// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;

#[test]
fn sends_are_listed_only_when_announcing_and_on_one_address() {
    let all = DiscoveryArg::All;
    // --no-announce alone: nothing listed (streams are still looked for).
    let no = listing_for(true, all, Ipv4Addr::LOCALHOST, None)
        .err()
        .unwrap();
    assert_eq!(
        no,
        "sends are announced over SAP only, not listed the RAVENNA way (--no-announce)"
    );
    let sap = listing_for(false, DiscoveryArg::Sap, Ipv4Addr::LOCALHOST, None)
        .err()
        .unwrap();
    assert_eq!(
        sap,
        "sends are announced over SAP only, not listed the RAVENNA way (--discovery sap)"
    );
    let every = listing_for(false, all, Ipv4Addr::UNSPECIFIED, None)
        .err()
        .unwrap();
    assert!(
        every.contains("every interface (--interface 0.0.0.0)"),
        "{every}"
    );
    // A real interface with no engine multicast DNS: none started for the listing alone.
    let none = listing_for(false, all, Ipv4Addr::new(192, 0, 2, 1), None)
        .err()
        .unwrap();
    assert!(none.ends_with("multicast DNS did not start"), "{none}");
}

#[test]
fn discovery_is_all_unless_sap_is_asked_for() {
    let Some(Command::Run(run)) = parse(&["run"]).unwrap().command else {
        panic!("not run");
    };
    assert_eq!(run.discovery, DiscoveryArg::All);
    assert!(!run.no_announce);
    let Some(Command::Run(sap)) = parse(&["run", "--discovery", "sap"]).unwrap().command else {
        panic!("not run");
    };
    assert_eq!(sap.discovery, DiscoveryArg::Sap);
    assert!(parse(&["run", "--discovery", "none"]).is_err());
}

fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
    Cli::try_parse_from(std::iter::once("anyway-route").chain(args.iter().copied()))
}

#[test]
fn a_patch_file_kept_under_the_old_name_is_copied_once_and_said() {
    let d = std::env::temp_dir().join(format!("anyway-route-legacy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("old")).unwrap();
    let (new, old) = (d.join("new/patch.toml"), d.join("old/patch.toml"));
    assert_eq!(bring_legacy_patch_forward(&new, Some(&old)), None);
    std::fs::write(&old, b"version = 2\n").unwrap();
    let said = bring_legacy_patch_forward(&new, Some(&old)).expect("said");
    assert!(said.starts_with("patch file: copied from "), "{said}");
    assert_eq!(std::fs::read(&new).unwrap(), b"version = 2\n");
    assert!(old.exists(), "the old file stays");
    assert_eq!(
        bring_legacy_patch_forward(&new, Some(&old)),
        None,
        "said once"
    );
    assert_eq!(bring_legacy_patch_forward(&new, None), None);
    let _ = std::fs::remove_dir_all(&d);
}

/// Without the store's lock nothing is copied into the store: another engine may hold it
/// by a lock this copy could not even ask for. The line says the file was left.
#[test]
fn an_old_patch_file_is_not_brought_into_a_store_that_is_not_locked() {
    let d = std::env::temp_dir().join(format!("anyway-route-legacy-nl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("old")).unwrap();
    let (new, old) = (d.join("new/patch.toml"), d.join("old/patch.toml"));
    assert_eq!(
        legacy_patch_note(false, &new, Some(&old)),
        None,
        "nothing to say"
    );
    std::fs::write(&old, b"version = 2\n").unwrap();
    let said = legacy_patch_note(false, &new, Some(&old)).expect("said");
    assert!(said.starts_with("patch file: not copied from "), "{said}");
    assert!(said.contains("could not be locked"), "{said}");
    assert!(!new.exists(), "nothing was written to the store");
    // With the lock it is copied, as before; with a patch file there, nothing is said.
    let said = legacy_patch_note(true, &new, Some(&old)).expect("said");
    assert!(said.starts_with("patch file: copied from "), "{said}");
    assert_eq!(legacy_patch_note(false, &new, Some(&old)), None);
    assert_eq!(legacy_patch_note(false, &new, None), None);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn two_services_set_to_run_on_a_mac_are_said() {
    let home = std::env::temp_dir().join(format!("anyway-route-two-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let agents = home.join("Library/LaunchAgents");
    std::fs::create_dir_all(&agents).unwrap();
    assert_eq!(two_services_line(&home), None);
    std::fs::write(agents.join("audio.anyway.route.plist"), "").unwrap();
    assert_eq!(two_services_line(&home), None, "one is as it should be");
    std::fs::write(agents.join("homebrew.mxcl.anyway-route.plist"), "").unwrap();
    let line = two_services_line(&home).expect("said");
    assert!(line.contains("brew services stop anyway-route"), "{line}");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_new_patch_with_no_sound_device_starts_headless_and_keeps_its_file() {
    let d = dir("headless");
    let Some(Command::Run(run)) = parse(&["run", "--interface", "192.0.2.10"])
        .unwrap()
        .command
    else {
        panic!("not run")
    };
    let gone: Result<DeviceSink, String> = Err("no sound card".into());
    let no_input: Result<InputProbe, String> = Err("no capture card".into());
    let path = d.0.join("patch.toml");
    let core = open_core(
        &run,
        (None, None),
        Store::at(path.clone()),
        (&gone, &no_input),
        Clock::new(),
    )
    .expect("a new patch starts with no sound device");
    {
        let c = lock(&core);
        assert!(c.patch().outputs.is_empty());
        assert!(c.patch().inputs.is_empty());
        assert!(c.patch().sends.is_empty());
    }
    drop(core);
    // The file is a real v3 patch, and is read the same on the next start.
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("version = 3"), "{text}");
    let again = open_core(
        &run,
        (None, None),
        Store::at(path.clone()),
        (&gone, &no_input),
        Clock::new(),
    )
    .expect("starts again");
    assert!(lock(&again).patch().outputs.is_empty());
}

#[test]
fn a_probed_input_device_names_the_inputs_and_gets_no_default_send() {
    let d = dir("probed-input");
    let Some(Command::Run(run)) = parse(&["run", "--interface", "192.0.2.10"])
        .unwrap()
        .command
    else {
        panic!("not run")
    };
    let gone: Result<DeviceSink, String> = Err("no sound card".into());
    let probed: Result<InputProbe, String> = Ok(InputProbe {
        channels: 2,
        description: "\"Example Mic\" at 48000 Hz, 2 channels, f32 samples".into(),
    });
    let core = open_core(
        &run,
        (None, Some("Example Mic")),
        Store::at(d.0.join("patch.toml")),
        (&gone, &probed),
        Clock::new(),
    )
    .expect("starts");
    let c = lock(&core);
    assert_eq!(c.patch().inputs, input_names(2));
    assert!(
        c.patch().sends.is_empty(),
        "a device's inputs get no default send"
    );
    drop(c);
    assert_eq!(
        sound_lines(None, (&gone, None), &probed, true)[1],
        "input device: \"Example Mic\" at 48000 Hz, 2 channels, f32 samples"
    );
}

#[test]
fn the_input_probe_fails_as_the_open_does_for_a_device_not_there() {
    let name = "no input device is named this 7f3c";
    let probed = probe_input(Some(name)).expect_err("no such device");
    let opened = DeviceSource::open(Some(name))
        .err()
        .expect("no such device");
    assert_eq!(probed, opened);
}

#[test]
fn no_command_and_no_interface_mean_run_on_an_interface_chosen() {
    assert!(parse(&[]).unwrap().command.is_none());
    let Command::Run(run) = default_command() else {
        panic!("not run")
    };
    assert_eq!(run.interface, InterfaceArg::Auto);
    let Some(Command::Run(run)) = parse(&["run"]).unwrap().command else {
        panic!("not run")
    };
    assert_eq!(run.interface, InterfaceArg::Auto);
}

#[test]
fn run_takes_an_interface() {
    let cli = parse(&["run", "--interface", "192.0.2.10"]).unwrap();
    let Some(Command::Run(run)) = cli.command else {
        panic!("not run")
    };
    assert_eq!(
        run.interface,
        InterfaceArg::Address(Ipv4Addr::new(192, 0, 2, 10))
    );
    assert_eq!((run.wait_interface, run.watchdog), (None, 30));
    assert_eq!(run.watchdog_limit(), Some(Duration::from_secs(30)));
    assert_eq!(run.mode(), Mode::Normal);
    assert_eq!(run.second_interface, None);
    assert_eq!(run.port, 65000);
    assert_eq!(run.name, None);
    assert!(run.patch.is_none() && run.device.is_none());
    assert!(run.input_device.is_none());
    assert_eq!(run.send_rules(), SendRules::default());
    assert!(!run.no_announce, "announced unless asked not to");
    let Some(Command::Run(quiet)) = parse(&["run", "--interface", "192.0.2.10", "--no-announce"])
        .unwrap()
        .command
    else {
        panic!("not run")
    };
    assert!(quiet.no_announce);
}

#[test]
fn the_interface_may_be_named() {
    let Some(Command::Run(run)) = parse(&["run", "--interface", "eth0", "--watchdog", "0"])
        .unwrap()
        .command
    else {
        panic!("not run")
    };
    assert_eq!(run.interface, InterfaceArg::Name("eth0".into()));
    assert_eq!(run.watchdog_limit(), None);
    assert!(parse(&["run", "--interface", ""]).is_err());
}

/// A unit's `Environment=` lines as systemd reads them (systemd.exec(5)): space-separated
/// assignments, each quoted whole or not at all.
fn unit_environment(unit: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in unit.lines() {
        let Some(rest) = line.strip_prefix("Environment=") else {
            continue;
        };
        let mut words = Vec::new();
        let mut rest = rest.trim();
        while !rest.is_empty() {
            if let Some(quoted) = rest.strip_prefix('"') {
                let end = quoted.find('"').expect("a closing quote");
                words.push(&quoted[..end]);
                rest = quoted[end + 1..].trim_start();
            } else {
                let end = rest.find(' ').unwrap_or(rest.len());
                words.push(&rest[..end]);
                rest = rest[end..].trim_start();
            }
        }
        // A word that is no assignment is dropped (systemd logs it as invalid).
        for w in words {
            if let Some((k, v)) = w.split_once('=') {
                out.push((k.to_string(), v.to_string()));
            }
        }
    }
    out
}

/// The program's arguments a unit's `ExecStart=` gives, with its default environment (no
/// EnvironmentFile): `$NAME` split at spaces, as systemd does.
fn unit_argv(unit: &str) -> Vec<String> {
    let env = unit_environment(unit);
    let exec = unit
        .lines()
        .find_map(|l| l.strip_prefix("ExecStart="))
        .expect("an ExecStart line");
    let mut argv = Vec::new();
    for word in exec.split_whitespace() {
        if let Some(name) = word.strip_prefix('$') {
            let value = env
                .iter()
                .rev()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
                .unwrap_or("");
            argv.extend(value.split_whitespace().map(str::to_string));
        } else {
            argv.push(word.to_string());
        }
    }
    argv
}

#[test]
fn each_service_unit_starts_the_program_with_the_arguments_meant() {
    // The system unit names eth0 (a Raspberry Pi's); the user unit, which install.sh puts
    // in place, leaves the choice to the program.
    for (unit, interface) in [
        (
            include_str!("../../../dist/systemd/anyway-route.service"),
            InterfaceArg::Name("eth0".into()),
        ),
        (
            include_str!("../../../dist/systemd/user/anyway-route.service"),
            InterfaceArg::Auto,
        ),
    ] {
        let argv = unit_argv(unit);
        assert!(argv[0].ends_with("/anyway-route"), "{argv:?}");
        let cli = Cli::try_parse_from(argv.iter().map(String::as_str))
            .unwrap_or_else(|e| panic!("{argv:?}: {e}"));
        let Some(Command::Run(run)) = cli.command else {
            panic!("not run: {argv:?}");
        };
        assert_eq!(run.interface, interface, "{argv:?}");
    }
    // The reader is systemd's: unquoted, the value would end at the space.
    assert_eq!(
        unit_environment("Environment=A=--interface eth0\n"),
        [("A".to_string(), "--interface".to_string())]
    );
}

fn run_of(args: &[&str]) -> Box<Run> {
    let mut all = vec!["run", "--interface", "192.0.2.10"];
    all.extend_from_slice(args);
    match parse(&all).unwrap().command {
        Some(Command::Run(run)) => run,
        _ => panic!("not run"),
    }
}

#[test]
fn the_state_and_log_folders_and_the_modes_say_where_the_files_are() {
    let default = || PathBuf::from("/default/patch.toml");
    let plain = run_of(&[]).storage(default);
    assert_eq!(plain.patch, PathBuf::from("/default/patch.toml"));
    assert_eq!(plain.log, Some(PathBuf::from("/default/patch.log")));
    assert_eq!(plain.mode, Mode::Normal);

    let state = run_of(&["--state-dir", "/state"]).storage(default);
    assert_eq!(state.patch, PathBuf::from("/state/patch.toml"));
    assert_eq!(state.log, Some(PathBuf::from("/state/patch.log")));

    let logged = run_of(&["--state-dir", "/state", "--log-dir", "/ram"]).storage(default);
    assert_eq!(logged.log, Some(PathBuf::from("/ram/patch.log")));

    // A mode that writes nothing keeps no log beside the patch file, only one asked for.
    let ro = run_of(&["--patch", "/image/patch.toml", "--read-only"]).storage(default);
    assert_eq!(
        (ro.patch.clone(), ro.log.clone(), ro.mode),
        (PathBuf::from("/image/patch.toml"), None, Mode::ReadOnly)
    );
    let pinned = run_of(&["--pinned", "--log-dir", "/ram"]).storage(default);
    assert_eq!(pinned.mode, Mode::Pinned);
    assert_eq!(pinned.log, Some(PathBuf::from("/ram/patch.log")));

    let base = ["run", "--interface", "192.0.2.10"];
    let with = |extra: &[&str]| {
        let mut all = base.to_vec();
        all.extend_from_slice(extra);
        parse(&all)
    };
    assert!(with(&["--read-only", "--pinned"]).is_err());
    assert!(with(&["--patch", "/p.toml", "--state-dir", "/s"]).is_err());
}

#[test]
fn run_takes_the_three_options() {
    let cli = parse(&[
        "run",
        "--interface",
        "192.0.2.10",
        "--input-device",
        "Example Mic",
        "--send-on-wifi",
        "--send-own-clock",
    ])
    .unwrap();
    let Some(Command::Run(run)) = cli.command else {
        panic!("not run")
    };
    assert_eq!(run.input_device.as_deref(), Some("Example Mic"));
    assert_eq!(
        run.send_rules(),
        SendRules {
            allow_wifi: true,
            clock: SendClock::Own
        }
    );
    let wifi_only = parse(&["run", "--interface", "192.0.2.10", "--send-on-wifi"]).unwrap();
    let Some(Command::Run(run)) = wifi_only.command else {
        panic!("not run")
    };
    assert_eq!(
        run.send_rules(),
        SendRules {
            allow_wifi: true,
            clock: SendClock::Ptp { domain: 0 }
        }
    );
}

#[test]
fn another_interface_on_the_engines_network_is_said() {
    let a = |s: &str| s.parse::<Ipv4Addr>().unwrap();
    let mask = a("255.255.255.128");
    let listing = vec![
        ("lo".to_string(), vec![(a("127.0.0.1"), a("255.0.0.0"))]),
        ("eth0".to_string(), vec![(a("192.0.2.10"), mask)]),
        ("wlan0".to_string(), vec![(a("192.0.2.11"), mask)]),
        // Another network: not said.
        (
            "eth1".to_string(),
            vec![(a("198.51.100.10"), a("255.255.255.0"))],
        ),
    ];
    assert_eq!(
            same_network_line(a("192.0.2.10"), &listing).unwrap(),
            "interface: wlan0 (192.0.2.11) on the same network as eth0 (192.0.2.10): the engine serves 192.0.2.10 only, and is announced there only; this computer's own name may give the other address"
        );
    // Outside the /25: another network.
    let mut apart = listing.clone();
    apart[2].1 = vec![(a("192.0.2.200"), mask)];
    assert_eq!(same_network_line(a("192.0.2.10"), &apart), None);
    // One interface, the second network's, loopback, an address not listed: nothing said.
    assert_eq!(same_network_line(a("198.51.100.10"), &listing), None);
    assert_eq!(same_network_line(a("127.0.0.1"), &listing), None);
    assert_eq!(same_network_line(a("203.0.113.1"), &listing), None);
}

#[test]
fn a_second_interface_is_checked_and_said() {
    let first = Ipv4Addr::new(192, 0, 2, 10);
    let second = Ipv4Addr::new(198, 51, 100, 10);
    let local = [first, second];
    assert_eq!(
        second_interface_line(None, first, &local).unwrap(),
        "second paths: on 192.0.2.10 (no --second-interface)"
    );
    assert_eq!(
        second_interface_line(Some(second), first, &local).unwrap(),
        "second paths: on 198.51.100.10"
    );
    assert!(second_interface_line(Some(second), first, &[first])
        .unwrap()
        .contains("not an address of this machine now"));
    for refused in [Ipv4Addr::UNSPECIFIED, first, Ipv4Addr::new(239, 1, 2, 3)] {
        assert!(
            second_interface_line(Some(refused), first, &local).is_err(),
            "{refused}"
        );
    }
}

#[test]
fn paths_saved_on_other_interfaces_are_said_at_start() {
    let dir = std::env::temp_dir().join(format!("anyway-route-paths-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ip = |n: u8| Ipv4Addr::new(192, 0, 2, n);
    let listed = [("eth0".to_string(), ip(1)), ("eth1".to_string(), ip(2))];
    let paired = ["\"Desk\"".to_string()];
    let at = |a: u8, b: u8, paired: &[String]| {
        paths_moved_line(&dir, true, &listed, [ip(a), ip(b)], paired)
    };
    assert_eq!(at(1, 2, &paired), None, "the first start");
    assert_eq!(at(1, 2, &paired), None);
    // Swapped: said, once.
    let line = at(2, 1, &paired).unwrap();
    assert!(line.contains("the first path on eth1 (192.0.2.2), last time on eth0"));
    assert!(line.contains("the second path on eth0") && line.contains("Desk"));
    assert_eq!(at(2, 1, &paired), None);
    // No subscription has two paths: nothing to say. One interface for both: said.
    assert_eq!(at(1, 2, &[]), None);
    let line = at(1, 1, &paired).unwrap();
    assert!(line.contains("second path on eth0") && !line.contains("first path on"));
    // The same interface at another address is the same network.
    let listed = [("eth0".to_string(), ip(9))];
    assert_eq!(
        paths_moved_line(&dir, true, &listed, [ip(9), ip(9)], &paired),
        None
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_second_interface_is_taken_for_second_paths() {
    let cli = parse(&[
        "run",
        "--interface",
        "192.0.2.10",
        "--second-interface",
        "198.51.100.10",
    ])
    .unwrap();
    let Some(Command::Run(run)) = cli.command else {
        panic!("not run")
    };
    assert_eq!(run.second_interface, Some(Ipv4Addr::new(198, 51, 100, 10)));
    assert!(parse(&[
        "run",
        "--interface",
        "192.0.2.10",
        "--second-interface",
        "x"
    ])
    .is_err());
}

#[test]
fn the_ptp_domain_and_no_serve_are_taken_as_paradiso_takes_them() {
    let default = parse(&["run", "--interface", "192.0.2.10"]).unwrap();
    let Some(Command::Run(run)) = default.command else {
        panic!("not run")
    };
    assert_eq!((run.domain, run.no_serve), (0, false));
    for flag in ["--domain", "--ptp-domain"] {
        let cli = parse(&["run", "--interface", "192.0.2.10", flag, "7", "--no-serve"]).unwrap();
        let Some(Command::Run(run)) = cli.command else {
            panic!("not run")
        };
        assert_eq!((run.domain, run.no_serve), (7, true));
        assert_eq!(
            run.send_rules(),
            SendRules {
                allow_wifi: false,
                clock: SendClock::Ptp { domain: 7 }
            }
        );
    }
    // A domain is 0 to 255, as Paradiso's own --domain.
    assert!(parse(&["run", "--interface", "192.0.2.10", "--domain", "256"]).is_err());
    assert!(parse(&["run", "--interface", "192.0.2.10", "--domain", "255"]).is_ok());
}

// F66: the opt-in step guard, in milliseconds; off by default.
#[test]
fn ptp_max_step_is_off_by_default_and_taken_in_milliseconds() {
    let run_of = |args: &[&str]| {
        let Some(Command::Run(run)) = parse(args).unwrap().command else {
            panic!("not run")
        };
        run
    };
    assert_eq!(
        run_of(&["run", "--interface", "192.0.2.10"]).ptp_max_step_ns(),
        None
    );
    let on = run_of(&["run", "--interface", "192.0.2.10", "--ptp-max-step", "50"]);
    assert_eq!(on.ptp_max_step_ns(), Some(50_000_000));
    // Stream slews anything within 1 ms: a smaller guard would hold slews' steps too; 0 or
    // less, or past an hour, is refused.
    for bad in ["0", "-5", "3600001", "x"] {
        assert!(
            parse(&["run", "--interface", "192.0.2.10", "--ptp-max-step", bad]).is_err(),
            "{bad}"
        );
    }
    assert!(parse(&["run", "--interface", "192.0.2.10", "--ptp-max-step", "1"]).is_ok());
    // Said at start, or that it has no effect with --ptp never.
    assert_eq!(
        run_of(&["run", "--interface", "192.0.2.10"]).ptp_max_step_note(),
        None
    );
    assert!(on
        .ptp_max_step_note()
        .unwrap()
        .contains("beyond 50 ms is held"));
    let never = run_of(&[
        "run",
        "--interface",
        "192.0.2.10",
        "--ptp",
        "never",
        "--ptp-max-step",
        "50",
    ]);
    assert!(never.ptp_max_step_note().unwrap().contains("no effect"));
}

#[test]
fn ptp_by_address_is_off_by_default_and_follows_or_serves() {
    let run_of = |more: &[&str]| {
        let args = [&["run", "--interface", "192.0.2.10"], more].concat();
        match parse(&args).map(|c| c.command) {
            Ok(Some(Command::Run(run))) => Some(run),
            _ => None,
        }
    };
    let off = run_of(&[]).unwrap();
    assert_eq!(off.ptp_unicast(), Ok(UnicastConfig::default()));
    assert!(off.may_serve() && off.ptp_unicast_note().is_none());
    let leader = "--ptp-unicast-leader";
    let two = run_of(&[leader, "192.0.2.1", leader, "198.51.100.7"]).unwrap();
    let all: Vec<IpAddr> = two
        .ptp_unicast()
        .unwrap()
        .leaders
        .iter()
        .map(|a| a.ip())
        .collect();
    assert_eq!(all.len(), 2);
    assert!(!two.may_serve(), "it follows only");
    let note = two.ptp_unicast_note().unwrap();
    assert!(
        note.contains("follows by address, 192.0.2.1, 198.51.100.7"),
        "{note}"
    );
    let serve = "--ptp-unicast-serve";
    let serves = run_of(&[serve, "--ptp-unicast-client", "198.51.100.8"]).unwrap();
    let by_address = serves.ptp_unicast().unwrap();
    assert!(by_address.serve && serves.may_serve());
    assert!(by_address.clients.contains("198.51.100.8".parse().unwrap()));
    for bad in [
        &[serve, leader, "192.0.2.1"][..],
        &[serve, "--no-serve"],
        &["--ptp-unicast-client", "192.0.2.1"],
        &[leader, "clock.example"],
    ] {
        assert!(run_of(bad).is_none(), "{bad:?}");
    }
    // Not one machine's address, and too many.
    assert!(run_of(&[leader, "224.0.1.129"])
        .unwrap()
        .ptp_unicast()
        .is_err());
    let nine: Vec<String> = (1..=9).map(|n| format!("192.0.2.{n}")).collect();
    let nine: Vec<&str> = nine.iter().flat_map(|a| [leader, a]).collect();
    assert!(run_of(&nine).unwrap().ptp_unicast().is_err());
    let never = run_of(&[serve, "--ptp", "never"]).unwrap();
    assert!(never.ptp_unicast_note().unwrap().contains("no effect"));
}

#[test]
fn ptp_never_is_no_ptp_and_sends_on_the_engines_own_clock() {
    let run_of = |args: &[&str]| {
        let Some(Command::Run(run)) = parse(args).unwrap().command else {
            panic!("not run")
        };
        run
    };
    let default = run_of(&["run", "--interface", "192.0.2.10"]);
    assert_eq!(default.ptp, PtpArg::Auto);
    assert_eq!(default.ptp_policy(), PtpPolicy::Auto);
    assert!(default.may_serve() && !default.own_clock());
    let auto = run_of(&["run", "--interface", "192.0.2.10", "--ptp", "auto"]);
    assert_eq!(auto.ptp_policy(), PtpPolicy::Auto);
    let never = run_of(&[
        "run",
        "--interface",
        "192.0.2.10",
        "--ptp",
        "never",
        "--domain",
        "7",
    ]);
    assert_eq!(never.ptp_policy(), PtpPolicy::Never);
    assert!(!never.may_serve() && never.own_clock());
    assert_eq!(
        never.send_rules(),
        SendRules {
            allow_wifi: false,
            clock: SendClock::Own
        }
    );
    assert!(parse(&["run", "--interface", "192.0.2.10", "--ptp", "sometimes"]).is_err());
    // --ptp-domain is still the domain, not --ptp.
    assert_eq!(
        run_of(&["run", "--interface", "192.0.2.10", "--ptp-domain", "9"]).domain,
        9
    );
}

#[test]
fn two_engines_on_one_computer_do_not_share_a_default_send_name() {
    let first = default_send_name(None, "desk", DEFAULT_PORT);
    let second = default_send_name(None, "desk", 65_010);
    assert_eq!(first, "desk");
    assert_eq!(second, "desk (65010)");
    assert_eq!(default_send_name(Some("Stage"), "desk", 65_010), "Stage");
    assert_eq!(default_send_name(Some(" "), "desk", DEFAULT_PORT), "desk");
}

#[test]
fn the_send_name_is_the_computers_and_a_host_name_up_to_its_first_dot() {
    let host = NameKind::Host;
    let computer = NameKind::Computer;
    assert_eq!(
        computer_name(Some("example-host.example.com\n"), host),
        "example-host"
    );
    // A name a person gave a Mac keeps its dots.
    assert_eq!(computer_name(Some("Studio 2.0\n"), computer), "Studio 2.0");
    assert_eq!(
        computer_name(Some("Example Studio Mac\n"), computer),
        "Example Studio Mac"
    );
    assert_eq!(computer_name(Some("  \n"), computer), "Anyway Route");
    assert_eq!(computer_name(Some(".example.com"), host), "Anyway Route");
    assert_eq!(computer_name(None, host), "Anyway Route");
    assert!(!send_name().is_empty());
    assert_eq!(input_names(2), ["In 1", "In 2"]);
}

#[test]
fn an_input_device_given_that_differs_from_the_patch_is_saved_with_a_line() {
    let d = dir("input-device");
    let path = d.0.join("patch.toml");
    let core: Shared = Arc::new(Mutex::new(Core::open(
        Store::at(path.clone()),
        None,
        "Anyway Route test",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    )));
    assert_eq!(stored_input_device(&path), None);
    adopt_input_device(&core, None, 2_000);
    assert_eq!(
        stored_input_device(&path),
        None,
        "nothing given, nothing saved"
    );
    adopt_input_device(&core, Some("Example Mic"), 2_000);
    assert_eq!(stored_input_device(&path).as_deref(), Some("Example Mic"));
    let newest = lock(&core).history().newest(1);
    assert!(newest[0].line.contains("Example Mic"), "{newest:?}");
}

struct Mic;
impl DescribedSource for Mic {
    fn described(&self) -> String {
        "\"Example Mic\"".into()
    }
}

#[test]
fn a_card_says_the_card_and_nothing_of_a_device_not_available() {
    let (sound, input) = (
        Err::<(), _>(NOT_PROBED.to_string()),
        Err::<Mic, _>(NOT_PROBED.to_string()),
    );
    for kind in [CardKind::Virtual, CardKind::Null] {
        for speakers in [true, false] {
            let lines = sound_lines(Some(kind), (&sound, None), &input, speakers);
            assert_eq!(lines.len(), 1, "{lines:?}");
            assert!(
                lines[0].starts_with(&format!("sound card: {}", kind.words())),
                "{lines:?}"
            );
            assert!(
                !lines[0].contains("not available") && !lines[0].contains("trying again"),
                "{lines:?}"
            );
        }
    }
    let null = sound_lines(Some(CardKind::Null), (&sound, None), &input, true);
    assert!(!null[0].contains("speakers"), "{null:?}");
    if OWN_OUTPUTS {
        let on = sound_lines(Some(CardKind::Virtual), (&sound, None), &input, true);
        assert!(
            on[0].ends_with("beside it in the matrix (--no-speakers: not)"),
            "{on:?}"
        );
        let off = sound_lines(Some(CardKind::Virtual), (&sound, None), &input, false);
        assert!(
            off[0].ends_with("are not offered (--no-speakers)"),
            "{off:?}"
        );
    }
}

#[test]
fn a_device_says_what_it_opened_or_why_not() {
    let opened = sound_lines(
        None,
        (&Ok::<(), String>(()), Some(&"device: \"Example\"".into())),
        &Ok::<Mic, String>(Mic),
        true,
    );
    assert_eq!(
        opened,
        ["device: \"Example\"", "input device: \"Example Mic\""]
    );
    let missing = sound_lines(
        None,
        (&Err::<(), _>("no such device".to_string()), None),
        &Err::<Mic, _>("none".to_string()),
        true,
    );
    assert_eq!(
        missing,
        [
            "device: not available (no such device); trying again",
            "input device: not available (none); trying again"
        ]
    );
    // A card asked for and refused (a pinned patch keeps the device): not probed, opened as
    // the engine starts.
    let refused = sound_lines(
        None,
        (&Err::<(), _>(NOT_PROBED.to_string()), None),
        &Err::<Mic, _>(NOT_PROBED.to_string()),
        true,
    );
    assert_eq!(
        refused,
        [
            "device: opened as the engine starts",
            "input device: opened as the engine starts"
        ]
    );
}

#[test]
fn the_lines_naming_device_patch_and_address_come_before_the_history() {
    let d = dir("start-order");
    let path = d.0.join("patch.toml");
    let core: Shared = Arc::new(Mutex::new(Core::open(
        Store::at(path.clone()),
        None,
        "Anyway Route test",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    )));
    adopt_input_device(&core, Some("Example Mic"), 2_000);
    let history_len = lock(&core).history().since(0).len();
    assert!(history_len > 0, "the test needs history made before start");
    let addr: SocketAddr = "127.0.0.1:65000".parse().unwrap();
    let mut described: Vec<Line> = vec!["device: \"Example\" at 48000 Hz".into()];
    described.extend(describe_lines(
        &core,
        &path,
        Bound {
            tcp: addr,
            web: None,
            core_web: None,
            page_here: true,
        },
        None,
    ));
    let report = start_report(&core, described);
    assert!(report.stderr.is_empty(), "{:?}", report.stderr);
    let at = |needle: &str| {
        report
            .stdout
            .iter()
            .position(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("no line with {needle:?}: {:?}", report.stdout))
    };
    let (device, file, aes70) = (at("device:"), at("patch file:"), at("AES70: 127.0.0.1"));
    assert_eq!(
        report.stdout[aes70 + 1],
        format!("source (AGPL-3.0-or-later): {SOURCE}")
    );
    let first_history = at("Example Mic");
    assert!(
        device < file && file < aes70 && aes70 < first_history,
        "{:?}",
        report.stdout
    );
    assert_eq!(report.stdout.len() - first_history, history_len);
    assert_eq!(report.seen, lock(&core).history().newest(1)[0].seq);
}

#[test]
fn an_unreadable_patch_is_said_on_stderr_not_among_the_start_lines() {
    let d = dir("start-unreadable");
    let path = d.0.join("patch.toml");
    std::fs::write(&path, b"not a patch \xff\xfe").unwrap();
    let core: Shared = Arc::new(Mutex::new(Core::open(
        Store::at(path),
        None,
        "Anyway Route test",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    )));
    let report = start_report(&core, vec!["AES70: x".into()]);
    assert!(
        report.stderr.iter().any(|l| l.contains(UNREADABLE)),
        "{:?}",
        report.stderr
    );
    assert!(report.stdout.iter().all(|l| !l.contains(UNREADABLE)));
    assert_eq!(report.stdout[0], "AES70: x");
}

#[test]
fn a_bind_that_fails_still_says_the_unreadable_patch_and_the_history_first() {
    let d = dir("bind-fails");
    let path = d.0.join("patch.toml");
    std::fs::write(&path, b"not a patch \xff\xfe").unwrap();
    let core: Shared = Arc::new(Mutex::new(Core::open(
        Store::at(path.clone()),
        None,
        "Anyway Route test",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    )));
    lock(&core).say(2_000, 0, "an example history line".to_string());
    // A port that is taken, on loopback.
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = taken.local_addr().unwrap();
    let slot: NotifySlot = Arc::new(Mutex::new(None));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let failed = rt.block_on(async {
        bind_and_report(
            &core,
            Clock::new(),
            &mut Listening {
                tcp: addr,
                web: None,
                web_optional: false,
                core_web: None,
                core_web_optional: false,
                core_web_hosts: Vec::new(),
                page: Page::Here,
                levels: Arc::default(),
            },
            &path,
            vec!["device: \"Example\"".into()],
            (&slot, None),
            None,
            (&mut out, &mut err),
        )
        .await
        .err()
    });
    let failed = failed.expect("the bind fails");
    assert!(failed.contains("cannot listen on"), "{failed}");
    let (out, err) = (
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    );
    assert!(err.contains(UNREADABLE), "{err}");
    assert!(out.starts_with("device: \"Example\"\n"), "{out}");
    assert!(!out.contains("AES70:"), "no address to say: {out}");
    assert!(
        out.contains("an example history line"),
        "the history is said: {out}"
    );
}

/// The head of the answer to a WebSocket upgrade of `/` at `addr`, sent with `origin`.
async fn upgrade(addr: SocketAddr, origin: &str) -> String {
    upgrade_as(addr, &addr.to_string(), origin).await
}

/// A WebSocket upgrade to `addr` naming `host` in its Host, from a page of `origin`: the
/// answer's head.
async fn upgrade_as(addr: SocketAddr, host: &str, origin: &str) -> String {
    let head = format!(
        "GET / HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\
             Origin: {origin}\r\n\r\n"
    );
    request(addr, &head).await
}

/// Sends `head` to `addr`; the answer's head.
async fn request(addr: SocketAddr, head: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    s.write_all(head.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    let mut byte = [0u8; 1];
    while !answer.ends_with(b"\r\n\r\n") {
        if s.read(&mut byte).await.unwrap() == 0 {
            break;
        }
        answer.push(byte[0]);
    }
    String::from_utf8_lossy(&answer).into_owned()
}

#[test]
fn the_metrics_are_served_read_only_on_their_own_port() {
    let d = dir("metrics");
    let core: Shared = Arc::new(Mutex::new(Core::open(
        Store::at(d.0.join("patch.toml")),
        None,
        "Anyway Route test",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    )));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let listener = metrics::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(metrics::serve(listener, core.clone(), Default::default()));
        let get = |extra: &str| format!("GET /metrics HTTP/1.1\r\nHost: {addr}\r\n{extra}\r\n");
        let answer = request_all(addr, &get("")).await;
        assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
        assert!(
            answer.contains("Content-Type: text/plain; version=0.0.4; charset=utf-8\r\n"),
            "{answer}"
        );
        assert!(
            answer.contains("\r\n\r\n# HELP anyway_route_info "),
            "{answer}"
        );
        assert!(answer.contains("anyway_route_clock_role{role=\"none\"} 1\n"));
        assert!(answer.contains("anyway_route_uptime_seconds "), "{answer}");
        assert!(
            !answer.contains("anyway_route_start_time_seconds 0\n"),
            "{answer}"
        );
        assert!(
            answer.contains("anyway_route_patch_state{state=\"ok\"} 1\n"),
            "{answer}"
        );
        let page = request_all(addr, &get("Origin: http://127.0.0.1:8080\r\n")).await;
        assert!(page.starts_with("HTTP/1.1 403 "), "{page}");
        let rebound = request_all(
            addr,
            "GET /metrics HTTP/1.1\r\nHost: metrics.example\r\n\r\n",
        )
        .await;
        assert!(rebound.starts_with("HTTP/1.1 403 "), "{rebound}");
        let other = request_all(addr, &format!("GET / HTTP/1.1\r\nHost: {addr}\r\n\r\n")).await;
        assert!(other.starts_with("HTTP/1.1 404 "), "{other}");
        let post = request_all(
            addr,
            &format!("POST /metrics HTTP/1.1\r\nHost: {addr}\r\n\r\n"),
        )
        .await;
        assert!(post.starts_with("HTTP/1.1 405 "), "{post}");
        assert!(post.contains("Allow: GET, HEAD\r\n"), "{post}");
        let head = request_all(
            addr,
            &format!("HEAD /metrics HTTP/1.1\r\nHost: {addr}\r\n\r\n"),
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
        assert!(head.ends_with("\r\n\r\n"), "no body: {head}");
        task.abort();
    });
}

/// Sends `head` to `addr`; the whole answer, to the close.
async fn request_all(addr: SocketAddr, head: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    s.write_all(head.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    s.read_to_end(&mut answer).await.unwrap();
    String::from_utf8_lossy(&answer).into_owned()
}

#[test]
fn metrics_names_needs_metrics() {
    let base = ["run", "--interface", "127.0.0.1"];
    assert!(parse(&[&base[..], &["--metrics-names"]].concat()).is_err());
    let Some(Command::Run(r)) =
        parse(&[&base[..], &["--metrics", "9100", "--metrics-names"]].concat())
            .unwrap()
            .command
    else {
        panic!("not run");
    };
    assert_eq!((r.metrics, r.metrics_names), (Some(9100), true));
    let Some(Command::Run(r)) = parse(&base).unwrap().command else {
        panic!("not run");
    };
    assert_eq!(r.metrics, None, "off unless asked for");
}

#[cfg(feature = "page")]
#[test]
fn the_page_is_served_and_its_websocket_opened_under_anyway_local() {
    let list = OriginList::with_limit(ORIGIN_LIMIT);
    let d = dir("anyway-local");
    let core: Shared = Arc::new(Mutex::new(Core::open(
        Store::at(d.0.join("patch.toml")),
        None,
        "Anyway Route test",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    )));
    let loopback = SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0));
    let listening = Listening {
        tcp: loopback,
        web: Some((loopback, Run::web_options(page::EMBEDDED, &list))),
        web_optional: false,
        core_web: None,
        core_web_optional: false,
        core_web_hosts: Vec::new(),
        page: Page::Here,
        levels: Arc::default(),
    };
    let slot: NotifySlot = Arc::new(Mutex::new(None));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let (running, bound) = start_server(&core, Clock::new(), &listening, &slot, None)
            .await
            .expect("binds on loopback");
        // The control network object is told the OCP.1 port as bound and the interface
        // it is on; with no announcement, no service name.
        {
            let core = lock(&core);
            let control = core.control_network();
            assert_eq!(control.port, bound.tcp.port());
            assert_ne!(control.port, 0);
            assert_eq!(control.interfaces.len(), 1, "{control:?}");
            assert_eq!(control.interfaces[0].address, "127.0.0.1");
            assert_eq!(control.service_name, None);
        }
        let web = bound.web.expect("a web listener");
        // Held (by this engine, or a holder found): the page under the name is let in.
        set_origins(
            &list,
            &known_origins(web, None, true),
            &dnssd::Origins::default(),
        );
        let serving = tokio::spawn(running);
        let patience = Duration::from_secs(20);
        let named = format!("{}:{}", claim::NAME, claim::PORT);
        // The page itself, asked for by the name.
        let get = format!("GET / HTTP/1.1\r\nHost: {named}\r\nConnection: close\r\n\r\n");
        let head = tokio::time::timeout(patience, request(web, &get))
            .await
            .unwrap();
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        // Its WebSocket, from the page under the name (the same host), and another engine's,
        // reached by address from that page.
        let origin = format!("http://{named}");
        for host in [named.clone(), web.to_string()] {
            let head = tokio::time::timeout(patience, upgrade_as(web, &host, &origin))
                .await
                .unwrap();
            assert!(head.starts_with("HTTP/1.1 101"), "{host}: {head}");
        }
        // A name off the local network is still refused.
        let get = "GET / HTTP/1.1\r\nHost: anyway.example.com:8080\r\nConnection: close\r\n\r\n";
        let head = tokio::time::timeout(patience, request(web, get))
            .await
            .unwrap();
        assert!(head.starts_with("HTTP/1.1 4"), "{head}");
        serving.abort();
    });
}

/// F40: an engine that serves no page answers no file, opens its WebSocket to the pages let
/// in as any engine does, and says no page of its own (WebURL empty); one that names where
/// its page is answers its own address with the link there, and says that address.
#[test]
fn an_engine_without_the_page_serves_the_websocket_alone() {
    let d = dir("no-page");
    let core: Shared = Arc::new(Mutex::new(Core::open(
        Store::at(d.0.join("patch.toml")),
        None,
        "Anyway Route test",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    )));
    let loopback = SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let patience = Duration::from_secs(20);
    let host = "http://169.254.2.20:8080";
    for (extra, status, url) in [
        (&["--no-page"][..], "HTTP/1.1 404", String::new()),
        (&["--page-at", host], "HTTP/1.1 200", format!("{host}/")),
    ] {
        let args = [&["run", "--interface", "127.0.0.1"][..], extra].concat();
        let Some(Command::Run(run)) = parse(&args).unwrap().command else {
            panic!("not run")
        };
        let list = OriginList::with_limit(ORIGIN_LIMIT);
        let (options, _) = run.page(&list, None).unwrap();
        let listening = Listening {
            tcp: loopback,
            web: Some((loopback, options.expect("a web listener"))),
            web_optional: false,
            core_web: None,
            core_web_optional: false,
            core_web_hosts: Vec::new(),
            page: run.page_where(),
            levels: Arc::default(),
        };
        let slot: NotifySlot = Arc::new(Mutex::new(None));
        rt.block_on(async {
                let (running, bound) = start_server(&core, Clock::new(), &listening, &slot, None)
                    .await
                    .expect("binds on loopback");
                let web = bound.web.expect("a web listener");
                assert!(!bound.page_here);
                assert_eq!(lock(&core).web_url(), url, "{extra:?}");
                let mut admit = Admit::new(list.clone(), None, run.allowed_pages());
                admit.set_web(Some(web));
                let serving = tokio::spawn(running);
                let get = format!(
                    "GET / HTTP/1.1\r\nHost: {web}\r\nAccept-Encoding: gzip\r\nConnection: close\r\n\r\n"
                );
                let answer = tokio::time::timeout(patience, request_all(web, &get))
                    .await
                    .unwrap();
                assert!(answer.starts_with(status), "{extra:?}: {answer}");
                assert_eq!(
                    answer.contains(&format!("href=\"{host}/\"")),
                    !url.is_empty(),
                    "{answer}"
                );
                for path in ["/page.mjs", "/anyway_control_web_bg.wasm", "/version.json"] {
                    let get = format!(
                        "GET {path} HTTP/1.1\r\nHost: {web}\r\nAccept-Encoding: gzip\r\nConnection: close\r\n\r\n"
                    );
                    let head = tokio::time::timeout(patience, request(web, &get))
                        .await
                        .unwrap();
                    assert!(head.starts_with("HTTP/1.1 404"), "{path}: {head}");
                }
                // The page of the machine named may open the WebSocket; with --no-page, only
                // the pages DNS-SD finds (none here), so that one is refused.
                let head = tokio::time::timeout(patience, upgrade(web, host))
                    .await
                    .unwrap();
                let want = if url.is_empty() { "HTTP/1.1 403" } else { "HTTP/1.1 101" };
                assert!(head.starts_with(want), "{extra:?}: {head}");
                // A controller that is no browser page (no Origin) is let in, as on any engine.
                let plain = format!(
                    "GET / HTTP/1.1\r\nHost: {web}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
                     Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
                );
                let head = tokio::time::timeout(patience, request(web, &plain))
                    .await
                    .unwrap();
                assert!(head.starts_with("HTTP/1.1 101"), "{extra:?}: {head}");
                serving.abort();
            });
    }
}

/// F40: the page built in is gzipped only, but for its index; with it, what the engine
/// says it serves.
#[cfg(feature = "page")]
#[test]
fn the_page_built_in_is_served_gzipped_with_the_engines_version() {
    let d = dir("gzip-only");
    let core: Shared = Arc::new(Mutex::new(Core::open(
        Store::at(d.0.join("patch.toml")),
        None,
        "Anyway Route test",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    )));
    let Some(Command::Run(run)) = parse(&["run", "--interface", "127.0.0.1"]).unwrap().command
    else {
        panic!("not run")
    };
    let list = OriginList::with_limit(ORIGIN_LIMIT);
    let (options, _) = run.page(&list, None).unwrap();
    let loopback = SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0));
    let listening = Listening {
        tcp: loopback,
        web: Some((loopback, options.unwrap())),
        web_optional: false,
        core_web: None,
        core_web_optional: false,
        core_web_hosts: Vec::new(),
        page: run.page_where(),
        levels: Arc::default(),
    };
    let slot: NotifySlot = Arc::new(Mutex::new(None));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let (running, bound) = start_server(&core, Clock::new(), &listening, &slot, None)
            .await
            .expect("binds on loopback");
        let web = bound.web.expect("a web listener");
        assert!(bound.page_here);
        let serving = tokio::spawn(running);
        let patience = Duration::from_secs(20);
        let get = |path: &str, gzip: bool| {
            let accept = if gzip {
                "Accept-Encoding: gzip\r\n"
            } else {
                ""
            };
            format!("GET {path} HTTP/1.1\r\nHost: {web}\r\n{accept}Connection: close\r\n\r\n")
        };
        for (path, gzip, status) in [
            ("/", true, "HTTP/1.1 200"),
            ("/", false, "HTTP/1.1 200"),
            ("/page.mjs", true, "HTTP/1.1 200"),
            ("/page.mjs", false, "HTTP/1.1 406"),
            ("/anyway_control_web_bg.wasm", true, "HTTP/1.1 200"),
            ("/anyway_control_web_rest.wasm", true, "HTTP/1.1 200"),
            ("/anyway_control_web_rest.wasm", false, "HTTP/1.1 406"),
            ("/version.json", false, "HTTP/1.1 200"),
        ] {
            let head = tokio::time::timeout(patience, request(web, &get(path, gzip)))
                .await
                .unwrap();
            assert!(head.starts_with(status), "{path} gzip {gzip}: {head}");
            if path.ends_with(".wasm") && gzip {
                assert!(
                    head.contains("Content-Type: application/wasm\r\n"),
                    "{head}"
                );
                assert!(head.contains("Content-Encoding: gzip\r\n"), "{head}");
            }
        }
        let version =
            tokio::time::timeout(patience, request_all(web, &get("/version.json", false)))
                .await
                .unwrap();
        let body = version.split("\r\n\r\n").nth(1).unwrap_or_default();
        assert_eq!(
            body,
            format!(
                "{{\"engine\":\"{}\",\"page\":\"{}\"}}\n",
                env!("CARGO_PKG_VERSION"),
                page::page_id(page::EMBEDDED).expect("the build's ID")
            )
        );
        serving.abort();
    });
}

#[test]
fn the_engines_txt_keys_are_its_identity_state_and_firmware() {
    let d = dir("txt-keys");
    let mut core = Core::open(
        Store::at(d.0.join("patch.toml")),
        None,
        "Anyway Route test",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    );
    core.set_identity(anyway_route::core::core::Identity {
        aid: [9; 16],
        caps: control::ENGINE_CAPS,
    });
    let keys = anyway_keys(&core);
    assert_eq!((keys.aid, keys.place), ([9; 16], 0));
    core.set_place(anyway_route::core::place::Place {
        device_id: [9; 16],
        number: 4,
        ..Default::default()
    });
    assert_eq!(anyway_keys(&core).place, 4);
    assert_eq!(keys.caps, control::ENGINE_CAPS);
    assert_eq!(keys.st, 0);
    // major.minor.build, build from ANYWAY_BUILD at build time (0 without it).
    assert_eq!(
        keys.fw,
        format!(
            "{}.{}.{}",
            env!("CARGO_PKG_VERSION_MAJOR"),
            env!("CARGO_PKG_VERSION_MINOR"),
            control::build_number()
        )
    );
    assert_eq!(keys.validate(), Ok(()));
    // Pinned: locked.
    let pinned = Core::open(
        Store::at(d.0.join("pinned.toml")).with_mode(anyway_route::core::store::Mode::Pinned),
        None,
        "Anyway Route test",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    );
    assert_eq!(anyway_keys(&pinned).st, 1 << 1);
}

#[test]
fn an_allowed_pages_host_is_taken_from_its_origin() {
    assert_eq!(
        origin_host("http://Studio.example:8080").as_deref(),
        Some("studio.example")
    );
    assert_eq!(
        origin_host("http://198.51.100.7").as_deref(),
        Some("198.51.100.7")
    );
    assert_eq!(
        origin_host("http://[2001:db8::7]:80").as_deref(),
        Some("[2001:db8::7]")
    );
    assert_eq!(
        origin_host("studio.local:65080").as_deref(),
        Some("studio.local")
    );
    assert_eq!(origin_host("http://"), None);
}

#[test]
fn the_device_cores_listener_lets_in_local_pages_and_the_allowed_ones() {
    let d = dir("core-web-allow");
    let core: Shared = Arc::new(Mutex::new(Core::open(
        Store::at(d.0.join("patch.toml")),
        None,
        "Anyway Route test",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    )));
    let loopback = SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0));
    let listening = Listening {
        tcp: loopback,
        web: None,
        web_optional: false,
        core_web: Some(loopback),
        core_web_optional: false,
        core_web_hosts: ["http://studio.example:8080"]
            .iter()
            .filter_map(|o| origin_host(o))
            .collect(),
        page: Page::Here,
        levels: Arc::default(),
    };
    let slot: NotifySlot = Arc::new(Mutex::new(None));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let (running, bound) = start_server(&core, Clock::new(), &listening, &slot, None)
            .await
            .expect("binds on loopback");
        let ws = bound.core_web.expect("the device core's listener");
        let serving = tokio::spawn(running);
        let patience = Duration::from_secs(20);
        let host = ws.to_string();
        for (origin, let_in) in [
            ("http://studio.local:8080", true),
            ("http://studio.example:8080", true),
            ("http://elsewhere.example", false),
        ] {
            let head = tokio::time::timeout(patience, upgrade_as(ws, &host, origin))
                .await
                .unwrap();
            assert_eq!(head.starts_with("HTTP/1.1 101"), let_in, "{origin}: {head}");
        }
        serving.abort();
    });
}

#[test]
fn the_web_listener_lets_in_the_pages_of_engines_found_and_no_other() {
    let d = dir("origins");
    let core: Shared = Arc::new(Mutex::new(Core::open(
        Store::at(d.0.join("patch.toml")),
        None,
        "Anyway Route test",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    )));
    let loopback = SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0));
    let list = OriginList::with_limit(ORIGIN_LIMIT);
    let listening = Listening {
        tcp: loopback,
        web: Some((loopback, Run::web_options(page::EMBEDDED, &list))),
        web_optional: false,
        core_web: None,
        core_web_optional: false,
        core_web_hosts: Vec::new(),
        page: Page::Here,
        levels: Arc::default(),
    };
    let slot: NotifySlot = Arc::new(Mutex::new(None));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let (running, bound) = start_server(&core, Clock::new(), &listening, &slot, None)
            .await
            .expect("binds on loopback");
        let web = bound.web.expect("a web listener");
        assert_eq!(lock(&core).web_url(), format!("http://{web}/"));
        let serving = tokio::spawn(running);
        let patience = Duration::from_secs(20);
        let answer = |origin: String| async move {
            tokio::time::timeout(patience, upgrade(web, &origin))
                .await
                .expect("in time")
        };
        // Another engine found by DNS-SD serves a page at 127.0.0.2:8080.
        let found = dnssd::Origins {
            list: vec!["http://127.0.0.2:8080".into()],
            ..Default::default()
        };
        let said = set_origins(&list, &known_origins(web, None, false), &found);
        assert!(said.is_empty(), "{said:?}");
        // This engine's own page, and the engine's found: let in.
        for origin in [format!("http://{web}"), "http://127.0.0.2:8080".into()] {
            let head = answer(origin.clone()).await;
            assert!(head.starts_with("HTTP/1.1 101"), "{origin}: {head}");
        }
        // A page of the local network that no engine announced (a router's), one from the
        // internet, one not over http: refused.
        for origin in [
            "http://192.168.1.1",
            "http://localhost:8080",
            "http://example.com",
            "https://localhost:8080",
            "null",
        ] {
            let head = answer(origin.into()).await;
            assert!(head.starts_with("HTTP/1.1 403"), "{origin}: {head}");
        }
        // The engine leaves: its page is refused from then on.
        set_origins(
            &list,
            &known_origins(web, None, false),
            &dnssd::Origins::default(),
        );
        let head = answer("http://127.0.0.2:8080".into()).await;
        assert!(head.starts_with("HTTP/1.1 403"), "{head}");
        serving.abort();
    });
}

#[test]
fn the_known_origins_come_first_and_a_full_list_or_a_bad_entry_is_said() {
    let web: SocketAddr = "192.0.2.10:8080".parse().unwrap();
    assert_eq!(
        known_origins(web, Some("studio"), true),
        [
            "http://anyway.local:8080",
            "http://192.0.2.10:8080",
            "http://studio.local:8080"
        ]
    );
    assert_eq!(
        known_origins(web, Some("studio"), false),
        ["http://192.0.2.10:8080", "http://studio.local:8080"]
    );
    let list = OriginList::with_limit(4);
    let found = dnssd::Origins {
        list: vec![
            "http://192.0.2.20:8080".into(),
            "http://192.0.2.21:8080".into(),
            "http://bad name.local:8080".into(),
        ],
        skipped: vec!["ストゥディオ.local (of \"Wide\")".into()],
        refused: vec!["http://attacker.example:8080 (of \"Public\")".into()],
    };
    let said = set_origins(&list, &known_origins(web, Some("studio"), true), &found);
    assert!(list.contains("http://anyway.local:8080") && list.contains("http://192.0.2.20:8080"));
    assert_eq!(list.len(), 4);
    assert_eq!(
            said,
            [
                "web: the list of engine pages let in is full (4); left out: http://192.0.2.21:8080".to_string(),
                "web: not an origin of a page, left out: \"http://bad name.local:8080\"".to_string(),
                "web: a name that is not ASCII is left out (no IDNA conversion): ストゥディオ.local (of \"Wide\")".to_string(),
                "web: not on the local network, left out: http://attacker.example:8080 (of \"Public\")".to_string(),
            ]
        );
}

#[test]
fn the_pages_let_in_follow_the_port_bound_and_anyway_local_only_while_it_is_held() {
    let list = OriginList::with_limit(ORIGIN_LIMIT);
    let mut admit = Admit::new(list.clone(), Some("studio".into()), Vec::new());
    // --web 0: the port the system gave, not 0.
    admit.set_web(Some("127.0.0.1:41234".parse().unwrap()));
    assert!(list.contains("http://127.0.0.1:41234"));
    assert!(list.contains("http://studio.local:41234"));
    assert!(!list.contains("http://127.0.0.1:0"));
    // Not held by this engine, no holder found: not let in.
    assert!(!list.contains("http://anyway.local:8080"));
    admit.set_anyway_local(true);
    assert!(list.contains("http://anyway.local:8080"));
    admit.set_anyway_local(false);
    assert!(!list.contains("http://anyway.local:8080"));
    // Started again on another port: the new one, not the old.
    admit.set_web(Some("127.0.0.1:41235".parse().unwrap()));
    assert!(list.contains("http://127.0.0.1:41235"));
    assert!(!list.contains("http://127.0.0.1:41234"));
}

#[test]
fn a_page_found_off_the_local_network_is_said_once() {
    let list = OriginList::with_limit(ORIGIN_LIMIT);
    let mut admit = Admit::new(list.clone(), None, Vec::new());
    admit.set_web(Some("127.0.0.1:8080".parse().unwrap()));
    let public = dnssd::Origins {
        list: vec!["http://127.0.0.2:8080".into()],
        refused: vec!["http://attacker.example:8080 (of \"Public\")".into()],
        ..Default::default()
    };
    let line =
        "web: not on the local network, left out: http://attacker.example:8080 (of \"Public\")";
    assert_eq!(admit.set_found(public.clone()), [line]);
    assert!(!list.contains("http://attacker.example:8080"));
    // Found again, and other changes: not said again.
    assert!(admit.set_found(public.clone()).is_empty());
    assert!(admit.set_anyway_local(true).is_empty());
    let more = dnssd::Origins {
        list: vec!["http://127.0.0.3:8080".into()],
        ..public
    };
    assert!(admit.set_found(more).is_empty());
}

#[test]
fn the_page_is_on_by_default_on_port_8080_and_web_and_no_web_change_it() {
    let base = ["run", "--interface", "192.0.2.10"];
    let with = |extra: &[&str]| parse(&[&base[..], extra].concat());
    let Some(Command::Run(plain)) = with(&[]).unwrap().command else {
        panic!("not run")
    };
    assert_eq!(plain.web_port(), Some(DEFAULT_WEB_PORT));
    assert_eq!(DEFAULT_WEB_PORT, 8080);
    assert!(plain.web_is_default());
    let (options, lines) = plain.page(&OriginList::new(), None).unwrap();
    let options = options.expect("a web listener");
    assert_eq!(options.origin_policy, OriginPolicy::Listed);
    if cfg!(feature = "page") {
        assert_eq!(
            options.files.len(),
            page::EMBEDDED.len() + 1,
            "the page built in, and what the engine says it serves"
        );
        assert_eq!(lines, ["page: the routing page built into this program"]);
    } else {
        // Built without a page: as with --no-page, and said so.
        assert_eq!(plain.page_where(), Page::None);
        assert!(options.files.is_empty());
        assert_eq!(
                lines,
                ["page: none is built into this program (--page <dir> serves one): only AES70 over WebSocket on its web port, for the pages other engines serve"]
            );
    }

    let Some(Command::Run(web)) = with(&["--web", "9000"]).unwrap().command else {
        panic!("not run")
    };
    assert_eq!((web.web_port(), web.web_is_default()), (Some(9000), false));

    let Some(Command::Run(off)) = with(&["--no-web"]).unwrap().command else {
        panic!("not run")
    };
    assert_eq!(off.web_port(), None);
    let (options, lines) = off.page(&OriginList::new(), None).unwrap();
    assert!(options.is_none(), "no web listener");
    assert_eq!(lines, ["web: off (--no-web): no routing page"]);
    assert!(with(&["--no-web", "--web", "9000"]).is_err());
    assert!(with(&["--no-web", "--page", "somewhere"]).is_err());

    let Some(Command::Run(missing)) = with(&["--page", "/no/such/page/dir"]).unwrap().command
    else {
        panic!("not run")
    };
    let e = missing.page(&OriginList::new(), None).expect_err("refused");
    assert!(e.starts_with("--page: cannot read "), "{e}");
}

#[cfg(feature = "page")]
#[test]
fn the_page_served_carries_what_the_engine_says_it_serves() {
    let Some(Command::Run(plain)) = parse(&["run", "--interface", "192.0.2.10"])
        .unwrap()
        .command
    else {
        panic!("not run")
    };
    assert_eq!(plain.page_where(), Page::Here);
    let (files, _) = plain.page_files().unwrap();
    let files = files.unwrap();
    assert_eq!(files.len(), page::EMBEDDED.len() + 1);
    let v = files
        .iter()
        .find(|f| f.path == page::VERSION_PATH)
        .expect("version.json");
    let text = std::str::from_utf8(v.bytes).unwrap();
    assert!(
        text.starts_with(&format!(
            "{{\"engine\":\"{}\",\"page\":\"",
            env!("CARGO_PKG_VERSION")
        )),
        "{text}"
    );
    // Made once: an engine started again serves the same table.
    let (again, _) = plain.page_files().unwrap();
    assert!(std::ptr::eq(files, again.unwrap()));
}

#[test]
fn no_page_serves_the_websocket_alone_and_page_at_points_to_another_machine() {
    let base = ["run", "--interface", "192.0.2.10"];
    let with = |extra: &[&str]| parse(&[&base[..], extra].concat());
    let run = |extra: &[&str]| match with(extra).unwrap().command {
        Some(Command::Run(r)) => r,
        _ => panic!("not run"),
    };

    let none = run(&["--no-page"]);
    assert_eq!(none.page_where(), Page::None);
    assert!(!none.serves_page(), "not announced as a page host");
    assert_eq!(run(&[]).serves_page(), cfg!(feature = "page"));
    assert!(!run(&["--no-web"]).serves_page());
    assert_eq!(
        none.web_port(),
        Some(DEFAULT_WEB_PORT),
        "the listener stays"
    );
    let (options, lines) = none.page(&OriginList::new(), None).unwrap();
    let options = options.expect("a web listener, for the WebSocket");
    assert!(options.files.is_empty(), "no file is served");
    assert_eq!(options.origin_policy, OriginPolicy::Listed);
    assert_eq!(
            lines,
            ["page: none (--no-page): this engine serves only AES70 over WebSocket on its web port, for the pages other engines serve"]
        );
    assert!(none.allowed_pages().is_empty());

    let at = run(&[
        "--page-at",
        "http://169.254.2.20:8080",
        "--allow-page",
        "http://192.0.2.30:8080",
    ]);
    assert_eq!(
        at.page_where(),
        Page::At("http://169.254.2.20:8080/".into())
    );
    assert!(!at.serves_page());
    assert_eq!(
        at.allowed_pages(),
        ["http://192.0.2.30:8080", "http://169.254.2.20:8080"],
        "the page's origin is let in, after the ones given"
    );
    // No pairing code is added to a page that is not here.
    let pairing = Some(("Desk", "192.0.2.10:65000".parse().unwrap()));
    let (options, lines) = at.page(&OriginList::new(), pairing).unwrap();
    let files = options.expect("a web listener").files;
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "/index.html");
    assert!(std::str::from_utf8(files[0].bytes)
        .unwrap()
        .contains("href=\"http://169.254.2.20:8080/\""));
    assert_eq!(
            lines,
            ["page: served by another machine, at http://169.254.2.20:8080/ (--page-at): this engine serves only AES70 over WebSocket on its web port, and lets that page in"]
        );
    let (_, lines) = run(&["--page-at", "http://203.0.113.9/"])
        .page(&OriginList::new(), None)
        .unwrap();
    assert!(
        lines[0].ends_with("can control this engine"),
        "off the local network: warned: {lines:?}"
    );

    for bad in [
        &["--no-page", "--no-web"][..],
        &["--no-page", "--page", "somewhere"],
        &["--page-at", "http://192.0.2.20:8080", "--no-web"],
        &["--page-at", "http://192.0.2.20:8080", "--page", "somewhere"],
        &["--page-at", "https://192.0.2.20/"],
        &["--page-at", "192.0.2.20:8080"],
    ] {
        assert!(with(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn the_web_url_is_where_the_page_is() {
    let web = Some("192.0.2.10:8080".parse().unwrap());
    assert_eq!(web_url(web, &Page::Here), "http://192.0.2.10:8080/");
    assert_eq!(web_url(web, &Page::None), "");
    assert_eq!(
        web_url(web, &Page::At("http://192.0.2.20:8080/".into())),
        "http://192.0.2.20:8080/"
    );
    assert_eq!(web_url(None, &Page::Here), "");
}

#[test]
fn allow_page_takes_well_formed_origins_and_may_be_repeated() {
    let base = ["run", "--interface", "127.0.0.1"];
    let with = |extra: &[&str]| parse(&[&base[..], extra].concat());
    let Some(Command::Run(two)) = with(&[
        "--allow-page",
        "http://127.0.0.1:41000",
        "--allow-page",
        "http://studio.local:8080",
    ])
    .unwrap()
    .command
    else {
        panic!("not run")
    };
    assert_eq!(
        two.allow_page,
        ["http://127.0.0.1:41000", "http://studio.local:8080"]
    );
    for bad in [
        "not an origin",
        "http://127.0.0.1:41000/page",
        "ftp://127.0.0.1",
    ] {
        assert!(with(&["--allow-page", bad]).is_err(), "{bad}");
    }
    assert!(with(&["--no-web", "--allow-page", "http://127.0.0.1:41000"]).is_err());
}

#[test]
fn each_page_allowed_is_said_and_one_off_the_local_network_with_a_warning() {
    let allowed = [
        "http://127.0.0.1:41000".to_string(),
        "http://[::1]:41000".to_string(),
        "http://Studio.local:8080".to_string(),
        "http://169.254.2.20:8080".to_string(),
        "http://attacker.example:8080".to_string(),
        "http://203.0.113.9".to_string(),
    ];
    let lines = allow_page_lines(&allowed);
    assert_eq!(lines.len(), allowed.len());
    for (line, origin) in lines.iter().zip(&allowed) {
        assert!(
            line.starts_with(&format!(
                "web: also letting in pages from {origin} (--allow-page)"
            )),
            "{line}"
        );
    }
    for line in &lines[..4] {
        assert!(!line.contains("warning"), "{line}");
    }
    for line in &lines[4..] {
        assert!(
            line.ends_with(
                "; warning: its host is not on the local network, so a page served there \
                     (from the internet, say) can control this engine"
            ),
            "{line}"
        );
    }
}

#[test]
fn the_pages_allowed_on_the_command_line_stay_listed_whatever_dns_sd_finds() {
    let list = OriginList::with_limit(ORIGIN_LIMIT);
    let allowed = vec!["http://127.0.0.1:41000".to_string()];
    let mut admit = Admit::new(list.clone(), None, allowed);
    admit.set_web(Some("127.0.0.1:41001".parse().unwrap()));
    assert!(list.contains("http://127.0.0.1:41000"));
    admit.set_found(dnssd::Origins {
        list: vec!["http://127.0.0.3:8080".into()],
        ..Default::default()
    });
    admit.set_anyway_local(true);
    admit.set_found(dnssd::Origins::default());
    admit.set_web(Some("127.0.0.1:41002".parse().unwrap()));
    assert!(list.contains("http://127.0.0.1:41000"));
    assert!(!list.contains("http://127.0.0.3:8080"));
}

#[test]
fn the_web_url_is_the_page_address_as_bound() {
    assert_eq!(page_url(None), "");
    assert_eq!(
        page_url(Some("192.0.2.10:8080".parse().unwrap())),
        "http://192.0.2.10:8080/"
    );
    assert_eq!(
        page_url(Some("0.0.0.0:8080".parse().unwrap())),
        "",
        "bound to every interface: no one address to give"
    );
}

#[test]
fn the_web_line_says_the_page_and_its_websocket() {
    let d = dir("web-line");
    let path = d.0.join("patch.toml");
    let core: Shared = Arc::new(Mutex::new(Core::open(
        Store::at(path.clone()),
        None,
        "Anyway Route test",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    )));
    let bound = Bound {
        tcp: "192.0.2.10:65000".parse().unwrap(),
        web: Some("192.0.2.10:8080".parse().unwrap()),
        core_web: None,
        page_here: true,
    };
    let lines = describe_lines(&core, &path, bound, Some("studio"));
    assert_eq!(
            lines[1],
            "AES70: 192.0.2.10:65000 (control is open to everyone on this network: any controller that reaches the engine can change it)"
        );
    assert_eq!(
        lines[3],
        "web: http://studio.local:8080/ (the routing page, by this computer's name)"
    );
    assert_eq!(
            lines[4],
            "web: http://192.0.2.10:8080/ (the routing page by address; AES70 over WebSocket at ws://192.0.2.10:8080/)"
        );
    // No name known: the address only. Bound to every interface: the name only.
    let lines = describe_lines(&core, &path, bound, None);
    assert!(
        lines[3].starts_with("web: http://192.0.2.10:8080/ "),
        "{lines:?}"
    );
    // No page here (--no-page, --page-at): the WebSocket alone is said.
    let bare = Bound {
        page_here: false,
        ..bound
    };
    let lines = describe_lines(&core, &path, bare, Some("studio"));
    assert_eq!(
        lines[3],
        "web: AES70 over WebSocket at ws://192.0.2.10:8080/ (no routing page here)"
    );
    assert!(
        !lines.iter().any(|l| l.contains("the routing page")),
        "{lines:?}"
    );
    let every = Bound {
        web: Some("0.0.0.0:8080".parse().unwrap()),
        ..bound
    };
    let lines = describe_lines(&core, &path, every, Some("studio"));
    assert_eq!(
        lines[3],
        "web: http://studio.local:8080/ (the routing page, by this computer's name)"
    );
    assert_eq!(
        lines[4],
        "web: on port 8080 of every interface (AES70 over WebSocket there too)"
    );
}

/// On Windows, the name is the DNS host name, as `hostname` prints it (not the NetBIOS
/// `COMPUTERNAME`).
#[cfg(windows)]
#[test]
fn the_windows_name_is_the_dns_host_name() {
    let printed = std::process::Command::new("hostname").output().unwrap();
    let printed = String::from_utf8(printed.stdout).unwrap();
    assert_eq!(host_name().as_deref(), Some(printed.trim()));
}

#[test]
fn the_name_for_the_link_is_the_hosts_first_label_if_multicast_dns_can_carry_it() {
    assert_eq!(local_name(Some("studio\n")), Some("studio".into()));
    assert_eq!(
        local_name(Some("Studio-2.example.org")),
        Some("studio-2".into())
    );
    assert_eq!(local_name(Some("studio.local")), Some("studio".into()));
    for none in [
        None,
        Some(""),
        Some("  "),
        Some("my studio"),
        Some("-x"),
        Some("x_y"),
    ] {
        assert_eq!(local_name(none), None, "{none:?}");
    }
    assert_eq!(
        local_name(Some(&"a".repeat(64))),
        None,
        "longer than a label"
    );
}

#[test]
fn a_taken_default_web_port_is_said_and_the_engine_goes_on_without_the_page() {
    let d = dir("web-taken");
    let path = d.0.join("patch.toml");
    let core: Shared = Arc::new(Mutex::new(Core::open(
        Store::at(path.clone()),
        None,
        "Anyway Route test",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    )));
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let web = taken.local_addr().unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
            let mut listening = Listening {
                tcp: "127.0.0.1:0".parse().unwrap(),
                web: Some((web, Run::web_options(page::EMBEDDED, &OriginList::new()))),
                web_optional: true,
                core_web: None,
                core_web_optional: false,
            core_web_hosts: Vec::new(),
            page: Page::Here,
                levels: Arc::default(),
            };
            let slot: NotifySlot = Arc::new(Mutex::new(None));
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let started = bind_and_report(
                &core,
                Clock::new(),
                &mut listening,
                &path,
                Vec::new(),
                (&slot, None),
                None,
                (&mut out, &mut err),
            )
            .await;
            assert!(started.is_ok(), "goes on: {:?}", started.err());
            let out = String::from_utf8(out).unwrap();
            let want = format!(
                "web: port {} of 127.0.0.1 is taken, so the routing page is not served (--web <port> to choose another, --no-web to say none)",
                web.port()
            );
            assert!(out.contains(&want), "{out}");
            assert!(!out.contains("web: http://"), "{out}");
            assert!(listening.web.is_none(), "restarts go on without it");
            assert_eq!(lock(&core).web_url(), "");
        });
}

#[test]
fn dns_server_needs_a_domain() {
    let base = ["run", "--interface", "192.0.2.10"];
    let with = |extra: &[&str]| parse(&[&base[..], extra].concat());
    assert!(with(&["--dns-server", "192.0.2.1:53"]).is_err());
    assert!(with(&["--dns-domain", "example.test"]).is_err());
    let cli = with(&[
        "--dns-server",
        "192.0.2.1:53",
        "--dns-domain",
        "example.test",
    ])
    .unwrap();
    let Some(Command::Run(run)) = cli.command else {
        panic!("not run")
    };
    assert!(matches!(run.lookup(), Lookup::Dns { .. }));
}

#[test]
fn a_control_character_in_a_history_line_is_not_printed() {
    let mut history = anyway_route::core::history::History::new(None);
    let e = history
        .add(0, 1, "renamed to x\n00:00:00 [engine] forged\x1b[2J")
        .unwrap()
        .clone();
    let printed = format_line(e.time.epoch_ms(), e.endpoint, &e.line);
    assert!(!printed.chars().any(char::is_control), "{printed:?}");
}

#[test]
fn the_device_is_the_one_given_else_the_one_the_patch_names() {
    assert_eq!(device_to_open(None, None), None);
    assert_eq!(
        device_to_open(None, Some("Stored")).as_deref(),
        Some("Stored")
    );
    assert_eq!(
        device_to_open(Some("Given"), Some("Stored")).as_deref(),
        Some("Given")
    );
    assert_eq!(
        device_to_open(Some("Given"), None).as_deref(),
        Some("Given")
    );
}

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn dir(tag: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("anyway-route-cli-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

#[test]
fn a_device_given_that_differs_from_the_patch_is_saved_with_a_line() {
    let d = dir("device");
    let path = d.0.join("patch.toml");
    let open = |device: Option<&str>| -> Shared {
        Arc::new(Mutex::new(Core::open(
            Store::at(path.clone()),
            None,
            "Anyway Route test",
            device,
            vec!["Out 1".into()],
            true,
            0,
            1_000,
        )))
    };
    let core = open(Some("Stored"));
    drop(core);
    assert_eq!(stored_device(&path).as_deref(), Some("Stored"));
    let core = open(None);
    adopt_device(&core, None, 2_000);
    assert_eq!(
        lock(&core).patch().device.as_deref(),
        Some("Stored"),
        "kept"
    );
    adopt_device(&core, Some("Given"), 2_000);
    assert_eq!(stored_device(&path).as_deref(), Some("Given"));
    let newest = lock(&core).history().newest(1);
    assert!(newest[0].line.contains("Given"), "{newest:?}");
}

#[test]
fn the_log_is_beside_the_patch() {
    assert_eq!(
        log_path(std::path::Path::new("/x/studio.toml")),
        PathBuf::from("/x/studio.log")
    );
}

#[tokio::test]
async fn a_server_that_stops_is_said_and_served_again_until_it_listens() {
    let said = Arc::new(Mutex::new(Vec::<String>::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let tries = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let failed: Running = Box::pin(async { Err(std::io::Error::other("the listener failed")) });
    let start = {
        let tries = tries.clone();
        move || {
            let n = tries.fetch_add(1, Ordering::SeqCst);
            async move {
                if n < 2 {
                    Err(std::io::Error::other("address in use"))
                } else {
                    Ok(Box::pin(std::future::pending()) as Running)
                }
            }
        }
    };
    let say = {
        let said = said.clone();
        move |line: Line| said.lock().unwrap().push(line.to_string())
    };
    let addr = SocketAddr::from(([192, 0, 2, 10], 65000)).to_string();
    let serving = tokio::spawn(keep_serving(
        failed,
        start,
        say,
        stop.clone(),
        addr.clone(),
        Duration::from_millis(10),
    ));
    tokio::time::sleep(Duration::from_millis(300)).await;
    let lines = said.lock().unwrap().clone();
    assert_eq!(tries.load(Ordering::SeqCst), 3, "{lines:?}");
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines[0].contains("AES70 server stopped") && lines[0].contains("the listener failed"));
    assert!(lines[1].contains("address in use"));
    assert!(lines[2].contains("back") && lines[2].contains("192.0.2.10:65000"));
    assert!(!serving.is_finished(), "serving on");
    serving.abort();

    // Asked to stop, it ends at once and says nothing more.
    let said = Arc::new(Mutex::new(Vec::<String>::new()));
    stop.store(true, Ordering::SeqCst);
    let ended: Running = Box::pin(async { Ok(()) });
    let say = {
        let said = said.clone();
        move |line: Line| said.lock().unwrap().push(line.to_string())
    };
    keep_serving(
        ended,
        || async { Ok(Box::pin(std::future::pending()) as Running) },
        say,
        stop,
        addr,
        Duration::from_millis(10),
    )
    .await;
    assert!(said.lock().unwrap().is_empty());
}

#[test]
fn the_page_serves_the_pairing_code_beside_its_files_unless_on_loopback() {
    let at: SocketAddr = "192.0.2.10:65000".parse().unwrap();
    let (files, link) = with_pairing(page::EMBEDDED, "Desk", at).expect("a code");
    assert_eq!(link, "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000");
    assert_eq!(files.len(), page::EMBEDDED.len() + 1);
    let svg = files
        .iter()
        .find(|f| f.path == pair::SVG_PATH)
        .expect("/pair.svg");
    assert_eq!(svg.content_type, "image/svg+xml");
    assert!(svg.bytes.starts_with(b"<svg "));
    // Made again (a new address): the old code is replaced, not served twice.
    let (again, _) = with_pairing(files, "Desk", at).unwrap();
    assert_eq!(again.len(), files.len());
    assert!(with_pairing(page::EMBEDDED, "Desk", "127.0.0.1:65000".parse().unwrap()).is_none());
}

#[test]
fn pair_takes_the_runs_interface_and_port() {
    let cli = Cli::try_parse_from([
        "anyway-route",
        "pair",
        "--interface",
        "192.0.2.10",
        "--port",
        "65010",
        "--name",
        "Desk",
    ])
    .unwrap();
    let Some(Command::Pair(p)) = cli.command else {
        panic!("pair")
    };
    assert_eq!(
        p.interface,
        InterfaceArg::Address(Ipv4Addr::new(192, 0, 2, 10))
    );
    assert_eq!(
        (p.port, p.name.as_deref(), p.invert),
        (65010, Some("Desk"), false)
    );
}

#[test]
fn pair_takes_only_a_dynamic_port() {
    let at = |port: &str| Cli::try_parse_from(["anyway-route", "pair", "--port", port]);
    assert!(at("49152").is_ok() && at("65535").is_ok());
    assert!(at("49151").is_err() && at("8080").is_err() && at("0").is_err());
}

#[test]
fn devices_takes_nothing() {
    assert!(matches!(
        parse(&["devices"]).unwrap().command,
        Some(Command::Devices)
    ));
}

#[test]
fn a_history_line_is_time_id_and_text() {
    // 2026-12-13 05:16:03.386 UTC
    let ms = 1_797_138_963_386;
    assert_eq!(format_line(ms, 1, "receiving"), "05:16:03 [1] receiving");
    assert_eq!(format_line(ms, 0, "started"), "05:16:03 [engine] started");
    assert_eq!(format_line(0, 12, "x"), "00:00:00 [12] x");
}

/// Listen in the browser (lane C): one of the engine's own sends, at `/listen/<origin>/<session>`
/// on the page's listener, as a chunked WAV without an end while the send fills it; one listener
/// at a time; and when the page goes, the ring is given back and the send writes no more for it.
#[test]
fn an_own_send_is_heard_at_listen_until_the_page_goes() {
    use anyway_route::hear::{HearOffer, HearSlot};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let d = dir("listen");
    let core: Shared = Arc::new(Mutex::new(Core::open(
        Store::at(d.0.join("patch.toml")),
        None,
        "Anyway Route test",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    )));
    let listen = anyway_route::listen::Listen::new();
    let offer = HearOffer {
        origin: std::net::Ipv4Addr::new(192, 0, 2, 20),
        session_id: 77,
        name: "Mic".into(),
        rate: 48_000,
        channels: 2,
        generation: 1,
        slot: HearSlot::new(),
    };
    listen.set_offers(std::slice::from_ref(&offer));
    let loopback = SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0));
    let options = WebOptions::new(&[]).private().with_stream(listen_source(
        listen.clone(),
        (core.clone(), Clock::new(), None),
    ));
    let listening = Listening {
        tcp: loopback,
        web: Some((loopback, options)),
        web_optional: false,
        core_web: None,
        core_web_optional: false,
        core_web_hosts: Vec::new(),
        page: Page::Here,
        levels: Arc::default(),
    };
    let slot: NotifySlot = Arc::new(Mutex::new(None));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let (running, bound) = start_server(&core, Clock::new(), &listening, &slot, None)
            .await
            .expect("binds on loopback");
        let web = bound.web.expect("a web listener");
        let serving = tokio::spawn(running);
        // The send's thread, as it fills a packet a millisecond.
        let filling = {
            let slot = offer.slot.clone();
            tokio::spawn(async move {
                let model = anyway_stream::clock::ClockModel::fixed(0, 0);
                let samples = vec![0.5f32; 96];
                let mut p = 0i64;
                loop {
                    slot.put(p * 48, &model, &samples, p + 1);
                    p += 1;
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            })
        };
        let patience = Duration::from_secs(20);
        let get = "GET /listen/192.0.2.20/77?channels=1,2 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
        let mut s = tokio::net::TcpStream::connect(web).await.unwrap();
        s.write_all(get.as_bytes()).await.unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 4096];
        // The head, the WAV's head, and some sound (0.5 is 16384 in 16 bit).
        let sound = 16384i16.to_le_bytes();
        let enough = |got: &[u8]| {
            got.windows(4).any(|w| w == b"data")
                && got.windows(4).any(|w| w == [sound, sound].concat())
        };
        let deadline = std::time::Instant::now() + patience;
        while !enough(&got) {
            assert!(
                std::time::Instant::now() < deadline,
                "no sound in {} bytes",
                got.len()
            );
            let n = tokio::time::timeout(patience, s.read(&mut buf))
                .await
                .expect("the sound comes")
                .unwrap();
            assert_ne!(n, 0, "the stream goes on");
            got.extend_from_slice(&buf[..n]);
        }
        let text = String::from_utf8_lossy(&got).into_owned();
        assert!(text.starts_with("HTTP/1.1 200 OK\r\n"), "{text}");
        assert!(text.contains("Content-Type: audio/wav\r\n"), "{text}");
        assert!(text.contains("Transfer-Encoding: chunked\r\n"), "{text}");
        let wav = got.windows(4).position(|w| w == b"RIFF").unwrap();
        assert_eq!(&got[wav + 4..wav + 8], &[0xFF; 4], "no end");
        assert_eq!(&got[wav + 40..wav + 44], &[0xFF; 4], "no end");
        assert!(listen.taken());
        assert_eq!(offer.slot.users(), 1);
        // Another page: told somebody listens.
        let other = tokio::time::timeout(patience, request(web, get))
            .await
            .unwrap();
        assert!(other.starts_with("HTTP/1.1 409"), "{other}");
        // Not one of the engine's own sends.
        let not = "GET /listen/192.0.2.21/77 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
        let not = tokio::time::timeout(patience, request(web, not))
            .await
            .unwrap();
        assert!(not.starts_with("HTTP/1.1 404"), "{not}");
        // The page goes.
        drop(s);
        tokio::time::timeout(patience, async {
            while listen.taken() || offer.slot.users() != 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the listener ends with the page");
        filling.abort();
        let _ = filling.await;
        // Nobody listens: what the send puts is dropped, nothing kept.
        let last = offer.slot.last_ns();
        offer.slot.put(
            0,
            &anyway_stream::clock::ClockModel::fixed(0, 0),
            &[0.5; 96],
            i64::MAX - 1,
        );
        assert_eq!(offer.slot.last_ns(), last);
        serving.abort();
    });
}

#[test]
fn the_engine_leaves_the_network_after_two_seconds_away_from_the_screen() {
    let mut watch = ConsoleWatch::default();
    assert!(!watch.look(0, Some(false)));
    assert!(!watch.look(1_999, Some(false)));
    assert!(watch.look(2_000, Some(false)));
    // A flicker (a fast switch there and back) is not enough.
    let mut watch = ConsoleWatch::default();
    assert!(!watch.look(0, Some(false)));
    assert!(!watch.look(1_000, Some(true)));
    assert!(!watch.look(2_500, Some(false)));
    assert!(!watch.look(4_000, Some(false)));
    assert!(watch.look(4_500, Some(false)));
    // Unknown (no console to look at): never left for.
    let mut watch = ConsoleWatch::default();
    assert!(!watch.look(0, None));
    assert!(!watch.look(10_000, None));
}

#[test]
fn the_package_agent_is_known_by_its_launchd_label_whatever_its_arguments() {
    // An agent written by an older package (no --wait-for-ports) running this program.
    let Some(Command::Run(run)) = parse(&["run", "--card", "virtual"]).unwrap().command else {
        panic!("run")
    };
    assert!(as_the_agent(&run, Some("audio.anyway.route")));
    assert!(!as_the_agent(&run, None));
    assert!(!as_the_agent(&run, Some("0")));
    assert!(!as_the_agent(&run, Some("com.example.other")));
    let Some(Command::Run(run)) = parse(&["run", "--wait-for-ports"]).unwrap().command else {
        panic!("run")
    };
    assert!(as_the_agent(&run, None));
}

#[test]
fn the_address_is_read_after_the_wait_for_the_screen_not_before() {
    let order = std::cell::RefCell::new(Vec::new());
    let at = Ipv4Addr::new(192, 0, 2, 9);
    let got = start_address::<String>(
        None,
        &mut || {
            order.borrow_mut().push("screen");
            true
        },
        &mut || {
            order.borrow_mut().push("read");
            Ok(Some(at))
        },
    );
    assert_eq!(got, Ok(Some(at)));
    assert_eq!(*order.borrow(), ["screen", "read"]);
    // A stop during the wait: nothing read.
    order.borrow_mut().clear();
    let got = start_address::<String>(None, &mut || false, &mut || {
        order.borrow_mut().push("read");
        Ok(Some(at))
    });
    assert_eq!(got, Ok(None));
    assert!(order.borrow().is_empty());
}

#[test]
fn after_a_wait_for_the_screen_a_named_interface_is_read_again() {
    let at = Ipv4Addr::new(192, 0, 2, 7);
    assert_eq!(resume_address(&InterfaceArg::Name("en0".into()), at), None);
    assert_eq!(resume_address(&InterfaceArg::Address(at), at), Some(at));
}

#[test]
fn at_the_login_window_the_wait_says_nobody_is_at_the_screen() {
    let looks = std::sync::atomic::AtomicUsize::new(0);
    let at = || Some(looks.fetch_add(1, Ordering::SeqCst) >= 2);
    let mut said: Vec<Line> = Vec::new();
    assert!(wait_for_console(
        &at,
        &|| true,
        &AtomicBool::new(false),
        &mut |l| said.push(l),
        &|| {}
    ));
    let said: String = said.iter().map(|l| format!("{l}\n")).collect();
    assert!(said.contains("nobody is at the Mac's screen"), "{said}");
    assert!(!said.contains("another user"), "{said}");
    let leaving = leaving_for_screen(true).to_string();
    assert!(
        leaving.starts_with("nobody is at the Mac's screen"),
        "{leaving}"
    );
    assert!(leaving_for_screen(false)
        .to_string()
        .starts_with("another user"));
}

#[test]
fn the_engine_waits_for_the_screen_before_it_takes_the_network() {
    let looks = std::sync::atomic::AtomicUsize::new(0);
    let at = || {
        let n = looks.fetch_add(1, Ordering::SeqCst);
        Some(n >= 3)
    };
    let stop = AtomicBool::new(false);
    let mut said: Vec<Line> = Vec::new();
    assert!(wait_for_console(
        &at,
        &|| false,
        &stop,
        &mut |l| said.push(l),
        &|| {}
    ));
    let said: String = said.iter().map(|l| format!("{l}\n")).collect();
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(lines.len(), 2, "{said}");
    assert!(
        lines[0].contains("another user is at the Mac's screen"),
        "{said}"
    );
    assert!(lines[1].contains("at the Mac's screen again"), "{said}");
    // At the screen, or not known: no wait, nothing said.
    let mut said: Vec<Line> = Vec::new();
    assert!(wait_for_console(
        &|| Some(true),
        &|| false,
        &stop,
        &mut |l| said.push(l),
        &|| {}
    ));
    assert!(wait_for_console(
        &|| None,
        &|| false,
        &stop,
        &mut |l| said.push(l),
        &|| {}
    ));
    assert!(said.is_empty());
    // A stop ends the wait.
    let stop = AtomicBool::new(true);
    assert!(!wait_for_console(
        &|| Some(false),
        &|| false,
        &stop,
        &mut |_| {},
        &|| {}
    ));
}

#[test]
fn a_port_in_use_is_seen_and_a_free_one_is_not() {
    let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = held.local_addr().unwrap();
    assert_eq!(taken_port(&[at]), Some(at));
    drop(held);
    assert_eq!(taken_port(&[at]), None);
    assert_eq!(
        taken_port(&[SocketAddr::from((Ipv4Addr::LOCALHOST, 0))]),
        None
    );
}

#[test]
fn the_wait_for_a_port_doubles_from_one_second_to_thirty() {
    let mut wait = PORT_WAIT.0;
    let mut waits = vec![wait.as_secs()];
    for _ in 0..6 {
        wait = next_port_wait(wait);
        waits.push(wait.as_secs());
    }
    assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30]);
}

#[test]
fn a_held_port_is_waited_for_said_once_and_the_engine_starts_when_it_is_free() {
    let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = held.local_addr().unwrap();
    let freer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(2_500));
        drop(held);
    });
    let stop = AtomicBool::new(false);
    let mut said: Vec<Line> = Vec::new();
    let started = std::time::Instant::now();
    assert!(wait_for_ports(
        &[at],
        &stop,
        &mut |l| said.push(l),
        &|| None,
        &|| {}
    ));
    assert!(started.elapsed() >= Duration::from_millis(2_500));
    freer.join().unwrap();
    let said: String = said.iter().map(|l| format!("{l}\n")).collect();
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(lines.len(), 2, "said once taken, once free: {said}");
    assert!(lines[0].contains("in use by another program"), "{said}");
    assert!(lines[1].contains("is free"), "{said}");
}

#[test]
fn a_port_is_looked_at_again_at_once_when_this_user_comes_back_to_the_screen() {
    let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = held.local_addr().unwrap();
    let started = std::time::Instant::now();
    let freer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(3_200));
        drop(held);
    });
    // Away until 3.5 s, then back: waits of 1 and 2 s, then the next (4 s) is cut short.
    let at_screen = move || Some(started.elapsed() >= Duration::from_millis(3_500));
    let stop = AtomicBool::new(false);
    assert!(wait_for_ports(
        &[at],
        &stop,
        &mut |_| {},
        &at_screen,
        &|| {}
    ));
    freer.join().unwrap();
    assert!(
        started.elapsed() < Duration::from_millis(5_000),
        "{:?}: not looked at again on coming back",
        started.elapsed()
    );
}

#[test]
fn a_stop_ends_the_wait_for_a_port() {
    let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = held.local_addr().unwrap();
    let stop = AtomicBool::new(true);
    let mut said: Vec<Line> = Vec::new();
    assert!(!wait_for_ports(
        &[at],
        &stop,
        &mut |l| said.push(l),
        &|| None,
        &|| {}
    ));
    drop(held);
}
