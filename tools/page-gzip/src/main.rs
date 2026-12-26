// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! `page-gzip FILE...`: writes each file's `FILE.gz` beside it, with zopfli: gzip like any
//! other to a browser, some 4 % smaller than `gzip -9`. No name and no time in it, and the same
//! bytes on every Linux machine (tried with glibc and musl; not on a Mac: zopfli weighs with the
//! system's own log2).
//!
//! `page-gzip --no-comments FILE`: writes the module FILE to standard output without its comments.

use std::process::ExitCode;

fn gzip(data: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let options = zopfli::Options::default();
    zopfli::compress(options, zopfli::Format::Gzip, data, &mut out)?;
    Ok(out)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [how, file] = &args[..] {
        if how == "--no-comments" {
            return match std::fs::read_to_string(file) {
                Ok(text) => {
                    print!("{}", page_gzip::without_comments(&text));
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error: {file}: {e}");
                    ExitCode::FAILURE
                }
            };
        }
    }
    for file in args {
        let done = std::fs::read(&file)
            .and_then(|data| gzip(&data))
            .and_then(|packed| std::fs::write(format!("{file}.gz"), packed));
        if let Err(e) = done {
            eprintln!("error: {file}: {e}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::gzip;

    /// Two of one content are the same bytes, with no flags, no time (gzip's bytes 3 to 7).
    #[test]
    fn a_copy_carries_no_name_or_time_and_is_the_same_twice() {
        let data = b"the routing page ".repeat(500);
        let packed = gzip(&data).unwrap();
        assert_eq!(packed[..3], [0x1f, 0x8b, 8]);
        assert_eq!(packed[3..8], [0; 5]);
        assert_eq!(packed, gzip(&data).unwrap());
        assert!(packed.len() < 100, "{}", packed.len());
    }
}
