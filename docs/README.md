# Anyway Route documentation

The reference documents for this repository. The [README](../README.md) is the short version; the [wiki](https://github.com/Anyway-Audio/anyway-route/wiki) has guides.

- [getting-started/](getting-started/README.md): installing it as a user, per computer (Raspberry Pi, Linux, Mac, Windows), and the first route.
- [status.md](status.md): what the engine does and does not do yet, and the trust statement.
- [verifying-downloads.md](verifying-downloads.md): checking a download against the release's build attestation, what the install script and the package repositories check, and what is still trusted.
- [running.md](running.md): building and running `anyway-route`, its flags, and patching from a terminal.
- [routing-page.md](routing-page.md): the routing page, how it is built and checked, and opening it by name.
- [service.md](service.md): running it as a service (systemd, launchd, read-only and pinned, small devices).
- [virtual-card.md](virtual-card.md): the engine's own sound card (`--card virtual`): PipeWire on Linux, what macOS needs, Windows.
- [patch-file.md](patch-file.md): the patch file.
- [dante-lines-file.md](dante-lines-file.md): the file of the Dante output blocks.
- [networks-file.md](networks-file.md): two networks joined by one computer, and the file of it.
- [aes70.md](aes70.md): the AES70 face, its connections, health and alerts, and the provisional rules.
- [metrics.md](metrics.md): the Prometheus endpoint (`--metrics`), every metric, who may read it, and [example alert rules](prometheus-alerts.yml).
- [aes70-numbers.md](aes70-numbers.md): the numbers of the AES70 objects and where each member went.
- [nmos.md](nmos.md): the engine as an AMWA NMOS node (`--nmos`): what is served, registration, the listener's rules, what is not done.
- [conformance/](conformance/README.md): what is claimed for each standard, with every departure known; the AMWA NMOS statement is [conformance/nmos.md](conformance/nmos.md).
- [hardware-test-results.md](hardware-test-results.md): what has been run against hardware.
- [help-wanted.md](help-wanted.md): what could not be tried.
- [../words/](../words/README.md): the sentences people see and their languages, and how to add or change one.
- [design/](design): the designs the project is built from.
- [engine-receive-open-items.md](engine-receive-open-items.md): what the first build decided and left open.
- [RELEASING.md](RELEASING.md): how a release is made.
- [licence.md](licence.md): the full licence statement.
