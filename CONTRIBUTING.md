# Contributing

Contributions are welcome: bug reports, fixes, tests against real hardware,
and new features.

## Licence of contributions

This project is licensed under the Mozilla Public License, version 2.0
([LICENSE](LICENSE)). By contributing you agree that your contribution is
licensed under the same terms.

Every source file starts with the MPL notice:

    This Source Code Form is subject to the terms of the Mozilla Public
    License, v. 2.0. If a copy of the MPL was not distributed with this
    file, You can obtain one at https://mozilla.org/MPL/2.0/.

New files need it too.

## Sign your commits off

Each commit must carry a `Signed-off-by` line (`git commit -s`). With it you
certify the Developer Certificate of Origin, version 1.1
(https://developercertificate.org/): that you wrote the change or otherwise
have the right to submit it under this project's licence.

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

Also run, when you change dependencies, scripts or text that names
addresses or hosts (CI runs them):

    scripts/privacy-scan.sh         # no private network detail in tracked files
    scripts/check-mpl-notice.sh     # every source file has the notice
    cargo deny --locked check       # advisories, licences, sources

Use documentation addresses (192.0.2.x, 198.51.100.x, 203.0.113.x) and
`example.com` in tests and text. [docs/RELEASING.md](docs/RELEASING.md) has
the release, yank and tag policy.

Some tests send a stream to a multicast group and expect to hear it on the
same network interface. They use only the loopback interface (127.0.0.1),
never a real one, and do not open port 5353 (they find streams with SAP
alone, `cielo::discover::SapOnly`). Where multicast sent out of loopback is
not heard, they return without testing anything and say so on stderr.
