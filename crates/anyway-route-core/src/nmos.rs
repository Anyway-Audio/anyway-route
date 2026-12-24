// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The engine as an AMWA NMOS node: its IS-04 v1.3 resources, computed from the patch and the
//! engine's states each time, never kept as a second record of them (docs/nmos.md).
//!
//! - **Node**: one per engine. Its ID is the device core's NMOS node ID of the engine's device
//!   ID (`anyway_control_nmos::IdScheme::from_device_id`): the same engine keeps it across
//!   restarts and upgrades; another engine (another device ID) has another.
//! - **Device**: one, labelled with the engine's name.
//! - **Source, Flow and Sender**: one each per send, their IDs name-based from the send's uid,
//!   so a rename or a format change keeps them.
//! - **Receiver**: one per output pair of the sound device ("Out 1-2", "Out 3-4", ...; an odd
//!   last output is a one-channel receiver). Its subscription is read from whichever
//!   subscription holds the pair's first output.
//!
//! [`Versions`] gives each resource its `version`: kept while the resource is unchanged, and
//! the next TAI time (strictly later) when it changes, so a registry sees every change.

use std::net::Ipv4Addr;

pub use anyway_control_nmos as model;
use anyway_control_nmos::api::NodeResources;
use anyway_control_nmos::bcp002::{self, Asset, GroupHint, Scope};
use anyway_control_nmos::is04::{
    Channel, Clock, Device, Endpoint, Endpointed, Flow, Format, Interface, MacAddress, Node,
    NodeApi, Protocol, Rational, Receiver, ReceiverCaps, ReceiverSubscription, Registration,
    ResourceCore, Sender, SenderSubscription, Source, API_VERSION, CONTROL_SR_CTRL_V1_1,
    CONTROL_SR_CTRL_V1_2, DEVICE_GENERIC, MEDIA_TYPE_L16, MEDIA_TYPE_L24, PTP_VERSION,
    TRANSPORT_RTP, TRANSPORT_RTP_MCAST,
};
use anyway_control_nmos::is08::CONTROL_CM_CTRL_V1_0;
use anyway_control_nmos::ncp;
use anyway_control_nmos::{IdScheme, TaiTime, Uuid};
use serde_json::Map;

use crate::core::Core;
use crate::network::ClockState;
use crate::patch::{Patch, SendStream, Subscription};

/// The port the NMOS APIs are served on when `--nmos` names none (nmos-cpp's node port; the
/// page keeps 8080, AES70 65000 and 65001).
pub const DEFAULT_PORT: u16 = 3212;

/// The PTP clock's name; a send on PTP time names it.
pub const PTP_CLOCK: &str = "clk0";
/// The engine's own clock's name; a send on the engine's own clock names it.
pub const OWN_CLOCK: &str = "clk1";

/// BCP-002-02's asset tags of the Node and the Device.
pub const MANUFACTURER: &str = "Anyway Audio";
/// The product named in the asset tags.
pub const PRODUCT: &str = "Anyway Route";
/// The function named in the asset tags.
pub const FUNCTION: &str = "Audio endpoint";
/// The BCP-002-01 group of every Receiver.
pub const RECEIVER_GROUP: &str = "Outputs";
/// The BCP-002-01 role of every send's Source, Flow and Sender.
pub const SEND_ROLE: &str = "Audio";

/// The vendor URN of the AES70 OCP.1 (TCP) control endpoint, in the Device's controls.
pub const CONTROL_AES70_TCP: &str = "urn:x-anyway:control:aes70-tcp";
/// The vendor URN of the AES70 WebSocket control endpoint, in the Device's controls.
pub const CONTROL_AES70_WS: &str = "urn:x-anyway:control:aes70-ws";

/// A network interface the node lists (IS-04 `interfaces`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeInterface {
    /// Its name, as the operating system calls it ("en0", "eth0").
    pub name: String,
    /// Its hardware address.
    pub mac: [u8; 6],
}

/// What the node is told by the program: where it is served and what it runs on. Nothing here
/// is kept anywhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeSettings {
    /// The `--interface` address: the Node's `href` and API endpoint.
    pub address: Ipv4Addr,
    /// The NMOS port.
    pub port: u16,
    /// The computer's name, if known.
    pub hostname: Option<String>,
    /// The `--interface`, and the `--second-interface` when one is given.
    pub interfaces: Vec<NodeInterface>,
    /// Sends go on the engine's own clock (`--send-own-clock`), not PTP.
    pub own_clock: bool,
    /// The AES70 endpoints listed as the Device's controls: OCP.1 over TCP, and the device
    /// core's WebSocket listener if it runs.
    pub aes70_tcp: Option<u16>,
    /// The device core's WebSocket port, if it runs.
    pub aes70_ws: Option<u16>,
    /// The IS-05 Connection API and the IS-08 Channel Mapping API are served (their controls
    /// are listed).
    pub connection_api: bool,
    /// The status monitors are served over IS-12 on the same port (their control is listed).
    pub ncp: bool,
    /// The `--second-interface` address, when one is given: a Receiver's second leg.
    pub second_address: Option<Ipv4Addr>,
}

impl NodeSettings {
    fn base(&self) -> String {
        format!("http://{}:{}", self.address, self.port)
    }

    /// The URL of the IS-12 endpoint.
    pub fn ncp_href(&self) -> String {
        format!("ws://{}:{}{}", self.address, self.port, ncp::PATH)
    }

    /// The URL of the Connection API at `version` (`v1.1` or `v1.2`), with its trailing slash.
    pub fn connection_href(&self, version: &str) -> String {
        format!("{}/x-nmos/connection/{version}/", self.base())
    }

    /// A Sender's transport file, on the Connection API (v1.1, which every IS-05 controller
    /// speaks).
    pub fn transport_file_href(&self, sender: Uuid) -> String {
        format!(
            "{}single/senders/{sender}/transportfile",
            self.connection_href("v1.1")
        )
    }
}

/// The IDs of this engine's resources.
pub fn ids(core: &Core) -> IdScheme {
    IdScheme::from_device_id(core.identity().aid)
}

/// The first output of each Receiver: 1, 3, 5, ... up to the device's outputs.
pub fn receiver_firsts(outputs: usize) -> impl Iterator<Item = u16> {
    let n = u16::try_from(outputs).unwrap_or(u16::MAX);
    (1..=n).step_by(2)
}

/// A Receiver's label: "Out 1-2", or "Out 5" for an odd last output.
pub fn receiver_label(first: u16, outputs: usize) -> String {
    if usize::from(first) < outputs {
        format!("Out {}-{}", first, first + 1)
    } else {
        format!("Out {first}")
    }
}

/// Which Receiver (its first output) output `output` belongs to (0 for 0, which is no output).
pub fn receiver_of(output: u16) -> u16 {
    output.saturating_sub(1 - output % 2)
}

/// The subscription the Receiver of the pair starting at output `first` is: the one that holds
/// output `first`, else the one that holds `first + 1` (a mono subscription on the pair's
/// second output), else none.
pub fn holder(patch: &Patch, first: u16) -> Option<&Subscription> {
    let holding = |output: u16| {
        patch
            .subscriptions
            .iter()
            .find(|s| s.map.iter().any(|m| m.output == output))
    };
    holding(first).or_else(|| first.checked_add(1).and_then(holding))
}

/// A send's audio bit depth, for the encodings IS-04 raw audio can describe here (L16, L24);
/// none for another, whose send is left out of the node.
fn bit_depth(encoding: &str) -> Option<u32> {
    if encoding.eq_ignore_ascii_case("L16") {
        Some(16)
    } else if encoding.eq_ignore_ascii_case("L24") {
        Some(24)
    } else {
        None
    }
}

/// Where a send's SDP is served: the Connection API's transport file when it is served, else
/// the device core's WebSocket listener's `GET /sdp/<endpoint>`, else nowhere.
fn manifest_href(settings: &NodeSettings, send: &SendStream, id: Uuid) -> Option<String> {
    if settings.connection_api {
        return Some(settings.transport_file_href(id));
    }
    settings
        .aes70_ws
        .map(|port| format!("http://{}:{port}/sdp/{}", settings.address, send.id))
}

/// The resource IDs of the sends, by send ID, for the caller's mapping.
pub fn sender_id(ids: &IdScheme, send: &SendStream) -> Uuid {
    ids.sender(&send.uid)
}

/// The Receiver ID of the pair starting at output `first`.
pub fn receiver_id(ids: &IdScheme, first: u16) -> Uuid {
    ids.receiver(u32::from(first))
}

fn clocks(clock: &ClockState) -> Vec<Clock> {
    // The grandmaster: the leader followed, or this engine's own clock while it leads.
    let gm = clock.leader.as_deref().or(match clock.role {
        crate::network::ClockRole::Leading => clock.own_identity.as_deref(),
        _ => None,
    });
    let ptp = gm
        .and_then(|g| g.to_ascii_lowercase().parse().ok())
        .map(|gmid| Clock::Ptp {
            name: PTP_CLOCK.into(),
            // A grandmaster of clock class 6 is locked to a primary reference (IEEE 1588 table 5):
            // traceable. The engine does not read the Announce's timeTraceable flag.
            traceable: clock.leader_quality.is_some_and(|q| q.class == 6),
            version: PTP_VERSION.into(),
            gmid,
            locked: clock.locked,
        });
    vec![
        ptp.unwrap_or(Clock::Internal {
            name: PTP_CLOCK.into(),
        }),
        Clock::Internal {
            name: OWN_CLOCK.into(),
        },
    ]
}

fn core_of(id: Uuid, label: impl Into<String>) -> ResourceCore {
    ResourceCore::new(id, TaiTime::ZERO, label)
}

fn tag_hint(core: &mut ResourceCore, group: &str, role: &str) {
    if let Ok(h) = GroupHint::new(bcp002::component(group), role, Scope::Device) {
        h.set_in(&mut core.tags);
    }
}

/// The node's resources as the engine is now, every `version` zero ([`Versions`] gives them).
pub fn describe(core: &Core, settings: &NodeSettings) -> NodeResources {
    let ids = ids(core);
    let patch = core.patch();
    let node_id = ids.node();
    let device_id = ids.device();
    let asset = Asset {
        manufacturer: MANUFACTURER.into(),
        product: PRODUCT.into(),
        instance_id: node_id.to_string(),
        functions: vec![FUNCTION.into()],
    };
    let interface_names: Vec<String> = settings.interfaces.iter().map(|i| i.name.clone()).collect();
    let first_interface = interface_names.first().cloned();

    let mut node_core = core_of(node_id, patch.name.clone());
    asset.set_node_tags(&mut node_core.tags);
    let node = Node {
        core: node_core,
        href: format!("{}/", settings.base()),
        hostname: settings.hostname.clone(),
        caps: Map::new(),
        api: NodeApi {
            versions: vec![API_VERSION.into()],
            endpoints: vec![Endpoint {
                host: settings.address.to_string(),
                port: settings.port,
                protocol: Protocol::Http,
                authorization: None,
            }],
        },
        services: Vec::new(),
        clocks: clocks(core.clock()),
        interfaces: settings
            .interfaces
            .iter()
            .map(|i| Interface {
                chassis_id: None,
                port_id: MacAddress(i.mac),
                name: i.name.clone(),
                attached_network_device: None,
            })
            .collect(),
    };

    let clock_name = if settings.own_clock {
        OWN_CLOCK
    } else {
        PTP_CLOCK
    };
    let (mut sources, mut flows, mut senders) = (Vec::new(), Vec::new(), Vec::new());
    // A send to a unicast address is a controller session's, not advertised.
    for send in patch.sends.iter().filter(|s| !s.is_unicast()) {
        let Some(bit_depth) = bit_depth(&send.format.encoding) else {
            continue;
        };
        let (source_id, flow_id, id) = (
            ids.source(&send.uid),
            ids.flow(&send.uid),
            ids.sender(&send.uid),
        );
        let mut c = core_of(source_id, send.name.clone());
        tag_hint(&mut c, &send.name, SEND_ROLE);
        sources.push(Source {
            core: c,
            grain_rate: None,
            caps: Map::new(),
            device_id,
            parents: Vec::new(),
            clock_name: Some(clock_name.into()),
            format: Format::Audio,
            channels: send
                .sources
                .iter()
                .map(|&input| Channel {
                    label: patch
                        .inputs
                        .get(usize::from(input).wrapping_sub(1))
                        .filter(|n| !n.is_empty())
                        .cloned()
                        .unwrap_or_else(|| format!("In {input}")),
                    symbol: None,
                })
                .collect(),
        });
        let mut c = core_of(flow_id, send.name.clone());
        tag_hint(&mut c, &send.name, SEND_ROLE);
        flows.push(Flow {
            core: c,
            grain_rate: None,
            source_id,
            device_id,
            parents: Vec::new(),
            format: Format::Audio,
            sample_rate: Rational::new(i64::from(send.format.sample_rate), 1),
            media_type: if bit_depth == 16 {
                MEDIA_TYPE_L16.into()
            } else {
                MEDIA_TYPE_L24.into()
            },
            bit_depth,
        });
        let mut c = core_of(id, send.name.clone());
        tag_hint(&mut c, &send.name, SEND_ROLE);
        senders.push(Sender {
            core: c,
            caps: None,
            flow_id: Some(flow_id),
            transport: TRANSPORT_RTP_MCAST.into(),
            device_id,
            manifest_href: manifest_href(settings, send, id),
            interface_bindings: first_interface.iter().cloned().collect(),
            subscription: SenderSubscription {
                receiver_id: None,
                active: send.enabled && !core.is_held(send.id),
            },
        });
    }

    // A subscription can take a second path (ST 2022-7) on the second interface: a Receiver is
    // bound to each interface the engine has (one leg each); a Sender sends on the first only.
    let bindings: Vec<String> = interface_names.iter().take(2).cloned().collect();
    let outputs = patch.outputs.len();
    let receivers: Vec<Receiver> = receiver_firsts(outputs)
        .map(|first| {
            let label = receiver_label(first, outputs);
            let mut c = core_of(receiver_id(&ids, first), label.clone());
            let names: Vec<&str> = patch
                .outputs
                .iter()
                .skip(usize::from(first) - 1)
                .take(2)
                .map(String::as_str)
                .collect();
            c.description = names.join(", ");
            tag_hint(&mut c, RECEIVER_GROUP, &label);
            let held = holder(patch, first);
            Receiver {
                core: c,
                device_id,
                transport: TRANSPORT_RTP.into(),
                interface_bindings: bindings.clone(),
                subscription: ReceiverSubscription {
                    sender_id: None,
                    active: held.is_some_and(|s| s.enabled && !core.is_held(s.id)),
                },
                format: Format::Audio,
                caps: ReceiverCaps {
                    media_types: Some(vec![MEDIA_TYPE_L24.into(), MEDIA_TYPE_L16.into()]),
                    other: Map::new(),
                },
            }
        })
        .collect();

    let mut controls = Vec::new();
    if settings.connection_api {
        controls.push(Endpointed::new(
            CONTROL_SR_CTRL_V1_1,
            settings.connection_href("v1.1"),
        ));
        controls.push(Endpointed::new(
            CONTROL_SR_CTRL_V1_2,
            settings.connection_href("v1.2"),
        ));
        controls.push(Endpointed::new(
            CONTROL_CM_CTRL_V1_0,
            format!("{}/x-nmos/channelmapping/v1.0/", settings.base()),
        ));
    }
    if settings.ncp {
        controls.push(Endpointed::new(ncp::CONTROL_NCP_V1_0, settings.ncp_href()));
    }
    if let Some(port) = settings.aes70_tcp {
        controls.push(Endpointed::new(
            CONTROL_AES70_TCP,
            format!("tcp://{}:{port}", settings.address),
        ));
    }
    if let Some(port) = settings.aes70_ws {
        controls.push(Endpointed::new(
            CONTROL_AES70_WS,
            format!("ws://{}:{port}/", settings.address),
        ));
    }
    let mut dev_core = core_of(device_id, patch.name.clone());
    // The engine's name is checked text; a tag the register would refuse is left out.
    let _ = asset.set_device_tags(&mut dev_core.tags);
    let device = Device {
        core: dev_core,
        kind: DEVICE_GENERIC.into(),
        node_id,
        senders: senders.iter().map(|s| s.core.id).collect(),
        receivers: receivers.iter().map(|r| r.core.id).collect(),
        controls,
    };
    NodeResources {
        node,
        devices: vec![device],
        sources,
        flows,
        senders,
        receivers,
    }
}

/// What changed between two descriptions: the resources to register again (parents first) and
/// those gone (to unregister, children first).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    pub changed: Vec<Registration>,
    pub removed: Vec<Uuid>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.removed.is_empty()
    }
}

/// Gives a new description its versions from the one before: an unchanged resource keeps its
/// version; a changed or new one takes the next TAI time after `now` (strictly later than
/// what it had); a resource gone is listed.
pub struct Versions;

trait Versioned: Clone + PartialEq {
    fn core(&self) -> &ResourceCore;
    fn core_mut(&mut self) -> &mut ResourceCore;
    fn registration(&self) -> Registration;
}

macro_rules! versioned {
    ($t:ty, $v:ident) => {
        impl Versioned for $t {
            fn core(&self) -> &ResourceCore {
                &self.core
            }
            fn core_mut(&mut self) -> &mut ResourceCore {
                &mut self.core
            }
            fn registration(&self) -> Registration {
                Registration::$v(self.clone())
            }
        }
    };
}
versioned!(Node, Node);
versioned!(Device, Device);
versioned!(Source, Source);
versioned!(Flow, Flow);
versioned!(Sender, Sender);
versioned!(Receiver, Receiver);

fn carry_one<T: Versioned>(before: Option<&T>, next: &mut T, now: TaiTime) -> bool {
    match before {
        Some(b) => {
            let mut same = next.clone();
            same.core_mut().version = b.core().version;
            if &same == b {
                next.core_mut().version = b.core().version;
                false
            } else {
                next.core_mut().version = b.core().version.next_version(now);
                true
            }
        }
        None => {
            next.core_mut().version = TaiTime::ZERO.next_version(now);
            true
        }
    }
}

fn carry_all<T: Versioned>(
    before: &[T],
    next: &mut [T],
    now: TaiTime,
    changes: &mut Changes,
    removed: &mut Vec<Uuid>,
) {
    for n in next.iter_mut() {
        let b = before.iter().find(|b| b.core().id == n.core().id);
        if carry_one(b, n, now) {
            changes.changed.push(n.registration());
        }
    }
    for b in before {
        if !next.iter().any(|n| n.core().id == b.core().id) {
            removed.push(b.core().id);
        }
    }
}

impl Versions {
    /// Versions `next` from `before` at TAI time `now`. With no `before` (the first), every
    /// resource is new.
    pub fn carry(
        before: Option<&NodeResources>,
        next: &mut NodeResources,
        now: TaiTime,
    ) -> Changes {
        let empty = NodeResources {
            node: next.node.clone(),
            devices: Vec::new(),
            sources: Vec::new(),
            flows: Vec::new(),
            senders: Vec::new(),
            receivers: Vec::new(),
        };
        let mut changes = Changes::default();
        let node_before = before.map(|b| &b.node);
        if carry_one(node_before, &mut next.node, now) {
            changes.changed.push(next.node.registration());
        }
        let b = before.unwrap_or(&empty);
        // Removed children first: receivers, senders, flows, sources, devices.
        let mut gone: [Vec<Uuid>; 5] = Default::default();
        carry_all(
            &b.devices,
            &mut next.devices,
            now,
            &mut changes,
            &mut gone[4],
        );
        carry_all(
            &b.sources,
            &mut next.sources,
            now,
            &mut changes,
            &mut gone[3],
        );
        carry_all(&b.flows, &mut next.flows, now, &mut changes, &mut gone[2]);
        carry_all(
            &b.senders,
            &mut next.senders,
            now,
            &mut changes,
            &mut gone[1],
        );
        carry_all(
            &b.receivers,
            &mut next.receivers,
            now,
            &mut changes,
            &mut gone[0],
        );
        changes.removed = gone.into_iter().flatten().collect();
        changes
    }
}

/// A MAC address for an interface whose hardware address cannot be read: locally administered
/// (bit 1 of the first byte set), from the engine's device ID, so it is stable and never a
/// real vendor's.
pub fn stand_in_mac(aid: &[u8; 16]) -> [u8; 6] {
    let mut m = [0u8; 6];
    m.copy_from_slice(&aid[..6]);
    m[0] = (m[0] & 0xfc) | 0x02;
    m
}

pub mod connection;
pub mod mapping;
pub mod monitor;

/// The APIs served beside `api::Api`'s own two, as `/x-nmos/` lists them.
pub const OTHER_APIS: [&str; 1] = ["channelmapping/"];

#[cfg(test)]
mod tests;
