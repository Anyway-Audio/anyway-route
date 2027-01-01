// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use std::fs;
use std::net::Ipv4Addr;
use std::path::PathBuf;

use anyway_stream_proto::pcm::Encoding;
use anyway_stream_proto::ptp::ClockIdentity;
use anyway_stream_proto::sdp::{RefClock, StreamInfo};

use super::*;

mod checks;
mod lines;
mod takes;
use crate::health::AlertKind;
use crate::patch::{Format, PathEntry, PATCH_VERSION, SEND_PORT};
use crate::resolve::{Fine, SecondPath};
use crate::send_state::{Close, SendClock, SendFine, RETRY_MS, STALL_MS};

struct Dir(PathBuf);
impl Dir {
    fn new(tag: &str) -> Dir {
        let d =
            std::env::temp_dir().join(format!("anyway-route-core-{}-{tag}", std::process::id()));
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
        follow: None,
        enabled: true,
        last_ptp: true,
        redundant_set: 0,
        delay_us: None,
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
        "Anyway Route test",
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
        keywords: None,
        stream: stream(name),
        key: "sap 192.0.2.10 1".to_string(),
        heard_from: None,
        second: None,
        addresses: Vec::new(),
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
        no_room: None,
        change_waits: false,
        misread_ms: None,
        audio_bytes: 0,
        delay_ms: Some(2.0),
        counters: [0; 4],
        player: 1,
        second_path: SecondPath::None,
        look: Default::default(),
        beside: None,
        not_its_sender: None,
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

/// A send that loses a channel in use: the alert, the AES70 state and the NMOS monitor say so
/// while the rest plays, and until the channel is back; the route stays in the patch.
#[cfg(feature = "engine")]
#[test]
fn channels_that_are_not_sent_any_more_are_said_everywhere() {
    use crate::control::host::receiver_status;
    use crate::nmos::monitor::stream_reading;
    use anyway_control_face::numbers::flags::CHANNELS_MISSING;
    use anyway_control_nmos::ncp::monitor::Reading;
    let d = Dir::new("channels");
    let mut c = open(&d);
    let map = [(1, 1), (2, 2)];
    let id = c.add(1, 1_000, sub(1, "Stream A", &map, None)).unwrap();
    let mut on_air = |ms: u64, channels: u16, version: u64| {
        let mut said = sighting("Stream A");
        said.stream.channels = channels;
        said.stream.session_version = version;
        said.stream.destination = "192.0.2.77".parse().unwrap();
        c.found(ms, ms, said);
        c.report(ms + 100, ms + 100, id, heard(0));
        let alerts = c.health().alerts().iter();
        let alert = alerts.filter(|a| a.kind == AlertKind::ChannelsMissing);
        let alert: Vec<String> = alert.map(|a| a.text.clone()).collect();
        let st = c.state(id).unwrap();
        let bits = receiver_status(st).flags & CHANNELS_MISSING;
        assert_eq!(st.fine, Fine::Receiving);
        assert_eq!(c.patch().get(id).unwrap().map.len(), 2);
        let healthy = stream_reading(st.fine, st.flags, false) == Reading::Healthy;
        (alert, bits != 0, healthy)
    };
    assert_eq!(on_air(1_000, 2, 1), (vec![], false, true));
    let text = "channels not sent: Stream A is sent with fewer channels than are used here: channel 2 is not there, and the outputs on it are silent. Its channels may have moved up: check what the others play";
    assert_eq!(on_air(2_000, 1, 2), (vec![text.to_string()], true, false));
    assert_eq!(on_air(3_000, 2, 3), (vec![], false, true));
}

#[test]
fn a_failed_save_changes_nothing() {
    let d = Dir::new("fail");
    let mut c = open(&d);
    c.take_notices();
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
fn an_unreadable_patch_starts_empty_keeps_the_file_aside_and_takes_changes() {
    let d = Dir::new("bad");
    fs::write(d.file(), b"this is [not toml").unwrap();
    fs::write(d.0.join("patch.toml.previous"), b"nor [this").unwrap();
    let mut c = open(&d);
    assert!(c.patch().subscriptions.is_empty());
    let newest = c.history().newest(5);
    assert!(
        newest.iter().any(|e| e.line.contains("could not be read")
            && e.line.contains("kept as")
            && e.line.contains("patch.toml.damaged")),
        "{newest:?}"
    );
    // And it stands as an alert of level fail, for the page.
    let alert = &c.health().alerts()[0];
    assert_eq!(alert.kind, AlertKind::PatchUnreadable);
    assert_eq!(alert.level(), crate::health::Level::Fail);
    assert!(alert.text.contains("cannot parse"), "{}", alert.text);
    // The bad files are kept, renamed, never deleted.
    assert_eq!(
        fs::read(d.0.join("patch.toml.damaged")).unwrap(),
        b"this is [not toml"
    );
    assert_eq!(
        fs::read(d.0.join("patch.toml.previous.damaged")).unwrap(),
        b"nor [this"
    );
    // Changes are accepted and saved; the next start reads them.
    c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
        .unwrap();
    assert_eq!(saved(&d), *c.patch());
    assert_eq!(open(&d).patch().subscriptions.len(), 1);
}

#[test]
fn a_newer_patch_file_still_refuses_changes_and_is_left_alone() {
    let d = Dir::new("newer-refuse");
    drop(open(&d));
    let text: String = fs::read_to_string(d.file())
        .unwrap()
        .replace("version = 3", "version = 99")
        .lines()
        .filter(|l| !l.starts_with("# crc32"))
        .map(|l| format!("{l}\n"))
        .collect();
    fs::write(d.file(), &text).unwrap();
    let mut c = open(&d);
    let got = c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None));
    assert!(matches!(got, Err(Refused::NotSaved(_))), "{got:?}");
    assert_eq!(fs::read_to_string(d.file()).unwrap(), text);
    assert!(!d.0.join("patch.toml.damaged").exists());
}

#[test]
fn an_unreadable_patch_that_cannot_be_set_aside_refuses_changes() {
    let d = Dir::new("bad-noaside");
    fs::write(d.file(), b"this is [not toml").unwrap();
    for n in 0..crate::store::DAMAGED_KEPT {
        let name = if n == 0 {
            "patch.toml.damaged".to_string()
        } else {
            format!("patch.toml.damaged.{n}")
        };
        fs::write(d.0.join(name), b"x").unwrap();
    }
    let mut c = open(&d);
    let got = c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None));
    assert!(matches!(got, Err(Refused::NotSaved(_))), "{got:?}");
    assert_eq!(fs::read(d.file()).unwrap(), b"this is [not toml");
}

#[test]
fn a_store_that_fell_back_reads_in_the_state_bits() {
    use anyway_control_face::numbers::st;
    let fell_back = 1 << st::STORE_FELL_BACK;
    // Read whole: nothing.
    let d = Dir::new("st-fine");
    assert_eq!(open(&d).state_bits(), 0);
    // Unreadable, running on an empty patch: fell back.
    let d = Dir::new("st-unreadable");
    fs::write(d.file(), b"this is [not toml").unwrap();
    assert_eq!(open(&d).state_bits(), fell_back);
    // Read from its previous copy: fell back.
    let d = Dir::new("st-recovered");
    {
        let mut c = open(&d);
        c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
            .unwrap();
        c.add(2, 2_000, sub(2, "Stream B", &[(2, 1)], None))
            .unwrap();
    }
    fs::write(d.file(), b"version = 2\n[[damaged").unwrap();
    assert_eq!(open(&d).state_bits(), fell_back);
    // Pinned and fell back: both.
    let d = Dir::new("st-pinned-unreadable");
    fs::write(d.file(), b"this is [not toml").unwrap();
    assert_eq!(
        open_in(&d, Mode::Pinned).state_bits(),
        fell_back | 1 << st::LOCKED
    );
}

#[test]
fn a_damaged_patch_is_read_from_its_previous_copy_set_aside_and_saved_again() {
    let d = Dir::new("recover");
    {
        let mut c = open(&d);
        c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
            .unwrap();
        // The second save leaves the first subscription in .previous.
        c.add(2, 2_000, sub(2, "Stream B", &[(2, 1)], None))
            .unwrap();
    }
    fs::write(d.file(), b"version = 2\n[[damaged").unwrap();
    let mut c = open(&d);
    let names: Vec<&str> = c
        .patch()
        .subscriptions
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(names, ["Stream A"], "the previous copy's patch");
    let lines: Vec<String> = c.history().since(0).into_iter().map(|e| e.line).collect();
    let said = lines
        .iter()
        .find(|l| l.starts_with("the patch file could not be read"))
        .unwrap_or_else(|| panic!("{lines:?}"));
    assert!(
        said.contains("patch.toml.previous") && said.contains("damaged"),
        "{said}"
    );
    assert_eq!(
        fs::read(d.0.join("patch.toml.damaged")).unwrap(),
        b"version = 2\n[[damaged"
    );
    assert_eq!(saved(&d), *c.patch(), "the file is whole again");
    let alert = &c.health().alerts()[0];
    assert_eq!(alert.kind, AlertKind::PatchRecovered);
    assert!(c.take_notices().contains(&Notice::Alerts));
    // Changes are taken and saved again.
    assert_eq!(c.add(3, 3_000, sub(3, "Stream C", &[(3, 1)], None)), Ok(3));
    assert_eq!(saved(&d), *c.patch());
}

fn open_in(d: &Dir, mode: Mode) -> Core {
    Core::open(
        Store::at(d.file()).with_mode(mode),
        None,
        "Anyway Route test",
        None,
        (1..=4).map(|n| format!("Out {n}")).collect(),
        true,
        0,
        1_000,
    )
}

#[test]
fn a_pinned_patch_refuses_changes_and_writes_nothing() {
    let d = Dir::new("pinned");
    open(&d)
        .add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
        .unwrap();
    let before = fs::read(d.file()).unwrap();
    fs::remove_file(d.0.join("patch.toml.previous")).unwrap();
    let mut c = open_in(&d, Mode::Pinned);
    let alert = &c.health().alerts()[0];
    assert_eq!(alert.kind, AlertKind::Pinned);
    assert_eq!(
        alert.level(),
        crate::health::Level::Info,
        "a choice, not a fault"
    );
    let got = c.add(2, 2_000, sub(2, "Stream B", &[(2, 1)], None));
    assert_eq!(got, Err(Refused::Pinned));
    assert_eq!(c.remove(2_000, 2_000, 1), Err(Refused::Pinned));
    assert_eq!(c.patch().subscriptions.len(), 1);
    assert_eq!(fs::read(d.file()).unwrap(), before);
    assert!(!d.0.join("patch.toml.previous").exists());
}

#[test]
fn a_read_only_patch_takes_changes_in_memory_only() {
    let d = Dir::new("readonly");
    open(&d)
        .add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
        .unwrap();
    let before = fs::read(d.file()).unwrap();
    fs::remove_file(d.0.join("patch.toml.previous")).unwrap();
    let mut c = open_in(&d, Mode::ReadOnly);
    assert_eq!(c.health().alerts()[0].kind, AlertKind::ChangesNotKept);
    assert_eq!(c.add(2, 2_000, sub(2, "Stream B", &[(2, 1)], None)), Ok(2));
    assert_eq!(c.patch().subscriptions.len(), 2);
    assert_eq!(fs::read(d.file()).unwrap(), before, "nothing written");
    assert!(!d.0.join("patch.toml.previous").exists());
}

#[test]
fn another_nmos_system_or_ptp_domain_is_an_alert_and_changes_nothing() {
    let d = Dir::new("nmos-system");
    let mut c = open(&d);
    c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
        .unwrap();
    let before = c.patch().clone();
    c.nmos_system(2_000, None, None, None);
    assert!(c.health().alerts().is_empty());
    c.nmos_system(
        3_000,
        Some("now B, before A".into()),
        Some("127, not 0".into()),
        Some("every 600 s".into()),
    );
    let alerts: Vec<_> = c
        .health()
        .alerts()
        .iter()
        .map(|a| (a.kind, a.text.as_str()))
        .collect();
    assert_eq!(
        alerts,
        [
            (
                AlertKind::OtherSystem,
                "another NMOS system than the last time: now B, before A"
            ),
            (
                AlertKind::SystemDomain,
                "the NMOS system uses another PTP domain: 127, not 0"
            ),
            (
                AlertKind::SlowHeartbeat,
                "NMOS controllers may lose sight of this engine: every 600 s"
            ),
        ]
    );
    assert_eq!(c.patch(), &before);
}

#[test]
fn a_pinned_engine_with_only_the_previous_copy_runs_on_it() {
    let d = Dir::new("pinned-prev");
    {
        let mut c = open(&d);
        c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
            .unwrap();
        c.add(2, 2_000, sub(2, "Stream B", &[(2, 1)], None))
            .unwrap();
    }
    fs::remove_file(d.file()).unwrap();
    let prev = fs::read(d.0.join("patch.toml.previous")).unwrap();
    let Loaded::Patch(held) = Store::at(d.0.join("patch.toml.previous")).load() else {
        panic!("the previous copy reads");
    };
    let c = open_in(&d, Mode::Pinned);
    assert_eq!(
        c.patch().subscriptions.len(),
        1,
        "the previous copy's patch"
    );
    assert_eq!(*c.patch(), held, "as it is: nothing made up");
    assert!(c
        .health()
        .alerts()
        .iter()
        .any(|a| a.kind == AlertKind::PatchRecovered && a.text.contains("missing")));
    assert!(!d.file().exists(), "nothing written");
    assert_eq!(fs::read(d.0.join("patch.toml.previous")).unwrap(), prev);
}

#[test]
fn a_missing_patch_file_is_read_from_its_previous_copy_and_saved_again() {
    let d = Dir::new("missing");
    {
        let mut c = open(&d);
        c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
            .unwrap();
        c.add(2, 2_000, sub(2, "Stream B", &[(2, 1)], None))
            .unwrap();
    }
    // A recovery cut short: the damaged file set aside, the patch not yet saved again.
    fs::rename(d.file(), d.0.join("patch.toml.damaged")).unwrap();
    let c = open(&d);
    assert_eq!(c.patch().subscriptions.len(), 1);
    assert_eq!(saved(&d), *c.patch(), "the file is whole again");
    let lines: Vec<String> = c.history().since(0).into_iter().map(|e| e.line).collect();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("missing") && l.contains("no file to set aside")),
        "{lines:?}"
    );
    assert!(!d.0.join("patch.toml.damaged.1").exists());
}

#[test]
fn an_empty_start_leaves_a_damaged_previous_copy_until_a_change() {
    let d = Dir::new("empty-keeps");
    let prev = d.0.join("patch.toml.previous");
    fs::write(&prev, b"version = 2\n[[half").unwrap();
    let mut c = open(&d);
    assert!(c.patch().subscriptions.is_empty());
    assert!(d.file().exists(), "the new patch is saved");
    assert_eq!(fs::read(&prev).unwrap(), b"version = 2\n[[half");
    c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
        .unwrap();
    assert!(
        matches!(Store::at(prev.clone()).load(), Loaded::Patch(_)),
        "replaced at the first change"
    );
}

#[test]
fn a_patch_edited_by_hand_with_its_checksum_line_loads_with_a_warning() {
    let d = Dir::new("edited");
    open(&d)
        .add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
        .unwrap();
    let text = fs::read_to_string(d.file()).unwrap();
    fs::write(d.file(), text.replacen("Stream A", "Stream Z", 1)).unwrap();
    let c = open(&d);
    assert_eq!(c.patch().subscriptions[0].name, "Stream Z");
    let alert = &c.health().alerts()[0];
    assert_eq!(alert.kind, AlertKind::PatchEdited);
    assert_eq!(alert.level(), crate::health::Level::Warn);
    assert!(alert.text.contains("checksum"), "{}", alert.text);
    assert!(!d.0.join("patch.toml.damaged").exists(), "not damage");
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
    // Its description can be read: it is played with the first, so no flag is up.
    assert!(!c.state(1).unwrap().flags.second_path_not_played);
    assert!(c.take_notices().contains(&Notice::Endpoints));
    assert_eq!(
        c.add_path(3, 3_000, 7, None),
        Err(Refused::Patch(PatchError::UnknownId(7)))
    );

    c.remove_path(4, 4_000, 2).unwrap();
    assert_eq!(saved(&d).subscriptions[0].paths.len(), 1);
    assert!(!c.state(1).unwrap().flags.second_path_not_played);
    assert!(c.take_notices().contains(&Notice::Endpoints));
    assert_eq!(
        c.remove_path(5, 5_000, 2),
        Err(Refused::Patch(PatchError::UnknownId(2)))
    );
    assert_eq!(c.patch().next_id(), 3);

    // A second path with no description it can read is stored, flagged not played, and the
    // flag goes with it.
    assert_eq!(c.add_path(6, 6_000, 1, None), Ok(3));
    assert!(c.state(1).unwrap().flags.second_path_not_played);
    c.remove_path(7, 7_000, 3).unwrap();
    assert!(!c.state(1).unwrap().flags.second_path_not_played);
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
            heard_from: None,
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

// Sends.

const VERSION_1_FILE: &str = r#"version = 1
name = "Example Engine"
outputs = ["Out 1", "Out 2"]
last_id = 1

[[subscription]]
id = 1
label = "Desk"
name = "Example Stream"
enabled = true
last_ptp = false
redundant_set = 0

[[subscription.path]]
endpoint = 1
"#;

fn new_patch(inputs: usize) -> NewPatch {
    NewPatch {
        name: "Anyway Route test".into(),
        device: None,
        outputs: (1..=4).map(|n| format!("Out {n}")).collect(),
        input_device: Some("Example Input".into()),
        inputs: (1..=inputs).map(|n| format!("In {n}")).collect(),
        send_name: "example-host".into(),
        card: None,
    }
}

/// A core on a new patch on the virtual card, whose inputs (what programs play to it) are the
/// only ones a default send is made of.
fn open_sends(d: &Dir, inputs: usize) -> Core {
    Core::open_with(
        Store::at(d.file()),
        None,
        NewPatch {
            card: Some(CardKind::Virtual),
            ..new_patch(inputs)
        },
        SendRules::default(),
        true,
        0,
        1_000,
    )
}

fn new_send(name: &str, sources: &[u16]) -> NewSend {
    NewSend {
        name: name.into(),
        sources: sources.to_vec(),
        enabled: true,
    }
}

#[test]
fn a_new_store_gets_one_default_send_of_inputs_1_and_2() {
    let d = Dir::new("default2");
    let c = open_sends(&d, 4);
    let p = c.patch();
    // On the virtual card: a patch with a card is written as the version that reads it.
    assert_eq!(p.version, p.file_version());
    assert_eq!(p.input_device.as_deref(), Some("Example Input"));
    assert_eq!(p.inputs, vec!["In 1", "In 2", "In 3", "In 4"]);
    assert_eq!(p.sends.len(), 1);
    let s = &p.sends[0];
    assert_eq!(
        (s.id, s.name.as_str(), s.sources.clone()),
        (1, "example-host", vec![1, 2])
    );
    assert!(s.enabled);
    assert_eq!(s.port, SEND_PORT);
    assert_eq!(s.format, Format::default());
    assert_eq!(s.uid.len(), 32);
    assert!((1..=u64::from(u32::MAX)).contains(&s.session_id));
    assert!(s.group.octets()[..2] == [239, 69]);
    assert_eq!(p.last_id, 1);
    assert_eq!(saved(&d), *p);
    assert!(c
        .history()
        .since(0)
        .iter()
        .any(|e| e.line.contains("default send")));
}

#[test]
fn a_new_store_with_one_input_sends_input_1_and_with_none_makes_no_send() {
    let d = Dir::new("default1");
    let c = open_sends(&d, 1);
    assert_eq!(c.patch().sends.len(), 1);
    assert_eq!(c.patch().sends[0].sources, vec![1]);

    let d = Dir::new("default0");
    let c = open_sends(&d, 0);
    assert!(c.patch().sends.is_empty());
    assert_eq!(c.patch().last_id, 0);
    assert!(c
        .history()
        .since(0)
        .iter()
        .any(|e| e.line.contains("no input") && e.line.contains("no send")));
    assert!(saved(&d).sends.is_empty());
}

#[test]
fn a_version_1_file_gets_no_default_send() {
    let d = Dir::new("v1core");
    fs::write(d.file(), VERSION_1_FILE).unwrap();
    let mut c = open_sends(&d, 2);
    assert!(c.patch().sends.is_empty());
    assert_eq!(c.patch().version, PATCH_VERSION);
    assert_eq!(c.patch().subscriptions.len(), 1);
    assert!(c.patch().inputs.is_empty());
    assert!(c
        .history()
        .since(0)
        .iter()
        .any(|e| e.line.contains("version 1")));
    // The file is still version 1 until something is saved.
    assert_eq!(fs::read_to_string(d.file()).unwrap(), VERSION_1_FILE);
    c.set_label(1, 1_000, 1, "Desk 2".into()).unwrap();
    assert_eq!(saved(&d).version, PATCH_VERSION);
    assert_eq!(
        fs::read_to_string(d.0.join("patch.toml.previous")).unwrap(),
        VERSION_1_FILE
    );
    assert!(saved(&d).sends.is_empty());
}

#[test]
fn a_version_2_file_is_said_migrated_keeps_its_sends_and_is_copied_to_v2() {
    let d = Dir::new("v2core");
    let v2 = include_str!("../../tests/fixtures/v2/full.toml");
    fs::write(d.file(), v2).unwrap();
    let mut c = open_sends(&d, 3);
    assert_eq!(c.patch().version, PATCH_VERSION);
    assert_eq!(
        (c.patch().sends.len(), c.patch().subscriptions.len()),
        (2, 2)
    );
    // Its enabled send, with no card, would send the sound device's input: switched off at
    // this first start, and so saved at once (the version 2 bytes copied to patch.toml.v2).
    assert!(c.patch().sends.iter().all(|s| !s.enabled));
    assert_eq!(c.patch().clock_role, crate::patch::ClockPin::Auto);
    let said: Vec<String> = c
        .history()
        .since(0)
        .iter()
        .map(|e| e.line.clone())
        .collect();
    assert!(
        said.iter().any(|l| l.contains("version 2")
            && l.contains("clock role automatic")
            && l.contains("patch.toml.v2")),
        "{said:?}"
    );
    assert!(!saved(&d).sends.iter().any(|s| s.enabled));
    c.set_clock_pin(1_000, crate::patch::ClockPin::Primary)
        .unwrap();
    assert_eq!(saved(&d).version, PATCH_VERSION);
    assert_eq!(saved(&d).clock_role, crate::patch::ClockPin::Primary);
    assert_eq!(fs::read_to_string(d.0.join("patch.toml.v2")).unwrap(), v2);
    assert!(!d.0.join("patch.toml.v1").exists());
}

#[test]
fn a_deleted_default_send_is_not_made_again() {
    let d = Dir::new("nodefaultagain");
    let mut c = open_sends(&d, 2);
    c.remove_send(1, 1_000, 1).unwrap();
    assert!(c.patch().sends.is_empty());
    drop(c);
    let mut c = open_sends(&d, 2);
    assert!(c.patch().sends.is_empty());
    // And the id is not given again.
    assert_eq!(c.add_send(2, 2_000, new_send("Again", &[1])), Ok(2));
}

#[test]
fn uid_session_and_group_survive_a_restart_and_every_edit_but_a_rename_leaves_the_name() {
    let d = Dir::new("survive");
    let c = open_sends(&d, 4);
    let first = c.patch().sends[0].clone();
    drop(c);
    let mut c = open_sends(&d, 4);
    assert_eq!(c.patch().sends[0], first);
    c.set_send_enabled(1, 1_000, 1, false).unwrap();
    c.set_send_sources(2, 1_000, 1, vec![4, 3]).unwrap();
    let s = &saved(&d).sends[0];
    assert_eq!((s.enabled, s.sources.clone()), (false, vec![4, 3]));
    assert_eq!(
        (&s.uid, s.session_id, s.group, &s.name),
        (&first.uid, first.session_id, first.group, &first.name)
    );
    c.rename_send(3, 1_000, 1, "Renamed".into()).unwrap();
    let s = &saved(&d).sends[0];
    assert_eq!(
        (&s.uid, s.session_id, s.group),
        (&first.uid, first.session_id, first.group)
    );
    assert_eq!(s.name, "Renamed");
}

#[test]
fn a_location_is_kept_apart_from_the_name_and_the_same_one_says_nothing() {
    let d = Dir::new("locationcore");
    let mut c = open_sends(&d, 2);
    c.set_location(1_000, "FOH Booth / Rack B".into()).unwrap();
    assert_eq!(c.patch().location, "FOH Booth / Rack B");
    assert_eq!(c.patch().name, "Anyway Route test");
    assert_eq!(saved(&d).location, "FOH Booth / Rack B");
    let said = c.history().newest(1000).len();
    c.set_location(2_000, "FOH Booth / Rack B".into()).unwrap();
    assert_eq!(c.history().newest(1000).len(), said);
    assert!(c.set_location(3_000, "a\nb".into()).is_err());
    assert_eq!(c.patch().location, "FOH Booth / Rack B");
}

#[test]
fn renaming_the_engine_leaves_send_names_alone() {
    let d = Dir::new("renameengine");
    let mut c = open_sends(&d, 2);
    c.set_name(1_000, "Another engine".into()).unwrap();
    assert_eq!(c.patch().name, "Another engine");
    assert_eq!(c.patch().sends[0].name, "example-host");
    assert_eq!(saved(&d).sends[0].name, "example-host");
}

/// A start on the patch in `d` as a device with little memory.
fn open_small(d: &Dir) -> Core {
    Core::open_with(
        Store::at(d.file()).with_profile(crate::profile::Profile::Small),
        None,
        NewPatch {
            card: Some(CardKind::Virtual),
            ..new_patch(2)
        },
        SendRules::default(),
        true,
        0,
        1_000,
    )
}

/// A small device takes 8 streams and 4 sends, says so when it refuses one more, and tells
/// controllers these are its limits.
#[cfg(feature = "engine")]
#[test]
fn a_small_profile_refuses_with_its_own_numbers() {
    let d = Dir::new("small");
    let mut c = open_small(&d);
    for id in 2..=4 {
        c.add_send(1, 1_000, new_send(&format!("s{id}"), &[1]))
            .unwrap();
    }
    let full = c.add_send(1, 1_000, new_send("s5", &[1])).unwrap_err();
    assert_eq!(full, Refused::Patch(PatchError::TooManySends(4)));
    assert!(format!("{}", PatchError::TooManySends(4)).contains("at most 4"));
    for id in 5..=12 {
        c.add(1, 1_000, sub(id, &format!("Stream {id}"), &[], None))
            .unwrap();
    }
    let before = c.patch().clone();
    let full = c.add(1, 1_000, sub(13, "Stream 13", &[], None));
    assert_eq!(full, Err(Refused::Patch(PatchError::TooMany(8))));
    assert_eq!(*c.patch(), before);
    let limits = crate::control::host::engine_limits(c.patch().profile);
    assert_eq!((limits.max_receivers, limits.max_senders), (8, 4));
    assert!(not_running(&c).is_none(), "all of it runs");
    assert!(!fs::read_to_string(d.file()).unwrap().contains("profile"));
}

/// What the alert about a patch with more than the engine runs says.
fn not_running(c: &Core) -> Option<String> {
    let kind = crate::health::AlertKind::PatchOverProfile;
    let mut alerts = c.health().alerts().iter();
    alerts.find(|a| a.kind == kind).map(|a| a.text.clone())
}

/// A patch made on a larger engine: a small device starts all the same, runs the first that fit
/// in the patch's order, leaves the file as it is, and says by name what does not run and what
/// to do. A place that comes free is taken by the next one, and nothing that runs is cut off
/// for another.
#[test]
fn a_patch_with_more_than_the_profile_starts_with_the_first_and_names_the_others() {
    let d = Dir::new("over");
    let mut c = open_sends(&d, 2);
    for id in 2..=6 {
        c.add_send(1, 1_000, new_send(&format!("Send {id}"), &[1]))
            .unwrap();
    }
    for id in 7..=16 {
        c.add(1, 1_000, sub(id, &format!("Stream {id}"), &[], None))
            .unwrap();
    }
    c.set_enabled(1, 1_000, 8, false).unwrap();
    drop(c);
    let file = fs::read_to_string(d.file()).unwrap();
    let mut c = open_small(&d);
    assert_eq!(
        fs::read_to_string(d.file()).unwrap(),
        file,
        "the file is untouched"
    );
    assert_eq!(
        (c.patch().subscriptions.len(), c.patch().sends.len()),
        (10, 6)
    );
    let off = |c: &Core| -> Vec<u32> {
        let subs = c.patch().subscriptions.iter().map(|s| s.id);
        let off = |id: &u32| c.state(*id).unwrap().fine == Fine::Disabled;
        subs.filter(off).collect()
    };
    // 8 is switched off and takes no place: 7 and 9 to 15 run, 16 has none left. It is held,
    // never "disabled", and so are the two sends past the fourth.
    assert_eq!((off(&c), held(&c)), (vec![8], vec![16, 5, 6]));
    let lines = history_lines(&c);
    assert!(lines.contains(&"held: over this device's limit".to_string()));
    assert_eq!(lines.iter().filter(|l| *l == "disabled").count(), 1, "8");
    let text = not_running(&c).expect("it is said");
    for part in [
        "not played: \"Stream 16\" (it plays 8 streams: switch off or remove 1",
        "not sent: \"Send 5\", \"Send 6\" (it sends 4: switch off or remove 2",
        "--profile ordinary",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(history_lines(&c).iter().any(|l| l.contains("Stream 16")));
    // One is switched off: the next has its place, and keeps it.
    c.set_enabled(1, 1_000, 9, false).unwrap();
    assert_eq!((off(&c), held(&c)), (vec![8, 9], vec![5, 6]));
    assert!(!not_running(&c).unwrap().contains("not played"));
    // None that plays is cut off for it: refused, with the limit, and nothing is changed.
    let before = c.patch().clone();
    let refused = c.set_enabled(1, 1_000, 9, true).unwrap_err();
    assert!(refused
        .to_string()
        .contains("\"Stream 9\" is over this device's limit. This device runs 8 streams and 8 are on: switch 1 off first"));
    assert_eq!(*c.patch(), before);
    let last = history_lines(&c).pop().unwrap();
    assert!(last.contains("not switched on: \"Stream 9\""), "{last}");
    // One removed, and two sends: all of it runs, and the alert goes.
    c.remove(1, 1_000, 7).unwrap();
    c.set_enabled(1, 1_000, 9, true).unwrap();
    assert_eq!(off(&c), [8]);
    c.remove_send(1, 1_000, 1).unwrap();
    assert!(not_running(&c).unwrap().contains("not sent"));
    c.remove_send(1, 1_000, 2).unwrap();
    assert_eq!(not_running(&c), None);
    // On an ordinary engine the same patch ran whole.
    fs::write(d.file(), file).unwrap();
    let c = open_sends(&d, 2);
    assert_eq!((off(&c), not_running(&c)), (vec![8], None));
}

/// The streams, then the sends, that are held.
fn held(c: &Core) -> Vec<u32> {
    let subs = c.patch().subscriptions.iter().map(|s| s.id);
    let subs = subs.filter(|id| c.state(*id).unwrap().fine == Fine::Held);
    let sends = c.patch().sends.iter().map(|s| s.id);
    let sends = sends.filter(|id| c.send_state(*id).unwrap().fine == SendFine::Held);
    let held: Vec<u32> = subs.chain(sends).collect();
    assert!(held.iter().all(|id| c.is_held(*id)));
    held
}

/// A patch of 10 streams (6 to 15) and 5 sends (1 to 5), all on, made on an ordinary engine.
fn over_the_small_profile(d: &Dir) {
    let mut c = open_sends(d, 2);
    for id in 2..=5 {
        c.add_send(1, 1_000, new_send(&format!("Send {id}"), &[1]))
            .unwrap();
    }
    for id in 6..=15 {
        c.add(1, 1_000, sub(id, &format!("Stream {id}"), &[], None))
            .unwrap();
    }
}

/// Edits at random, on a small device with too much in its patch, the power cut after each:
/// all that ran runs again. A send to a phone's address, which no file keeps, is the exception.
#[test]
fn after_any_edit_a_power_cut_starts_what_ran() {
    let (mut some_held, mut seed) = (0, 0x9E37_79B9_7F4A_7C15u64);
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    for round in 0..40 {
        let d = Dir::new("ran-random");

        over_the_small_profile(&d);
        let mut c = open_small(&d);
        for step in 0..12 {
            let subs: Vec<u32> = c.patch().subscriptions.iter().map(|s| s.id).collect();
            let sends: Vec<u32> = c.patch().sends.iter().map(|s| s.id).collect();
            let on = random(2) == 0;
            // Some are refused, and then nothing changes: that is well too.
            let _ = match random(9) {
                0..=3 => c.set_enabled(1, 1_000, subs[random(subs.len())], on),
                4..=6 => c.set_send_enabled(1, 1_000, sends[random(sends.len())], on),
                7 if subs.len() > 9 => c.remove(1, 1_000, subs[random(subs.len())]),
                _ => {
                    let to = format!("192.0.2.50:{}", 5_004 + 2 * step);
                    let from = "192.0.2.50:40000".parse().unwrap();
                    c.add_unicast_send(
                        1,
                        1_000,
                        new_send(&format!("To {step}"), &[1]),
                        to.parse().unwrap(),
                        from,
                    )
                    .map(|_| ())
                }
            };
            // Those that run, a phone's apart: what is on and not held.
            let runs = |c: &Core| -> Vec<u32> {
                let subs = c.patch().subscriptions.iter().map(|s| (s.id, s.enabled));
                let sends = c.patch().sends.iter().filter(|s| !s.is_unicast());
                let all = subs.chain(sends.map(|s| (s.id, s.enabled)));
                all.filter(|(id, on)| *on && !c.is_held(*id))
                    .map(|(id, _)| id)
                    .collect()
            };
            some_held += u32::from(!held(&c).is_empty());
            let again = open_small(&d);
            assert_eq!(runs(&again), runs(&c), "{round}, {step}");
            if random(4) == 0 {
                c = again;
            }
        }
    }
    assert!(some_held > 100, "{some_held}");
}

/// The refusal says how many to switch off, and that many are enough, no fewer.
#[test]
fn a_refusal_says_how_many_to_switch_off() {
    let d = Dir::new("how-many");
    over_the_small_profile(&d);
    let mut c = open_small(&d);
    assert_eq!(held(&c), [14, 15, 5]);
    let says = |c: &mut Core, id| c.set_enabled(1, 1_000, id, true).unwrap_err().to_string();
    assert!(says(&mut c, 14).contains("switch 1 off first"));
    assert!(says(&mut c, 15).contains("runs 8 streams and 10 are on: switch 2 off first"));
    c.set_enabled(1, 1_000, 7, false).unwrap();
    assert_eq!(held(&c), [15, 5]);
    assert!(says(&mut c, 15).contains("switch 1 off first"));
    // 7 stands before 15, so one more switched off is its place.
    assert!(says(&mut c, 7).contains("switch 1 off first"));
    c.set_enabled(1, 1_000, 6, false).unwrap();
    assert_eq!(held(&c), [5]);
    let send = c.set_send_enabled(1, 1_000, 5, true).unwrap_err();
    assert!(send
        .to_string()
        .contains("runs 4 sends and 5 are on: switch 1 off first"));
}

/// One that is held, set again as it is: refused, said once in ten seconds or so, and never
/// "joined again"; it still takes edits that do not ask it to run.
#[test]
fn one_that_is_held_set_again_changes_nothing_and_says_so() {
    let d = Dir::new("held-again");
    over_the_small_profile(&d);
    let mut c = open_small(&d);
    let before = c.patch().clone();
    let at = c.history().since(0).len();
    let send = c.patch().send(5).unwrap().clone();
    let stream = c.patch().get(15).unwrap().clone();
    for now in 0..5 {
        c.set_enabled(now, 1_000, 15, true).unwrap_err();
        c.replace_subscription(now, 1_000, stream.clone())
            .unwrap_err();
        c.set_again(now, 1_000, 15);
        c.set_send_enabled(now, 1_000, 5, true).unwrap_err();
        c.route_send_to(now, 1_000, 5, (send.group, send.port), true)
            .unwrap_err();
        c.set_send_again(now, 1_000, 5);
    }
    assert_eq!(*c.patch(), before);
    let lines = history_lines(&c)[at..].to_vec();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains("not switched on: \"Stream 15\" is over this device's limit"));
    assert!(lines[1].contains("runs 4 sends and 5 are on"));
    c.set_label(1, 1_000, 15, "Balcony".into()).unwrap();
    c.set_enabled(1, 1_000, 15, false).unwrap();
    assert_eq!(held(&c), [14, 5]);
}

/// A small device with 40 outputs, and streams 1 to 3, each of `used` channels on outputs of its
/// own.
fn with_audio(d: &Dir, profile: crate::profile::Profile, used: [u16; 3]) -> Core {
    let mut c = Core::open_with(
        Store::at(d.file()).with_profile(profile),
        None,
        NewPatch {
            outputs: (1..=40).map(|n| format!("Out {n}")).collect(),
            ..new_patch(0)
        },
        SendRules::default(),
        true,
        0,
        1_000,
    );
    for (i, used) in used.into_iter().enumerate() {
        let id = c.patch().next_id();
        let map: Vec<(u16, u16)> = (1..=used).map(|n| (i as u16 * 12 + n, n)).collect();
        c.add(1, 1_000, sub(id, &format!("Stream {id}"), &map, None))
            .unwrap();
    }
    c
}

/// The bound on received audio counts the channels used here: 12, 8 and 6 of them at 48 kHz are
/// 3.5, 2.5 and 2 MB, all of a small device's 8.
#[test]
fn what_would_take_too_much_memory_is_refused_and_changes_nothing() {
    use crate::profile::Profile;
    let d = Dir::new("audio");
    let mut c = with_audio(&d, Profile::Small, [12, 8, 6]);
    // Until packets of them come they take nothing, and a map as large as any is taken.
    let entries = |n: u16| -> Vec<MapEntry> {
        (1..=n)
            .map(|n| MapEntry {
                output: 24 + n,
                channel: n,
            })
            .collect()
    };
    c.set_map(1, 1_000, 3, entries(16)).unwrap();
    c.set_map(1, 1_000, 3, entries(6)).unwrap();
    let plays = |c: &mut Core, id: u32, audio: u64| {
        let mut seen = sighting(&format!("Stream {id}"));
        seen.key = format!("sap 192.0.2.{id} 1");
        seen.stream.destination = Ipv4Addr::new(239, 69, 9, id as u8);
        seen.stream.channels = 64;
        c.found(1, 1_000, seen);
        let audio_bytes = audio << 18;
        c.report(
            2,
            1_000,
            id,
            Report {
                audio_bytes,
                ..heard(0)
            },
        );
        assert_eq!(c.state(id).unwrap().fine, Fine::Receiving);
    };
    // In quarters of a MB: 14, 10 and 8 of 32.
    for (id, audio) in [(1, 14), (2, 10), (3, 8)] {
        plays(&mut c, id, audio);
    }
    let before = c.patch().clone();
    let id = c.patch().next_id();
    let fourth = sub(id, "Stream 4", &[(40, 1)], None);
    let refused = c.add(1, 1_000, fourth.clone()).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "\"Stream 4\" is over this device's limit: no room for its audio: 1 channel is used \
         here, which take 0.8 MB, and 0 of its 8 MB for received audio are free"
    );
    c.set_map(1, 1_000, 3, entries(7)).unwrap_err();
    // Nor by a take or an NMOS channel map, which change many routes at once: all or nothing.
    let more = [line(1, None), line(40, Some(("Stream 4", 1)))];
    let no_room = |e: Refused| matches!(e, Refused::NoRoom { .. });
    assert!(no_room(c.take(1, 1_000, &more, None).unwrap_err()));
    let third = crate::patch::MapStream::of(before.get(3).unwrap());
    let more = [(40, None), (31, Some((third, 7)))]
        .map(|(output, to)| crate::patch::MapLine { output, to });
    assert!(no_room(c.take_map(1, 1_000, &more, &[], true).unwrap_err()));
    assert_eq!(*c.patch(), before);
    assert!(history_lines(&c).pop().unwrap().contains("not switched on"));
    // Less is always taken; what it frees is room for another once the engine has given it
    // back, and not before.
    c.set_map(1, 1_000, 3, entries(3)).unwrap();
    let small = |audio: u64| Report {
        audio_bytes: audio << 18,
        ..heard(0)
    };
    c.report(3, 1_000, 3, small(8));
    c.add(1, 1_000, fourth.clone()).unwrap_err();
    c.report(4, 1_000, 3, small(5));
    c.add(1, 1_000, fourth).unwrap();
    // What is held for a change that waits counts by what it asks for.
    plays(&mut c, 4, 3);
    c.set_map(1, 1_000, 4, vec![]).unwrap();
    // A stream whose packets stopped takes nothing from one that is there.
    c.set_map(1, 1_000, 3, entries(9)).unwrap_err();
    c.tick(2_500, 3_500);
    assert_eq!(c.state(1).unwrap().fine, Fine::Missing);
    c.set_map(2_500, 3_500, 3, entries(9)).unwrap();
}

/// A session listens on with nothing coming, and keeps 0.5 MB for its marks: with eight of them
/// half of a small device's 8 MB is there for others, and no more.
#[test]
fn a_quiet_stream_counts_by_what_it_keeps() {
    let d = Dir::new("quiet");
    let mut c = with_audio(&d, crate::profile::Profile::Small, [2, 2, 2]);
    for id in 4..=8 {
        let quiet = sub(id, &format!("Stream {id}"), &[(id as u16 + 32, 1)], None);
        c.add(1, 1_000, quiet).unwrap();
    }
    for id in 1..=8u32 {
        let mut seen = sighting(&format!("Stream {id}"));
        seen.key = format!("sap 192.0.2.{id} 1");
        seen.stream.destination = Ipv4Addr::new(239, 69, 9, id as u8);
        seen.stream.channels = 64;
        c.found(1, 1_000, seen);
        let quiet = Report {
            packet_age_ms: None,
            playing: false,
            audio_bytes: 1 << 20,
            ..heard(0)
        };
        c.report(2, 1_000, id, quiet);
    }
    c.tick(2_500, 3_500);
    assert_eq!(c.state(8).unwrap().fine, Fine::Missing);
    // Seven keep 3.5 MB; one of 16 channels takes 4.5, one of 17 a quarter more.
    let entries = |n: u16| -> Vec<MapEntry> {
        // Outputs no other stream has.
        let free = (3..=12).chain(15..=24).zip(1..=n);
        free.map(|(output, channel)| MapEntry { output, channel })
            .collect()
    };
    c.set_map(2_500, 3_500, 8, entries(17)).unwrap_err();
    c.set_map(2_500, 3_500, 8, entries(16)).unwrap();
}

/// A change of map that found no room: the stream plays in part, and the alert says so
/// until the change is done.
#[test]
fn a_change_that_waits_for_room_is_said() {
    let d = Dir::new("change-waits");
    let mut c = with_audio(&d, crate::profile::Profile::Small, [2, 4, 6]);
    let mut seen = sighting("Stream 2");
    seen.stream.channels = 4;
    c.found(1, 1_000, seen);
    let waits = |change_waits| Report {
        change_waits,
        ..heard(0)
    };
    c.report(2, 1_000, 2, waits(true));
    assert_eq!(c.state(2).unwrap().fine, Fine::Receiving);
    let alert = not_running(&c).unwrap();
    let said =
        "playing in part, with no room for the audio of all the channels chosen: \"Stream 2\"";
    assert!(alert.contains(said), "{alert}");
    c.report(3, 1_000, 2, waits(false));
    assert_eq!(not_running(&c), None);
}

/// The runner found no room for a stream's audio: it is held, with that reason, in the history,
/// the alert and to controllers, until it plays.
#[test]
fn a_stream_with_no_room_for_its_audio_is_held_and_says_why() {
    let d = Dir::new("no-room");
    let mut c = with_audio(&d, crate::profile::Profile::Small, [2, 4, 6]);
    let mut seen = sighting("Stream 2");
    seen.stream.channels = 4;
    c.found(1, 1_000, seen);
    let none = Report {
        joined: false,
        packet_age_ms: None,
        playing: false,
        no_room: Some(4),
        ..heard(0)
    };
    for now in 2..5 {
        c.report(now, 1_000, 2, none.clone());
    }
    assert_eq!(held(&c), [2]);
    let said = history_lines(&c);
    let why = "held: no room for its audio: 4 channels are used here";
    assert_eq!(said.iter().filter(|l| *l == why).count(), 1, "{said:?}");
    let alert = not_running(&c).unwrap();
    assert!(
        alert.contains("not played, with no room for their audio: \"Stream 2\" (all streams together may take 8 MB"),
        "{alert}"
    );
    // It is not for time to join it again: the runner does.
    c.tick(60_000, 61_000);
    assert!(!c
        .take_actions()
        .iter()
        .skip(1)
        .any(|a| matches!(a, Action::Join { .. })));
    // Set again as it is: refused. Set to take less: taken.
    c.set_enabled(60_000, 61_000, 2, true).unwrap_err();
    let mut less = c.patch().get(2).unwrap().clone();
    c.replace_subscription(60_000, 61_000, less.clone())
        .unwrap_err();
    less.map.truncate(2);
    c.replace_subscription(60_000, 61_000, less).unwrap();
    c.report(60_100, 61_100, 2, heard(0));
    assert_eq!((held(&c), not_running(&c)), (vec![], None));
    assert_eq!(c.state(2).unwrap().fine, Fine::Receiving);
}

#[test]
fn a_seventeenth_send_is_refused() {
    let d = Dir::new("seventeen");
    let mut c = open_sends(&d, 2);
    for n in 2..=16u32 {
        assert_eq!(
            c.add_send(1, 1_000, new_send(&format!("s{n}"), &[1])),
            Ok(n)
        );
    }
    let before = c.patch().clone();
    assert_eq!(
        c.add_send(1, 1_000, new_send("s17", &[1])),
        Err(Refused::Patch(PatchError::TooManySends(
            crate::patch::MAX_SENDS
        )))
    );
    assert_eq!(*c.patch(), before);
    assert_eq!(saved(&d), before);
}

#[test]
fn sources_keep_their_order_and_nine_unknown_or_none_are_refused() {
    let d = Dir::new("sources");
    let mut c = open_sends(&d, 12);
    let id = c
        .add_send(1, 1_000, new_send("Ordered", &[3, 1, 2]))
        .unwrap();
    assert_eq!(c.patch().send(id).unwrap().sources, vec![3, 1, 2]);
    assert_eq!(saved(&d).send(id).unwrap().sources, vec![3, 1, 2]);
    let before = c.patch().clone();
    let nine: Vec<u16> = (1..=9).collect();
    assert_eq!(
        c.set_send_sources(1, 1_000, id, nine.clone()),
        Err(PatchError::BadSources.into())
    );
    assert_eq!(
        c.set_send_sources(1, 1_000, id, vec![]),
        Err(PatchError::BadSources.into())
    );
    assert_eq!(
        c.set_send_sources(1, 1_000, id, vec![1, 13]),
        Err(PatchError::UnknownSource(13).into())
    );
    assert_eq!(
        c.add_send(1, 1_000, new_send("Nine", &nine)),
        Err(PatchError::BadSources.into())
    );
    assert_eq!(
        c.add_send(1, 1_000, new_send("None", &[])),
        Err(PatchError::BadSources.into())
    );
    assert_eq!(
        c.add_send(1, 1_000, new_send("Zero", &[0])),
        Err(PatchError::UnknownSource(0).into())
    );
    assert_eq!(*c.patch(), before);
}

#[test]
fn two_sends_never_share_a_group_session_or_name() {
    let d = Dir::new("distinct");
    let mut c = open_sends(&d, 2);
    for n in 0..14 {
        c.add_send(1, 1_000, new_send(&format!("s{n}"), &[1]))
            .unwrap();
    }
    let sends = &c.patch().sends;
    for (i, a) in sends.iter().enumerate() {
        for b in &sends[..i] {
            assert_ne!(a.uid, b.uid);
            assert_ne!(a.session_id, b.session_id);
            assert_ne!(a.group, b.group);
            assert_ne!(a.name, b.name);
        }
    }
    assert_eq!(
        c.add_send(1, 1_000, new_send("example-host", &[1])),
        Err(Refused::Patch(PatchError::DuplicateSendName))
    );
    c.remove_send(1, 1_000, 2).unwrap();
    assert_eq!(
        c.rename_send(1, 1_000, 3, "example-host".into()),
        Err(Refused::Patch(PatchError::DuplicateSendName))
    );
    // The name it already has changes nothing.
    assert_eq!(c.rename_send(1, 1_000, 3, "s1".into()), Ok(()));
}

#[test]
fn send_and_subscription_ids_never_meet() {
    let d = Dir::new("ids");
    let mut c = open_sends(&d, 2);
    assert_eq!(c.patch().sends[0].id, 1);
    let id = c.patch().next_id();
    assert_eq!(c.add(1, 1_000, sub(id, "Stream A", &[], None)), Ok(2));
    assert_eq!(c.add_send(1, 1_000, new_send("Second", &[1])), Ok(3));
    let id = c.patch().next_id();
    assert_eq!(c.add(1, 1_000, sub(id, "Stream B", &[], None)), Ok(4));
    c.remove_send(1, 1_000, 3).unwrap();
    c.remove(1, 1_000, 4).unwrap();
    assert_eq!(c.add_send(1, 1_000, new_send("Third", &[1])), Ok(5));
    // A subscription cannot be added on a send's id.
    assert!(c.add(1, 1_000, sub(5, "Stream C", &[], None)).is_err());
}

#[test]
fn a_failed_save_changes_nothing_for_every_send_edit() {
    type Edit = fn(&mut Core) -> Result<(), Refused>;
    let edits: [(&str, Edit); 7] = [
        ("add_send", |c| {
            c.add_send(9, 9_000, new_send("New", &[1])).map(|_| ())
        }),
        ("remove_send", |c| c.remove_send(9, 9_000, 1)),
        ("enable", |c| c.set_send_enabled(9, 9_000, 1, false)),
        ("rename", |c| c.rename_send(9, 9_000, 1, "New".into())),
        ("sources", |c| c.set_send_sources(9, 9_000, 1, vec![2])),
        ("input_device", |c| c.set_input_device(9_000, None)),
        ("inputs", |c| c.set_inputs(0, 9_000, vec!["x".into()])),
    ];
    for (name, edit) in edits {
        let d = Dir::new(&format!("sendfail-{name}"));
        let mut c = open_sends(&d, 2);
        if name == "inputs" {
            c.patch.inputs.clear();
            c.patch.sends.clear();
        }
        c.take_notices();
        let patch = c.patch().clone();
        fs::remove_dir_all(&d.0).unwrap();
        fs::write(&d.0, b"in the way").unwrap();
        let got = edit(&mut c);
        assert!(matches!(got, Err(Refused::NotSaved(_))), "{name}: {got:?}");
        assert_eq!(*c.patch(), patch, "{name}");
        assert!(c.take_notices().is_empty(), "{name}");
    }
}

#[test]
fn a_send_edit_is_a_notice_and_the_unknown_send_is_refused() {
    let d = Dir::new("sendnotice");
    let mut c = open_sends(&d, 2);
    c.take_notices();
    c.set_send_enabled(1, 1_000, 1, false).unwrap();
    assert!(c.take_notices().contains(&Notice::Sends));
    assert_eq!(
        c.set_send_enabled(1, 1_000, 99, true),
        Err(PatchError::UnknownId(99).into())
    );
    assert_eq!(
        c.remove_send(1, 1_000, 99),
        Err(PatchError::UnknownId(99).into())
    );
    assert!(c.take_notices().is_empty());
    assert!(c.rename_send(1, 1_000, 1, String::new()).is_err());
    assert!(c.rename_send(1, 1_000, 1, "tab\there".into()).is_err());
}

#[test]
fn outputs_are_set_only_while_empty_and_saved() {
    let d = Dir::new("outputs");
    let mut c = open_new(&d, new_patch(0));
    c.patch.outputs.clear();
    assert_eq!(c.set_outputs(1_000, vec![]), Ok(()));
    c.set_outputs(1_000, vec!["Out 1".into(), "Out 2".into()])
        .unwrap();
    assert_eq!(saved(&d).outputs, vec!["Out 1", "Out 2"]);
    assert_eq!(
        c.set_outputs(1_000, vec!["Other".into()]),
        Err(PatchError::OutputsFixed.into())
    );
    // The same names again change nothing.
    assert_eq!(
        c.set_outputs(1_000, vec!["Out 1".into(), "Out 2".into()]),
        Ok(())
    );
    let said: Vec<String> = c.history().since(0).into_iter().map(|e| e.line).collect();
    assert!(
        said.iter().any(|l| l.contains("2 outputs; saved")),
        "{said:?}"
    );
}

#[test]
fn outputs_are_not_taken_into_a_pinned_patch() {
    let d = Dir::new("outputs-pinned");
    drop(open_in(&d, Mode::Normal));
    let mut c = open_in(&d, Mode::Pinned);
    c.patch.outputs.clear();
    assert_eq!(
        c.set_outputs(1_000, vec!["Out 1".into()]),
        Err(Refused::Pinned)
    );
    assert!(c.patch().outputs.is_empty());
}

#[test]
fn inputs_are_set_only_while_empty_and_the_input_device_is_saved() {
    let d = Dir::new("inputs");
    let mut c = open_sends(&d, 0);
    assert_eq!(c.set_inputs(0, 1_000, vec![]), Ok(()));
    c.set_inputs(0, 1_000, vec!["In 1".into(), "In 2".into()])
        .unwrap();
    assert_eq!(saved(&d).inputs, vec!["In 1", "In 2"]);
    assert_eq!(
        c.set_inputs(0, 1_000, vec!["Other".into()]),
        Err(PatchError::InputsFixed.into())
    );
    // The same names again change nothing.
    assert_eq!(
        c.set_inputs(0, 1_000, vec!["In 1".into(), "In 2".into()]),
        Ok(())
    );
    assert_eq!(c.set_input_device(1_000, Some("Mic".into())), Ok(()));
    assert_eq!(saved(&d).input_device.as_deref(), Some("Mic"));
    let seen = c.history().since(0).len();
    assert_eq!(c.set_input_device(1_000, Some("Mic".into())), Ok(()));
    assert_eq!(c.history().since(0).len(), seen);
    assert!(c.set_input_device(1_000, Some("a\nb".into())).is_err());
    assert!(c.set_inputs(0, 1_000, vec![]).is_err());
}

/// The speakers get outputs of their own once: what the card's first two played, which was heard
/// on them, is routed to them, a stream that is off too. The older file is kept, and the history
/// says where and how one goes back.
#[test]
fn the_speakers_get_their_outputs_once_and_nobody_loses_sound() {
    let d = Dir::new("speakers");
    let mut c = open(&d);
    c.set_card(0, 1_000, Some(CardKind::Virtual)).unwrap();
    c.add(0, 1_000, sub(1, "a", &[(1, 2), (3, 1)], None))
        .unwrap();
    let off = Subscription {
        enabled: false,
        ..sub(2, "b", &[(2, 1)], None)
    };
    c.add(0, 1_000, off).unwrap();
    drop(c);
    let before = fs::read(d.file()).unwrap();

    let mut c = open(&d);
    c.offer_outputs(0, true);
    c.offer_speakers(0, 1_000, true);
    let maps = |p: &Patch| -> Vec<Vec<(u16, u16)>> {
        let of = |s: &Subscription| s.map.iter().map(|e| (e.output, e.channel)).collect();
        p.subscriptions.iter().map(of).collect()
    };
    let want = [vec![(1, 2), (3, 1), (257, 2)], vec![(2, 1), (258, 1)]];
    assert_eq!(maps(c.patch()), want);
    assert!(c
        .take_actions()
        .iter()
        .all(|a| !matches!(a, Action::Leave { .. })));
    let saved = saved(&d);
    assert_eq!((saved.version, maps(&saved)), (6, want.to_vec()));
    let kept = d.0.join("patch.toml.v4");
    assert_eq!(fs::read(&kept).unwrap(), before);
    let said = |c: &Core| -> Vec<String> {
        let all = c.history().since(0);
        let lines = all.iter().map(|e| e.line.clone());
        lines.filter(|l| l.contains("version 6")).collect()
    };
    let lines = said(&c);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains(&kept.display().to_string()), "{lines:?}");
    assert!(lines[0].contains("copy patch.toml.v4 over patch.toml"));

    // Once: a route a person takes off the speakers stays off.
    c.set_map(
        0,
        1_000,
        1,
        vec![MapEntry {
            output: 1,
            channel: 2,
        }],
    )
    .unwrap();
    drop(c);
    let mut c = open(&d);
    c.offer_speakers(0, 1_000, true);
    assert_eq!(maps(c.patch())[0], [(1, 2)]);
    assert!(said(&c).is_empty(), "{:?}", said(&c));
    assert_eq!(fs::read(&kept).unwrap(), before);
}

/// Where the speakers played nothing before (a Mac), they are only there to be routed to; a card
/// of one output was heard on both sides; and a pinned patch file is not written.
#[test]
fn the_speakers_are_offered_by_what_was_heard() {
    let d = Dir::new("speakers-not-copied");
    let mut c = open(&d);
    c.add(0, 1_000, sub(1, "a", &[(1, 1)], None)).unwrap();
    c.offer_speakers(0, 1_000, false);
    assert_eq!(c.patch().subscriptions[0].map.len(), 1);
    assert!(c.patch().has_output(258));

    let d = Dir::new("speakers-mono");
    let mut c = open(&d);
    c.set_card(0, 1_000, Some(CardKind::Virtual)).unwrap();
    for _ in 0..3 {
        c.delete_port(0, 1_000, true).unwrap();
    }
    c.add(0, 1_000, sub(1, "a", &[(1, 5)], None)).unwrap();
    drop(c);
    let before = fs::read(d.file()).unwrap();
    let mut c = open_in(&d, Mode::Pinned);
    c.offer_speakers(0, 1_000, true);
    let outputs = c.patch().subscriptions[0]
        .map
        .iter()
        .map(|e| (e.output, e.channel));
    assert_eq!(outputs.collect::<Vec<_>>(), [(1, 5), (257, 5), (258, 5)]);
    assert_eq!(fs::read(d.file()).unwrap(), before);
}

#[test]
fn a_newer_version_is_unreadable() {
    let d = Dir::new("v3");
    let text = fs::read_to_string(open_sends_path(&d))
        .unwrap()
        .replace("version = 4", "version = 8");
    // No checksum line: with one that fails, a version number is read as damage.
    let text: String = text
        .lines()
        .filter(|l| !l.starts_with("# crc32"))
        .map(|l| format!("{l}\n"))
        .collect();
    fs::write(d.file(), &text).unwrap();
    let mut c = open_sends(&d, 2);
    assert!(c.patch().sends.is_empty());
    assert!(c
        .history()
        .newest(5)
        .iter()
        .any(|e| e.line.contains("could not be read")));
    assert!(c.set_send_enabled(1, 1_000, 1, false).is_err());
    assert_eq!(fs::read_to_string(d.file()).unwrap(), text);
}

fn open_sends_path(d: &Dir) -> PathBuf {
    drop(open_sends(d, 2));
    d.file()
}

fn named_without_inputs(send_name: &str) -> NewPatch {
    NewPatch {
        input_device: None,
        inputs: Vec::new(),
        send_name: send_name.into(),
        ..new_patch(0)
    }
}

fn open_new(d: &Dir, new: NewPatch) -> Core {
    Core::open_with(
        Store::at(d.file()),
        None,
        new,
        SendRules::default(),
        true,
        0,
        1_000,
    )
}

fn says_about_inputs(c: &Core) -> usize {
    c.history()
        .since(0)
        .iter()
        .filter(|e| e.line.contains("input"))
        .count()
}

#[test]
fn a_new_store_opened_with_no_inputs_gets_no_send_says_nothing_and_stays_undecided() {
    let d = Dir::new("undecided");
    let c = open(&d);
    assert!(c.patch().sends.is_empty());
    assert!(!c.patch().default_send_decided);
    assert_eq!(says_about_inputs(&c), 0);
    assert!(fs::read_to_string(d.file())
        .unwrap()
        .contains("default_send_decided = false"));
    drop(c);
    let c = open(&d);
    assert!(!c.patch().default_send_decided);
    assert!(!saved(&d).default_send_decided);
    assert_eq!(says_about_inputs(&c), 0);
}

#[test]
fn the_default_send_appears_when_the_card_is_given_later_exactly_once() {
    let d = Dir::new("later");
    let mut c = open_new(&d, named_without_inputs("example-host"));
    assert!(c.patch().sends.is_empty() && !c.patch().default_send_decided);
    c.take_notices();
    // A sound device's inputs given later: still no send.
    c.set_inputs(0, 1_000, vec!["In 1".into(), "In 2".into(), "In 3".into()])
        .unwrap();
    assert!(c.patch().sends.is_empty() && !c.patch().default_send_decided);
    c.set_card(0, 1_000, Some(CardKind::Virtual)).unwrap();
    assert_eq!(c.patch().sends.len(), 1);
    let s = c.patch().sends[0].clone();
    assert_eq!(
        (s.name.as_str(), s.sources.clone(), s.id),
        ("example-host", vec![1, 2], 1)
    );
    assert!(c.patch().default_send_decided);
    assert!(c.take_notices().contains(&Notice::Sends));
    assert_eq!(saved(&d), *c.patch());
    // Again, and after a reload, there is still one.
    c.set_inputs(0, 1_000, vec!["In 1".into(), "In 2".into(), "In 3".into()])
        .unwrap();
    drop(c);
    let c = open_new(&d, named_without_inputs("example-host"));
    assert_eq!(c.patch().sends, vec![s]);
}

#[test]
fn a_store_made_without_inputs_takes_them_later_and_gets_its_send_only_with_the_card() {
    let d = Dir::new("laterstart");
    drop(open(&d));
    let mut c = open_sends(&d, 2);
    assert_eq!(c.patch().inputs, vec!["In 1", "In 2"]);
    assert_eq!(c.patch().input_device.as_deref(), Some("Example Input"));
    // A sound device's inputs: no send, and still undecided.
    assert!(c.patch().sends.is_empty());
    assert!(!saved(&d).default_send_decided);
    c.set_card(0, 1_000, Some(CardKind::Virtual)).unwrap();
    assert_eq!(c.patch().sends.len(), 1);
    assert_eq!(c.patch().sends[0].sources, vec![1, 2]);
    assert!(saved(&d).default_send_decided);
    assert_eq!(saved(&d).sends.len(), 1);
}

#[test]
fn a_deleted_default_send_stays_deleted_when_the_card_is_given_again_and_across_reloads() {
    let d = Dir::new("deletedlater");
    let mut c = open_new(&d, named_without_inputs("example-host"));
    c.set_card(0, 1_000, Some(CardKind::Virtual)).unwrap();
    c.remove_send(1, 1_000, 1).unwrap();
    drop(c);
    let mut c = open_sends(&d, 2);
    assert!(c.patch().sends.is_empty());
    assert!(c.patch().default_send_decided);
    c.set_card(0, 1_000, Some(CardKind::Null)).unwrap();
    c.set_card(0, 1_000, Some(CardKind::Virtual)).unwrap();
    assert!(c.patch().sends.is_empty());
    drop(c);
    assert!(open_sends(&d, 2).patch().sends.is_empty());
}

#[test]
fn a_migrated_store_never_gets_a_default_send() {
    let d = Dir::new("migratednever");
    fs::write(d.file(), VERSION_1_FILE).unwrap();
    let mut c = open_sends(&d, 2);
    assert!(c.patch().default_send_decided);
    c.set_label(1, 1_000, 1, "Desk 2".into()).unwrap();
    assert!(saved(&d).default_send_decided);
    drop(c);
    let c = open_sends(&d, 2);
    assert!(c.patch().sends.is_empty());
    assert!(d.0.join("patch.toml.v1").exists());
}

#[test]
fn a_card_with_no_input_decides_with_one_history_line() {
    let d = Dir::new("knownempty");
    let c = open_sends(&d, 0);
    assert!(c.patch().default_send_decided);
    assert_eq!(says_about_inputs(&c), 1);
    assert!(saved(&d).default_send_decided);
    drop(c);
    assert_eq!(says_about_inputs(&open_sends(&d, 0)), 0);

    // A sound device told later to have none decides nothing and says nothing: only a card's
    // inputs are ever sent unasked, and a card given later still gets the send.
    let d = Dir::new("knownemptylater");
    let mut c = open_new(&d, named_without_inputs("example-host"));
    c.set_inputs(0, 1_000, vec![]).unwrap();
    c.set_inputs(0, 1_000, vec![]).unwrap();
    assert!(!c.patch().default_send_decided && c.patch().sends.is_empty());
    assert_eq!(says_about_inputs(&c), 0);
}

fn history_lines(c: &Core) -> Vec<String> {
    c.history()
        .since(0)
        .iter()
        .map(|e| e.line.clone())
        .collect()
}

/// A temporary that is a folder makes every save of the patch fail, as root too.
fn block_saves(d: &Dir) {
    fs::create_dir_all(d.0.join("patch.toml.tmp")).unwrap();
}

fn allow_saves(d: &Dir) {
    fs::remove_dir(d.0.join("patch.toml.tmp")).unwrap();
}

#[test]
fn a_send_added_by_a_person_before_the_name_is_known_means_no_default_send() {
    let d = Dir::new("personfirst");
    let mut c = open_new(
        &d,
        NewPatch {
            send_name: String::new(),
            ..named_without_inputs("")
        },
    );
    c.set_inputs(0, 1_000, vec!["In 1".into(), "In 2".into()])
        .unwrap();
    assert!(c.patch().sends.is_empty() && !c.patch().default_send_decided);
    c.add_send(1, 1_000, new_send("Mine", &[2])).unwrap();
    drop(c);
    let c = open_sends(&d, 2);
    assert_eq!(c.patch().sends.len(), 1);
    assert_eq!(c.patch().sends[0].name, "Mine");
    assert!(c.patch().default_send_decided);
    assert!(saved(&d).default_send_decided);
    assert!(!history_lines(&c).iter().any(|l| l.contains("default send")));
}

/// A sound device's input (a laptop's built-in microphone, say) never gets a default send: it
/// would put the room on the network unasked. Nothing is sent until a person makes a send.
#[test]
fn a_fresh_patch_with_a_device_input_gets_no_default_send() {
    let d = Dir::new("nodevicesend");
    let c = open_new(&d, new_patch(2));
    assert!(c.patch().sends.is_empty(), "{:?}", c.patch().sends);
    assert!(saved(&d).sends.is_empty());
    assert!(!history_lines(&c)
        .iter()
        .any(|l| l.contains("made the default send")));
}

/// What programs play to the virtual card is the default send, enabled, as before: given at the
/// first start or at a later one (a patch first opened without a card).
#[test]
fn the_virtual_card_gets_the_default_send_of_its_inputs() {
    let d = Dir::new("cardsend");
    let mut c = open_new(&d, named_without_inputs("host"));
    assert!(c.patch().sends.is_empty());
    c.set_card(1, 1_000, Some(CardKind::Virtual)).unwrap();
    assert_eq!(c.patch().sends.len(), 1);
    let s = &c.patch().sends[0];
    assert!(s.enabled);
    assert_eq!(s.sources, [1, 2]);
    assert_eq!(saved(&d).sends, c.patch().sends);
    assert!(c.patch().default_send_decided);

    let d = Dir::new("cardsendlater");
    let mut c = open_new(&d, new_patch(2));
    assert!(c.patch().sends.is_empty());
    c.set_card(1, 1_000, Some(CardKind::Virtual)).unwrap();
    assert_eq!(c.patch().sends.len(), 1);
    assert_eq!(c.patch().sends[0].sources, [1, 2]);
}

/// Back from a virtual card to the sound device, a send would carry the device's input (a
/// microphone) without anyone having asked: every enabled send is switched off, and said; a
/// person switches on what is to be sent.
#[test]
fn going_back_to_the_sound_device_switches_the_sends_off() {
    let d = Dir::new("cardback");
    let mut c = open_sends(&d, 2);
    assert!(c.patch().sends[0].enabled);
    c.take_notices();
    c.set_card(1, 1_000, None).unwrap();
    assert!(!c.patch().sends[0].enabled, "no send left on");
    assert!(!saved(&d).sends[0].enabled);
    assert!(c.take_notices().contains(&Notice::Sends));
    let lines = history_lines(&c);
    assert!(
        lines.iter().any(|l| l.contains("switched off")),
        "{lines:?}"
    );
    // Switched on again by a person, it sends.
    c.set_send_enabled(2, 1_000, c.patch().sends[0].id, true)
        .unwrap();
    assert!(c.patch().sends[0].enabled);
}

/// A sound device with no input decides nothing: a card given at a later start still gets the
/// default send.
#[test]
fn a_device_with_no_input_leaves_the_default_send_to_a_later_card() {
    let d = Dir::new("noinputthencard");
    let mut c = open_new(&d, new_patch(0));
    assert!(c.patch().sends.is_empty() && !c.patch().default_send_decided);
    c.set_card(1, 1_000, Some(CardKind::Virtual)).unwrap();
    assert_eq!(c.patch().sends.len(), 1);
}

/// A patch with no card whose enabled sends were never checked (a file from an earlier
/// release, whose default send took the input device's inputs 1 and 2: a laptop's microphone)
/// has them switched off at its first start, said; once only: a send switched on again stays on.
#[test]
fn an_earlier_releases_device_send_is_switched_off_once() {
    let d = Dir::new("olddevicesend");
    let mut c = open_new(&d, new_patch(2));
    c.add_send(0, 1_000, new_send("Room", &[1, 2])).unwrap();
    let mut old = c.patch().clone();
    drop(c);
    // As an earlier release wrote it: no marker.
    old.sends_on_card = None;
    Store::at(d.file()).save(&old).unwrap();
    let mut c = open_new(&d, new_patch(2));
    assert!(!c.patch().sends[0].enabled, "switched off");
    assert!(!saved(&d).sends[0].enabled);
    let lines = history_lines(&c);
    assert!(
        lines.iter().any(|l| l.contains("\"Room\" switched off")),
        "{lines:?}"
    );
    // Switched on by a person, it stays on across starts.
    c.set_send_enabled(1, 1_000, 1, true).unwrap();
    drop(c);
    let c = open_new(&d, new_patch(2));
    assert!(c.patch().sends[0].enabled, "not switched off again");
}

/// A send switched on again after the card went (set_card) is the person's: kept at a restart.
#[test]
fn a_send_switched_on_after_the_card_went_stays_on_at_a_restart() {
    let d = Dir::new("cardgoneon");
    let mut c = open_sends(&d, 2);
    c.set_card(1, 1_000, None).unwrap();
    assert!(!c.patch().sends[0].enabled);
    let id = c.patch().sends[0].id;
    c.set_send_enabled(1, 1_000, id, true).unwrap();
    drop(c);
    let c = open_new(&d, new_patch(2));
    assert!(c.patch().sends[0].enabled, "kept on");
}

/// A pinned patch is no exception: its device sends are off in memory (the file is left as it
/// is), and said with how to keep one on: `sends_on_card = false` in the file.
#[test]
fn a_pinned_patchs_device_send_is_off_in_memory() {
    let d = Dir::new("pinneddevicesend");
    let mut c = open_new(&d, new_patch(2));
    c.add_send(0, 1_000, new_send("Room", &[1, 2])).unwrap();
    let mut old = c.patch().clone();
    drop(c);
    old.sends_on_card = None;
    Store::at(d.file()).save(&old).unwrap();
    let before = fs::read(d.file()).unwrap();
    let c = open_in(&d, Mode::Pinned);
    assert!(!c.patch().sends[0].enabled);
    assert_eq!(
        fs::read(d.file()).unwrap(),
        before,
        "the file is the person's"
    );
    assert!(history_lines(&c)
        .iter()
        .any(|l| l.contains("sends_on_card = false")));
}

/// A patch that lost its card outside the engine (`[card]` deleted by hand) would send the
/// device's input with the sends made for the card: they are switched off at the start, said.
#[test]
fn a_card_removed_by_hand_switches_the_sends_off() {
    let d = Dir::new("cardbyhand");
    let c = open_sends(&d, 2);
    assert!(c.patch().sends[0].enabled);
    let mut edited = c.patch().clone();
    drop(c);
    edited.card = None;
    edited.version = edited.file_version();
    Store::at(d.file()).save(&edited).unwrap();
    let c = open_new(&d, new_patch(2));
    assert!(!c.patch().sends[0].enabled);
    assert!(history_lines(&c).iter().any(|l| l.contains("switched off")));
}

/// A device send a person made and switched on, with no card, is theirs: kept on.
#[test]
fn a_device_send_a_person_switched_on_stays_on() {
    let d = Dir::new("persondevicesend");
    let mut c = open_new(&d, new_patch(2));
    c.add_send(0, 1_000, new_send("Room", &[1])).unwrap();
    assert!(c.patch().sends[0].enabled);
    drop(c);
    let c = open_new(&d, new_patch(2));
    assert!(c.patch().sends[0].enabled);
    assert!(!history_lines(&c).iter().any(|l| l.contains("switched off")));
}

/// A null card is a virtual card too (its inputs are silence, never a microphone): it gets the
/// default send, as engines run without sound (tests, routing-only machines) always have.
#[test]
fn a_null_card_gets_the_default_send_too() {
    let d = Dir::new("nullsend");
    let mut c = open_new(&d, named_without_inputs("host"));
    c.set_card(1, 1_000, Some(CardKind::Null)).unwrap();
    assert_eq!(c.patch().sends.len(), 1);
}

#[test]
fn a_default_send_that_cannot_be_made_leaves_the_store_undecided_and_says_so() {
    let mut p = Patch::new("x", None, vec![]);
    p.inputs = vec!["In 1".into()];
    p.card = Some(Card {
        kind: CardKind::Virtual,
        outputs: 0,
        inputs: 1,
    });
    // The id counter is at its top, so no send can be added: not reachable through the
    // Core's edits (the settle step runs only with no send, and a name that is clean).
    p.last_id = u32::MAX;
    let lines = settle_default_send(&mut p, "host", true, &BTreeSet::new(), pick_start);
    assert!(!p.default_send_decided && p.sends.is_empty());
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("could not be made"), "{lines:?}");
}

#[test]
fn a_failed_save_at_open_leaves_memory_as_the_disk_and_the_next_start_makes_the_one_send() {
    // A new store.
    let d = Dir::new("openfail");
    block_saves(&d);
    let c = open_sends(&d, 2);
    assert!(c.patch().sends.is_empty() && !c.patch().default_send_decided);
    let lines = history_lines(&c);
    assert!(
        lines.iter().any(|l| l.contains("could not be saved")),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.contains("made the default send")),
        "{lines:?}"
    );
    drop(c);
    allow_saves(&d);
    let c = open_sends(&d, 2);
    assert_eq!(c.patch().sends.len(), 1);
    let first = c.patch().sends[0].clone();
    drop(c);
    assert_eq!(open_sends(&d, 2).patch().sends, vec![first]);

    // A store waiting for its inputs.
    let d = Dir::new("openfail2");
    drop(open(&d));
    block_saves(&d);
    let mut c = open_sends(&d, 2);
    assert!(c.patch().sends.is_empty() && !c.patch().default_send_decided);
    assert!(history_lines(&c)
        .iter()
        .any(|l| l.contains("could not be saved")));
    assert!(saved(&d).sends.is_empty());
    allow_saves(&d);
    // A start that can save adopts the inputs; the card given then makes the one send.
    drop(c);
    c = open_sends(&d, 2);
    assert!(c.patch().sends.is_empty(), "a device's inputs get no send");
    c.set_card(0, 1_000, Some(CardKind::Virtual)).unwrap();
    assert_eq!(c.patch().sends.len(), 1);
    assert_eq!(saved(&d).sends, c.patch().sends);
}

#[test]
fn the_history_names_the_send_that_was_made() {
    let d = Dir::new("named");
    let c = open_sends(&d, 2);
    let s = &c.patch().sends[0];
    let lines = history_lines(&c);
    let line = lines
        .iter()
        .find(|l| l.contains("made the default send"))
        .unwrap();
    assert!(line.contains(&format!("\"{}\"", s.name)), "{line}");
    assert!(line.contains(&s.group.to_string()), "{line}");
}

#[test]
fn stored_inputs_keep_their_device_when_a_later_start_names_another() {
    let d = Dir::new("keepdevice");
    // Inputs known, name not: undecided, with a device and one input.
    let mut c = open_new(
        &d,
        NewPatch {
            input_device: Some("Device A".into()),
            inputs: vec!["Only".into()],
            send_name: String::new(),
            ..new_patch(0)
        },
    );
    assert!(!c.patch().default_send_decided);
    c.take_notices();
    drop(c);
    let c = open_new(
        &d,
        NewPatch {
            input_device: Some("Device B".into()),
            ..new_patch(3)
        },
    );
    assert_eq!(c.patch().input_device.as_deref(), Some("Device A"));
    assert_eq!(c.patch().inputs, vec!["Only"]);
    assert!(c.patch().sends.is_empty(), "a device's input gets no send");
}

#[test]
fn a_version_1_file_whose_copy_path_is_taken_says_so() {
    let d = Dir::new("v1taken");
    fs::write(d.0.join("patch.toml.v1"), b"not ours").unwrap();
    fs::write(d.file(), VERSION_1_FILE).unwrap();
    let mut c = open_sends(&d, 2);
    let lines = history_lines(&c);
    let line = lines.iter().find(|l| l.contains("version 1")).unwrap();
    assert!(
        line.contains("already exists") && !line.contains("kept as patch.toml.previous and"),
        "{line}"
    );
    c.set_label(1, 1_000, 1, "x".into()).unwrap();
    assert_eq!(fs::read(d.0.join("patch.toml.v1")).unwrap(), b"not ours");
}

// The send machine, held by the core.

/// A wired network, a PTP master followed, and an input device of two inputs.
fn ready_to_send(c: &mut Core, now_ms: u64) {
    c.send_link(now_ms, 1_000, LinkKind::Wired);
    c.send_clock(now_ms, 1_000, PtpState::Following);
    c.send_source(now_ms, 1_000, Some(2));
}

fn send_opens(acts: &[SendAction]) -> Vec<u32> {
    acts.iter()
        .filter_map(|a| match a {
            SendAction::Open { spec } => Some(spec.id),
            _ => None,
        })
        .collect()
}

#[test]
fn the_default_send_opens_once_the_network_clock_and_inputs_are_there() {
    let d = Dir::new("sendopens");
    let mut c = open_sends(&d, 2);
    assert_eq!(c.send_state(1).unwrap().fine, SendFine::NoNetwork);
    assert!(c.take_send_actions().is_empty());
    c.take_notices();
    ready_to_send(&mut c, 10);
    let acts = c.take_send_actions();
    assert_eq!(send_opens(&acts), vec![1]);
    let SendAction::Open { spec } = &acts[0] else {
        panic!("{acts:?}");
    };
    let s = &c.patch().sends[0];
    assert_eq!(
        (spec.session_id, spec.group, spec.port, &spec.name),
        (s.session_id, s.group, s.port, &s.name)
    );
    assert_eq!(c.send_state(1).unwrap().fine, SendFine::Opening);
    let notices = c.take_notices();
    assert!(notices.contains(&Notice::SendStatus(1)));
    assert!(history_lines(&c).iter().any(|l| l.contains("opening to")));
    c.send_report(
        20,
        1_000,
        1,
        SendReport {
            open: true,
            sent: 3,
            failed: 0,
            resyncs: 0,
            source_gaps: 0,
            late: 0,
            sdp: None,
            died: None,
            generation: 1,
        },
    );
    assert_eq!(c.send_state(1).unwrap().fine, SendFine::Sending);
}

#[test]
fn send_edits_reach_the_send_machine_and_only_open_close_and_resync_reach_the_runner() {
    let d = Dir::new("sendedits");
    let mut c = open_sends(&d, 2);
    ready_to_send(&mut c, 0);
    c.take_send_actions();
    c.rename_send(1, 1_000, 1, "Lectern".into()).unwrap();
    let acts = c.take_send_actions();
    assert_eq!(
        acts[0],
        SendAction::Close {
            id: 1,
            how: Close::LeaveAnnounced
        }
    );
    assert_eq!(send_opens(&acts), vec![1]);
    c.set_send_enabled(2, 1_000, 1, false).unwrap();
    assert_eq!(
        c.take_send_actions(),
        vec![SendAction::Close {
            id: 1,
            how: Close::Withdraw
        }]
    );
    assert_eq!(c.send_state(1).unwrap().fine, SendFine::Disabled);
    let id = c.add_send(3, 1_000, new_send("Booth", &[2])).unwrap();
    assert_eq!(send_opens(&c.take_send_actions()), vec![id]);
    c.set_send_sources(4, 1_000, id, vec![1]).unwrap();
    assert_eq!(send_opens(&c.take_send_actions()), vec![id]);
    c.send_clock_changed(5, 1_000, ClockChange::Stepped);
    assert_eq!(c.take_send_actions(), vec![SendAction::Resync { id }]);
    c.remove_send(6, 1_000, id).unwrap();
    assert_eq!(
        c.take_send_actions(),
        vec![SendAction::Close {
            id,
            how: Close::Withdraw
        }]
    );
    assert!(c.send_state(id).is_none());
    // A refused edit tells the machine nothing.
    assert!(c.rename_send(7, 1_000, 1, String::new()).is_err());
    assert!(c.take_send_actions().is_empty());
}

#[test]
fn the_device_states_are_a_notice_and_a_line() {
    let d = Dir::new("senddevice");
    let mut c = open_sends(&d, 2);
    // At start the machine knows no input device, and a send is enabled.
    assert_eq!(c.device_states(), &[DeviceState::NoInputDevice]);
    assert!(c.take_notices().contains(&Notice::Device));
    c.send_source(0, 1_000, Some(2));
    assert!(c.device_states().is_empty());
    assert!(c.take_notices().contains(&Notice::Device));
    c.send_link(0, 1_000, LinkKind::Wireless);
    assert_eq!(c.device_states(), &[DeviceState::NeedsWiredNetwork]);
    assert!(c.take_notices().contains(&Notice::Device));
    assert!(history_lines(&c)
        .iter()
        .any(|l| l.contains("needs a wired network to send")));
    // Told again, nothing.
    c.send_link(0, 1_000, LinkKind::Wireless);
    assert!(c.take_notices().is_empty());
}

#[test]
fn the_core_tick_drives_the_send_stall_and_retry() {
    let d = Dir::new("sendtick");
    let mut c = open_sends(&d, 2);
    ready_to_send(&mut c, 0);
    c.take_send_actions();
    // A stall is judged from the runner's reports: flat ones, a pass apart, over STALL_MS.
    for t in (0..=STALL_MS).step_by(100) {
        c.tick(t, 1_000);
        c.send_report(
            t,
            1_000,
            1,
            SendReport {
                open: true,
                sent: 0,
                failed: 0,
                resyncs: 0,
                source_gaps: 0,
                late: 0,
                sdp: None,
                died: None,
                generation: 1,
            },
        );
    }
    assert_eq!(
        c.take_send_actions(),
        vec![SendAction::Close {
            id: 1,
            how: Close::LeaveAnnounced
        }]
    );
    assert_eq!(c.send_state(1).unwrap().fine, SendFine::Failed);
    c.tick(STALL_MS + RETRY_MS, 1_000);
    assert_eq!(send_opens(&c.take_send_actions()), vec![1]);
}

#[test]
fn the_send_rules_are_start_options_never_stored() {
    let d = Dir::new("sendrules");
    drop(open_sends(&d, 2));
    let before = fs::read(d.file()).unwrap();
    let rules = SendRules {
        allow_wifi: true,
        ..SendRules::default()
    };
    let mut c = Core::open_with(
        Store::at(d.file()),
        None,
        new_patch(2),
        rules,
        true,
        0,
        1_000,
    );
    c.send_source(0, 1_000, Some(2));
    c.send_link(0, 1_000, LinkKind::Wireless);
    let acts = c.take_send_actions();
    let SendAction::Open { spec } = &acts[0] else {
        panic!("{acts:?}");
    };
    assert_eq!(spec.clock, SendClock::Own);
    assert!(c.send_state(1).unwrap().flags.high_latency);
    drop(c);
    assert_eq!(fs::read(d.file()).unwrap(), before);
}

#[test]
fn a_default_send_made_when_the_card_is_given_is_told_to_the_send_machine() {
    let d = Dir::new("sendlate");
    let mut c = open_new(&d, named_without_inputs("example-host"));
    assert!(c.patch().sends.is_empty());
    ready_to_send(&mut c, 0);
    c.set_card(0, 1_000, Some(CardKind::Virtual)).unwrap();
    let id = c.patch().sends[0].id;
    assert_eq!(c.send_state(id).unwrap().fine, SendFine::Opening);
    assert_eq!(send_opens(&c.take_send_actions()), vec![id]);
}

fn announcement(key: &str, session_id: u64, group: Ipv4Addr) -> Announced {
    Announced {
        key: key.into(),
        session_id,
        group,
        port: SEND_PORT,
    }
}

#[test]
fn a_repicked_group_is_saved_free_of_announcements_and_reopens_the_send() {
    let d = Dir::new("repick");
    let mut c = open_sends(&d, 2);
    ready_to_send(&mut c, 0);
    c.take_send_actions();
    let old = c.patch().send(1).unwrap().clone();
    // Another origin takes the send's group and port: Conflict, and the address stays.
    c.send_announced(1, 1_000, announcement("sap other", 99, old.group));
    assert_eq!(c.send_state(1).unwrap().fine, SendFine::Conflict);
    assert_eq!(c.patch().send(1).unwrap().group, old.group);
    for (i, n) in (1..=50u8).enumerate() {
        c.send_announced(
            1,
            1_000,
            announcement(
                &format!("k{i}"),
                200 + i as u64,
                Ipv4Addr::new(239, 69, 7, n),
            ),
        );
    }
    c.take_send_actions();
    c.take_notices();

    let group = c.repick_send_group(2, 2_000, 1).unwrap();
    assert_ne!(group, old.group);
    assert!(c.sends.announced_groups().iter().all(|g| *g != group));
    let file = saved(&d);
    let s = file.send(1).unwrap();
    // Only the group changes: uid, session, name, port and sources stay.
    assert_eq!(
        *s,
        SendStream {
            group,
            ..old.clone()
        }
    );
    assert_eq!(c.send_state(1).unwrap().fine, SendFine::Opening);
    let acts = c.take_send_actions();
    assert_eq!(send_opens(&acts), vec![1]);
    let SendAction::Open { spec } = acts
        .iter()
        .find(|a| matches!(a, SendAction::Open { .. }))
        .unwrap()
    else {
        unreachable!()
    };
    assert_eq!((spec.group, spec.port), (group, SEND_PORT));
    assert!(c.take_notices().contains(&Notice::Sends));
    assert!(c.history().newest(5).iter().any(
        |e| e.subscription == 1 && e.line.contains(&format!("now sent to {group}:{SEND_PORT}"))
    ));

    // An unknown send, and a save that fails, change nothing.
    assert_eq!(
        c.repick_send_group(3, 3_000, 9),
        Err(Refused::Patch(PatchError::UnknownId(9)))
    );
    let before = c.patch().clone();
    break_folder(&d);
    assert!(matches!(
        c.repick_send_group(3, 3_000, 1),
        Err(Refused::NotSaved(_))
    ));
    assert_eq!(*c.patch(), before);
}

#[test]
fn a_new_send_is_given_a_group_no_announcement_uses() {
    let d = Dir::new("newgroup");
    let mut c = open_sends(&d, 2);
    // The default send has 239.69.x.y somewhere; announce the first 200 groups of the range.
    for i in 0..200u32 {
        let g = Ipv4Addr::new(239, 69, (i / 254) as u8, (i % 254) as u8 + 1);
        c.send_announced(
            0,
            1_000,
            announcement(&format!("k{i}"), 500 + u64::from(i), g),
        );
    }
    let taken = c.sends.announced_groups();
    assert_eq!(taken.len(), 200);
    // Picked from the start of the range, the first group past them that no send has.
    let s = make_send(c.patch(), new_send("Send", &[1]), &taken, &mut || 0);
    let default = c.patch().sends[0].group;
    let want = if default == Ipv4Addr::new(239, 69, 0, 201) {
        Ipv4Addr::new(239, 69, 0, 202)
    } else {
        Ipv4Addr::new(239, 69, 0, 201)
    };
    assert_eq!(s.group, want);
    // Through the core, with its own random start.
    for n in 0..10 {
        let id = c
            .add_send(1, 1_000, new_send(&format!("Send {n}"), &[1]))
            .unwrap();
        assert!(!taken.contains(&c.patch().send(id).unwrap().group));
    }
}

/// The groups 239.69.0.1 to 239.69.0.n, announced by other origins.
fn announce_first_groups(c: &mut Core, n: u8) {
    for i in 1..=n {
        let g = Ipv4Addr::new(239, 69, 0, i);
        c.send_announced(
            0,
            1_000,
            announcement(&format!("first {i}"), 900 + u64::from(i), g),
        );
    }
}

/// With the pick started at the range's first group, the first group past 239.69.0.1-5 that
/// no send has.
fn first_free_past_five(c: &Core) -> Ipv4Addr {
    (6..=20)
        .map(|n| Ipv4Addr::new(239, 69, 0, n))
        .find(|g| !c.patch().sends.iter().any(|s| s.group == *g))
        .unwrap()
}

#[test]
fn a_repick_from_a_fixed_start_passes_over_the_announced_groups() {
    let d = Dir::new("repick-fixed");
    let mut c = open_sends(&d, 2);
    c.set_random(|| 0);
    announce_first_groups(&mut c, 5);
    let want = first_free_past_five(&c);
    assert_eq!(c.repick_send_group(1, 1_000, 1).unwrap(), want);
    assert_eq!(saved(&d).send(1).unwrap().group, want);
}

#[test]
fn a_send_added_from_a_fixed_start_passes_over_the_announced_groups() {
    let d = Dir::new("add-fixed");
    let mut c = open_sends(&d, 2);
    c.set_random(|| 0);
    announce_first_groups(&mut c, 5);
    let want = first_free_past_five(&c);
    let id = c.add_send(1, 1_000, new_send("Desk", &[1])).unwrap();
    assert_eq!(c.patch().send(id).unwrap().group, want);
}

#[test]
fn a_default_send_made_when_the_card_is_given_passes_over_the_announced_groups() {
    let d = Dir::new("default-fixed");
    let mut c = open_new(&d, named_without_inputs("example-host"));
    c.set_random(|| 0);
    announce_first_groups(&mut c, 5);
    c.set_card(0, 1_000, Some(CardKind::Virtual)).unwrap();
    assert_eq!(c.patch().sends[0].group, Ipv4Addr::new(239, 69, 0, 6));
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

fn history_for(c: &Core, id: u32) -> Vec<String> {
    c.history()
        .since(0)
        .iter()
        .filter(|e| e.subscription == id)
        .map(|e| e.line.clone())
        .collect()
}

#[test]
fn a_stream_left_out_is_said_for_the_engine_and_for_a_subscription_of_that_name_only() {
    let d = Dir::new("left-out");
    let mut c = open(&d);
    c.add(0, 1_000, sub(1, "Rack", &[(1, 1)], None)).unwrap();
    c.add(0, 1_000, sub(2, "Other", &[(2, 1)], None)).unwrap();
    c.take_actions();
    let before = c.state(1).unwrap().clone();

    c.left_out(2_000, "Rack", "\"Rack\" (port 5004) left out: too big");

    assert_eq!(
        history_for(&c, 0),
        ["\"Rack\" (port 5004) left out: too big"]
    );
    assert_eq!(
        history_for(&c, 1),
        [
            "missing: not announced yet; still looking",
            "not received: \"Rack\" (port 5004) left out: too big"
        ]
    );
    assert_eq!(
        history_for(&c, 2),
        ["missing: not announced yet; still looking"]
    );
    // It is not a stream found: nothing is joined and the state is what it was.
    assert!(c.take_actions().is_empty());
    assert_eq!(c.state(1).unwrap(), &before);
    assert_eq!(c.state(1).unwrap().fine, Fine::Missing);
}

#[test]
fn the_same_stream_left_out_again_is_said_once() {
    let d = Dir::new("left-out-twice");
    let mut c = open(&d);
    c.add(0, 1_000, sub(1, "Rack", &[(1, 1)], None)).unwrap();
    c.left_out(2_000, "Rack", "why");
    c.left_out(3_000, "Rack", "why");
    assert_eq!(history_for(&c, 0), ["why"]);
    assert_eq!(
        history_for(&c, 1),
        [
            "missing: not announced yet; still looking",
            "not received: why"
        ]
    );
}

#[test]
fn a_stream_left_out_is_said_with_no_subscription_to_hear_it() {
    let d = Dir::new("left-out-none");
    let mut c = open(&d);
    c.left_out(2_000, "Rack", "why");
    assert_eq!(history_for(&c, 0), ["why"]);
}

/// A name is shown (in the apps) with what could break the text replaced, but it is kept, saved and loaded
/// byte for byte: a subscription by a stream's name still matches its stream after a restart.
#[test]
fn a_name_is_saved_and_loaded_byte_exact_though_shown_replaced() {
    let d = Dir::new("name-exact");
    let name = "Stage\u{202e}mix";
    {
        let mut c = open(&d);
        c.add(1, 1_000, sub(1, name, &[(1, 1)], None)).unwrap();
    }
    assert_eq!(saved(&d).subscriptions[0].name.as_bytes(), name.as_bytes());
    let c = open(&d);
    assert_eq!(c.patch().subscriptions[0].name.as_bytes(), name.as_bytes());
    #[cfg(feature = "phone")]
    assert_eq!(crate::view::display_name(name), "Stage\u{fffd}mix");
}

#[test]
fn a_left_out_name_with_control_characters_cannot_forge_a_line() {
    let d = Dir::new("left-out-control");
    let mut c = open(&d);
    c.left_out(2_000, "Rack\n", "\"Rack\u{1b}[2J\" left out");
    assert!(history_for(&c, 0)[0].chars().all(|ch| !ch.is_control()));
}

#[test]
fn the_event_log_says_the_start_the_patch_file_and_each_change_with_its_source() {
    use crate::event_log::{Kind as EventKind, Named, RouteChange, Source};
    let d = Dir::new("event-log");
    {
        let mut c = open(&d);
        let kinds: Vec<u16> = c.events().newest(10).map(|e| e.kind.number()).collect();
        assert_eq!(kinds, [1], "a new patch: only the start");
        c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
            .unwrap();
        c.set_enabled(2, 1_001, 1, false).unwrap();
        c.set_source(3, 1_002, 1, "Stream B".into(), None).unwrap();
        let e: Vec<_> = c.events().newest(3).cloned().collect();
        assert_eq!(e[0].source, Source::Aes70);
        assert_eq!(e[0].endpoint, 1);
        assert_eq!(
            e[0].kind,
            EventKind::RouteChanged {
                change: RouteChange::SourceSet,
                what: Named {
                    is: "subscription",
                    name: "Stream B".into()
                }
            }
        );
        assert!(matches!(
            e[1].kind,
            EventKind::RouteChanged {
                change: RouteChange::Disabled,
                ..
            }
        ));
        assert!(c.take_notices().contains(&Notice::Event(e[0].seq)));
        // A refused edit is not an event.
        let before = c.events().len();
        assert!(c.set_enabled(4, 1_003, 99, true).is_err());
        assert_eq!(c.events().len(), before);
        c.remove(5, 1_004, 1).unwrap();
        let last = c.events().newest(1).next().unwrap().clone();
        assert_eq!(last.kind.text(), "subscription \"Stream B\": removed");
        c.add(6, 1_005, sub(2, "Stream C", &[(1, 1)], None))
            .unwrap();
        c.stopping(7, 1_006);
        assert_eq!(
            c.events().newest(1).next().unwrap().kind,
            EventKind::EngineStopping
        );
    }
    // Opened again: what the file holds is said as loaded from it.
    let c = open(&d);
    let e: Vec<_> = c.events().newest(10).collect();
    assert_eq!(e.len(), 2);
    assert_eq!(e[0].source, Source::PatchFile);
    assert_eq!(
        e[0].kind.text(),
        "subscription \"Stream C\": in the patch file"
    );
    assert_eq!(e[1].kind, EventKind::EngineStarted);
}

#[test]
fn an_alert_is_a_history_line_an_event_and_a_notice() {
    let d = Dir::new("alert");
    let mut c = open(&d);
    c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
        .unwrap();
    c.take_notices();
    // Never found: missing from the start, so silence after 5 s.
    for s in 0..=7u64 {
        c.tick(s * 1000, 1_000 + s * 1000);
    }
    let alerts = c.health().alerts().to_vec();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].endpoint, 1);
    let notices = c.take_notices();
    assert!(notices.contains(&Notice::Alerts));
    assert!(c
        .history()
        .since(0)
        .iter()
        .any(|l| l.subscription == 1 && l.line == "alert: silence: no packets"));
    let event = c.events().newest(1).next().unwrap();
    assert_eq!(event.kind.number(), 5);
    // Disabled: cleared at once, said both ways.
    c.set_enabled(8_000, 9_000, 1, false).unwrap();
    c.tick(9_000, 10_000);
    assert!(c.health().alerts().is_empty());
    assert!(c
        .history()
        .since(0)
        .iter()
        .any(|l| l.line == "alert cleared: silence: no packets"));
}

#[test]
fn a_leader_change_is_a_notice_and_a_full_patch_keeps_the_start_in_the_log() {
    use crate::network::{ClockRole, ClockState};
    use crate::patch::MAX_SUBSCRIPTIONS;
    let d = Dir::new("leader-notice");
    {
        let mut c = open(&d);
        let leader = |id: &str| ClockState {
            role: ClockRole::Following,
            locked: true,
            leader: Some(id.into()),
            ..ClockState::none(0)
        };
        c.set_clock(leader("00-1D-C1-FF-FE-12-34-56"));
        c.tick(0, 1_000);
        c.set_clock(leader("00-1D-C1-FF-FE-00-00-01"));
        c.tick(1_000, 2_000);
        c.take_notices();
        c.set_clock(leader("00-1D-C1-FF-FE-12-34-56"));
        c.tick(2_000, 3_000);
        assert!(
            c.take_notices().contains(&Notice::Alerts),
            "the alert's text changed"
        );
        for id in 1..=MAX_SUBSCRIPTIONS as u32 {
            c.add(3, 4_000, sub(id, &format!("Stream {id}"), &[], None))
                .unwrap();
        }
    }
    let c = open(&d);
    let e: Vec<_> = c.events().newest(crate::event_log::EVENT_LOG_LEN).collect();
    assert_eq!(e.len(), MAX_SUBSCRIPTIONS + 1);
    assert_eq!(
        e.last().unwrap().kind,
        crate::event_log::Kind::EngineStarted
    );
}

#[test]
fn keys_not_announced_stand_as_an_alert_until_good_keys_go_out() {
    let d = Dir::new("keys-refused");
    let mut c = open(&d);
    let standing = |c: &Core| {
        c.health()
            .alerts()
            .iter()
            .filter(|a| a.kind == AlertKind::KeysNotAnnounced)
            .count()
    };
    c.keys_refused(1_000, None);
    assert_eq!(standing(&c), 0);
    c.keys_refused(2_000, Some("fw is not major.minor.build".into()));
    assert_eq!(standing(&c), 1);
    assert!(c
        .history()
        .newest(5)
        .iter()
        .any(|l| l.line.starts_with("alert: DNS-SD does not carry")));
    // Told again: still one.
    c.keys_refused(2_500, Some("fw is not major.minor.build".into()));
    assert_eq!(standing(&c), 1);
    c.keys_refused(3_000, None);
    assert_eq!(standing(&c), 0);
}

fn session(kind: u8, name: &str, peer: &str) -> FaceSource {
    FaceSource {
        kind,
        principal: String::new(),
        name: name.into(),
        via: 2,
        peer: peer.into(),
    }
}

// ER 1009 5.14 over AES70 (F58): a clock role set from another host raises an alert naming who
// and from where; one set on this machine, or by the engine itself, does not.
#[test]
fn a_clock_role_set_from_another_host_raises_an_alert_naming_who_and_from_where() {
    let d = Dir::new("role-alert");
    let mut c = open_sends(&d, 2);
    let role_alerts = |c: &Core| -> Vec<String> {
        c.health()
            .alerts()
            .iter()
            .filter(|a| a.kind == AlertKind::ClockRoleChanged)
            .map(|a| a.text.clone())
            .collect()
    };
    c.made_by(session(2, "", "127.0.0.1:50000"), |c| {
        c.set_clock_pin(1_000, crate::patch::ClockPin::Primary)
    })
    .unwrap();
    assert!(role_alerts(&c).is_empty(), "set on this machine");
    c.made_by(session(2, "", "[::1]:50000"), |c| {
        c.set_clock_pin(1_000, crate::patch::ClockPin::Backup)
    })
    .unwrap();
    assert!(role_alerts(&c).is_empty(), "set on this machine");
    c.made_by(session(2, "", "[::ffff:127.0.0.1]:50000"), |c| {
        c.set_clock_pin(1_500, crate::patch::ClockPin::Auto)
    })
    .unwrap();
    assert!(
        role_alerts(&c).is_empty(),
        "set on this machine, IPv4 mapped"
    );
    c.made_by(session(2, "", "192.0.2.7:50000"), |c| {
        c.set_clock_pin(2_000, crate::patch::ClockPin::Primary)
    })
    .unwrap();
    let said = role_alerts(&c);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("pinned primary")
            && said[0].contains("anonymous")
            && said[0].contains("192.0.2.7:50000"),
        "{}",
        said[0]
    );
    c.made_by(session(3, "Desk tablet", "192.0.2.8:50001"), |c| {
        c.set_clock_pin(3_000, crate::patch::ClockPin::Auto)
    })
    .unwrap();
    let said = role_alerts(&c);
    assert_eq!(said.len(), 1, "one alert, saying the newest");
    assert!(
        said[0].contains("automatic")
            && said[0].contains("Desk tablet")
            && said[0].contains("192.0.2.8"),
        "{}",
        said[0]
    );
}

// F59 follow-up: Stream says a contested master again each minute while it lasts; the standing
// alert is held again, and the 256-event log takes the first only, so it is not filled.
#[test]
fn a_master_contested_again_while_its_alert_stands_adds_no_event() {
    use crate::event_log::Kind as EventKind;
    use crate::health::ClockEvent;
    let d = Dir::new("contested-again");
    let mut c = open(&d);
    let contested = || ClockEvent::Contested {
        master: "00-1D-C1-FF-FE-12-34-56/1".into(),
    };
    let before = c.events().len();
    c.clock_event(1_700_000_000_000, contested());
    let first = c.events().len();
    assert!(first > before, "the first is logged");
    for minute in 1..30u64 {
        c.clock_event(1_700_000_000_000 + minute * 60_000, contested());
    }
    assert_eq!(c.events().len(), first, "a repeat adds nothing");
    let clock_events = c
        .events()
        .newest(256)
        .filter(|e| matches!(e.kind, EventKind::Clock { .. }))
        .count();
    assert_eq!(clock_events, 1);
    // Another master is news.
    c.clock_event(
        1_700_000_000_000 + 31 * 60_000,
        ClockEvent::Contested {
            master: "AC-DE-48-FF-FE-00-00-01/1".into(),
        },
    );
    assert!(c.events().len() > first);
}

// A wandering path delay (some Wi-Fi) is said each time it moves beyond Stream's 1 ms lock
// bound, at most once in 10 s: while its alert stands, a change within the delays already
// logged (widened by 1 ms) holds the alert again and adds no event, so 60 changes do not fill
// the 256-event log.
#[test]
fn a_wandering_path_delay_does_not_fill_the_event_log() {
    use crate::event_log::Kind as EventKind;
    use crate::health::ClockEvent;
    let d = Dir::new("path-wander");
    let mut c = open(&d);
    let leader = "00-1D-C1-FF-FE-12-34-56".to_string();
    let delays = [300_000i64, 3_200_000, 1_100_000, 4_000_000];
    for n in 0..60u64 {
        let from = delays[(n as usize) % delays.len()];
        let to = delays[(n as usize + 1) % delays.len()];
        c.clock_event(
            1_700_000_000_000 + n * 10_000,
            ClockEvent::PathDelayChanged {
                leader: leader.clone(),
                from_ns: from,
                to_ns: to,
            },
        );
    }
    let logged = c
        .events()
        .newest(256)
        .filter(|e| matches!(e.kind, EventKind::Clock { .. }))
        .count();
    // The first change (0.3 to 3.2 ms) is logged; every later delay, 0.3 to 4.0 ms, lies
    // within 1 ms of what it said.
    assert_eq!(logged, 1, "{logged} path delay events");
    let a = c
        .health()
        .alerts()
        .iter()
        .find(|a| a.kind == AlertKind::PathDelayJumped)
        .unwrap();
    assert!(a.text.contains("60 changes"), "{}", a.text);
    // A delay well beyond any logged is news.
    c.clock_event(
        1_700_000_700_000,
        ClockEvent::PathDelayChanged {
            leader,
            from_ns: 4_000_000,
            to_ns: 9_000_000,
        },
    );
    let after = c
        .events()
        .newest(256)
        .filter(|e| matches!(e.kind, EventKind::Clock { .. }))
        .count();
    assert_eq!(after, logged + 1);
}

// --- a take: many routes in one edit

fn line(output: u16, to: Option<(&str, u16)>) -> RouteLine {
    RouteLine {
        output,
        to: to.map(|(n, c)| (n.to_string(), c)),
        expects: None,
    }
}

/// Outputs 1 to 4; A on 1 and 2, B on 3.
fn routed(d: &Dir) -> Core {
    let mut c = open(d);
    c.add(1, 1_000, sub(1, "A", &[(1, 1), (2, 2)], None))
        .unwrap();
    c.add(1, 1_000, sub(2, "B", &[(3, 1)], None)).unwrap();
    c.take_notices();
    c.take_actions();
    c
}

fn lines_said(c: &Core) -> Vec<String> {
    c.history().since(0).into_iter().map(|e| e.line).collect()
}

#[test]
fn a_take_saves_the_file_once_and_tells_once() {
    let d = Dir::new("take-once");
    let mut c = routed(&d);
    let before = c.patch().clone();
    let said = lines_said(&c).len();
    let edit = c
        .take(
            2,
            2_000,
            &[
                line(1, Some(("B", 2))),
                line(3, Some(("New", 1))),
                line(4, Some(("A", 1))),
            ],
            Some("Show open"),
        )
        .unwrap();
    assert_eq!(saved(&d), *c.patch());
    assert_eq!(c.patch().plays(1), Some(("B", 2)));
    assert_eq!(c.patch().plays(3), Some(("New", 1)));
    assert_eq!(c.patch().plays(4), Some(("A", 1)));
    assert_eq!(edit.outputs.len(), 3);
    // One save: the copy kept from before the last save is the patch before the take, not a
    // patch part of the way through it.
    let mut previous = Store::at(d.0.join("patch.toml.previous"));
    let Loaded::Patch(p) = previous.load() else {
        panic!("no previous copy");
    };
    assert_eq!(p.subscriptions, before.subscriptions);
    let notices = c.take_notices();
    let endpoints = notices.iter().filter(|n| **n == Notice::Endpoints).count();
    assert_eq!(endpoints, 1, "{notices:?}");
    let new = lines_said(&c)[said..].to_vec();
    assert_eq!(new[0], "took 3 routes (Show open)");
    assert_eq!(
        new[1..4],
        [
            "output 1 (Out 1): \"B\" channel 2, was \"A\" channel 1",
            "output 3 (Out 3): \"New\" channel 1, was \"B\" channel 1",
            "output 4 (Out 4): \"A\" channel 1, was nothing",
        ]
    );
    // The resolver knows the added subscription.
    assert!(c.state(3).is_some());
}

#[test]
fn a_take_that_cannot_be_saved_changes_nothing() {
    let d = Dir::new("take-fail");
    let mut c = routed(&d);
    let before = c.patch().clone();
    let said = lines_said(&c).len();
    break_folder(&d);
    let got = c.take(
        2,
        2_000,
        &[line(1, Some(("B", 2))), line(4, Some(("New", 1)))],
        None,
    );
    assert!(matches!(got, Err(Refused::NotSaved(_))), "{got:?}");
    assert_eq!(*c.patch(), before);
    assert!(c.take_actions().is_empty());
    assert!(c.take_notices().is_empty());
    assert!(c.state(3).is_none());
    assert_eq!(lines_said(&c).len(), said);
}

#[test]
fn one_unexpected_output_refuses_the_whole_take_in_the_core() {
    let d = Dir::new("take-changed");
    let mut c = routed(&d);
    let before = c.patch().clone();
    let mut second = line(3, Some(("A", 3)));
    // Output 3 plays B's channel 1; the take was made up when it played nothing.
    second.expects = Some(None);
    let got = c.take(2, 2_000, &[line(1, Some(("B", 2))), second], None);
    assert_eq!(got, Err(Refused::Patch(PatchError::Changed(3))));
    assert_eq!(*c.patch(), before);
    assert_eq!(saved(&d), before);
    assert!(c.take_notices().is_empty());
}

#[test]
fn an_empty_take_and_one_that_changes_nothing_save_and_say_nothing() {
    let d = Dir::new("take-nothing");
    let mut c = routed(&d);
    let said = lines_said(&c).len();
    // Nothing can be saved: a take that changes nothing does not try.
    break_folder(&d);
    assert!(c.take(2, 2_000, &[], None).unwrap().is_empty());
    let same = [
        line(1, Some(("A", 1))),
        line(3, Some(("B", 1))),
        line(4, None),
    ];
    assert!(c.take(2, 2_000, &same, Some("Same")).unwrap().is_empty());
    assert!(c.take_notices().is_empty());
    assert!(c.take_actions().is_empty());
    assert_eq!(lines_said(&c).len(), said);
}

#[test]
fn a_pinned_engine_refuses_a_take() {
    let d = Dir::new("take-pinned");
    drop(routed(&d));
    let mut c = open_in(&d, Mode::Pinned);
    let before = c.patch().clone();
    let got = c.take(2, 2_000, &[line(4, Some(("A", 1)))], None);
    assert_eq!(got, Err(Refused::Pinned));
    assert_eq!(*c.patch(), before);
}

/// A click on the page, as the engine is asked for it today: `view::route_plan`'s calls on
/// the engine's endpoints as the page reads them, made one by one.
fn click(c: &mut Core, name: &str, channel: u16, output: u16, on: bool) {
    use crate::view::fixtures::{engine, out, state, sub_in_set, with, with_ports};
    use crate::view::{route_plan, to_output, Call};
    let p = c.patch().clone();
    let endpoints = p
        .subscriptions
        .iter()
        .map(|s| {
            let map = s
                .map
                .iter()
                .map(|m| to_output(m.channel, m.output))
                .collect();
            sub_in_set(s.id, &s.name, map, s.redundant_set)
        })
        .collect();
    let ports = (1..=p.outputs.len() as u16).map(out).collect();
    let mut dev = with_ports(with(engine("e", "Engine"), endpoints), ports);
    dev.states = p
        .subscriptions
        .iter()
        .map(|s| state(s.id, u8::from(s.enabled), &s.name))
        .collect();
    for call in route_plan(&dev, (name, ""), channel, output, on).unwrap() {
        match call {
            Call::Add { endpoint } => {
                let id = c.patch().next_id();
                let mut new = sub(id, name, &[], None);
                new.label = String::new();
                new.last_ptp = false;
                // As the face adds one that is named and not described.
                new.follow = Some(c.follow_of(name, None));
                new.redundant_set = endpoint.redundant_set_id;
                new.map = endpoint
                    .channel_map
                    .0
                    .iter()
                    .map(|(channel, port)| MapEntry {
                        output: port.index,
                        channel: *channel,
                    })
                    .collect();
                c.add(1, 1_000, new).unwrap();
            }
            Call::SetMap { id, map, .. } => {
                let map = map
                    .iter()
                    .map(|(channel, port)| MapEntry {
                        output: port.index,
                        channel: *channel,
                    })
                    .collect();
                c.set_map(1, 1_000, id, map).unwrap();
            }
            Call::Start { id } => c.set_enabled(1, 1_000, id, true).unwrap(),
            Call::Delete { id } => c.remove(1, 1_000, id).unwrap(),
            Call::DanteRoute { .. } => panic!("the patch has no line"),
        }
    }
}

/// The key test of a take: whatever the patch and the lines, it leaves the patch that the
/// page's clicks, one a line in the lines' order, would have left.
#[test]
fn a_take_is_what_the_clicks_would_have_made() {
    // A small generator of its own (no dependency): the same patches and lines every run.
    let mut seed = 0x2026_1222_u64;
    let mut next = move |n: u64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % n
    };
    const NAMES: [&str; 5] = ["A", "B", "C", "D", "E"];
    const OUTPUTS: u16 = 6;
    for round in 0..300 {
        let (da, db) = (Dir::new("take-clicks-a"), Dir::new("take-clicks-b"));
        let make = |d: &Dir| {
            Core::open(
                Store::at(d.file()),
                None,
                "Anyway Route test",
                None,
                (1..=OUTPUTS).map(|n| format!("Out {n}")).collect(),
                true,
                0,
                1_000,
            )
        };
        let (mut a, mut b) = (make(&da), make(&db));
        // Up to four subscriptions, to names that may repeat, some turned off, some on no
        // output; no output in two maps.
        let mut free: Vec<u16> = (1..=OUTPUTS).collect();
        for _ in 0..next(5) {
            let mut map = Vec::new();
            for _ in 0..next(3) {
                if free.is_empty() {
                    break;
                }
                let output = free.remove(next(free.len() as u64) as usize);
                map.push((output, next(3) as u16 + 1));
            }
            let id = a.patch().next_id();
            let mut s = sub(id, NAMES[next(4) as usize], &map, None);
            s.redundant_set = id as u16;
            s.enabled = next(4) != 0;
            a.add(1, 1_000, s.clone()).unwrap();
            b.add(1, 1_000, s).unwrap();
        }
        // Lines on outputs each named once: to a stream's channel, or to nothing.
        let mut outputs: Vec<u16> = (1..=OUTPUTS).collect();
        let mut lines = Vec::new();
        for _ in 0..=next(u64::from(OUTPUTS)) {
            let output = outputs.remove(next(outputs.len() as u64) as usize);
            let to = (next(4) != 0).then(|| (NAMES[next(5) as usize], next(3) as u16 + 1));
            lines.push(line(output, to));
        }
        let start = a.patch().clone();
        a.take(2, 2_000, &lines, None).unwrap();
        for l in &lines {
            match &l.to {
                Some((name, channel)) => click(&mut b, name, *channel, l.output, true),
                None => {
                    // A click turns off the route that is there, whatever subscription has
                    // it, turned on or not.
                    let held = b.patch().subscriptions.iter().find_map(|s| {
                        let e = s.map.iter().find(|e| e.output == l.output)?;
                        Some((s.name.clone(), e.channel))
                    });
                    if let Some((name, channel)) = held {
                        click(&mut b, &name, channel, l.output, false);
                    }
                }
            }
        }
        assert_eq!(
            a.patch().subscriptions,
            b.patch().subscriptions,
            "round {round}: from {:?} with {lines:?}",
            start.subscriptions
        );
        assert_eq!(a.patch().next_id(), b.patch().next_id(), "round {round}");
        assert_eq!(saved(&da), *a.patch(), "round {round}");
    }
}

/// A name saved while the limit was 255 characters (here 1,020 bytes) is loaded, shown and
/// kept through changes of other things; it meets the 255 bytes when it is itself changed.
#[test]
fn a_longer_saved_name_is_kept_until_it_is_changed() {
    use crate::patch::MAX_TEXT;
    let d = Dir::new("long-saved");
    let old = "\u{1F3B5}".repeat(MAX_TEXT);
    let first = {
        let mut c = open(&d);
        c.add(1, 1_000, sub(1, "A", &[(1, 1)], None)).unwrap();
        c.patch().outputs[0].clone()
    };
    // The file as an earlier version left it: the stream's name and the first output's.
    let text = fs::read_to_string(d.file()).unwrap();
    let old_output = format!("{}o", "\u{1F3B5}".repeat(MAX_TEXT - 1));
    let text = text.replacen(&format!("\"{first}\""), &format!("\"{old_output}\""), 1);
    let text: String = text
        .lines()
        .filter(|l| !l.starts_with("checksum"))
        .map(|l| {
            if l == "name = \"A\"" {
                format!("name = \"{old}\"\n")
            } else {
                format!("{l}\n")
            }
        })
        .collect();
    assert!(text.contains(&old), "{text}");
    fs::write(d.file(), text).unwrap();
    let mut c = open(&d);
    assert_eq!(
        c.patch().get(1).unwrap().name,
        old,
        "loaded and shown as it is"
    );
    // The device's names given again at a start, as they are in the file: nothing to refuse.
    let outputs = c.patch().outputs.clone();
    assert_eq!(outputs[0], old_output);
    c.set_outputs(2_000, outputs).unwrap();
    // Something else changes: the name stays.
    c.set_enabled(2, 2_000, 1, false).unwrap();
    c.set_map(
        2,
        2_000,
        1,
        vec![MapEntry {
            output: 2,
            channel: 1,
        }],
    )
    .unwrap();
    c.set_label(2, 2_000, 1, "Monitor".into()).unwrap();
    assert_eq!(c.patch().get(1).unwrap().name, old);
    assert_eq!(saved(&d).get(1).unwrap().name, old);
    // The name itself: 256 bytes are refused, 255 taken.
    let got = c.set_source(2, 2_000, 1, "x".repeat(256), None);
    assert_eq!(got, Err(Refused::Patch(PatchError::TooLong("name"))));
    assert_eq!(c.patch().get(1).unwrap().name, old);
    c.set_source(2, 2_000, 1, "x".repeat(255), None).unwrap();
    assert_eq!(c.patch().get(1).unwrap().name.len(), 255);
}

#[test]
fn an_edit_held_back_hides_its_own_lines_and_no_others() {
    use anyway_control_face::Source as Who;
    let d = Dir::new("held-back");
    let mut c = open_sends(&d, 2);
    let send = c
        .add_send(
            0,
            1_000,
            NewSend {
                name: "Stage".into(),
                sources: vec![1],
                enabled: false,
            },
        )
        .unwrap();
    // Saving failed before; this edit saves, and that is news of the engine's own.
    c.save_failing = true;
    let seen = c.history().since(0).last().map_or(0, |e| e.seq);
    let events = c.events().last_seq();
    let peer = Who::device();
    let ((), says) = c.made_by_telling(peer.clone(), false, |c| {
        c.set_send_sources(0, 2_000, send, vec![2]).unwrap();
        c.say(2_000, send, "of this send");
        c.say(2_000, 77, "of another stream");
        c.say_output(2_000, 1, &None, &Some(("Desk".into(), 1)));
    });
    assert!(says);
    let said: Vec<String> = c
        .history()
        .since(seen)
        .into_iter()
        .map(|e| e.line)
        .collect();
    assert_eq!(
        said,
        ["the patch file is being saved again", "of another stream"]
    );
    assert_eq!(c.events().last_seq(), events);
    // Nothing of its own: it had nothing to say.
    let ((), says) = c.made_by_telling(peer.clone(), false, |c| c.say(2_000, 77, "again"));
    assert!(!says);
    // One that panics leaves the history speaking, as the engine.
    let gone = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        c.made_by_telling(peer, false, |_| panic!("on purpose"))
    }));
    assert!(gone.is_err());
    let seen = c.history().last_seq();
    c.say(3_000, 0, "still here");
    assert_eq!(c.history().since(seen).len(), 1);
}

fn seen(id: &str, name: &str, channels: u16) -> outputs::SeenOutput {
    outputs::SeenOutput {
        id: id.into(),
        name: name.into(),
        channels,
        twice: false,
    }
}

/// The numbers of the ports listed beside the card's, as first and count.
fn listed(c: &Core) -> Vec<(u16, usize)> {
    let all = c.listed_outputs();
    all.map(|(k, names)| (k.first(), names.len())).collect()
}

fn standing(c: &Core, kind: AlertKind) -> Option<String> {
    let all = c.health().alerts();
    all.iter().find(|a| a.kind == kind).map(|a| a.text.clone())
}

/// Each sound output keeps its numbers for good: pulled out and back, under another system ID,
/// renamed, after a restart. It is listed while it is there or routed to, and a minute more.
#[test]
fn an_output_keeps_its_numbers_and_is_listed_while_it_matters() {
    let d = Dir::new("outputs-numbers");
    let mut c = open(&d);
    c.outputs_seen(0, 1_000, &[seen("a", "USB", 4)]);
    assert!(listed(&c).is_empty(), "not offered");
    c.offer_outputs(0, true);
    c.outputs_seen(0, 1_000, &[seen("a", "USB", 4), seen("tv", "TV", 2)]);
    assert_eq!(listed(&c), [(513, 4), (769, 2)]);
    assert_eq!(c.patch().output_name(514), Some("USB 2"));
    c.set_port_name(1_000, true, 514, "Booth".into()).unwrap();

    // Gone with nothing routed: a minute, then no more.
    c.outputs_seen(1_000, 1_000, &[seen("tv", "TV", 2)]);
    c.tick(60_000, 1_000);
    assert_eq!(listed(&c), [(513, 4), (769, 2)]);
    c.take_notices();
    c.tick(61_000, 1_000);
    assert_eq!(listed(&c), [(769, 2)]);
    assert!(c.take_notices().contains(&Notice::Ports));

    // Back in another socket, under another ID and with another count: the same numbers, and a
    // person's name stays.
    c.outputs_seen(62_000, 1_000, &[seen("b", "USB", 6), seen("tv", "TV", 2)]);
    assert_eq!(listed(&c), [(513, 6), (769, 2)]);
    let name = |c: &Core, n| c.patch().output_name(n).unwrap().to_string();
    assert_eq!(
        (name(&c, 514), name(&c, 518)),
        ("Booth".into(), "USB 6".into())
    );
    // Renamed in the system: found by its ID, and the names nobody gave follow.
    c.outputs_seen(63_000, 1_000, &[seen("b", "Desk", 6), seen("tv", "TV", 2)]);
    assert_eq!(
        (name(&c, 513), name(&c, 514)),
        ("Desk 1".into(), "Booth".into())
    );
    // Never a guess between two of one name.
    c.outputs_seen(64_000, 1_000, &[]);
    let two = [seen("x", "Desk", 2), seen("y", "Desk", 2)];
    c.outputs_seen(65_000, 1_000, &two);
    let ids = |c: &Core| -> Vec<(u8, String)> {
        let known = c.patch().known_outputs.iter();
        known.map(|k| (k.block, k.id.clone())).collect()
    };
    let is = |b: u8, id: &str| (b, id.to_string());
    assert_eq!(ids(&c), [is(2, "b"), is(3, "tv"), is(4, "x"), is(5, "y")]);

    drop(c);
    let mut c = open(&d);
    c.offer_outputs(0, true);
    c.outputs_seen(0, 1_000, &[seen("y", "Desk", 2)]);
    assert_eq!(listed(&c), [(1_281, 2)]);
    assert_eq!(saved(&d).version, 6);
}

/// What is remembered is bounded, and what is there or routed to never makes room for another.
#[test]
fn no_more_outputs_are_kept_than_can_be_told() {
    let d = Dir::new("outputs-most");
    let mut c = open(&d);
    c.offer_outputs(0, true);
    let many = |from: usize| -> Vec<outputs::SeenOutput> {
        let one = |n| seen(&format!("id {n}"), &format!("Device {n}"), 2);
        (from..from + 29).map(one).collect()
    };
    c.outputs_seen(0, 1_000, &many(0));
    assert_eq!(c.patch().known_outputs.len(), 29);
    c.add(0, 1_000, sub(1, "a", &[(513, 1)], None)).unwrap();
    // All others: each gets the place of one that is gone, but for the one routed to.
    c.outputs_seen(1_000, 1_000, &many(100));
    let known = &c.patch().known_outputs;
    assert_eq!((known.len(), known[0].id.as_str()), (29, "id 0"));
    assert!(known[1..].iter().all(|k| k.id.len() == 6), "{known:?}");
    let all = c.history().since(0);
    let lines = all.iter().filter(|e| e.line.contains("is not offered"));
    let lines = lines.count();
    assert_eq!(lines, 1, "said once");
    let blocks: BTreeSet<u8> = known.iter().map(|k| k.block).collect();
    assert_eq!(blocks, (2..=30).collect());

    // By channels too: 1,024 ports at most.
    let d = Dir::new("outputs-most-channels");
    let mut c = open(&d);
    c.offer_outputs(0, true);
    let wide: Vec<_> = (0..9)
        .map(|n| seen(&format!("w{n}"), "Wide", 300))
        .collect();
    c.outputs_seen(0, 1_000, &wide);
    assert_eq!(
        listed(&c),
        [(513, 256), (769, 256), (1_025, 256), (1_281, 256)]
    );
    assert_eq!(crate::patch::MAX_KNOWN_CHANNELS, 4 * 256);
    // Names that could not be kept don't get into the file.
    let odd = [seen("odd", &format!("a\u{7}b{}", "é".repeat(200)), 2)];
    let d = Dir::new("outputs-odd-name");
    let mut c = open(&d);
    c.offer_outputs(0, true);
    c.outputs_seen(0, 1_000, &odd);
    assert_eq!(saved(&d).known_outputs, c.patch().known_outputs);
}

/// Pulled out, an output that is routed to stays listed for as long as that lasts, and one alert
/// says it; a stream that is off asks nothing of it. The Speakers are named with what they are.
#[test]
fn an_output_that_is_gone_is_told_and_its_routes_stay() {
    let d = Dir::new("outputs-gone");
    let mut c = open(&d);
    c.offer_outputs(0, true);
    c.offer_speakers(0, 1_000, false);
    c.speakers_are(0, 1_000, "Laptop", true);
    c.outputs_seen(0, 1_000, &[seen("usb", "USB", 2), seen("lap", "Laptop", 2)]);
    c.add(0, 1_000, sub(1, "a", &[(1, 1), (257, 1), (514, 2)], None))
        .unwrap();
    assert_eq!(c.blocks_in_use(), [1, 2].into());
    c.output_is(0, 1_000, 2, outputs::OutputState::Plays);
    assert_eq!(standing(&c, AlertKind::OutputAway), None);

    c.outputs_seen(1_000, 1_000, &[seen("lap", "Laptop", 2)]);
    c.speakers_are(1_000, 1_000, "Booth", false);
    c.tick(500_000, 1_000);
    let away = "silent: Speakers: Booth is not here; USB is not here";
    assert_eq!(standing(&c, AlertKind::OutputAway).as_deref(), Some(away));
    assert_eq!(listed(&c), [(257, 2), (513, 2), (769, 2)]);
    let there: Vec<bool> = c.output_groups().iter().map(|g| g.there).collect();
    assert_eq!(there, [false, false, true]);

    c.speakers_are(500_000, 1_000, "Booth", true);
    c.output_is(
        500_000,
        1_000,
        1,
        outputs::OutputState::Failed("busy".into()),
    );
    let away = "silent: USB is not here";
    assert_eq!(standing(&c, AlertKind::OutputAway).as_deref(), Some(away));
    let failed = "silent, could not be opened: Speakers: Booth: busy";
    assert_eq!(
        standing(&c, AlertKind::OutputFailed).as_deref(),
        Some(failed)
    );

    c.set_enabled(500_000, 1_000, 1, false).unwrap();
    c.tick(500_000, 1_000);
    assert_eq!(standing(&c, AlertKind::OutputAway), None);
    assert_eq!(standing(&c, AlertKind::OutputFailed), None);
    assert_eq!(listed(&c).len(), 3, "its route stays, so its column does");
}

/// A controller that isn't told of the speakers cannot name them in the map it sends: what is
/// routed to them is kept, and plays when they are back.
#[test]
fn a_map_from_a_controller_that_does_not_see_the_speakers_keeps_them() {
    let d = Dir::new("outputs-kept");
    let mut c = open(&d);
    c.offer_outputs(0, true);
    c.offer_speakers(0, 1_000, false);
    c.speakers_are(0, 1_000, "Laptop", true);
    c.add(0, 1_000, sub(1, "a", &[(1, 1), (257, 1), (258, 2)], None))
        .unwrap();
    let numbers = |c: &Core| -> Vec<u16> {
        let mut all: Vec<u16> = c
            .patch()
            .get(1)
            .unwrap()
            .map
            .iter()
            .map(|m| m.output)
            .collect();
        all.sort();
        all
    };
    let entry = |output, channel| MapEntry { output, channel };
    // The speakers are out: still listed, being routed to, so the map sent has them.
    c.speakers_are(1_000, 1_000, "Laptop", false);
    c.tick(900_000, 1_000);
    assert_eq!(listed(&c), [(257, 2)]);
    c.set_map(
        900_000,
        1_000,
        1,
        vec![entry(2, 1), entry(257, 1), entry(258, 2)],
    )
    .unwrap();
    assert_eq!(numbers(&c), [2, 257, 258]);
    // The engine is started with --no-speakers: not listed, and the map sent lacks them.
    c.offer_outputs(0, false);
    c.tick(900_000, 1_000);
    assert!(listed(&c).is_empty());
    c.set_map(900_000, 1_000, 1, vec![entry(3, 1)]).unwrap();
    assert_eq!(numbers(&c), [3, 257, 258]);
    c.offer_outputs(0, true);
    c.speakers_are(900_000, 1_000, "Laptop", true);
    // Told of them, a person takes them off.
    c.set_map(900_000, 1_000, 1, vec![entry(3, 1)]).unwrap();
    assert_eq!(numbers(&c), [3]);
}

/// Levels are told by the place in the list of ports, so a further output's come after the
/// card's, whatever its number.
#[test]
fn the_levels_are_in_the_order_of_the_ports() {
    let d = Dir::new("outputs-levels");
    let mut c = open(&d);
    c.offer_outputs(0, true);
    c.offer_speakers(0, 1_000, false);
    c.speakers_are(0, 1_000, "Laptop", true);
    c.outputs_seen(0, 1_000, &[seen("usb", "USB", 3)]);
    c.add(0, 1_000, sub(1, "a", &[(2, 1), (258, 2), (515, 3)], None))
        .unwrap();
    let plan = c.level_plan();
    assert_eq!(
        (plan.outputs, plan.more.clone()),
        (4, vec![(257, 2), (513, 3)])
    );
    let from = |n: u16| Some((1, n));
    let receives = [
        None,
        from(0),
        None,
        None, // the card's four
        None,
        from(1), // the speakers
        None,
        None,
        from(2), // the USB device's three
    ];
    assert_eq!(plan.receives, receives);
    let frame = plan.unmeasured();
    assert_eq!((frame.outputs.len(), frame.receives.len()), (9, 9));
}

/// At a start the system's outputs are found one by one: what is routed to one is an alert only
/// once that has lasted, and one that comes meanwhile was never missing.
#[test]
fn an_output_not_found_yet_at_a_start_is_no_alert() {
    let d = Dir::new("outputs-start");
    let mut c = open(&d);
    c.offer_outputs(0, true);
    c.outputs_seen(0, 1_000, &[seen("usb", "USB", 2), seen("tv", "TV", 2)]);
    let map = [(513, 1), (769, 1)];
    c.add(0, 1_000, sub(1, "a", &map, None)).unwrap();
    drop(c);
    let mut c = open(&d);
    c.offer_outputs(0, true);
    c.outputs_seen(0, 1_000, &[]);
    c.tick(900, 1_000);
    assert_eq!(standing(&c, AlertKind::OutputAway), None);
    c.outputs_seen(900, 1_000, &[seen("usb", "USB", 2)]);
    c.tick(1_000, 1_000);
    let away = "silent: TV is not here";
    assert_eq!(standing(&c, AlertKind::OutputAway).as_deref(), Some(away));
}

/// What the patch file holds now is read again, whole, and is what runs.
fn loads_again(c: &Core, d: &Dir, what: &str) {
    let text = fs::read_to_string(d.file()).unwrap();
    match Patch::parse_file(&text) {
        Err(e) => panic!("{what}: {e:?}"),
        Ok((p, _)) => {
            assert_eq!(p.known_outputs, c.patch().known_outputs, "{what}");
            assert_eq!(p.subscriptions, c.patch().subscriptions, "{what}");
        }
    }
    assert_eq!(standing(c, AlertKind::PatchNotSaved), None, "{what}");
}

/// Whatever the system calls its outputs and however many channels they get, the file is read
/// again: 1,024 channels in all, IDs of any length and any characters, a card of 300 outputs.
#[test]
fn what_the_system_lists_is_never_kept_so_that_the_file_does_not_load() {
    let d = Dir::new("load-grow");
    let mut c = open(&d);
    c.offer_outputs(0, true);
    c.offer_speakers(0, 1_000, false);
    let all = |n: u16| -> Vec<_> {
        let one = |i| seen(&format!("id{i}"), &format!("Dev {i}"), n);
        (0..5).map(one).collect()
    };
    c.outputs_seen(0, 1_000, &all(2));
    c.outputs_seen(10, 1_000, &all(256));
    loads_again(&c, &d, "grown");
    let sizes: Vec<usize> = listed(&c).iter().map(|(_, n)| *n).collect();
    assert_eq!(sizes.iter().sum::<usize>(), 1_024, "{sizes:?}");

    for id in ["x".repeat(300), "a\tb".to_string(), "é".repeat(200)] {
        let d = Dir::new("load-id");
        let mut c = open(&d);
        c.add(0, 1_000, sub(1, "a", &[(1, 1)], None)).unwrap();
        c.offer_outputs(0, true);
        c.offer_speakers(0, 1_000, false);
        c.outputs_seen(
            0,
            1_000,
            &[seen(&id, "Dev", 2), seen(&format!("{id}2"), "Dev B", 2)],
        );
        loads_again(&c, &d, "an odd ID");
        assert_eq!(
            listed(&c),
            [(257, 2), (513, 2), (769, 2)],
            "two such are two"
        );
        c.add(0, 1_000, sub(2, "b", &[(513, 1)], None)).unwrap();
        drop(c);
        let mut c = open(&d);
        assert_eq!(c.patch().subscriptions.len(), 2);
        c.offer_outputs(0, true);
        c.outputs_seen(0, 1_000, &[seen(&id, "Dev", 2)]);
        assert!(c.output_groups()[1].there, "found again by it");
    }

    let names = || (1..=300).map(|n| format!("Out {n}")).collect::<Vec<_>>();
    let d = Dir::new("load-300");
    let store = Store::at(d.file());
    let mut c = Core::open(store, None, "x", None, names(), true, 0, 1_000);
    c.add(0, 1_000, sub(1, "a", &[(2, 1), (280, 2)], None))
        .unwrap();
    c.offer_speakers(0, 1_000, false);
    loads_again(&c, &d, "a wide card");
    let map = &c.patch().subscriptions[0].map;
    assert_eq!(map.len(), 1, "280 is no output of the Speakers");
    // The device is opened only later.
    let d = Dir::new("load-300-later");
    let mut c = Core::open(Store::at(d.file()), None, "x", None, vec![], true, 0, 1_000);
    c.offer_speakers(0, 1_000, false);
    c.set_outputs(1_000, names()).unwrap();
    loads_again(&c, &d, "a wide card later");
}

/// What would be refused at the next start is not written: the last good file stays, the engine
/// runs on, and says it.
#[test]
fn a_patch_that_would_not_load_is_not_written() {
    let d = Dir::new("not-written");
    let mut c = open(&d);
    c.add(0, 1_000, sub(1, "a", &[(1, 1)], None)).unwrap();
    let good = fs::read(d.file()).unwrap();
    c.patch.subscriptions[0].name = "x".repeat(300);
    c.save_remembered(0, 1_000);
    assert_eq!(fs::read(d.file()).unwrap(), good);
    let told = standing(&c, AlertKind::PatchNotSaved).unwrap();
    assert!(told.contains("the last good file is kept"), "{told}");
    c.patch.subscriptions[0].name = "a".into();
    c.set_enabled(0, 1_000, 1, false).unwrap();
    assert_eq!(standing(&c, AlertKind::PatchNotSaved), None);
    loads_again(&c, &d, "after");
}

/// Whatever comes and goes and whatever people change, in any order: the file is read again
/// after every step, with every route there is, and the engine starts on it.
#[test]
fn every_patch_the_program_can_reach_loads_again() {
    let seeds = std::env::var("ANYWAY_ROUTE_REACH_SEEDS");
    let seeds = seeds.map_or(8, |s| s.parse().unwrap());
    for seed in 1u64..=seeds {
        let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut roll = move |n: usize| {
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as usize % n
        };
        let d = Dir::new(&format!("reach-{seed}"));
        let wide = [0, 1, 2, 64, 256, 257, 300][roll(7)];
        let names = |n: usize| -> Vec<String> { (1..=n).map(|n| format!("Out {n}")).collect() };
        let new = |wide| {
            Core::open(
                Store::at(d.file()),
                None,
                "x",
                None,
                names(wide),
                true,
                0,
                0,
            )
        };
        let mut c = new(wide);
        let mut now = 0;
        let text = |roll: &mut dyn FnMut(usize) -> usize| {
            let part = ["a", "é", "\u{7}", "\n", "\u{1F3B5}", " ", "#", "\"", "\\"][roll(9)];
            part.repeat([0, 1, 3, 63, 64, 254, 255, 256, 300, 1_100][roll(10)])
        };
        for step in 0..40 {
            now += [0, 50, 6_000, 70_000][roll(4)];
            let some = |roll: &mut dyn FnMut(usize) -> usize| match roll(3) {
                0 => 1 + roll(300) as u16,
                1 => 257 + roll(3) as u16,
                _ => 513 + 256 * roll(29) as u16 + roll(4) as u16,
            };
            let what = roll(13);
            match what {
                0 => c.offer_outputs(now, roll(4) > 0),
                1 => c.offer_speakers(now, 0, roll(2) == 0),
                2..=5 => {
                    let one = |roll: &mut dyn FnMut(usize) -> usize| outputs::SeenOutput {
                        id: match roll(3) {
                            0 => text(roll),
                            _ => format!("id{}", roll(40)),
                        },
                        name: match roll(3) {
                            0 => text(roll),
                            _ => format!("Dev {}", roll(6)),
                        },
                        channels: [0, 1, 2, 8, 64, 256, 300, 65_535][roll(8)],
                        twice: roll(9) == 0,
                    };
                    let all: Vec<_> = (0..roll(35)).map(|_| one(&mut roll)).collect();
                    c.outputs_seen(now, 0, &all);
                }
                6 | 7 => {
                    let id = c.patch().next_id();
                    let map = [(some(&mut roll), 1), (some(&mut roll), 2)];
                    let _ = c.add(now, 0, sub(id, &format!("s{id}"), &map, None));
                }
                8 => {
                    let (output, name) = (some(&mut roll), text(&mut roll));
                    let _ = c.set_port_name(0, true, output, name);
                }
                9 => {
                    let kind = [None, Some(CardKind::Virtual), Some(CardKind::Null)][roll(3)];
                    let _ = c.set_card(now, 0, kind);
                }
                10 => {
                    let _ = c.add_port(now, 0, true, text(&mut roll));
                    let _ = c.set_outputs(0, names([2, 300][roll(2)]));
                }
                11 => {
                    let _ = c.set_location(0, text(&mut roll));
                    let _ = c.set_name(0, text(&mut roll));
                }
                _ => c = new(2),
            }
            c.tick(now, 0);
            let text = fs::read_to_string(d.file()).unwrap();
            let read = Patch::parse_file(&text);
            let at = format!("seed {seed}, step {step}, {what}");
            let (read, _) = read.unwrap_or_else(|e| panic!("{at}: {e:?}"));
            assert_eq!(read.subscriptions, c.patch().subscriptions, "{at}");
            let routed = |p: &Patch| -> Vec<KnownOutput> {
                let maps = c.patch().subscriptions.iter().flat_map(|s| &s.map);
                let maps: Vec<u8> = maps.map(|m| outputs::block_of(m.output)).collect();
                let known = p.known_outputs.iter().filter(|k| maps.contains(&k.block));
                known.cloned().collect()
            };
            assert_eq!(routed(&read), routed(c.patch()), "{at}");
            assert_eq!(standing(&c, AlertKind::PatchNotSaved), None, "{at}");
        }
    }
}

/// Gone back to an older version, changed there, and on to the newer one again: the history
/// names a copy of the file as it was then, and the first copy is left alone.
#[test]
fn each_way_back_to_an_older_version_is_a_true_copy() {
    let d = Dir::new("way-back");
    let mut c = open(&d);
    c.add(0, 1_000, sub(1, "a", &[(1, 1)], None)).unwrap();
    let first = fs::read(d.file()).unwrap();
    c.offer_speakers(0, 1_000, false);
    drop(c);
    fs::copy(d.0.join("patch.toml.v3"), d.file()).unwrap();
    let mut c = open(&d);
    c.add(0, 1_000, sub(2, "b", &[(2, 1)], None)).unwrap();
    drop(c);
    let edited = fs::read(d.file()).unwrap();
    let mut c = open(&d);
    c.offer_speakers(0, 1_000, false);
    let all = c.history().since(0);
    let line = &all
        .iter()
        .find(|e| e.line.contains("version 6"))
        .unwrap()
        .line;
    let copy = "copy patch.toml.v3.2 over patch.toml";
    assert!(line.contains(copy), "{line}");
    assert_eq!(fs::read(d.0.join("patch.toml.v3.2")).unwrap(), edited);
    assert_eq!(fs::read(d.0.join("patch.toml.v3")).unwrap(), first);
}

/// Another device of the same name in the place of one that is gone is its spare: it plays, and
/// that is said. One that is known with numbers of its own is not, nor is one of two; and two
/// plugged in together, one a moment before the other, stay what they are.
#[test]
fn a_spare_plays_and_is_told_and_nothing_moves_back_by_itself() {
    let d = Dir::new("spare");
    let mut c = open(&d);
    c.offer_outputs(0, true);
    let s = |id: &str| seen(id, "Scarlett", 2);
    assert!(!c.outputs_seen(0, 1_000, &[s("a")]));
    c.add(0, 1_000, sub(1, "a", &[(513, 1)], None)).unwrap();
    c.outputs_seen(10_000, 1_000, &[]);
    // A moment later: it may be the other's turn yet.
    assert!(c.outputs_seen(11_000, 1_000, &[s("b")]), "asked again");
    assert_eq!(listed(&c), [(513, 2)]);
    assert!(!c.outputs_seen(15_000, 1_000, &[s("b")]));
    let ids = |c: &Core| -> Vec<(u8, String, Option<String>)> {
        let all = c.patch().known_outputs.iter();
        all.map(|k| (k.block, k.id.clone(), k.was.clone()))
            .collect()
    };
    let is = |b: u8, id: &str, was: Option<&str>| (b, id.to_string(), was.map(str::to_string));
    assert_eq!(ids(&c), [is(2, "b", Some("a"))]);
    let told = |c: &Core| standing(c, AlertKind::SparePlays);
    assert_eq!(told(&c).as_deref(), Some("a spare plays: Scarlett"));
    assert_eq!(c.output_groups()[0].name, "Scarlett (spare)");
    // The first is back: it has columns of its own, and nothing moves. After a restart too.
    c.outputs_seen(20_000, 1_000, &[s("a"), s("b")]);
    for _ in 0..2 {
        assert_eq!(ids(&c), [is(2, "b", Some("a")), is(3, "a", None)]);
        let back = "a spare plays: Scarlett, and the first one is back";
        assert_eq!(told(&c).as_deref(), Some(back));
        drop(c);
        c = open(&d);
        c.offer_outputs(0, true);
        c.outputs_seen(0, 1_000, &[s("a"), s("b")]);
    }
    // The spare is pulled out: silent, though the first is there with numbers of its own.
    c.outputs_seen(10_000, 1_000, &[s("a")]);
    c.outputs_seen(30_000, 1_000, &[s("a")]);
    assert_eq!(ids(&c)[0], is(2, "b", Some("a")));
    assert!(!c.output_groups()[0].there);
    assert_eq!(told(&c), None);
    // Given back: the routes are on the first one's own columns.
    c.outputs_seen(40_000, 1_000, &[s("a"), s("b")]);
    let map = vec![MapEntry {
        output: 769,
        channel: 1,
    }];
    c.set_map(40_000, 1_000, 1, map).unwrap();
    c.tick(40_000, 1_000);
    assert_eq!(told(&c), None);
    c.outputs_seen(40_050, 1_000, &[s("a"), s("b")]);
    assert_eq!(ids(&c), [is(2, "b", None), is(3, "a", None)]);

    // Two of that name: neither, and it is said.
    let d = Dir::new("spare-two");
    let mut c = open(&d);
    c.offer_outputs(0, true);
    c.outputs_seen(0, 1_000, &[s("a")]);
    c.add(0, 1_000, sub(1, "a", &[(513, 1)], None)).unwrap();
    c.outputs_seen(10_000, 1_000, &[]);
    c.outputs_seen(20_000, 1_000, &[s("b"), s("c")]);
    assert_eq!(ids(&c)[0], is(2, "a", None));
    let away = "silent: Scarlett is not here, and 2 others have its name";
    assert_eq!(standing(&c, AlertKind::OutputAway).as_deref(), Some(away));
    // The first one is back while its spare is out: it is the one it was, and no spare.
    let d = Dir::new("spare-back");
    let mut c = open(&d);
    c.offer_outputs(0, true);
    c.outputs_seen(0, 1_000, &[s("a")]);
    c.add(0, 1_000, sub(1, "a", &[(513, 1)], None)).unwrap();
    c.outputs_seen(10_000, 1_000, &[]);
    c.outputs_seen(20_000, 1_000, &[s("b")]);
    c.outputs_seen(21_000, 1_000, &[s("a")]);
    assert_eq!(ids(&c), [is(2, "a", None)]);
    assert_eq!(told(&c), None);
    // At a start the outputs are found one by one.
    drop(c);
    let mut c = open(&d);
    c.offer_outputs(300, true);
    assert!(c.outputs_seen(300, 1_000, &[s("b")]));
    c.outputs_seen(1_500, 1_000, &[s("b"), s("a")]);
    assert_eq!(ids(&c), [is(2, "a", None), is(3, "b", None)]);
}

/// Back with fewer channels: the others are silent and said, as a group of their own that is not
/// here; with nothing routed to them they are listed a minute more.
#[test]
fn a_device_back_with_fewer_channels_says_what_is_silent() {
    let d = Dir::new("fewer");
    let mut c = open(&d);
    c.offer_outputs(0, true);
    c.outputs_seen(0, 1_000, &[seen("usb", "USB", 8)]);
    c.add(0, 1_000, sub(1, "a", &[(513, 1), (519, 2)], None))
        .unwrap();
    c.outputs_seen(1_000, 1_000, &[seen("usb", "USB", 2)]);
    let groups = |c: &Core| -> Vec<(u16, u16, bool)> {
        let all = c.output_groups().into_iter();
        all.map(|g| (g.first, g.channels, g.there)).collect()
    };
    assert_eq!(groups(&c), [(513, 2, true), (515, 6, false)]);
    let told = |c: &Core| standing(c, AlertKind::OutputAway);
    let only = "silent: USB has only 2 outputs now";
    assert_eq!(told(&c).as_deref(), Some(only));
    c.tick(500_000, 1_000);
    assert_eq!(listed(&c), [(513, 8)], "a route stands there");
    c.set_map(
        500_000,
        1_000,
        1,
        vec![MapEntry {
            output: 513,
            channel: 1,
        }],
    )
    .unwrap();
    c.tick(500_000, 1_000);
    assert_eq!((told(&c), listed(&c)), (None, vec![(513, 2)]));
    c.outputs_seen(500_000, 1_000, &[seen("usb", "USB", 8)]);
    assert_eq!(groups(&c), [(513, 8, true)]);
    // The Speakers, by what the device that is opened has.
    c.offer_speakers(500_000, 1_000, false);
    c.speakers_are(500_000, 1_000, "Mono", true);
    c.output_has(500_000, 1_000, 1, 1);
    c.add(500_000, 1_000, sub(2, "b", &[(258, 1)], None))
        .unwrap();
    c.tick(500_000, 1_000);
    let only = "silent: Speakers: Mono has only 1 output now";
    assert_eq!(told(&c).as_deref(), Some(only));
    c.computer_uses(Some(("usb", "USB")));
    assert!(!c.move_speakers("usb".into()), "they are not silent");
}

/// `--no-speakers` once, and the routes on App are never made on the Speakers too: that would be
/// loud all of a sudden.
#[test]
fn after_a_start_without_speakers_nothing_is_routed_to_them() {
    let d = Dir::new("no-speakers");
    let mut c = open(&d);
    c.set_card(0, 1_000, Some(CardKind::Virtual)).unwrap();
    c.add(0, 1_000, sub(1, "a", &[(1, 1)], None)).unwrap();
    c.app_not_heard(1_000);
    assert_eq!(saved(&d).version, 4, "the patch file is not touched for it");
    drop(c);
    let mut c = open(&d);
    c.offer_speakers(0, 1_000, true);
    assert_eq!(c.patch().subscriptions[0].map.len(), 1);
    // The file is damaged: nothing is known, and nothing made louder for a guess.
    let d = Dir::new("no-speakers-damaged");
    let mut c = open(&d);
    c.set_card(0, 1_000, Some(CardKind::Virtual)).unwrap();
    c.add(0, 1_000, sub(1, "a", &[(1, 1)], None)).unwrap();
    drop(c);
    fs::write(d.0.join("speakers.toml"), "on = 7").unwrap();
    let mut c = open(&d);
    c.offer_speakers(0, 1_000, true);
    assert_eq!(c.patch().subscriptions[0].map.len(), 1);
}

/// A disk that takes its time over the patch file is told in the log, and nowhere else.
#[test]
fn a_slow_save_is_in_the_log() {
    #[derive(Default)]
    struct Kept(Mutex<Vec<String>>);
    impl Sink for Kept {
        fn line(&self, _: u32, line: Line) {
            self.0.lock().unwrap().push(line.into());
        }
    }
    let d = Dir::new("slow-save");
    let log = Arc::new(Kept::default());
    let store = Store::at(d.file());
    let sink: Arc<dyn Sink> = log.clone();
    let mut c = Core::open(
        store,
        Some(sink),
        "x",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    );
    let shown = c.history().last_seq();
    for (ms, times) in [(240, 0), (1_300, 1), (0, 1)] {
        c.store.took.set(std::time::Duration::from_millis(ms));
        c.note_saved(1_000);
        let told = "writing the patch file took 1300 ms";
        let log = log.0.lock().unwrap();
        assert_eq!(log.iter().filter(|l| *l == told).count(), times);
    }
    assert_eq!(c.history().last_seq(), shown);
}

/// A stream chosen that does not come: after 2 s it is said, once, which one is heard in its place, and
/// taken back as it comes. Another choice begins the 2 s anew.
#[test]
fn a_stream_still_heard_in_the_place_of_the_one_chosen_is_said_after_two_seconds() {
    let d = Dir::new("still-heard");
    let mut c = open(&d);
    c.add(0, 0, sub(1, "Desk Mix", &[(1, 1)], None)).unwrap();
    c.add(0, 0, sub(2, "Stage Left", &[(2, 1), (3, 2)], None))
        .unwrap();
    let told = |c: &Core| -> Vec<(u32, String)> {
        let alerts = c.health().alerts().iter();
        let of = alerts.filter(|a| a.kind == AlertKind::StillHeard);
        of.map(|a| (a.endpoint, a.text.clone())).collect()
    };
    let from = std::net::Ipv4Addr::new(192, 0, 2, 7);
    let on = |stream: &str, outputs: &[u16]| HeardOn {
        stream: stream.into(),
        from,
        outputs: outputs.to_vec(),
    };
    let desk = [on("Desk Mix", &[2, 3])];
    c.still_heard(1_000, 1_000, &desk);
    c.still_heard(2_999, 2_999, &desk);
    assert_eq!(told(&c), []);
    c.still_heard(3_000, 3_000, &desk);
    let said = "Out 2, Out 3 still on Desk Mix: Stage Left has not come";
    assert_eq!(told(&c), [(2, said.to_string())]);
    // One of them has come.
    let one = [on("Desk Mix", &[3])];
    c.still_heard(3_050, 3_050, &one);
    let said = "Out 3 still on Desk Mix: Stage Left has not come";
    assert_eq!(told(&c), [(2, said.to_string())]);
    // Another is chosen for it: nobody has waited for that yet.
    c.set_map(
        3_100,
        3_100,
        1,
        vec![MapEntry {
            output: 1,
            channel: 1,
        }],
    )
    .unwrap();
    c.add(3_100, 3_100, sub(3, "Stage Right", &[(3, 1)], None))
        .unwrap();
    c.still_heard(3_100, 3_100, &one);
    assert_eq!(told(&c), []);
    c.still_heard(5_100, 5_100, &one);
    assert_eq!(told(&c).len(), 1);
    // Another device's of the same name is another stream, told by its address. One that is off awaits
    // nothing.
    let namesake = [on("Stage Right", &[3])];
    c.still_heard(5_200, 5_200, &namesake);
    assert_eq!(told(&c), []);
    c.still_heard(7_200, 7_200, &namesake);
    let said = "Out 3 still on Stage Right (192.0.2.7): Stage Right has not come";
    assert_eq!(told(&c), [(3, said.to_string())]);
    c.set_enabled(7_300, 7_300, 3, false).unwrap();
    c.still_heard(7_300, 7_300, &one);
    c.still_heard(9_900, 9_900, &one);
    assert_eq!(told(&c), []);
}

#[test]
fn a_subscription_given_another_stream_is_told_once() {
    let d = Dir::new("chosen");
    let mut c = open(&d);
    c.add(0, 0, sub(1, "Desk Mix", &[(1, 1)], None)).unwrap();
    assert!(c.take_chosen().is_empty());
    c.set_source(10, 10, 1, "Stage Left".into(), None).unwrap();
    assert_eq!(c.take_chosen(), BTreeSet::from([1]));
    assert!(c.take_chosen().is_empty());
    c.set_source(20, 20, 1, "Stage Left".into(), None).unwrap();
    assert!(c.take_chosen().is_empty(), "the same stream");
    let mut other = sub(1, "Desk Mix", &[(1, 1)], Some(&stream("Desk Mix")));
    other.last_ptp = false;
    c.replace_subscription(30, 30, other.clone()).unwrap();
    assert_eq!(c.take_chosen(), BTreeSet::from([1]));
    other.map = vec![MapEntry {
        output: 2,
        channel: 1,
    }];
    c.replace_subscription(40, 40, other).unwrap();
    assert!(c.take_chosen().is_empty(), "another output");
}
