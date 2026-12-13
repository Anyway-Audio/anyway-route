use std::fs;
use std::net::{IpAddr, Ipv4Addr};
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
        from: IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10)),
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
    assert!(c.state(1).is_none());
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
