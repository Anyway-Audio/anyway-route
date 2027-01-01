# Contributing

Contributions are welcome: bug reports, fixes, tests against real hardware,
and new features.

For now, though, **outside code contributions (fixes, features) are on
hold** until the CLA is final: it is a draft, pending legal review. Issues,
discussions, bug reports and test results are welcome now. The rest of this
file describes how code contributions will work.

## Licence of contributions

This project is licensed under the GNU Affero General Public License,
version 3 or later (AGPL-3.0-or-later; [LICENSE](LICENSE)). Anyway Route has made
no release yet; its source as published here before the change stays under
MPL-2.0. See docs/licence.md.

Two things go with every contribution:

1. **The Contributor Licence Agreement ([CLA.md](CLA.md)), once.** It lets
   the maintainer offer your contribution under the AGPL and, for the
   commercial licences ([COMMERCIAL.md](COMMERCIAL.md)), under other terms
   too, and it carries a patent licence. You keep the copyright in your
   work. To sign it, add a line to [CLA-SIGNATURES](CLA-SIGNATURES) in a
   commit of your first pull request, a commit you author yourself: your
   GitHub login, the CLA version (it is at the top of CLA.md) and the date,
   e.g. `octocat 0.2 2027-01-15`. You sign the text of that version as
   published on the main branch, identified by the SHA-256 that
   CLA-SIGNATURES records for it, not any text a pull request proposes.
   Author your commits with an email address linked to your GitHub account
   (the `users.noreply.github.com` address will do).

   CI's "CLA signatures" job is a reminder and a record, not proof of
   identity. A pull request opened by the maintainer or by Dependabot is
   exempt; in any other, it fails unless whoever opened it and the author
   of every commit are in CLA-SIGNATURES. GitHub names a commit's author
   from its email address, which anyone can set, so a maintainer confirms
   that a login added to CLA-SIGNATURES is that person's own, in a commit
   they authored, before merging.
2. **A `Signed-off-by` line on every commit** (the DCO, next section).

Every source file starts with the licence header, in the file's comment
style:

    SPDX-License-Identifier: AGPL-3.0-or-later
    Copyright (C) 2026 Chase Fiore

New files need it too (`scripts/check-licence-notice.sh` checks the first
ten lines). In a file you create, you may name yourself as the copyright
holder on the `Copyright` line, or add a line of your own beside it.

## Sign your commits off

Each commit must carry a `Signed-off-by` line (`git commit -s`). With it you
certify the Developer Certificate of Origin, version 1.1
(https://developercertificate.org/): that you wrote the change or otherwise
have the right to submit it under this project's licence. The DCO and the
CLA work together: the sign-off says where each change came from; the CLA
says what the project may do with it.

## Sources

Do not copy code from closed or differently licensed patching and routing
products, and do not paste text from the standards. Describe behaviour in
your own words and say where you learned it.

## Before you open a pull request

CI runs these commands (the last only on Linux) on Linux (Fedora, with `alsa-lib-devel`
installed) and on macOS; run them first:

    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace
    cargo doc --workspace --no-deps
    cargo rustdoc -p anyway-route-cli --bin anyway-route --target-dir target/doc-cli -- --document-private-items

Also run, when you change dependencies, scripts or text that names
addresses or hosts (CI runs them):

    scripts/privacy-scan.sh         # no private network detail in tracked files
    scripts/check-words.sh          # clocks are leader and follower in every name and text
    scripts/check-licence-notice.sh # every source file has the licence header
    cargo deny --locked check       # advisories, licences, sources

After a change in `words/` (the sentences and their languages): `scripts/words.sh`
([words/README.md](words/README.md)).

Use documentation addresses (192.0.2.x, 198.51.100.x, 203.0.113.x) and
`example.com` in tests and text. [docs/RELEASING.md](docs/RELEASING.md) has
the release, yank and tag policy.

Some tests send a stream to a multicast group and expect to hear it on the
same network interface. They use only the loopback interface (127.0.0.1),
never a real one, and do not open port 5353 (they find streams with SAP
alone, `anyway_route::discover::SapOnly`). Where multicast sent out of loopback is
not heard, they return without testing anything and say so on stderr.
