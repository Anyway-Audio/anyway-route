// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The transport object: the engine's subscriptions as the input endpoints of the standard
//! class OcaMediaTransportApplication, and the sound device's outputs as its ports.

use std::collections::BTreeMap;

use aes70_device::generated::{OcaMediaTransportApplication, OcaNetworkApplication, OcaRoot};
use aes70_device::model::{
    oca_media_transport_application as mta, OcaCounter, OcaCounterSet, OcaIODirection, OcaMap,
    OcaMediaFrameFormat, OcaMediaStreamCastMode, OcaMediaStreamEndpoint,
    OcaMediaStreamEndpointCommand as Command, OcaMediaStreamEndpointState as EpState,
    OcaMediaStreamEndpointStatus, OcaMediaStreamMode, OcaMultiMap, OcaPort, OcaPortID,
    OcaSecurityType, OcaStatus, OCA_MEDIA_TRANSPORT_APPLICATION,
};
use aes70_device::{impl_object, Context};
use paradiso_proto::sdp::Sdp;

use super::adaptation::{self, Adaptation};
use super::Clock;
use crate::core::{lock, Core, Refused, Shared};
use crate::patch::{MapEntry, PatchError, PathEntry, Subscription, MAX_SUBSCRIPTIONS};
use crate::resolve::{Fine, State};

/// The transport object's role and label.
pub const ROLE: &str = "Streams";
/// The most stream channels an endpoint's map may name, and a stream may have.
pub use crate::patch::MAX_CHANNELS;
/// The roles of an endpoint's counters, IDs 1 to 4, in the order of State::counters.
pub const COUNTER_ROLES: [&str; 4] = ["Lost packets", "Late packets", "Gaps played", "Resyncs"];
/// ErrorHalt's error code for a name conflict.
pub const ERROR_CONFLICT: u16 = 1;
/// ErrorHalt's error code for a stream whose format cannot be played.
pub const ERROR_FORMAT: u16 = 2;

pub struct Transport {
    core: Shared,
    clock: Clock,
    /// The counter values at each endpoint's last ResetEndpointCounterSet; not in the patch file.
    offsets: BTreeMap<u32, [u64; 4]>,
    /// The endpoints and statuses as last raised in PropertyChanged, so that a change already
    /// told is not told again.
    told_endpoints: Option<Vec<OcaMediaStreamEndpoint>>,
    told_statuses: Option<OcaMap<u32, OcaMediaStreamEndpointStatus>>,
}

/// The stream mode of an endpoint with no description.
pub fn no_stream_mode() -> OcaMediaStreamMode {
    OcaMediaStreamMode {
        frame_format: OcaMediaFrameFormat::Undefined,
        encoding_type: String::new(),
        sampling_rate: 0.0,
        channel_count: 0,
        packet_time: 0.0,
    }
}

/// The rate and channel count of a description; the empty mode if there is none or it does not parse.
fn stream_mode(sdp: Option<&str>) -> OcaMediaStreamMode {
    let stream = sdp
        .and_then(|t| Sdp::parse(t).ok())
        .and_then(|s| s.streams().into_iter().next());
    match stream {
        Some(s) => OcaMediaStreamMode {
            sampling_rate: s.sample_rate as f32,
            channel_count: s.channels,
            ..no_stream_mode()
        },
        None => no_stream_mode(),
    }
}

fn port(index: u16) -> OcaPortID {
    OcaPortID {
        direction: OcaIODirection::Output,
        index,
    }
}

/// The endpoint for path `path` (0 or 1) of a subscription.
fn endpoint_of(s: &Subscription, path: usize) -> OcaMediaStreamEndpoint {
    let p = &s.paths[path];
    let mut map: Vec<(u16, OcaPortID)> =
        s.map.iter().map(|e| (e.channel, port(e.output))).collect();
    map.sort_by_key(|(c, p)| (*c, p.index));
    OcaMediaStreamEndpoint {
        id_internal: p.endpoint,
        id_external: s.identity.clone().unwrap_or_default().into_bytes(),
        direction: OcaIODirection::Input,
        user_label: s.label.clone(),
        network_assignment_i_ds: Vec::new(),
        stream_mode_capability_i_ds: Vec::new(),
        clock_o_no: 0,
        channel_map_dynamic: true,
        channel_map: OcaMultiMap(map),
        alignment_level: 0.0,
        current_stream_mode: stream_mode(p.sdp.as_deref()),
        security_type: OcaSecurityType::None,
        stream_cast_mode: OcaMediaStreamCastMode::Unknown,
        adaptation_data: adaptation::write(&Adaptation {
            name: s.name.clone(),
            identity: s.identity.clone(),
            sdp: p.sdp.clone(),
        }),
        redundant_set_id: s.redundant_set,
    }
}

/// The subscription an endpoint belongs to and which of its paths it is.
fn find(core: &Core, endpoint: u32) -> Option<(&Subscription, usize)> {
    core.patch().subscriptions.iter().find_map(|s| {
        s.paths
            .iter()
            .position(|p| p.endpoint == endpoint)
            .map(|i| (s, i))
    })
}

/// Every stored path, as endpoints, in the patch's order.
pub(super) fn endpoints(core: &Core) -> Vec<OcaMediaStreamEndpoint> {
    core.patch()
        .subscriptions
        .iter()
        .flat_map(|s| (0..s.paths.len()).map(move |i| endpoint_of(s, i)))
        .collect()
}

/// The standard state for a fine state; a subscription with no state yet reads as Missing.
fn status_for(fine: Option<Fine>) -> OcaMediaStreamEndpointStatus {
    let (state, error_code) = match fine.unwrap_or(Fine::Missing) {
        Fine::Disabled | Fine::NoOutputs => (EpState::NotReady, 0),
        Fine::Missing | Fine::NoOutputDevice => (EpState::Ready, 0),
        Fine::Found => (EpState::Connected, 0),
        Fine::Receiving => (EpState::Running, 0),
        Fine::Conflict => (EpState::ErrorHalt, ERROR_CONFLICT),
        Fine::FormatMismatch => (EpState::ErrorHalt, ERROR_FORMAT),
    };
    OcaMediaStreamEndpointStatus { state, error_code }
}

fn status_of(core: &Core, s: &Subscription, path: usize) -> OcaMediaStreamEndpointStatus {
    if path == 0 {
        status_for(core.state(s.id).map(|st| st.fine))
    } else {
        // Only the first path is run.
        status_for(Some(Fine::Disabled))
    }
}

pub(super) fn statuses(core: &Core) -> OcaMap<u32, OcaMediaStreamEndpointStatus> {
    OcaMap(
        core.patch()
            .subscriptions
            .iter()
            .flat_map(|s| {
                s.paths
                    .iter()
                    .enumerate()
                    .map(move |(i, p)| (p.endpoint, status_of(core, s, i)))
            })
            .collect(),
    )
}

/// What a refused edit answers.
pub(super) fn refused(e: Refused) -> OcaStatus {
    match e {
        Refused::NotSaved(_) => OcaStatus::DeviceError,
        Refused::Patch(PatchError::TooMany | PatchError::TooManySends) => OcaStatus::BufferOverflow,
        Refused::Patch(
            PatchError::EmptyName | PatchError::BadText(_) | PatchError::DuplicateSendName,
        ) => OcaStatus::ParameterError,
        Refused::Patch(PatchError::TooLong(_)) => OcaStatus::ParameterOutOfRange,
        Refused::Patch(PatchError::BadId(_) | PatchError::InputsFixed) => OcaStatus::DeviceError,
        Refused::Patch(
            PatchError::UnknownId(_)
            | PatchError::UnknownOutput(_)
            | PatchError::DuplicateOutputInMap(_)
            | PatchError::BadChannel(_)
            | PatchError::UnknownSource(_)
            | PatchError::BadSources
            | PatchError::BadGroup(_)
            | PatchError::BadPort,
        ) => OcaStatus::ParameterOutOfRange,
    }
}

/// An endpoint's channel map as the patch's, every port checked against the outputs.
fn to_map(map: &OcaMultiMap<u16, OcaPortID>, outputs: usize) -> Result<Vec<MapEntry>, OcaStatus> {
    map.0
        .iter()
        .map(|(channel, p)| {
            let known = p.direction == OcaIODirection::Output
                && p.index >= 1
                && usize::from(p.index) <= outputs;
            if !known || !(1..=MAX_CHANNELS).contains(channel) {
                return Err(OcaStatus::ParameterOutOfRange);
            }
            Ok(MapEntry {
                output: p.index,
                channel: *channel,
            })
        })
        .collect()
}

/// A description of a stream with more than MAX_CHANNELS channels: ParameterOutOfRange. Such a
/// stream is never joined; it is refused here rather than stored.
fn check_channels(sdp: Option<&str>) -> Result<(), OcaStatus> {
    let wide = sdp
        .and_then(|t| Sdp::parse(t).ok())
        .is_some_and(|s| s.streams().iter().any(|s| s.channels > MAX_CHANNELS));
    if wide {
        Err(OcaStatus::ParameterOutOfRange)
    } else {
        Ok(())
    }
}

fn subscription_of(core: &Core, endpoint: u32) -> Result<u32, OcaStatus> {
    find(core, endpoint)
        .map(|(s, _)| s.id)
        .ok_or(OcaStatus::ParameterOutOfRange)
}

impl Transport {
    pub(super) fn new(core: Shared, clock: Clock) -> Transport {
        Transport {
            core,
            clock,
            offsets: BTreeMap::new(),
            told_endpoints: None,
            told_statuses: None,
        }
    }

    /// Makes an edit through the core and, if it is made, raises the new endpoints.
    fn edit<R>(
        &mut self,
        cx: &mut Context<'_>,
        f: impl FnOnce(&mut Core, u64, u64) -> Result<R, OcaStatus>,
    ) -> Result<R, OcaStatus> {
        let (now_ms, unix_ms) = (self.clock)();
        let (result, list) = {
            let mut core = lock(&self.core);
            let result = f(&mut core, now_ms, unix_ms)?;
            (result, endpoints(&core))
        };
        cx.property_changed(mta::PROP_ENDPOINTS, &list);
        self.told_endpoints = Some(list);
        Ok(result)
    }

    /// Raises what changed since it was last told: called by announce, outside the core's lock.
    pub(super) fn tell(
        &mut self,
        cx: &mut Context<'_>,
        endpoints: Vec<OcaMediaStreamEndpoint>,
        statuses: OcaMap<u32, OcaMediaStreamEndpointStatus>,
    ) {
        if self.told_endpoints.as_ref() != Some(&endpoints) {
            cx.property_changed(mta::PROP_ENDPOINTS, &endpoints);
            self.told_endpoints = Some(endpoints);
        }
        if self.told_statuses.as_ref() != Some(&statuses) {
            cx.property_changed(mta::PROP_ENDPOINT_STATUSES, &statuses);
            self.told_statuses = Some(statuses);
        }
    }

    fn counter_set(&self, core: &Core, endpoint: u32) -> Result<OcaCounterSet, OcaStatus> {
        let (s, path) = find(core, endpoint).ok_or(OcaStatus::ParameterOutOfRange)?;
        let raw = match path {
            0 => core.state(s.id).map_or([0; 4], |st: &State| st.counters),
            _ => [0; 4],
        };
        let offset = self.offsets.get(&endpoint).copied().unwrap_or([0; 4]);
        let counters = (0..4)
            .map(|i| OcaCounter {
                id: i as u16 + 1,
                value: raw[i].saturating_sub(offset[i]),
                initial_value: 0,
                role: COUNTER_ROLES[i].to_string(),
                notifiers: Vec::new(),
            })
            .collect();
        Ok(OcaCounterSet {
            id: endpoint.to_be_bytes().to_vec(),
            counters,
        })
    }
}

impl OcaRoot for Transport {}

impl OcaNetworkApplication for Transport {
    fn get_label(&mut self, _cx: &mut Context<'_>) -> Result<String, OcaStatus> {
        Ok(ROLE.to_string())
    }

    /// The block holding it, as aes70-device's agents answer.
    fn get_owner(&mut self, cx: &mut Context<'_>) -> Result<u32, OcaStatus> {
        Ok(cx.tree().parent(cx.this()).unwrap_or(0))
    }

    /// From the root block's member down to it, the root block not in it, as aes70-device's
    /// agents answer.
    fn get_path(&mut self, cx: &mut Context<'_>) -> Result<(Vec<String>, Vec<u32>), OcaStatus> {
        let tree = cx.tree();
        let (mut roles, mut onos) = (Vec::new(), Vec::new());
        let mut ono = cx.this();
        while let Some(parent) = tree.parent(ono) {
            roles.push(tree.role(ono).unwrap_or_default().to_string());
            onos.push(ono);
            ono = parent;
        }
        roles.reverse();
        onos.reverse();
        Ok((roles, onos))
    }
}

impl OcaMediaTransportApplication for Transport {
    fn get_ports(&mut self, cx: &mut Context<'_>) -> Result<Vec<OcaPort>, OcaStatus> {
        let owner = cx.this();
        let core = lock(&self.core);
        Ok((1..)
            .zip(&core.patch().outputs)
            .map(|(i, name)| OcaPort {
                owner,
                id: port(i),
                role: name.clone(),
            })
            .collect())
    }

    fn get_port_name(&mut self, _cx: &mut Context<'_>, id: OcaPortID) -> Result<String, OcaStatus> {
        let core = lock(&self.core);
        let index = usize::from(id.index).checked_sub(1);
        match (
            id.direction,
            index.and_then(|i| core.patch().outputs.get(i)),
        ) {
            (OcaIODirection::Output, Some(name)) => Ok(name.clone()),
            _ => Err(OcaStatus::ParameterOutOfRange),
        }
    }

    fn get_max_endpoint_counts(&mut self, _cx: &mut Context<'_>) -> Result<(u16, u16), OcaStatus> {
        Ok((MAX_SUBSCRIPTIONS as u16, 0))
    }

    fn get_max_ports_per_channel(&mut self, _cx: &mut Context<'_>) -> Result<u16, OcaStatus> {
        Ok(1)
    }

    fn get_max_channels_per_endpoint(&mut self, _cx: &mut Context<'_>) -> Result<u16, OcaStatus> {
        Ok(MAX_CHANNELS)
    }

    fn get_endpoints(
        &mut self,
        _cx: &mut Context<'_>,
    ) -> Result<Vec<OcaMediaStreamEndpoint>, OcaStatus> {
        Ok(endpoints(&lock(&self.core)))
    }

    fn get_endpoint(
        &mut self,
        _cx: &mut Context<'_>,
        id: u32,
    ) -> Result<OcaMediaStreamEndpoint, OcaStatus> {
        let core = lock(&self.core);
        let (s, path) = find(&core, id).ok_or(OcaStatus::ParameterOutOfRange)?;
        Ok(endpoint_of(s, path))
    }

    fn get_endpoint_statuses(
        &mut self,
        _cx: &mut Context<'_>,
    ) -> Result<OcaMap<u32, OcaMediaStreamEndpointStatus>, OcaStatus> {
        Ok(statuses(&lock(&self.core)))
    }

    fn get_endpoint_status(
        &mut self,
        _cx: &mut Context<'_>,
        id: u32,
    ) -> Result<OcaMediaStreamEndpointStatus, OcaStatus> {
        let core = lock(&self.core);
        let (s, path) = find(&core, id).ok_or(OcaStatus::ParameterOutOfRange)?;
        Ok(status_of(&core, s, path))
    }

    fn add_endpoint(
        &mut self,
        cx: &mut Context<'_>,
        endpoint: OcaMediaStreamEndpoint,
        initial_status: EpState,
    ) -> Result<OcaMediaStreamEndpoint, OcaStatus> {
        if endpoint.direction != OcaIODirection::Input {
            return Err(OcaStatus::ParameterOutOfRange);
        }
        let a =
            adaptation::parse(&endpoint.adaptation_data).map_err(|_| OcaStatus::ParameterError)?;
        check_channels(a.sdp.as_deref())?;
        let identity = match a.identity {
            Some(id) => Some(id),
            None if endpoint.id_external.is_empty() => None,
            None => Some(
                String::from_utf8(endpoint.id_external.clone())
                    .map_err(|_| OcaStatus::ParameterError)?,
            ),
        };
        self.edit(cx, |core, now_ms, unix_ms| {
            let map = to_map(&endpoint.channel_map, core.patch().outputs.len())?;
            let set = endpoint.redundant_set_id;
            // A second path must name its set's stream; a set has two paths at most. Its own
            // map, label and initial status are not used.
            let pair = match core
                .patch()
                .subscriptions
                .iter()
                .find(|s| set != 0 && s.redundant_set == set)
            {
                Some(s) if s.paths.len() >= 2 => return Err(OcaStatus::ParameterOutOfRange),
                Some(s) if s.name != a.name => return Err(OcaStatus::ParameterError),
                Some(s) => Some(s.id),
                None => None,
            };
            let id = match pair {
                Some(id) => core.add_path(now_ms, unix_ms, id, a.sdp).map_err(refused)?,
                None => {
                    let id = core.patch().next_id();
                    let sub = Subscription {
                        id,
                        label: endpoint.user_label.clone(),
                        name: a.name,
                        identity,
                        enabled: initial_status != EpState::NotReady,
                        last_ptp: false,
                        redundant_set: set,
                        map,
                        paths: vec![PathEntry {
                            endpoint: id,
                            sdp: a.sdp,
                        }],
                    };
                    core.add(now_ms, unix_ms, sub).map_err(refused)?
                }
            };
            let (s, path) = find(core, id).ok_or(OcaStatus::DeviceError)?;
            Ok(endpoint_of(s, path))
        })
    }

    fn delete_endpoint(&mut self, cx: &mut Context<'_>, id: u32) -> Result<(), OcaStatus> {
        self.edit(cx, |core, now_ms, unix_ms| {
            match core.patch().get(id) {
                Some(_) => core.remove(now_ms, unix_ms, id),
                None => core.remove_path(now_ms, unix_ms, id),
            }
            .map_err(refused)
        })?;
        self.offsets.remove(&id);
        Ok(())
    }

    fn apply_endpoint_command(
        &mut self,
        cx: &mut Context<'_>,
        endpoint_id: u32,
        command: Command,
    ) -> Result<(), OcaStatus> {
        let enable = match command {
            Command::ConnectAndStart | Command::Connect | Command::Start | Command::SetReady => {
                true
            }
            Command::StopAndDisconnect | Command::Disconnect | Command::Stop => false,
            Command::None => {
                subscription_of(&lock(&self.core), endpoint_id)?;
                return Ok(());
            }
        };
        self.edit(cx, |core, now_ms, unix_ms| {
            let id = subscription_of(core, endpoint_id)?;
            core.set_enabled(now_ms, unix_ms, id, enable)
                .map_err(refused)
        })
    }

    fn set_endpoint_user_label(
        &mut self,
        cx: &mut Context<'_>,
        endpoint_id: u32,
        label: String,
    ) -> Result<(), OcaStatus> {
        self.edit(cx, |core, now_ms, unix_ms| {
            let id = subscription_of(core, endpoint_id)?;
            core.set_label(now_ms, unix_ms, id, label).map_err(refused)
        })
    }

    fn set_endpoint_channel_map(
        &mut self,
        cx: &mut Context<'_>,
        endpoint_id: u32,
        channel_map: OcaMultiMap<u16, OcaPortID>,
    ) -> Result<(), OcaStatus> {
        self.edit(cx, |core, now_ms, unix_ms| {
            let id = subscription_of(core, endpoint_id)?;
            let map = to_map(&channel_map, core.patch().outputs.len())?;
            core.set_map(now_ms, unix_ms, id, map).map_err(refused)
        })
    }

    /// The stream a subscription names, through its first path's endpoint only.
    fn set_endpoint_adaptation_data(
        &mut self,
        cx: &mut Context<'_>,
        endpoint_id: u32,
        data: Vec<u8>,
    ) -> Result<(), OcaStatus> {
        let a = adaptation::parse(&data).map_err(|_| OcaStatus::ParameterError)?;
        check_channels(a.sdp.as_deref())?;
        self.edit(cx, |core, now_ms, unix_ms| {
            if core.patch().get(endpoint_id).is_none() {
                return Err(OcaStatus::ParameterOutOfRange);
            }
            core.set_source(now_ms, unix_ms, endpoint_id, a.name, a.sdp)
                .map_err(refused)
        })
    }

    fn get_endpoint_counter_sets(
        &mut self,
        _cx: &mut Context<'_>,
    ) -> Result<OcaMap<u32, OcaCounterSet>, OcaStatus> {
        let core = lock(&self.core);
        endpoints(&core)
            .iter()
            .map(|e| Ok((e.id_internal, self.counter_set(&core, e.id_internal)?)))
            .collect::<Result<Vec<_>, _>>()
            .map(OcaMap)
    }

    fn get_endpoint_counter_set(
        &mut self,
        _cx: &mut Context<'_>,
        endpoint_id: u32,
    ) -> Result<OcaCounterSet, OcaStatus> {
        self.counter_set(&lock(&self.core), endpoint_id)
    }

    fn get_endpoint_counter(
        &mut self,
        _cx: &mut Context<'_>,
        endpoint_id: u32,
        counter_id: u16,
    ) -> Result<OcaCounter, OcaStatus> {
        let set = self.counter_set(&lock(&self.core), endpoint_id)?;
        set.counters
            .into_iter()
            .find(|c| c.id == counter_id)
            .ok_or(OcaStatus::ParameterOutOfRange)
    }

    /// Resets the endpoint's whole set; the second input is not used.
    fn reset_endpoint_counter_set(
        &mut self,
        _cx: &mut Context<'_>,
        endpoint_id: u32,
        _counter_id: u16,
    ) -> Result<(), OcaStatus> {
        let core = lock(&self.core);
        let (s, path) = find(&core, endpoint_id).ok_or(OcaStatus::ParameterOutOfRange)?;
        let now = match path {
            0 => core.state(s.id).map_or([0; 4], |st| st.counters),
            _ => [0; 4],
        };
        drop(core);
        self.offsets.insert(endpoint_id, now);
        Ok(())
    }
}

impl_object!(
    Transport,
    OcaMediaTransportApplication,
    OCA_MEDIA_TRANSPORT_APPLICATION
);
