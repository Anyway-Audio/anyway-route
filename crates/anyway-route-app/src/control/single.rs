// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A pick's changes one by one, on an engine that has the object `Anyway Routes` (docs/aes70.md):
//! what is to differ is sent, not a map whole, so that what somebody else changes in the same
//! instant stands. As the routing page does it (`joinedOps` in page/page.mjs).

use std::collections::{BTreeMap, BTreeSet};

use anyway_control_client::model::{MethodId, OcaIODirection, OcaMultiMap, OcaPortID};
use anyway_control_client::ocp1::Params;
use anyway_control_client::{Call, Error};
use anyway_control_face::numbers::{routes, take_result};
use anyway_control_face::wire::{TakeAnswerEntry, TakeEntry};

use super::{entries, model, Endpoints, Link};

/// The object's role, and the number a new engine gives it; it is asked for its role before use.
pub(crate) const ROLE: &str = "Anyway Routes";
pub(crate) const OBJECT: u32 = 64001;
/// ChangeEndpointChannelMap(endpoint, set, clear).
pub(crate) const CHANGE: MethodId = MethodId { level: 3, index: 1 };

/// How often a pick is planned again, whose subscription somebody removed in that instant.
pub(crate) const AGAIN_MOST: usize = 3;

type Map = Vec<(u16, OcaPortID)>;

/// Asks the engine for a whole Take: all of its lines, or none (class version 2; an older one
/// refuses the method).
pub(crate) async fn take(link: &Link, take: &TakeEntry) -> Result<TakeAnswerEntry, Error> {
    let what = (take.clone(),);
    let call = Call::new(OBJECT, routes::TAKE, &what, |n, bytes| {
        <(TakeAnswerEntry,) as Params>::decode_params(n, bytes).map(|a| a.0)
    });
    anyway_control_client::Caller::call(link, call).await
}

/// Whether nothing was made only because the engine has not heard a stream yet: a plan's own calls
/// bring its description with them.
pub(crate) fn unheard(a: &TakeAnswerEntry) -> bool {
    use take_result::{DONE, NOT_DONE, SOURCE_NOT_HEARD};
    let mut all = a.results.iter().map(|r| r.result);
    !a.applied
        && all.clone().any(|r| r == SOURCE_NOT_HEARD)
        && all.all(|r| matches!(r, DONE | NOT_DONE | SOURCE_NOT_HEARD))
}

/// One step of a pick.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Step {
    /// A call as the plan has it.
    Whole(model::Call),
    /// These entries into endpoint `id`'s map, and those out of it.
    Change { id: u32, set: Map, clear: Map },
}

impl Step {
    /// The endpoint it is a change of.
    pub(crate) fn of(&self) -> Option<u32> {
        match self {
            Step::Change { id, .. }
            | Step::Whole(
                model::Call::SetMap { id, .. }
                | model::Call::Delete { id }
                | model::Call::Start { id },
            ) => Some(*id),
            Step::Whole(_) => None,
        }
    }

    /// The ports it puts something on.
    pub(super) fn sets(&self) -> BTreeSet<super::Port> {
        let map = match self {
            Step::Change { set, .. } => set,
            Step::Whole(model::Call::SetMap { map, .. }) => map,
            Step::Whole(model::Call::Add { endpoint }) => &endpoint.channel_map.0,
            Step::Whole(_) => return BTreeSet::new(),
        };
        entries(map).into_iter().map(|(_, port)| port).collect()
    }
}

/// `calls`, planned from the endpoints `read`, for an engine with the object. A subscription goes
/// only as far as it was seen: one that has something else by then stays. And the redundant set
/// a new one gets is drawn, as two that take the first free one would make the second's a second
/// path of the first's.
pub(crate) fn steps(
    calls: Vec<model::Call>,
    read: &Endpoints,
    mut draw: impl FnMut() -> u64,
) -> Vec<Step> {
    let mut used: BTreeSet<u16> = read.iter().map(|e| e.redundant_set_id).collect();
    used.insert(0);
    let mut drawn: BTreeMap<u16, u16> = BTreeMap::new();
    let less = |a: &Map, b: &Map| -> Map {
        let has = entries(b);
        let one = |e: &(u16, OcaPortID)| entries(std::slice::from_ref(e)).is_subset(&has);
        a.iter().filter(|e| !one(e)).cloned().collect()
    };
    let step = |call: model::Call| {
        let (id, next) = match &call {
            model::Call::Add { endpoint } => {
                let planned = endpoint.redundant_set_id;
                if planned == 0 || read.iter().any(|e| e.redundant_set_id == planned) {
                    return Step::Whole(call);
                }
                let set = *drawn.entry(planned).or_insert_with(|| loop {
                    let n = (draw() >> 48) as u16;
                    if used.insert(n) {
                        return n;
                    }
                });
                let mut endpoint = endpoint.clone();
                endpoint.redundant_set_id = set;
                return Step::Whole(model::Call::Add { endpoint });
            }
            model::Call::SetMap { id, map, kept } => (*id, Some([&map[..], &kept[..]].concat())),
            model::Call::Delete { id } => (*id, None),
            _ => return Step::Whole(call),
        };
        let Some(was) = read.iter().find(|e| e.id_internal == id) else {
            return Step::Whole(call);
        };
        // A send removed is no change of its map, nor is a second path, which has none.
        let whole = was.direction != OcaIODirection::Input
            || (was.channel_map.0.is_empty()
                && was.redundant_set_id != 0
                && read
                    .iter()
                    .any(|e| e.id_internal != id && e.redundant_set_id == was.redundant_set_id));
        if next.is_none() && whole {
            return Step::Whole(call);
        }
        let next = next.unwrap_or_default();
        Step::Change {
            id,
            set: less(&next, &was.channel_map.0),
            clear: less(&was.channel_map.0, &next),
        }
    };
    calls.into_iter().map(step).collect()
}

/// Asks the engine for [`Step::Change`].
pub(crate) async fn change_map(link: &Link, id: u32, set: Map, clear: Map) -> Result<(), Error> {
    let what = (id, OcaMultiMap(set), OcaMultiMap(clear));
    let call = Call::new(OBJECT, CHANGE, &what, |n, bytes| {
        <() as Params>::decode_params(n, bytes)
    });
    anyway_control_client::Caller::call(link, call).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_route_core::view::{new_subscription, to_output};

    fn endpoint(
        id: u32,
        set: u16,
        map: Map,
    ) -> anyway_control_client::model::OcaMediaStreamEndpoint {
        let mut e = new_subscription("s", map, set);
        e.id_internal = id;
        e
    }

    fn outputs(map: &Map) -> Vec<(u16, u16)> {
        map.iter().map(|(ch, p)| (*ch, p.index)).collect()
    }

    #[test]
    fn only_what_differs_is_sent() {
        let read = vec![endpoint(5, 1, vec![to_output(1, 1), to_output(2, 2)])];
        // What the engine keeps of outputs that are not there is no change.
        let set = model::Call::SetMap {
            id: 5,
            map: vec![to_output(1, 3)],
            kept: vec![to_output(2, 2)],
        };
        let made = steps(vec![set, model::Call::Delete { id: 5 }], &read, || 0);
        let [Step::Change { id: 5, set, clear }, Step::Change {
            id: 5,
            set: none,
            clear: all,
        }] = &made[..]
        else {
            panic!("{made:?}")
        };
        assert_eq!((outputs(set), outputs(clear)), (vec![(1, 3)], vec![(1, 1)]));
        assert_eq!(
            (outputs(none), outputs(all)),
            (vec![], vec![(1, 1), (2, 2)])
        );
    }

    #[test]
    fn the_end_of_a_second_path_stays_a_removal() {
        let read = vec![
            endpoint(5, 1, vec![to_output(1, 1)]),
            endpoint(6, 1, vec![]),
        ];
        let call = model::Call::Delete { id: 6 };
        let made = steps(vec![call.clone()], &read, || 0);
        assert_eq!(made, [Step::Whole(call)]);
    }

    #[test]
    fn a_new_set_is_drawn_until_it_is_free_and_one_of_two_paths_is_the_same() {
        let read = vec![endpoint(5, 9, vec![])];
        let add = |set| model::Call::Add {
            endpoint: new_subscription("n", vec![], set),
        };
        let mut numbers = [0u64, 9, 700, 700, 800].into_iter().map(|n| n << 48);
        let made = steps(vec![add(1), add(1), add(2), add(9)], &read, || {
            numbers.next().unwrap()
        });
        let sets: Vec<u16> = made
            .iter()
            .map(|s| match s {
                Step::Whole(model::Call::Add { endpoint }) => endpoint.redundant_set_id,
                other => panic!("{other:?}"),
            })
            .collect();
        // 0 is no set, 9 is taken; the second path of a set that is there keeps it.
        assert_eq!(sets, [700, 700, 800, 9]);
    }
}
