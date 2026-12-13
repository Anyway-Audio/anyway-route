// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The extension object: what the standard class has no place for, the fine state of each
//! subscription, its receive counts and the event history. A hand-written class derived from OcaAgent, with a
//! proprietary class ID.

use aes70_device::generated::{dispatch_oca_agent, OcaRoot};
use aes70_device::model::{
    ClassInfo, EventId, EventInfo, FieldDesc, Getter, MethodId, MethodInfo, OcaStatus, ParamInfo,
    PropertyId, PropertyInfo, StructDesc, TypeDesc, OCA_AGENT,
};
use aes70_device::ocp1::{Decode, DecodeError, Encode, EncodeError, Params, Reader};
use aes70_device::{impl_agent, AgentBase, Context, Object};

use crate::core::{lock, Core, Shared};
use crate::dropouts::Counts;
use crate::history::Event;
use crate::patch::Subscription;
use crate::resolve::{Fine, Flags, State};

/// The organisation ID in the extension's class ID. A placeholder: not registered with the
/// IEEE, and chosen so that it cannot be anyone's (its group bit is set).
pub const ORGANISATION_ID: [u8; 3] = [0xFF, 0xFF, 0xFF];

/// The extension object's role and label.
pub const ROLE: &str = "Cielo";

pub const GET_STATES: MethodId = MethodId { level: 3, index: 1 };
pub const GET_HISTORY: MethodId = MethodId { level: 3, index: 2 };
/// 3.3 to 3.5 are the send side's (GetSendStates, GetDeviceStates, RepickSendGroup).
pub const GET_COUNTERS: MethodId = MethodId { level: 3, index: 6 };
pub const PROP_STATES: PropertyId = PropertyId { level: 3, index: 1 };
/// Read by GetCounters; never raised as PropertyChanged (it changes with every packet). 3.2 and
/// 3.3 are the send side's (SendStates, DeviceStates).
pub const PROP_COUNTERS: PropertyId = PropertyId { level: 3, index: 4 };
pub const EVENT_HISTORY_ADDED: EventId = EventId { level: 3, index: 1 };
/// OcaRoot's SetLabel, refused: the extension's label is its role.
const SET_LABEL: MethodId = MethodId { level: 2, index: 2 };
/// The most one GetHistory answer carries, encoded: the newest lines that fit.
pub const HISTORY_ANSWER_MAX: usize = 256 * 1024;

/// OcaAgent's class ID fields, then the proprietary fields: a 65535 sentinel, then the reserved
/// byte (0) and the three organisation ID bytes packed into two 16-bit fields (the layout of
/// the model's OcaClassAuthorityID), then this class's index, 1. Provisional.
const fn class_id(org: [u8; 3]) -> [u16; 6] {
    let agent = OCA_AGENT.class_id;
    [
        agent[0],
        agent[1],
        0xFFFF,
        org[0] as u16,
        ((org[1] as u16) << 8) | org[2] as u16,
        1,
    ]
}

const CLASS_ID: [u16; 6] = class_id(ORGANISATION_ID);

static STATE: StructDesc = StructDesc {
    name: "CieloState",
    fields: &[
        FieldDesc {
            name: "EndpointID",
            ty: TypeDesc::U32,
        },
        FieldDesc {
            name: "FineState",
            ty: TypeDesc::U8,
        },
        FieldDesc {
            name: "Flags",
            ty: TypeDesc::BitSet,
        },
        FieldDesc {
            name: "StreamName",
            ty: TypeDesc::String,
        },
        FieldDesc {
            name: "Identity",
            ty: TypeDesc::String,
        },
        FieldDesc {
            name: "LastHeard",
            ty: TypeDesc::U64,
        },
        FieldDesc {
            name: "Delay",
            ty: TypeDesc::F32,
        },
    ],
};

const fn u64_field(name: &'static str) -> FieldDesc {
    FieldDesc {
        name,
        ty: TypeDesc::U64,
    }
}

static COUNTS: StructDesc = StructDesc {
    name: "CieloCounts",
    fields: &[
        u64_field("Received"),
        u64_field("Lost"),
        u64_field("Late"),
        u64_field("Reordered"),
        u64_field("Resyncs"),
        u64_field("Dropouts"),
        u64_field("DropoutTime"),
    ],
};

static COUNTERS: StructDesc = StructDesc {
    name: "CieloCounters",
    fields: &[
        FieldDesc {
            name: "EndpointID",
            ty: TypeDesc::U32,
        },
        u64_field("ReceivingSince"),
        FieldDesc {
            name: "SinceReceiving",
            ty: TypeDesc::Struct(&COUNTS),
        },
        FieldDesc {
            name: "SinceStart",
            ty: TypeDesc::Struct(&COUNTS),
        },
    ],
};

static HISTORY_LINE: StructDesc = StructDesc {
    name: "CieloHistoryLine",
    fields: &[
        FieldDesc {
            name: "Sequence",
            ty: TypeDesc::U64,
        },
        FieldDesc {
            name: "Time",
            ty: TypeDesc::U64,
        },
        FieldDesc {
            name: "EndpointID",
            ty: TypeDesc::U32,
        },
        FieldDesc {
            name: "Line",
            ty: TypeDesc::String,
        },
    ],
};

/// The extension's class: CieloSubscriptions, derived from OcaAgent.
pub static CIELO_SUBSCRIPTIONS: ClassInfo = ClassInfo {
    name: "CieloSubscriptions",
    class_id: &CLASS_ID,
    version: 1,
    parent: Some(&OCA_AGENT),
    is_abstract: false,
    deprecated: false,
    properties: &[
        PropertyInfo {
            name: "States",
            id: PROP_STATES,
            type_name: "Vec<CieloState>",
            ty: TypeDesc::List(&TypeDesc::Struct(&STATE)),
            deprecated: false,
            alias_of: None,
            // Read by GetStates (its one output); no method sets it.
            getter: Some(Getter {
                method: GET_STATES,
                value: 0,
                min: None,
                max: None,
            }),
            setter: None,
        },
        PropertyInfo {
            name: "Counters",
            id: PROP_COUNTERS,
            type_name: "Vec<CieloCounters>",
            ty: TypeDesc::List(&TypeDesc::Struct(&COUNTERS)),
            deprecated: false,
            alias_of: None,
            // Read by GetCounters; no method sets it, and it is not raised.
            getter: Some(Getter {
                method: GET_COUNTERS,
                value: 0,
                min: None,
                max: None,
            }),
            setter: None,
        },
    ],
    methods: &[
        MethodInfo {
            name: "GetStates",
            id: GET_STATES,
            inputs: &[],
            outputs: &[ParamInfo {
                name: "States",
                type_name: "Vec<CieloState>",
                ty: TypeDesc::List(&TypeDesc::Struct(&STATE)),
            }],
            deprecated: false,
            alias_of: None,
        },
        MethodInfo {
            name: "GetHistory",
            id: GET_HISTORY,
            // Before is optional: without it, the newest lines.
            inputs: &[
                ParamInfo {
                    name: "Count",
                    type_name: "u16",
                    ty: TypeDesc::U16,
                },
                ParamInfo {
                    name: "Before",
                    type_name: "u64",
                    ty: TypeDesc::U64,
                },
            ],
            outputs: &[ParamInfo {
                name: "Lines",
                type_name: "Vec<CieloHistoryLine>",
                ty: TypeDesc::List(&TypeDesc::Struct(&HISTORY_LINE)),
            }],
            deprecated: false,
            alias_of: None,
        },
        MethodInfo {
            name: "GetCounters",
            id: GET_COUNTERS,
            inputs: &[],
            outputs: &[ParamInfo {
                name: "Counters",
                type_name: "Vec<CieloCounters>",
                ty: TypeDesc::List(&TypeDesc::Struct(&COUNTERS)),
            }],
            deprecated: false,
            alias_of: None,
        },
    ],
    events: &[EventInfo {
        name: "HistoryAdded",
        id: EVENT_HISTORY_ADDED,
        data_type_name: "CieloHistoryLine",
        data: TypeDesc::Struct(&HISTORY_LINE),
        deprecated: false,
        alias_of: None,
    }],
};

/// One subscription's fine state, as GetStates and the States property carry it.
#[derive(Clone, Debug, PartialEq)]
pub struct StateEntry {
    pub endpoint: u32,
    /// Disabled 0, Missing 1, Found 2, Receiving 3, Conflict 4, FormatMismatch 5,
    /// NoOutputDevice 6, NoOutputs 7.
    pub fine: u8,
    /// unit_replaced 1, renamed 2, clock_holdover 4, clock_changed 8, stream_clock 16,
    /// second_path_unsupported 32, name_conflict 64.
    pub flags: u16,
    pub name: String,
    /// Empty when not known.
    pub identity: String,
    /// When a packet was last heard, in milliseconds since 1970; 0 = never.
    pub last_heard_unix_ms: u64,
    /// The delay it plays at, in milliseconds; 0 = not known.
    pub delay_ms: f32,
}

/// One subscription's receive counts, as GetCounters carries them. Read-only.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CounterEntry {
    pub endpoint: u32,
    /// When it last began receiving, in milliseconds since 1970; 0 = never.
    pub receiving_since_unix_ms: u64,
    /// Since then, to when it stopped if it is not receiving now.
    pub since_receiving: Counts,
    /// Since the engine started.
    pub since_start: Counts,
}

/// One history line, as GetHistory and the HistoryAdded event carry it.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryEntry {
    pub seq: u64,
    /// Milliseconds since 1970.
    pub unix_ms: u64,
    /// The subscription it is about; 0 = the engine.
    pub endpoint: u32,
    pub line: String,
}

impl Encode for StateEntry {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), EncodeError> {
        self.endpoint.encode(out)?;
        self.fine.encode(out)?;
        self.flags.encode(out)?;
        self.name.encode(out)?;
        self.identity.encode(out)?;
        self.last_heard_unix_ms.encode(out)?;
        self.delay_ms.encode(out)
    }
}

impl Decode for StateEntry {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(StateEntry {
            endpoint: Decode::decode(r)?,
            fine: Decode::decode(r)?,
            flags: Decode::decode(r)?,
            name: Decode::decode(r)?,
            identity: Decode::decode(r)?,
            last_heard_unix_ms: Decode::decode(r)?,
            delay_ms: Decode::decode(r)?,
        })
    }
}

/// Received, lost, late, reordered, resyncs, dropouts, dropout time (ms): seven u64.
fn encode_counts(c: &Counts, out: &mut Vec<u8>) -> Result<(), EncodeError> {
    for value in [
        c.received,
        c.lost,
        c.late,
        c.reordered,
        c.resyncs,
        c.dropouts,
        c.dropout_ms,
    ] {
        value.encode(out)?;
    }
    Ok(())
}

fn decode_counts(r: &mut Reader<'_>) -> Result<Counts, DecodeError> {
    Ok(Counts {
        received: Decode::decode(r)?,
        lost: Decode::decode(r)?,
        late: Decode::decode(r)?,
        reordered: Decode::decode(r)?,
        resyncs: Decode::decode(r)?,
        dropouts: Decode::decode(r)?,
        dropout_ms: Decode::decode(r)?,
    })
}

impl Encode for CounterEntry {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), EncodeError> {
        self.endpoint.encode(out)?;
        self.receiving_since_unix_ms.encode(out)?;
        encode_counts(&self.since_receiving, out)?;
        encode_counts(&self.since_start, out)
    }
}

impl Decode for CounterEntry {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(CounterEntry {
            endpoint: Decode::decode(r)?,
            receiving_since_unix_ms: Decode::decode(r)?,
            since_receiving: decode_counts(r)?,
            since_start: decode_counts(r)?,
        })
    }
}

impl Encode for HistoryEntry {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), EncodeError> {
        self.seq.encode(out)?;
        self.unix_ms.encode(out)?;
        self.endpoint.encode(out)?;
        self.line.encode(out)
    }
}

impl Decode for HistoryEntry {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(HistoryEntry {
            seq: Decode::decode(r)?,
            unix_ms: Decode::decode(r)?,
            endpoint: Decode::decode(r)?,
            line: Decode::decode(r)?,
        })
    }
}

fn fine_number(fine: Fine) -> u8 {
    match fine {
        Fine::Disabled => 0,
        Fine::Missing => 1,
        Fine::Found => 2,
        Fine::Receiving => 3,
        Fine::Conflict => 4,
        Fine::FormatMismatch => 5,
        Fine::NoOutputDevice => 6,
        Fine::NoOutputs => 7,
    }
}

fn flag_bits(f: &Flags) -> u16 {
    [
        f.unit_replaced,
        f.renamed,
        f.clock_holdover,
        f.clock_changed,
        f.stream_clock,
        f.second_path_unsupported,
        f.name_conflict,
    ]
    .iter()
    .enumerate()
    .filter(|(_, on)| **on)
    .fold(0, |bits, (i, _)| bits | 1 << i)
}

/// A subscription's entry; one with no state yet reads as Missing.
pub fn state_entry(s: &Subscription, state: Option<&State>) -> StateEntry {
    StateEntry {
        endpoint: s.id,
        fine: fine_number(state.map_or(Fine::Missing, |st| st.fine)),
        flags: state.map_or(0, |st| flag_bits(&st.flags)),
        name: s.name.clone(),
        identity: s.identity.clone().unwrap_or_default(),
        last_heard_unix_ms: state.and_then(|st| st.last_heard_unix_ms).unwrap_or(0),
        delay_ms: state.and_then(|st| st.delay_ms).unwrap_or(0.0),
    }
}

pub(super) fn states(core: &Core) -> Vec<StateEntry> {
    core.patch()
        .subscriptions
        .iter()
        .map(|s| state_entry(s, core.state(s.id)))
        .collect()
}

/// Every subscription's counts; one never counted reads all zero.
fn counters(core: &Core) -> Vec<CounterEntry> {
    core.patch()
        .subscriptions
        .iter()
        .map(|s| {
            let c = core.counters(s.id).unwrap_or_default();
            CounterEntry {
                endpoint: s.id,
                receiving_since_unix_ms: c.receiving_since_unix_ms.unwrap_or(0),
                since_receiving: c.since_receiving,
                since_start: c.since_start,
            }
        })
        .collect()
}

/// Up to `count` lines older than sequence number `before`, newest first, as many as fit in
/// HISTORY_ANSWER_MAX encoded; a caller pages back with the oldest one's sequence number.
fn history_page(core: &Core, count: u16, before: u64) -> Vec<HistoryEntry> {
    // The list's count, then each line: sequence, time, endpoint, and the text with its length.
    let mut size = 2;
    core.history()
        .newest(usize::MAX)
        .iter()
        .filter(|e| e.seq < before)
        .take(usize::from(count))
        .map(history_entry)
        .take_while(|e| {
            size += 8 + 8 + 4 + 2 + e.line.len();
            size <= HISTORY_ANSWER_MAX
        })
        .collect()
}

pub(super) fn history_entry(e: &Event) -> HistoryEntry {
    HistoryEntry {
        seq: e.seq,
        unix_ms: e.unix_ms,
        endpoint: e.subscription,
        line: e.line.clone(),
    }
}

pub struct Extension {
    base: AgentBase,
    core: Shared,
    /// The states as last raised, so that a change already told is not told again.
    told_states: Option<Vec<StateEntry>>,
    /// The sequence number of the last history line raised.
    told_seq: u64,
}

impl Extension {
    pub(super) fn new(core: Shared) -> Extension {
        Extension {
            base: AgentBase::new(ROLE),
            core,
            told_states: None,
            told_seq: 0,
        }
    }

    /// The sequence number of the last history line announced.
    pub(super) fn told_seq(&self) -> u64 {
        self.told_seq
    }

    /// Raises what changed since it was last told: called by announce, outside the core's lock.
    pub(super) fn tell(
        &mut self,
        cx: &mut Context<'_>,
        states: Option<Vec<StateEntry>>,
        lines: Vec<HistoryEntry>,
    ) {
        if let Some(states) = states.filter(|s| self.told_states.as_ref() != Some(s)) {
            cx.property_changed(PROP_STATES, &states);
            self.told_states = Some(states);
        }
        for line in lines {
            cx.event(EVENT_HISTORY_ADDED, &line);
            self.told_seq = self.told_seq.max(line.seq);
        }
    }
}

/// Writes one output; DeviceError, with out as it was, when it does not encode.
fn output<T: Encode>(out: &mut Vec<u8>, value: &T) -> Result<u8, OcaStatus> {
    let start = out.len();
    match value.encode(out) {
        Ok(()) => Ok(1),
        Err(_) => {
            out.truncate(start);
            Err(OcaStatus::DeviceError)
        }
    }
}

impl OcaRoot for Extension {}
impl_agent!(Extension, base);

impl Object for Extension {
    fn class(&self) -> &'static ClassInfo {
        &CIELO_SUBSCRIPTIONS
    }

    fn dispatch(
        &mut self,
        cx: &mut Context<'_>,
        method: MethodId,
        param_count: u8,
        params: &[u8],
        out: &mut Vec<u8>,
    ) -> Result<u8, OcaStatus> {
        match method {
            GET_STATES => {
                <() as Params>::decode_params(param_count, params)
                    .map_err(|_| OcaStatus::ParameterError)?;
                let states = states(&lock(&self.core));
                output(out, &states)
            }
            GET_HISTORY => {
                let (count, before) = match param_count {
                    2 => <(u16, u64) as Params>::decode_params(param_count, params),
                    _ => <(u16,) as Params>::decode_params(param_count, params)
                        .map(|(count,)| (count, u64::MAX)),
                }
                .map_err(|_| OcaStatus::ParameterError)?;
                let lines = history_page(&lock(&self.core), count, before);
                output(out, &lines)
            }
            GET_COUNTERS => {
                <() as Params>::decode_params(param_count, params)
                    .map_err(|_| OcaStatus::ParameterError)?;
                let counters = counters(&lock(&self.core));
                output(out, &counters)
            }
            SET_LABEL => Err(OcaStatus::NotImplemented),
            _ if method.level == 3 => Err(OcaStatus::BadMethod),
            _ => dispatch_oca_agent(self, cx, method, param_count, params, out),
        }
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
