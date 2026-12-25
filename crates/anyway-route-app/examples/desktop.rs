// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A whole shell in a terminal: what `desktop::App` says, printed, and what is typed handed
//! back. It finds the engines on this network and watches them.
//!
//! `cargo run -p anyway-route-app --features desktop --example desktop -- [--state FOLDER]
//! [--engine ADDRESS] [--loopback]`; then type the number of an engine, `yes` for what is
//! offered, `history`, or an address. End of input, or `quit`, ends it.

use std::io::BufRead;
use std::sync::{mpsc, Arc};

use anyway_route_app::desktop::{App, Config, Shown, View};
use anyway_route_app::words;

/// What wakes the shell: the app, or the person.
enum Wake {
    Changed,
    Typed(String),
    End,
}

fn main() -> Result<(), String> {
    let mut config = Config {
        state_dir: std::env::temp_dir().join("anyway-desktop-example"),
        ..Config::default()
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--state" => config.state_dir = args.next().ok_or("--state FOLDER")?.into(),
            "--engine" => config.engine = Some(args.next().ok_or("--engine ADDRESS")?),
            "--loopback" => config.loopback = true,
            _ => return Err("[--state FOLDER] [--engine ADDRESS] [--loopback]".into()),
        }
    }
    let (tell, told) = mpsc::channel();
    let typed = tell.clone();
    // A window would post this to its UI thread.
    let app = App::start(config, Arc::new(move || drop(tell.send(Wake::Changed))))?;
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let _ = typed.send(Wake::Typed(line.trim().to_string()));
        }
        let _ = typed.send(Wake::End);
    });
    let mut before = None;
    loop {
        let shown = app.shown();
        if before.as_ref() != Some(&shown) {
            draw(&shown);
        }
        for n in app.notices() {
            println!("\n*** {}\n    {}\n", n.title, n.body);
        }
        match told.recv() {
            Err(_) | Ok(Wake::End) => break,
            Ok(Wake::Changed) => {}
            Ok(Wake::Typed(line)) => match (line.as_str(), &shown.view) {
                ("quit", _) => break,
                ("history", _) => {
                    for e in app.history(20) {
                        println!("  {} {:?} {} {}", e.at / 1000, e.kind, e.name, e.text);
                    }
                }
                (
                    "yes",
                    View::Say {
                        offer: Some((id, _)),
                        ..
                    },
                ) => app.choose(id),
                (text, _) => {
                    let n: Option<usize> = text.parse().ok();
                    let picked = n.and_then(|n| shown.engines.get(n.checked_sub(1)?));
                    if let Some(e) = picked {
                        app.choose(&e.id);
                    } else if let Err(why) = app.choose_address(text) {
                        println!("{why}");
                    }
                }
            },
        }
        before = Some(shown);
    }
    println!("{}", words::QUIT);
    app.stop();
    Ok(())
}

fn draw(s: &Shown) {
    println!(
        "\n== {} == {}{}",
        s.title,
        s.summary,
        if s.problem { "  (!)" } else { "" }
    );
    for (n, e) in (1..).zip(&s.engines) {
        let mark = if e.chosen { ">" } else { " " };
        println!(" {mark}{n}. {}  {}", e.name, e.state);
    }
    for line in s.gap.iter().chain(&s.trouble) {
        println!("  {line}");
    }
    match &s.view {
        View::Page { url, visit, .. } => println!("  [ {url} ] visit {visit}"),
        View::Say {
            heading,
            lines,
            offer,
        } => {
            println!("  {heading}");
            for line in lines {
                println!("  {line}");
            }
            if let Some((_, button)) = offer {
                println!("  ( {button} )  type yes");
            }
        }
    }
}
