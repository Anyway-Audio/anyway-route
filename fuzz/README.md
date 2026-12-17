# Fuzz targets

[cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz) (libFuzzer) target for
the patch file's parser. A workspace of its own, not published; it uses
`anyway-route-core`'s public API only.

```sh
rustup toolchain install nightly-2026-12-16 --profile minimal
cargo install cargo-fuzz --locked
cd fuzz
cargo +nightly-2026-12-16 fuzz build
cargo +nightly-2026-12-16 fuzz run patch_file -- -max_total_time=60
```

`cargo fuzz run` adds what it finds to `corpus/patch_file/`; to keep the
checked-in seeds as they are, name a scratch directory first:
`cargo +nightly-2026-12-16 fuzz run patch_file /some/scratch/dir corpus/patch_file`.
Nothing here touches the network or the disk: inputs are bytes in memory.
CI runs it for 60 s on that dated nightly (any nightly will do locally) (job "Fuzz patch file parser").

| Target | Entry point | Checks |
| --- | --- | --- |
| `patch_file` | `patch::Patch::parse_file` | never panics or hangs; an accepted patch validates again and, written by the store's writer, reads back as the same patch |

## Seeds

`corpus/patch_file/` holds the files of `crates/anyway-route-core/tests/fixtures/`
(a test keeps them in step: every fixture must be there) and a few hostile
files. Made-up names only; no real patch file is used.
