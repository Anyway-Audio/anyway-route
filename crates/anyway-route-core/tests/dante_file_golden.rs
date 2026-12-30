// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The file of the Dante output blocks (docs/dante-lines-file.md): what this Anyway Route writes,
//! byte for byte, in `tests/golden/dante-v2/`, and the seeds of its fuzz target, which are read.
//! `tests/golden/dante-v1/` is what 0.1.0-beta.8 wrote, frozen: it is read as blocks. Until the
//! release after 0.1.0-beta.8, the first that writes version 2, its golden may change with it
//! (`UPDATE_GOLDEN=1 cargo test -p anyway-route-core --test dante_file_golden`). From then on it is
//! frozen as the patch file's are.

use std::fs;
use std::path::Path;

use anyway_route_core::dante::document::{Document, Id};

fn seed(name: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/dante_file");
    fs::read_to_string(root.join(name))
        .unwrap()
        .replace("\r\n", "\n")
}

fn golden(version: &str, name: &str) -> std::path::PathBuf {
    let golden = format!("tests/golden/{version}/{name}.toml");
    Path::new(env!("CARGO_MANIFEST_DIR")).join(golden)
}

#[test]
fn what_is_written_is_the_golden_file() {
    for name in ["lines", "kept"] {
        let doc = Document::parse(&seed(name)).unwrap();
        // What beta.8 wrote of it reads as the same blocks.
        let beta8 = fs::read_to_string(golden("dante-v1", name)).unwrap();
        assert_eq!(
            Document::parse(&beta8.replace("\r\n", "\n")),
            Ok(doc.clone()),
            "{name}"
        );
        let written = doc.to_text().unwrap();
        let golden = golden("dante-v2", name);
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            fs::create_dir_all(golden.parent().unwrap()).unwrap();
            fs::write(&golden, &written).unwrap();
        }
        let kept = fs::read_to_string(&golden).unwrap().replace("\r\n", "\n");
        assert_eq!(written, kept, "{name}");
        assert_eq!(Document::parse(&kept), Ok(doc));
    }
}

/// The documentation's examples are documents, and mean what they say: version 2's first, then
/// version 1's.
#[test]
fn the_example_in_the_documentation_reads() {
    let doc = include_str!("../../../docs/dante-lines-file.md");
    let example = |n| {
        doc.split("```toml\n")
            .nth(n)
            .unwrap()
            .split("```")
            .next()
            .unwrap()
    };
    let v2 = Document::parse(example(1)).unwrap();
    assert_eq!(v2.version, 2);
    let block = &v2.lines[0];
    assert_eq!(
        (block.name.as_str(), block.change_count()),
        ("Stage amps", 7)
    );
    assert_eq!(block.labels, ["Amp L", ""]);
    assert_eq!(block.route(1).unwrap().stream, "Stage box : 1");
    assert_eq!(v2.block_order(), [block.uid]);
    assert_eq!(v2.order.rebalance, 1);
    let pi = &v2.chain.computers[1];
    assert_eq!((pi.name.as_str(), pi.limits()), ("Pi 2", (4, 32)));
    assert_eq!(v2.chain.computers[0].limits(), (16, 128));
    let doc = Document::parse(example(2)).unwrap();
    let line = &doc.lines[0];
    assert_eq!(
        (line.name().as_str(), line.change_count()),
        ("Anyway Out 3", 7)
    );
    assert_eq!(line.route(1).unwrap().stream, "Stage box : 1");
    assert!(doc.is_carried_by(Id::parse("0123456789abcdef0123456789abcdef").unwrap()));
}

/// Two versions of one line: the one of the computer in the chain holds, the other is kept.
#[test]
fn a_kept_version_is_read_as_that() {
    let doc = Document::parse(&seed("kept")).unwrap();
    assert_eq!((doc.lines.len(), doc.kept_lines.len()), (1, 1));
    assert_eq!(doc.lines[0].route(1).unwrap().from, 2);
    assert_eq!(doc.kept_lines[0].route(1).unwrap().from, 1);
}
