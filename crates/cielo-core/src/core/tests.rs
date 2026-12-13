// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use std::fs;
use std::net::Ipv4Addr;
use std::path::PathBuf;

use paradiso_proto::pcm::Encoding;
use paradiso_proto::ptp::ClockIdentity;
use paradiso_proto::sdp::{RefClock, StreamInfo};

use super::*;
use crate::patch::PathEntry;
use crate::resolve::Fine;

struct Dir(PathBuf);
impl Dir {
    fn new(tag: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("cielo-core-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn file(&self) -> PathBuf {
        self.0.join("patch.toml")
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
        let _ = fs::remove_file(&self.0);
    }
}

fn stream(name: &str) -> StreamInfo {
    StreamInfo {
        name: name.to_string(),
        origin: Ipv4Addr::new(192, 0, 2, 10),
        session_id: 1,
        session_version: 1,
        destination: "239.69.1.1".parse().unwrap(),
        port: 5004,
        ttl: 32,
        payload_type: 97,
        encoding: Encoding::L24,
        sample_rate: 48_000,
        channels: 2,
        frames_per_packet: 48,
        ref_clock: RefClock::Ptp {
            grandmaster: ClockIdentity([0x02, 0, 0, 0xff, 0xfe, 0, 0, 0x01]),
            domain: 0,
        },
        media_clock_offset: Some(0),
        source: None,
    }
}

fn sub(id: u32, name: &str, map: &[(u16, u16)], stored: Option<&StreamInfo>) -> Subscription {
    Subscription {
        id,
        label: format!("label {id}"),
        name: name.to_string(),
        identity: None,
        enabled: true,
        last_ptp: true,
        redundant_set: 0,
        map: map
            .iter()
            .map(|&(output, channel)| MapEntry { output, channel })
            .collect(),
        paths: vec![PathEntry {
            endpoint: id,
            sdp: stored.map(StreamInfo::to_sdp),
        }],
    }
}

fn open(d: &Dir) -> Core {
    Core::open(
        Store::at(d.file()),
        None,
        "Cielo test",
        None,
        (1..=4).map(|n| format!("Out {n}")).collect(),
        true,
        0,
        1_000,
    )
}

fn saved(d: &Dir) -> Patch {
    match Store::at(d.file()).load() {
        Loaded::Patch(p) => p,
        _ => panic!("no patch in the file"),
    }
}

fn sighting(name: &str) -> Sighting {
    Sighting {
        stream: stream(name),
        key: "sap 192.0.2.10 1".to_string(),
        identity: None,
    }
}

fn heard(age: u64) -> Report {
    Report {
        joined: true,
        packet_age_ms: Some(age),
        playing: true,
        ptp: Some(true),
        ptp_locked: true,
        ptp_usable: true,
        stream_clock_why: None,
        grandmaster_changed: false,
        failed: None,
        delay_ms: Some(2.0),
        counters: [0; 4],
    }
}

#[test]
fn an_add_is_in_the_file_before_it_returns() {
    let d = Dir::new("add");
    let mut c = open(&d);
    assert_eq!(c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None)), Ok(1));
    assert_eq!(saved(&d), *c.patch());
    assert_eq!(saved(&d).subscriptions.len(), 1);
    assert!(c.take_notices().contains(&Notice::Endpoints));
}

#[test]
fn a_failed_save_changes_nothing() {
    let d = Dir::new("fail");
    let mut c = open(&d);
    let before = c.patch().clone();
    // The folder goes, and a file takes its place, so the patch file cannot be made.
    fs::remove_dir_all(&d.0).unwrap();
    fs::write(&d.0, b"in the way").unwrap();
    let st = stream("Stream A");
    let got = c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], Some(&st)));
    assert!(matches!(got, Err(Refused::NotSaved(_))), "{got:?}");
    assert_eq!(*c.patch(), before);
    assert!(c.take_actions().is_empty());
    assert!(c.take_notices().is_empty());
    assert!(c.state(1).is_none());
}

/// Every edit shares one path through the save; each is refused whole when the save fails.
#[test]
fn a_failed_save_changes_nothing_for_every_edit() {
    type Edit = fn(&mut Core) -> Result<(), Refused>;
    let edits: [(&str, Edit); 8] = [
        ("add", |c| {
            c.add(9, 9_000, sub(4, "Stream C", &[(1, 1)], None))
                .map(|_| ())
        }),
        ("remove", |c| c.remove(9, 9_000, 1)),
        ("set_map", |c| {
            c.set_map(
                9,
                9_000,
                2,
                vec![MapEntry {
                    output: 1,
                    channel: 1,
                }],
            )
        }),
        ("set_enabled", |c| c.set_enabled(9, 9_000, 1, false)),
        ("set_label", |c| c.set_label(9, 9_000, 1, "Desk".into())),
        ("set_source", |c| {
            c.set_source(9, 9_000, 1, "Stream Z".into(), None)
        }),
        ("add_path", |c| c.add_path(9, 9_000, 1, None).map(|_| ())),
        ("remove_path", |c| c.remove_path(9, 9_000, 3)),
    ];
    for (name, edit) in edits {
        let d = Dir::new(&format!("every-{name}"));
        let mut c = open(&d);
        c.add(
            1,
            1_000,
            sub(1, "Stream A", &[(1, 1)], Some(&stream("Stream A"))),
        )
        .unwrap();
        c.add(
            1,
            1_000,
            sub(2, "Stream B", &[(2, 1)], Some(&stream("Stream B"))),
        )
        .unwrap();
        // Endpoint 3: a second path of subscription 2, for remove_path.
        c.add_path(1, 1_000, 2, None).unwrap();
        c.take_actions();
        c.take_notices();
        let patch = c.patch().clone();
        let states = (c.state(1).cloned(), c.state(2).cloned());
        fs::remove_dir_all(&d.0).unwrap();
        fs::write(&d.0, b"in the way").unwrap();
        let got = edit(&mut c);
        assert!(matches!(got, Err(Refused::NotSaved(_))), "{name}: {got:?}");
        assert_eq!(*c.patch(), patch, "{name}");
        assert!(c.take_actions().is_empty(), "{name}");
        assert!(c.take_notices().is_empty(), "{name}");
        assert_eq!((c.state(1).cloned(), c.state(2).cloned()), states, "{name}");
    }
}

/// The stream is announced again on another port by its announcer: it moved.
/// The stream moves to another port, and its packets arrive there (resolver rule 7: a move is
/// remembered once they do).
fn move_to(c: &mut Core, now: u64, unix: u64, port: u16) {
    let mut s = sighting("Stream A");
    s.stream.port = port;
    c.found(now, unix, s);
    c.report(now, unix, 1, heard(1));
}

fn unsaved_lines(c: &Core) -> usize {
    c.history()
        .since(0)
        .iter()
        .filter(|e| e.line.contains("could not be saved"))
        .count()
}

fn break_folder(d: &Dir) {
    let _ = fs::remove_dir_all(&d.0);
    fs::write(&d.0, b"in the way").unwrap();
}

fn mend_folder(d: &Dir) {
    fs::remove_file(&d.0).unwrap();
    fs::create_dir_all(&d.0).unwrap();
}

#[test]
fn a_remember_that_cannot_be_saved_is_kept_in_memory_and_said_once() {
    let d = Dir::new("remember-fail");
    let mut c = open(&d);
    c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
        .unwrap();
    c.take_actions();
    break_folder(&d);
    c.found(2, 1_001, sighting("Stream A"));
    assert_eq!(
        c.patch().get(1).unwrap().paths[0].sdp,
        Some(stream("Stream A").to_sdp())
    );
    assert!(matches!(c.take_actions()[0], Action::Join { id: 1, .. }));
    assert_eq!(unsaved_lines(&c), 1);
    // The stream moves: another Remember, another failed save, no second line.
    move_to(&mut c, 1_002, 1_002, 5006);
    assert_eq!(
        c.patch().get(1).unwrap().paths[0].sdp,
        Some({
            let mut s = stream("Stream A");
            s.port = 5006;
            s.to_sdp()
        })
    );
    assert_eq!(unsaved_lines(&c), 1);
}

#[test]
fn saving_again_is_said_and_a_new_failure_is_said_again() {
    let d = Dir::new("remember-recover");
    let mut c = open(&d);
    c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
        .unwrap();
    break_folder(&d);
    c.found(2, 1_001, sighting("Stream A"));
    assert_eq!(unsaved_lines(&c), 1);
    mend_folder(&d);
    move_to(&mut c, 1_002, 1_002, 5006);
    let again = |c: &Core| {
        c.history()
            .since(0)
            .iter()
            .filter(|e| e.line.contains("being saved again"))
            .count()
    };
    assert_eq!(again(&c), 1);
    assert_eq!(saved(&d), *c.patch());
    break_folder(&d);
    move_to(&mut c, 2_003, 1_003, 5008);
    assert_eq!(unsaved_lines(&c), 2);
}

#[test]
fn an_unreadable_patch_starts_empty_and_says_so() {
    let d = Dir::new("bad");
    fs::write(d.file(), b"this is [not toml").unwrap();
    let mut c = open(&d);
    assert!(c.patch().subscriptions.is_empty());
    let newest = c.history().newest(1);
    assert!(newest[0].line.contains("could not be read"), "{newest:?}");
    let got = c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None));
    assert!(matches!(got, Err(Refused::NotSaved(_))), "{got:?}");
    assert!(c.patch().subscriptions.is_empty());
    assert_eq!(fs::read(d.file()).unwrap(), b"this is [not toml");
}

#[test]
fn taking_an_output_tells_the_one_that_lost_it() {
    let d = Dir::new("take");
    let st = stream("Stream A");
    let mut first = open(&d);
    first
        .add(1, 1_000, sub(1, "Stream A", &[(1, 1)], Some(&st)))
        .unwrap();
    drop(first);
    // Reopened, the stored description is joined at once.
    let mut c = open(&d);
    assert!(matches!(c.take_actions()[0], Action::Join { id: 1, .. }));
    c.take_notices();
    c.add(5, 1_005, sub(2, "Stream B", &[(1, 1)], None))
        .unwrap();
    assert!(c.patch().get(1).unwrap().map.is_empty());
    assert_eq!(c.state(1).unwrap().fine, Fine::NoOutputs);
    assert_eq!(c.take_actions(), vec![Action::Leave { id: 1 }]);
    assert!(c.take_notices().contains(&Notice::Status(1)));
    assert_eq!(saved(&d), *c.patch());
}

#[test]
fn a_state_change_is_a_history_line_and_two_notices() {
    let d = Dir::new("change");
    let mut c = open(&d);
    c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
        .unwrap();
    c.take_notices();
    let seen = c.history().since(0).len();
    c.found(2, 1_001, sighting("Stream A"));
    assert_eq!(c.state(1).unwrap().fine, Fine::Found);
    let lines = c.history().since(0);
    assert_eq!(lines.len(), seen + 1);
    let line = lines.last().unwrap();
    assert_eq!(line.subscription, 1);
    assert_eq!(
        c.take_notices(),
        vec![Notice::Status(1), Notice::History(line.seq)]
    );
}

#[test]
fn a_remembered_description_is_in_the_file() {
    let d = Dir::new("remember");
    let mut c = open(&d);
    c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
        .unwrap();
    assert!(saved(&d).get(1).unwrap().paths[0].sdp.is_none());
    c.found(2, 1_001, sighting("Stream A"));
    assert_eq!(
        saved(&d).get(1).unwrap().paths[0].sdp,
        Some(stream("Stream A").to_sdp())
    );
    assert_eq!(
        c.patch().get(1).unwrap().paths[0].sdp,
        saved(&d).get(1).unwrap().paths[0].sdp
    );
}

#[test]
fn last_heard_is_kept_here_and_raises_no_notice() {
    let d = Dir::new("heard");
    let mut c = open(&d);
    c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
        .unwrap();
    c.found(2, 1_001, sighting("Stream A"));
    c.report(3, 5_000, 1, heard(40));
    assert_eq!(c.state(1).unwrap().fine, Fine::Receiving);
    assert_eq!(c.state(1).unwrap().last_heard_unix_ms, Some(4_960));
    c.take_notices();
    c.report(4, 6_000, 1, heard(10));
    assert_eq!(c.state(1).unwrap().last_heard_unix_ms, Some(5_990));
    assert!(c.take_notices().is_empty());
}

#[test]
fn a_new_source_forgets_the_unit_and_the_old_description() {
    let d = Dir::new("source");
    let mut c = open(&d);
    let mut s = sub(1, "Stream A", &[(1, 1)], Some(&stream("Stream A")));
    s.identity = Some("unit-1".into());
    c.add(1, 1_000, s).unwrap();
    c.set_source(2, 1_001, 1, "Stream B".into(), None).unwrap();
    let got = saved(&d);
    let s = got.get(1).unwrap();
    assert_eq!((s.name.as_str(), s.identity.as_ref()), ("Stream B", None));
    assert!(s.paths[0].sdp.is_none());
    assert_eq!(
        c.set_source(3, 1_002, 1, String::new(), None),
        Err(Refused::Patch(PatchError::EmptyName))
    );
    assert_eq!(
        c.set_enabled(3, 1_002, 9, false),
        Err(Refused::Patch(PatchError::UnknownId(9)))
    );
}

#[test]
fn remove_and_disable_stop_the_session_and_the_label_changes_only_the_file() {
    let d = Dir::new("edits");
    let st = stream("Stream A");
    let mut c = open(&d);
    c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], Some(&st)))
        .unwrap();
    c.add(
        1,
        1_000,
        sub(2, "Stream B", &[(2, 1)], Some(&stream("Stream B"))),
    )
    .unwrap();
    c.take_actions();
    c.set_label(2, 1_001, 1, "Desk".into()).unwrap();
    assert!(c.take_actions().is_empty());
    assert_eq!(saved(&d).get(1).unwrap().label, "Desk");
    c.set_enabled(3, 1_002, 1, false).unwrap();
    assert_eq!(c.state(1).unwrap().fine, Fine::Disabled);
    assert_eq!(c.take_actions(), vec![Action::Leave { id: 1 }]);
    c.remove(4, 1_003, 2).unwrap();
    assert_eq!(c.take_actions(), vec![Action::Leave { id: 2 }]);
    assert!(c.state(2).is_none());
    assert_eq!(saved(&d), *c.patch());
}

#[test]
fn a_poisoned_lock_is_recovered() {
    let d = Dir::new("poison");
    let shared: Shared = Arc::new(Mutex::new(open(&d)));
    let other = shared.clone();
    let _ = std::thread::spawn(move || {
        let _g = other.lock().unwrap();
        panic!("holding the core");
    })
    .join();
    assert!(lock(&shared).patch().subscriptions.is_empty());
}

#[test]
fn has_notices_says_whether_any_wait_without_taking_them() {
    let d = Dir::new("has-notices");
    let mut c = open(&d);
    c.take_notices();
    assert!(!c.has_notices());
    c.say(1_000, 0, "a line");
    assert!(c.has_notices());
    assert!(c.has_notices());
    assert_eq!(c.take_notices().len(), 1);
    assert!(!c.has_notices());
}

#[test]
fn a_new_map_for_a_joined_subscription_refeeds_it() {
    let d = Dir::new("remap-join");
    let mut c = open(&d);
    let st = stream("Stream A");
    c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], Some(&st)))
        .unwrap();
    assert_eq!(c.take_actions().len(), 1);
    c.set_map(
        2,
        2_000,
        1,
        vec![
            MapEntry {
                output: 1,
                channel: 1,
            },
            MapEntry {
                output: 2,
                channel: 2,
            },
        ],
    )
    .unwrap();
    assert_eq!(c.take_actions(), vec![Action::Refeed { id: 1 }]);
}

#[test]
fn losing_an_output_to_another_subscription_refeeds_it() {
    let d = Dir::new("remap-lose");
    let mut c = open(&d);
    c.add(
        1,
        1_000,
        sub(1, "Stream A", &[(1, 1), (2, 2)], Some(&stream("Stream A"))),
    )
    .unwrap();
    c.take_actions();
    c.add(
        2,
        2_000,
        sub(2, "Stream B", &[(2, 1)], Some(&stream("Stream B"))),
    )
    .unwrap();
    let acts = c.take_actions();
    assert!(
        matches!(
            acts.as_slice(),
            [Action::Join { id: 2, .. }, Action::Refeed { id: 1 }]
        ),
        "output 2 leaves subscription 1's feed at once: {acts:?}"
    );
}

#[test]
fn losing_every_output_to_another_subscription_leaves() {
    let d = Dir::new("remap-lose-all");
    let mut c = open(&d);
    c.add(
        1,
        1_000,
        sub(1, "Stream A", &[(2, 2)], Some(&stream("Stream A"))),
    )
    .unwrap();
    c.take_actions();
    c.add(
        2,
        2_000,
        sub(2, "Stream B", &[(2, 1)], Some(&stream("Stream B"))),
    )
    .unwrap();
    let acts = c.take_actions();
    assert!(
        matches!(
            acts.as_slice(),
            [Action::Join { id: 2, .. }, Action::Leave { id: 1 }]
        ),
        "{acts:?}"
    );
    assert_eq!(c.state(1).unwrap().fine, Fine::NoOutputs);
}

#[test]
fn a_second_path_is_saved_flagged_and_removed() {
    let d = Dir::new("path");
    let mut c = open(&d);
    c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
        .unwrap();
    c.take_notices();
    let sdp = stream("Stream A").to_sdp();
    assert_eq!(c.add_path(2, 2_000, 1, Some(sdp.clone())), Ok(2));
    assert_eq!(saved(&d), *c.patch());
    assert_eq!(saved(&d).subscriptions[0].paths[1].sdp, Some(sdp));
    assert!(c.state(1).unwrap().flags.second_path_unsupported);
    assert!(c.take_notices().contains(&Notice::Endpoints));
    assert_eq!(
        c.add_path(3, 3_000, 7, None),
        Err(Refused::Patch(PatchError::UnknownId(7)))
    );

    c.remove_path(4, 4_000, 2).unwrap();
    assert_eq!(saved(&d).subscriptions[0].paths.len(), 1);
    assert!(!c.state(1).unwrap().flags.second_path_unsupported);
    assert!(c.take_notices().contains(&Notice::Endpoints));
    assert_eq!(
        c.remove_path(5, 5_000, 2),
        Err(Refused::Patch(PatchError::UnknownId(2)))
    );
    assert_eq!(c.patch().next_id(), 3);
}

#[test]
fn edits_past_the_text_limits_are_refused_and_remembered_text_that_does_not_fit_is_not_kept() {
    use crate::patch::{MAX_SDP, MAX_TEXT};
    let d = Dir::new("limits");
    let mut c = open(&d);
    c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
        .unwrap();
    let before = c.patch().clone();
    assert_eq!(
        c.set_label(2, 2_000, 1, "x".repeat(MAX_TEXT + 1)),
        Err(Refused::Patch(PatchError::TooLong("label")))
    );
    assert_eq!(
        c.set_label(2, 2_000, 1, "a\nb".into()),
        Err(Refused::Patch(PatchError::BadText("label")))
    );
    assert_eq!(
        c.set_source(2, 2_000, 1, "x".repeat(MAX_TEXT + 1), None),
        Err(Refused::Patch(PatchError::TooLong("name")))
    );
    assert_eq!(
        c.set_source(
            2,
            2_000,
            1,
            "Stream A".into(),
            Some("v".repeat(MAX_SDP + 1))
        ),
        Err(Refused::Patch(PatchError::TooLong("sdp")))
    );
    assert_eq!(*c.patch(), before);
    assert_eq!(saved(&d), before);

    // An identity from the network that the file could not hold is not kept.
    c.found(
        3,
        3_000,
        Sighting {
            identity: Some("unit\n7".into()),
            ..sighting("Stream A")
        },
    );
    assert_eq!(c.patch().subscriptions[0].identity, None);
    let mut file = saved(&d);
    assert!(file.validate().is_ok());
}

#[test]
fn a_source_set_again_without_a_description_keeps_the_stored_one() {
    let d = Dir::new("same-source");
    let mut c = open(&d);
    let st = stream("Stream A");
    c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], Some(&st)))
        .unwrap();
    c.set_source(2, 1_001, 1, "Stream A".into(), None).unwrap();
    assert_eq!(c.patch().get(1).unwrap().paths[0].sdp, Some(st.to_sdp()));
    assert_eq!(saved(&d).get(1).unwrap().paths[0].sdp, Some(st.to_sdp()));
    // A new name without one does forget it.
    c.set_source(3, 1_002, 1, "Stream B".into(), None).unwrap();
    assert_eq!(c.patch().get(1).unwrap().paths[0].sdp, None);
}

#[test]
fn remembered_values_of_one_subscription_are_saved_at_most_once_a_second() {
    let d = Dir::new("remember-rate");
    let mut c = open(&d);
    c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
        .unwrap();
    let version = |v: u64| {
        let mut s = sighting("Stream A");
        s.stream.session_version = v;
        s
    };
    let in_file = |d: &Dir| saved(d).get(1).unwrap().paths[0].sdp.clone();
    let sdp = |v: u64| Some(version(v).stream.to_sdp());
    c.found(1_000, 2_000, version(1));
    assert_eq!(in_file(&d), sdp(1), "the first is saved at once");
    // A flood of new versions: memory has the newest, the file waits.
    for v in 2..=9 {
        c.found(1_000 + v * 50, 2_000, version(v));
        c.tick(1_000 + v * 50, 2_000);
    }
    assert_eq!(c.patch().get(1).unwrap().paths[0].sdp, sdp(9));
    assert_eq!(in_file(&d), sdp(1));
    c.tick(1_999, 2_000);
    assert_eq!(in_file(&d), sdp(1));
    // A second after the last save, the newest is saved.
    c.tick(2_000, 2_000);
    assert_eq!(in_file(&d), sdp(9));
    assert_eq!(saved(&d), *c.patch());
}

#[test]
fn a_device_given_is_saved_with_a_history_line_and_the_same_one_changes_nothing() {
    let d = Dir::new("device");
    let mut c = open(&d);
    assert_eq!(c.patch().device, None);
    c.set_device(1_000, Some("Example Interface".into()))
        .unwrap();
    assert_eq!(saved(&d).device.as_deref(), Some("Example Interface"));
    let newest = c.history().newest(1);
    assert!(newest[0].line.contains("Example Interface"), "{newest:?}");
    let lines = c.history().since(0).len();
    c.set_device(1_001, Some("Example Interface".into()))
        .unwrap();
    assert_eq!(c.history().since(0).len(), lines);
    // Text it cannot hold is refused, and nothing changes.
    let refused = c.set_device(1_002, Some("bad\nname".into()));
    assert!(matches!(refused, Err(Refused::Patch(_))), "{refused:?}");
    assert_eq!(saved(&d).device.as_deref(), Some("Example Interface"));
}

fn counted(packets: u64) -> Sample {
    Sample {
        session: 1,
        packets,
        feed: 1,
        margin_ms: Some(2.0),
        reach_frames: 32,
        rate: 48_000,
        packet_frames: 48,
        ..Sample::default()
    }
}

fn said(c: &Core, id: u32) -> Vec<String> {
    c.history()
        .since(0)
        .into_iter()
        .filter(|e| e.subscription == id)
        .map(|e| e.line)
        .collect()
}

#[test]
fn receive_counts_are_kept_and_said_when_it_stops_receiving_and_at_stop() {
    let d = Dir::new("counts");
    let s = stream("Stream A");
    let mut c = open(&d);
    c.add(0, 1_000, sub(1, "Stream A", &[(1, 1)], Some(&s)))
        .unwrap();
    c.sample(100, 1_100, 1, &counted(0));
    c.report(100, 1_100, 1, heard(1));
    assert_eq!(c.state(1).unwrap().fine, Fine::Receiving);
    c.sample(2_100, 3_100, 1, &counted(2_000));
    c.report(2_100, 3_100, 1, heard(1));
    let counts = c.counters(1).expect("counted");
    assert_eq!(counts.since_receiving.received, 2_000);
    assert_eq!(counts.receiving_since_unix_ms, Some(1_100));
    // Counts for a subscription not in the patch are not kept.
    c.sample(2_100, 3_100, 9, &counted(5));
    assert_eq!(c.counters(9), None);

    c.set_enabled(2_200, 3_200, 1, false).unwrap();
    assert_eq!(
        said(&c, 1).last().map(String::as_str),
        Some(
            "stopped receiving after 2 s: 2000 packets received, 0 lost, 0 late, 0 reordered, \
             0 resyncs; no dropouts"
        )
    );
    c.stopping(2_300, 3_300);
    assert_eq!(
        said(&c, 1).last().map(String::as_str),
        Some(
            "the engine is stopping: since it started, 2000 packets received, 0 lost, 0 late, \
             0 reordered, 0 resyncs; no dropouts"
        )
    );
}

#[test]
fn a_stop_folded_into_the_rate_limit_is_said_by_a_tick_once_its_time_is_up() {
    let d = Dir::new("folded-stop");
    let s = stream("Stream A");
    let mut c = open(&d);
    c.add(0, 1_000, sub(1, "Stream A", &[(1, 1)], Some(&s)))
        .unwrap();
    let mut packets = 0;
    let mut run = |c: &mut Core, at: u64| {
        c.sample(at, 1_000 + at, 1, &counted(packets));
        c.report(at, 1_000 + at, 1, heard(1));
        packets += 1_000;
        c.sample(at + 1_000, 2_000 + at, 1, &counted(packets));
        c.report(at + 1_000, 2_000 + at, 1, heard(1));
        c.set_enabled(at + 1_100, 2_100 + at, 1, false).unwrap();
        c.set_enabled(at + 1_200, 2_200 + at, 1, true).unwrap();
    };
    run(&mut c, 100);
    run(&mut c, 2_000);
    let stops = |c: &Core| {
        said(c, 1)
            .iter()
            .filter(|l| l.starts_with("stopped receiving"))
            .count()
    };
    assert_eq!(stops(&c), 1);
    c.tick(9_000, 10_000);
    assert_eq!(stops(&c), 1);
    c.tick(12_000, 13_000);
    assert_eq!(stops(&c), 2, "{:?}", said(&c, 1));
}
