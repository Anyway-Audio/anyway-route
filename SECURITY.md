# Security policy

## Reporting a vulnerability

Report it privately, through GitHub's private vulnerability reporting: the
**Report a vulnerability** button on this repository's **Security** tab
(https://github.com/Anyway-Audio/anyway-route/security/advisories/new).
Please do not open a public issue, pull request or discussion for it. If
the button is missing, open a public issue that says only that you have
something to report privately, with no detail.

Say what you found, the version or commit, how to reproduce it (a packet
capture or a few bytes is ideal), and what it lets an attacker do. Remove
your own network's addresses and host names first.

## In scope

- Anything reachable from the network while `anyway-route run` runs: a panic, a
  hang, unbounded memory or CPU, reading or writing outside a buffer, or
  a packet or AES70 message that makes the engine do what it should not.
- The patch file, where a crafted one makes the engine do more than it
  should.

Out of scope: what the engine's trust model allows anyone on the network
to do. Nothing on the network is checked: there is no login, so anyone on
the network can patch the engine over AES70, and announcements and audio
are not checked either; anyone can announce a stream and send one. The
engine is to be run only on a network you trust. Reports that the engine
bounds such a case badly (a table that grows without limit, a stream
taken over against the rules in docs/status.md) are in scope.

## Supported versions

Anyway Route is alpha (`0.1.0-alpha.2`, the newest release with programs; its
crates on crates.io are at `0.1.0-alpha.1`). Fixes
go to `main`; there are no backports.

## What to expect

Reports are read. This is a small volunteer project with one maintainer,
with no guarantee of a response time. A fix is made in the advisory's
private fork and the advisory is published with it, crediting you unless
you ask not to be named.
