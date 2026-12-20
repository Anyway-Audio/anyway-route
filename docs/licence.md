# Licence

The full licence statement. A short version is in the [README](../README.md).

Copyright (C) 2026 Chase Fiore.

**From its first release on** (`0.1.0-alpha.1`, published to crates.io on
2026-12-18, and every release after it), this project is licensed under the GNU Affero
General Public License, version 3, or (at your option) any later version:
AGPL-3.0-or-later. The text is in [LICENSE](../LICENSE).

**Releases already published keep the licence they were published under.**
Anyway Route published no release before the change. Its source as published in this repository
before the change (up to commit `b3767e5`) was under the Mozilla Public
License 2.0, and stays so. This change does not alter or withdraw that
licence: anyone may keep using, changing and shipping that source under it.

In short, and not as a replacement for the licence (nor legal advice), what
AGPL-3.0-or-later asks of you:

- **Running it** for any purpose, commercial included, asks nothing of you;
  neither does changing it for your own private use.
- **If you ship it**, changed or not, on its own or inside a product (an
  application, a device's firmware), you pass on the same freedoms: the
  people you give it to get the licence text and the complete source code
  of the work based on this project, your changes included, under the same
  licence. A program built with these crates is usually such a work. On a
  device sold to consumers, that includes what they need to install a
  changed version.
- **If you change it and let people use it over a network** (a device's
  AES70 control or web page, a hosted service), you offer those people the
  source code of your changed version as well, even if you never ship a
  copy to them.

What the AGPL does **not** require: it does not make a product's AES70
control open (a licensee may restrict or remove it), and outside consumer
products it does not require that the owner can install a changed firmware.
That openness comes only from the conditions of a commercial licence
([COMMERCIAL.md](../COMMERCIAL.md)) and of the "compatible" label
([TRADEMARKS.md](../TRADEMARKS.md)).

Anyway Route's control is AES70, and the routing page built on it. Its offer
of the source (AGPL section 13) is a notice, and the page's "Source (AGPL)"
link at its foot (in `page/index.html`): `anyway-route run` prints
`source (AGPL-3.0-or-later): <address>` among its start lines, and
`anyway-route --help` ends with it; both come from `SOURCE` in
`tools/anyway-route-cli/src/main.rs`. Someone who changes Anyway Route and lets others
control it over a network points both at the source of the changed version,
and must still offer it prominently to everyone controlling it remotely, for
example in the product's own user interface or a web page it serves. A
source address that the AES70 interface itself reports is a planned
follow-up; the `anyway-control-device` crate Anyway Route is built on has no field for it
yet.

If your product cannot meet these terms, a commercial licence may be
available, under conditions that keep the network open: see
[COMMERCIAL.md](../COMMERCIAL.md). The project's names are covered by
[TRADEMARKS.md](../TRADEMARKS.md).

Why this licence: Anyway Route exists so that patching audio between devices does not
belong to one company. The AGPL keeps the engine, and every improvement made
to it, open to everyone who receives it or uses it over a network, including
inside products.

The written definition of the behaviour and its conformance test, when they
exist, will be free for anyone to implement.

Contributions are accepted under the [Contributor Licence Agreement](../CLA.md)
and the Developer Certificate of Origin; see
[CONTRIBUTING.md](../CONTRIBUTING.md).
