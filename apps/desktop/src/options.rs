// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The command line.

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// An engine's address, chosen at the start or, when the app runs already, in its window.
    pub engine: Option<String>,
    /// Linux: draw without the graphics card's fast path.
    pub simple_drawing: bool,
}

const HELP: &str = "anyway-desktop: a window on an Anyway engine

  --engine <address>   open the engine at this address
  --simple-drawing     Linux: for a window that stays blank (some graphics drivers)
  --version            the version
  --help               this text";

impl Options {
    /// Reads the arguments after the program's name; the error is what to print instead of
    /// starting. What is not known is passed over: a system may add its own.
    pub fn read(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
        let mut options = Options::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--version" | "-V" => {
                    return Err(format!("anyway-desktop {}", env!("CARGO_PKG_VERSION")));
                }
                "--help" | "-h" => return Err(HELP.into()),
                "--simple-drawing" => options.simple_drawing = true,
                "--engine" => options.engine = args.next(),
                _ => {
                    if let Some(engine) = arg.strip_prefix("--engine=") {
                        options.engine = Some(engine.to_string());
                    }
                }
            }
        }
        Ok(options)
    }
}

/// Starts the program again with WebKitGTK's DMA-BUF renderer off (Tauri's help page "Linux
/// graphics"), which it reads from its environment.
#[cfg(target_os = "linux")]
pub fn simple_drawing() {
    use std::os::unix::process::CommandExt;
    const OFF: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";
    if std::env::var_os(OFF).is_some() {
        return;
    }
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    let e = std::process::Command::new(program)
        .args(std::env::args_os().skip(1))
        .env(OFF, "1")
        .exec();
    crate::note!("anyway-desktop: --simple-drawing: {e}");
}

#[cfg(not(target_os = "linux"))]
pub fn simple_drawing() {}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(args: &[&str]) -> Result<Options, String> {
        Options::read(args.iter().map(|a| a.to_string()))
    }

    #[test]
    fn the_engine_is_read_either_way() {
        for args in [&["--engine", "192.0.2.10"][..], &["--engine=192.0.2.10"]] {
            assert_eq!(read(args).unwrap().engine.as_deref(), Some("192.0.2.10"));
        }
        assert_eq!(read(&["--engine"]).unwrap(), Options::default());
        assert!(
            read(&["-psn_0_1", "--simple-drawing"])
                .unwrap()
                .simple_drawing
        );
    }

    #[test]
    fn the_version_is_said_and_nothing_starts() {
        assert!(
            read(&["--version"])
                .unwrap_err()
                .ends_with(env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn one_version_number_with_the_engine() {
        let root = include_str!("../../../Cargo.toml");
        let version = format!("version = \"{}\"", env!("CARGO_PKG_VERSION"));
        assert!(
            root.lines().any(|l| l == version),
            "{version} is not Route's"
        );
    }
}
