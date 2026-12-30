// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Dante output blocks made and changed in the core (Task 5): by name, size and home, with no
//! receiver chosen; renamed, labelled, given a home.

use super::*;

/// The block's send, as it was opened last.
fn spec(r: &Rig) -> SendSpec {
    r.open[&r.line()].0.clone()
}

fn history(c: &Core) -> Vec<String> {
    let all = c.history().since(0);
    all.iter().map(|e| e.line.clone()).collect()
}

#[test]
fn a_block_is_made_silent_and_sent_with_no_receiver_chosen() {
    let mut r = Rig::new("blocks-made", &[Unit::new("Stage : 1", 1)]);
    let uid = r.c.add_block(r.now, r.now, "Stage amps", 4, OWN).unwrap();
    r.run(3_000);
    let now = r.c.lines().unwrap();
    let block = &now.lines[0];
    assert_eq!((block.name, block.labels.len()), ("Stage amps", 4));
    assert!(block.labels.iter().all(String::is_empty));
    assert_eq!((block.delay_ms, block.home), (5, OWN));
    assert_eq!(block.send.unwrap().fine, SendFine::Sending);
    assert_eq!(r.states(uid), [SourceState::None; 4]);
    // Sent, silent, under its own name; nobody's receiver.
    let spec = spec(&r);
    assert_eq!(spec.name, "Stage amps");
    assert!(matches!(spec.feed, Feed::Line { channels: 4, .. }));
    assert_eq!(r.audio(r.line()), []);
    let kept = r.kept().unwrap();
    assert!(kept.lines[0].receiver.is_none());
    assert_eq!(kept.lines[0].home, OWN);
    let said = history(&r.c);
    assert!(
        said.iter()
            .any(|l| l
                .contains("Stage amps added, 4 channels: silent until something is routed to it")),
        "{said:?}"
    );
    // No alert for what nobody asked of it.
    assert_eq!(r.alert(AlertKind::LineSilent), None);
}

#[test]
fn its_address_session_and_ssrc_survive_a_rename_and_a_restart() {
    let mut r = Rig::new("blocks-kept", &[]);
    let uid = r.c.add_block(r.now, r.now, "Stage amps", 2, OWN).unwrap();
    r.run(3_000);
    let was = r.kept().unwrap().lines[0].clone();
    let sent = spec(&r);
    r.c.rename_block(r.now, r.now, uid, "Foyer").unwrap();
    r.run(3_000);
    r.restart();
    r.run(LOOK_FIRST_MS);
    let now = r.kept().unwrap().lines[0].clone();
    assert_eq!(now.name, "Foyer");
    let same = |l: &crate::dante::document::Line| {
        (
            l.uid,
            l.number,
            l.group,
            l.port,
            l.session_id,
            l.origin,
            l.ssrc(),
        )
    };
    assert_eq!(same(&now), same(&was));
    let again = spec(&r);
    assert_eq!(again.name, "Foyer");
    assert_eq!(
        (again.group, again.port, again.session_id),
        (sent.group, sent.port, sent.session_id)
    );
    let ssrc = |s: &SendSpec| match &s.feed {
        Feed::Line { ssrc, .. } => *ssrc,
        _ => panic!("no block"),
    };
    assert_eq!(ssrc(&again), ssrc(&sent));
}

/// The words of the page, exactly: the refusal and the history line say the same.
#[test]
fn the_seventeenth_is_refused_in_words() {
    let d = Dir::new("blocks-17");
    let mut c = start_named(&d, 0, false, OWN, "Pi 2");
    let now = LOOK_FIRST_MS;
    for n in 1..=16 {
        c.add_block(now, now, &format!("Block {n}"), 1, OWN)
            .unwrap();
    }
    let over = c.add_block(now, now, "Block 17", 1, OWN).unwrap_err();
    let words =
        "16 of 16 Dante output blocks on Pi 2. Add a conductor, or put the block on another engine";
    assert_eq!(over.to_string(), words);
    let said = history(&c);
    let line = said.last().unwrap();
    assert_eq!(line, &format!("no Dante output block was added: {words}"));
    assert_eq!(c.lines().unwrap().lines.len(), 16);
    // The small profile has room for 4, and says so of itself.
    let d = Dir::new("blocks-small");
    let mut c = start_named(&d, 0, false, OWN, "Pi 2");
    c.patch.profile = crate::profile::Profile::Small;
    for n in 1..=4 {
        c.add_block(now, now, &format!("Block {n}"), 8, OWN)
            .unwrap();
    }
    let over = c.add_block(now, now, "Block 5", 1, OWN).unwrap_err();
    assert_eq!(
        over.to_string(),
        "4 of 4 Dante output blocks on Pi 2. Add a conductor, or put the block on another engine"
    );
}

/// A label goes into the block's description, and nothing else of the block changes: its
/// session's ID and group stay, and its sound goes on.
#[test]
fn a_label_changes_the_description_and_nothing_else() {
    let mut r = Rig::new("blocks-label", &[Unit::new("Stage : 1", 1)]);
    let uid = r.c.add_block(r.now, r.now, "Stage amps", 2, OWN).unwrap();
    r.route(uid, 1, Some(("Stage : 1", 1)));
    r.run(3_000);
    let was = spec(&r);
    let doc = r.kept().unwrap();
    r.c.set_block_label(r.now, r.now, uid, 1, "Amp L").unwrap();
    r.take();
    r.run(3_000);
    let now = spec(&r);
    let names = |s: &SendSpec| match &s.feed {
        Feed::Line { channel_names, .. } => channel_names.clone(),
        _ => panic!("no block"),
    };
    assert_eq!(names(&was), ["1", "2"]);
    assert_eq!(names(&now), ["Amp L", "2"]);
    assert_eq!(
        (now.session_id, now.group, now.port, &now.name),
        (was.session_id, was.group, was.port, &was.name)
    );
    let kept = r.kept().unwrap();
    assert_eq!(kept.lines[0].labels, ["Amp L", ""]);
    let mut back = kept.lines[0].clone();
    back.labels = doc.lines[0].labels.clone();
    assert_eq!(back.routes, doc.lines[0].routes, "its routes stay");
    assert_eq!(
        kept.lines[0].change_count(),
        doc.lines[0].change_count() + 1
    );
    assert_eq!(r.audio(r.line()), [Some((0, 1)), None], "it sounds again");
    // The same label again changes nothing, and writes nothing.
    let opened = r.opened;
    r.c.set_block_label(r.now, r.now, uid, 1, "Amp L").unwrap();
    r.run(1_000);
    assert_eq!(r.kept(), Some(kept));
    assert_eq!(r.opened, opened);
    // What a label cannot be is refused at entry, never at the send.
    let refused = r.c.set_block_label(r.now, r.now, uid, 2, "Amp R, main");
    assert_eq!(refused, Err(Refused::Line(LineError::BadLabel)));
    let refused = r.c.set_block_label(r.now, r.now, uid, 3, "Amp");
    assert_eq!(refused, Err(Refused::Line(LineError::UnknownChannel(3))));
}

/// Task 4's open question, now answered: a rename or a label changes the block's description and
/// nothing else, so its send is told the new one (`SendAction::Describe`) and is neither closed
/// nor opened again: no gap, and the relay goes on with the routes it has. (That the session
/// version rises and the RTP stream runs on is Anyway Stream's `SendSession::describe`, tested
/// there and in the runner's tests.) Anything else that changes opens it again, as before.
#[test]
fn a_rename_or_a_label_describes_the_send_anew_and_does_not_open_it_again() {
    let mut r = Rig::new("blocks-describe", &[Unit::new("Stage : 1", 1)]);
    let uid = r.c.add_block(r.now, r.now, "Stage amps", 2, OWN).unwrap();
    r.route(uid, 1, Some(("Stage : 1", 1)));
    r.run(3_000);
    let (opened, was) = (r.opened, spec(&r));
    let line = r.line();
    // What the runner is told of the block's send: Open, Close and Describe.
    let told = |r: &mut Rig| -> Vec<SendAction> {
        let all = std::mem::take(&mut r.told);
        let of_send = |a: &SendAction| {
            matches!(
                a,
                SendAction::Open { .. } | SendAction::Close { .. } | SendAction::Describe { .. }
            )
        };
        all.into_iter().filter(of_send).collect()
    };
    told(&mut r);
    r.c.rename_block(r.now, r.now, uid, "Foyer").unwrap();
    r.take();
    assert_eq!(
        told(&mut r),
        [SendAction::Describe {
            id: line,
            name: "Foyer".into(),
            channel_names: vec!["1".into(), "2".into()],
        }],
        "a rename is a new description, nothing else"
    );
    r.c.set_block_label(r.now, r.now, uid, 2, "Amp R").unwrap();
    r.take();
    assert_eq!(
        told(&mut r),
        [SendAction::Describe {
            id: line,
            name: "Foyer".into(),
            channel_names: vec!["1".into(), "Amp R".into()],
        }],
        "and so is a label"
    );
    r.run(3_000);
    assert_eq!(r.opened, opened, "never opened again");
    let now = spec(&r);
    assert_eq!(now.generation, was.generation);
    assert_eq!(
        (now.session_id, now.group, now.port, now.uid.clone()),
        (was.session_id, was.group, was.port, was.uid.clone())
    );
    assert_eq!(r.audio(r.line()), [Some((0, 1)), None]);
    assert_eq!(told(&mut r), [], "nothing more told while it plays");
    // Its name in other letters is a new description too.
    r.c.rename_block(r.now, r.now, uid, "FOYER").unwrap();
    r.take();
    assert!(matches!(&told(&mut r)[..], [SendAction::Describe { name, .. }] if name == "FOYER"));
}

#[test]
fn a_rename_is_refused_where_another_is_named_alike_and_said() {
    let mut r = Rig::new("blocks-rename", &[Unit::new("Lobby speakers", 1)]);
    let one = r.c.add_block(r.now, r.now, "Stage amps", 2, OWN).unwrap();
    let two = r.c.add_block(r.now, r.now, "Foyer", 2, OWN).unwrap();
    r.run(3_000);
    let kept = r.kept();
    let refused = r.c.rename_block(r.now, r.now, two, " stage  AMPS");
    assert_eq!(
        refused,
        Err(Refused::Line(LineError::NameTaken("Stage amps".into())))
    );
    let refused = r.c.rename_block(r.now, r.now, two, "lobby speakers");
    assert_eq!(
        refused,
        Err(Refused::Line(LineError::NameTaken("Lobby speakers".into())))
    );
    assert_eq!(r.kept(), kept, "nothing written");
    let said = history(&r.c);
    assert!(
        said.iter().any(|l| l.starts_with(
            "Foyer was not renamed: a name like Lobby speakers is taken: Dante Controller would list the two alike"
        )),
        "{said:?}"
    );
    // Its own name, in other letters, is no other's; nor the name it is announced under now.
    r.c.rename_block(r.now, r.now, one, "Stage Amps").unwrap();
    let own = r.kept().unwrap().lines[0].group;
    let mut announced = Unit::new("Stage Amps", HOST);
    announced.session = r.kept().unwrap().lines[0].session_id;
    let ours = Sighting {
        keywords: Some(BLOCK_KEYWORDS.into()),
        stream: StreamInfo {
            destination: own,
            ..announced.stream()
        },
        key: announced.key(),
        heard_from: Some(host(HOST)),
        second: None,
        addresses: Vec::new(),
    };
    r.c.found(r.now, r.now, ours);
    r.c.rename_block(r.now, r.now, one, "Main").unwrap();
    r.c.rename_block(r.now, r.now, one, "Stage amps").unwrap();
    assert_eq!(r.kept().unwrap().lines[0].name, "Stage amps");
}

/// In a release one engine sends the blocks: a home is this one, or one of a chain the file names.
#[test]
fn a_home_found_here_joins_the_chain_at_its_end() {
    let mut r = Rig::new("blocks-home", &[]);
    let found = FoundEngine {
        name: "Rack".into(),
        address: "192.0.2.11:65000".into(),
        aid: [0x6b; 16],
        caps: ENGINE_CAPS,
        addresses: vec![host(11)],
        ..FoundEngine::default()
    };
    r.c.set_engines(r.now, vec![found]);
    let uid = r.c.add_block(r.now, r.now, "Stage amps", 2, OWN).unwrap();
    let moved = r.c.set_block_home(r.now, r.now, uid, Id([0x6b; 16]));
    assert_eq!(
        moved,
        Err(Refused::Line(LineError::NobodyHere)),
        "not in the chain yet"
    );
    let unknown = r.c.add_block(r.now, r.now, "Lobby", 2, Id([0x6c; 16]));
    assert_eq!(unknown, Err(Refused::Line(LineError::NobodyHere)));
    let elsewhere =
        r.c.add_block(r.now, r.now, "Foyer", 2, Id([0x6b; 16]))
            .unwrap();
    let kept = r.kept().unwrap();
    let chain: Vec<Id> = kept.chain.computers.iter().map(|c| c.id).collect();
    assert_eq!(chain, [OWN, Id([0x6b; 16])]);
    assert_eq!(kept.line(elsewhere).unwrap().home, Id([0x6b; 16]));
    assert_eq!(
        r.c.set_block_home(r.now, r.now, uid, Id([0x6b; 16])),
        Ok(())
    );
    // This engine writes itself in with its kind and limits.
    assert_eq!(kept.chain.computers[0].max_blocks, 16);
}
