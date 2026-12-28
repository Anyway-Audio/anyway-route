// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! AnywayRoutes: a channel map changed by what is to be different, not given whole. Two controllers
//! that change one stream's outputs at once each made their map of the same one before, so with
//! SetEndpointChannelMap the later call takes the earlier one's change back, and both are told OK.
//! Here each says its own entries alone, and the engine joins them to the map as it stands.

use anyway_control_device::generated::{dispatch_oca_agent, OcaRoot};
use anyway_control_device::model::{
    ClassInfo, MethodId, OcaIODirection, OcaMultiMap, OcaPortID, OcaStatus, OCA_AGENT,
};
use anyway_control_device::ocp1::Params;
use anyway_control_device::{impl_agent, AgentBase, Context, Need, Object};
use anyway_control_face::{Change, ChangeSource, EndpointId, Host, HostCell, MapEntry};

use super::CoreCell;

/// The object's role: controllers find it by this.
pub const ROLE: &str = "Anyway Routes";
/// Its object number, away from the others' (which follow one another from 4096); not contract.
pub const OBJECT: u32 = 64001;
/// The class's index (docs/aes70-numbers.md).
pub const CLASS_INDEX: u16 = 7;
/// ChangeEndpointChannelMap(endpoint, set, clear).
pub const CHANGE_ENDPOINT_CHANNEL_MAP: MethodId = MethodId { level: 3, index: 1 };

const CLASS_ID: [u16; 6] = anyway_control_face::numbers::class_id(CLASS_INDEX);

pub static ANYWAY_ROUTES: ClassInfo = ClassInfo {
    name: "AnywayRoutes",
    class_id: &CLASS_ID,
    version: 1,
    parent: Some(&OCA_AGENT),
    is_abstract: false,
    deprecated: false,
    properties: &[],
    methods: &[],
    events: &[],
};

type Entries = OcaMultiMap<u16, OcaPortID>;

pub struct AnywayRoutes {
    base: AgentBase,
    cell: CoreCell,
}

impl AnywayRoutes {
    pub fn new(cell: CoreCell) -> AnywayRoutes {
        AnywayRoutes {
            base: AgentBase::new(ROLE),
            cell,
        }
    }
}

impl OcaRoot for AnywayRoutes {}
impl_agent!(AnywayRoutes, base);

impl Object for AnywayRoutes {
    fn class(&self) -> &'static ClassInfo {
        &ANYWAY_ROUTES
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn method_access(&self, method: MethodId) -> Need {
        match method {
            CHANGE_ENDPOINT_CHANNEL_MAP => Need::Operate,
            _ => anyway_control_device::method_access(&ANYWAY_ROUTES, method),
        }
    }

    fn dispatch(
        &mut self,
        cx: &mut Context<'_>,
        method: MethodId,
        param_count: u8,
        params: &[u8],
        out: &mut Vec<u8>,
    ) -> Result<u8, OcaStatus> {
        if method != CHANGE_ENDPOINT_CHANNEL_MAP {
            return dispatch_oca_agent(self, cx, method, param_count, params, out);
        }
        let (id, set, clear) = <(u32, Entries, Entries)>::decode_params(param_count, params)
            .map_err(|_| OcaStatus::BadFormat)?;
        let src = ChangeSource::of(cx.grant());
        // Read, joined and saved with the core held: nobody's change comes between.
        self.cell.with(|h| {
            if let Some(change) = joined(&*h, EndpointId(id), &set.0, &clear.0)? {
                h.authorize(&src, &change)
                    .map_err(|_| OcaStatus::PermissionDenied)?;
                let now = h.now();
                h.apply(now, &src, change).map_err(|r| r.status())?;
            }
            Ok(0)
        })
    }
}

/// The change that puts the entries of `set` in endpoint `id`'s map and takes those of `clear` out
/// of it, which go only as they are given: channel and port. A subscription left with none is
/// removed. None: nothing would be different.
fn joined(
    h: &dyn Host,
    id: EndpointId,
    set: &[(u16, OcaPortID)],
    clear: &[(u16, OcaPortID)],
) -> Result<Option<Change>, OcaStatus> {
    let out_of_range = Err(OcaStatus::ParameterOutOfRange);
    let limits = h.info().limits;
    let (mut receive, mut second, mut send) = (None, false, None);
    h.receivers(&mut |e, c, _| {
        if e == id {
            receive = Some(c.map.clone());
        }
        second |= c.second_path.as_ref().is_some_and(|p| p.endpoint == id);
    });
    h.senders(&mut |e, c, _| {
        if e == id {
            send = Some(c.sources.clone());
        }
    });
    if second {
        return Err(OcaStatus::InvalidRequest);
    }
    let ports = h.ports();
    if let Some(sources) = send {
        // By the send's channel, each of which takes one input.
        let mut map: std::collections::BTreeMap<u16, u16> = (1..).zip(sources.clone()).collect();
        let input = |p: &OcaPortID| {
            p.direction == OcaIODirection::Input
                && (1..=ports.inputs.len()).contains(&usize::from(p.index))
        };
        map.retain(|k, n| !clear.iter().any(|(ch, p)| ch == k && p.index == *n));
        for (ch, p) in set {
            if !input(p) {
                return out_of_range;
            }
            map.insert(*ch, p.index);
        }
        if map.is_empty()
            || map.len() > usize::from(limits.max_channels_per_send)
            || !map.keys().copied().eq(1..=map.len() as u16)
        {
            return out_of_range;
        }
        let next: Vec<u16> = map.into_values().collect();
        return Ok((next != sources).then_some(Change::SetSenderSources { id, sources: next }));
    }
    let Some(was) = receive else {
        // Removed meanwhile (an ID is never given again): what was to be taken away is gone.
        return if set.is_empty() {
            Ok(None)
        } else {
            out_of_range
        };
    };
    let mut listed: std::collections::BTreeSet<u16> = (1..).take(ports.outputs.len()).collect();
    h.more_outputs(&mut |n, _| {
        listed.insert(n);
    });
    let mut map = was.clone();
    map.retain(|m| {
        let goes = |(ch, p): &(u16, OcaPortID)| *ch == m.channel && p.index == m.output;
        !clear.iter().any(goes) && !set.iter().any(|(_, p)| p.index == m.output)
    });
    for (channel, p) in set {
        if p.direction != OcaIODirection::Output
            || !listed.contains(&p.index)
            || !(1..=limits.max_channels_per_receive).contains(channel)
        {
            return out_of_range;
        }
        map.push(MapEntry {
            channel: *channel,
            output: p.index,
        });
    }
    if map.is_empty() {
        return Ok(Some(Change::Remove(id)));
    }
    let same = map.len() == was.len() && map.iter().all(|m| was.contains(m));
    Ok((!same).then_some(Change::SetMap { id, map }))
}
