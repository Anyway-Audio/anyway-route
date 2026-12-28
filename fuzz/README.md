# Fuzz targets

[cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz) (libFuzzer) targets for what Anyway
Route reads from a file or from the network. A workspace of its own, not published.

```sh
rustup toolchain install nightly-2026-12-16 --profile minimal
cargo install cargo-fuzz --locked
cd fuzz
cargo +nightly-2026-12-16 fuzz build
cargo +nightly-2026-12-16 fuzz run patch_file -- -max_total_time=60
./run.sh 30        # every target, 30 s each, on scratch copies of the seeds
FUZZ_SEED=77 ./run.sh 600   # again as a run that said "seed 77" (the same commit)
```

`cargo fuzz run` adds what it finds to `corpus/<target>/`; to keep the checked-in seeds as
they are, name a scratch directory first:
`cargo +nightly-2026-12-16 fuzz run patch_file /some/scratch/dir corpus/patch_file`
(`run.sh` does). Nothing here touches the network or the disk: inputs are bytes in memory.
CI runs every target for 30 s on that dated nightly on each pull request (job "Fuzz patch
file parser (60 s)", the name the ruleset requires), and for 10 minutes each every night (`.github/workflows/fuzz-nightly.yml`); any
nightly will do locally. A crash found is fixed with a test beside the code, and its input
is added to the seeds (named `found-...`).

| Target | Entry point | Checks |
| --- | --- | --- |
| `patch_file` | `patch::Patch::parse_file` | never panics or hangs; an accepted patch validates again and, written by the store's writer, reads back as the same patch |
| `metrics_head` | the metrics listener's `read_request` and Host rule (`tools/anyway-route-cli/src/heads.rs`) | never panics; only GET or HEAD of `/metrics` with one allowed Host and no Origin is let in; the Host rule lets in no name but `localhost` and `.local` |
| `nmos_head` | the NMOS listener's `read_nmos_head` and Host rule (the same file) | never panics; a head let in has a target that starts with `/`, no line break or space in its method or target, a body within the bound, no Transfer-Encoding, and an Origin only if the Origin rule took it |
| `nmos_sdp` | `nmos::connection::read_sdp`, `check_receivable`, `with_leg` | never panics or hangs; an SDP taken from an NMOS controller is within the stored bound and names a stream; with a leg written in it still reads |
| `dante_file` | `dante::document::Document::parse`, `to_text`, `merge` | never panics; a document taken is written and read back the same, and joining a copy of itself changes nothing |
| `guards_file` | `guards::Guards::parse`, `identity` | never panics; a file taken holds at most 64 clock identities, each written as it reads; what is written reads back the same |
| `set_file` | `sets::from_file`, `to_file` | never panics; a set taken is written as it was read |
| `place_file` | `place::Place::parse` | never panics; what is taken is written and read back the same |
| `system_file` | `system::System::parse`, `to_text` | never panics; a system taken, with the sets in it, is written and read back the same |
| `pairing` | the phone's `pairing::parse_with`; `reach::literal`, `Reach::takes`, `Reach::takes_found`, `listed` | never panics; every address taken from a code is one written out that the rule takes, never the internet for a phone with no subnet of its own, never loopback, multicast or unspecified; a found device is taken only on the phone's own subnets, with no zone but its own |
| `sentence` | `words::reader::read`, `Said::shown`; the tool's `canonical`, `check::translation`, `read_xliff`, `read_json` (`tools/words`) | never panics; a sentence that reads has no brace in its own words, reads the same as the one way we write it, and shows a hostile name cleaned and nowhere but in its place; one that the checker takes reads for every number |

The two request heads are fuzzed from the program's own source file: `heads.rs` uses only
the standard library, and the targets include it by path, so nothing of the program is
built around it. The other targets use the crates' public API.

## Seeds

Every target has seeds in `corpus/<target>/` (`run.sh` refuses a target with none): a few
well-formed inputs and a few hostile ones, with documentation addresses and made-up names
only.

`corpus/patch_file/` holds the files of `crates/anyway-route-core/tests/fixtures/`
(a test keeps them in step: every fixture must be there) and a few hostile
files. Made-up names only; no real patch file is used.
