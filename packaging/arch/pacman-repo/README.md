# Anyway Audio's pacman repository

Served at <https://anyway-audio.github.io/pacman/> by GitHub Pages, from the pacman packages
(`*.pkg.tar.zst`) of [Anyway Route](https://github.com/Anyway-Audio/anyway-route)'s releases:
the repository `anyway`, `x86_64` and `aarch64`. `.github/workflows/publish.yml` remakes and
re-signs it every hour when a release brings new packages. Nothing but this README, the page,
the public key and the workflow is in git: the packages come from the releases.

Adding it and installing: see the page, or anyway-route's `docs/getting-started/arch.md`. The
signing key's public half is `anyway-pacman-key.asc`; its private half is the secret
`PACMAN_SIGNING_KEY` (how it was made: anyway-route's `docs/packaging/pacman.md`).

Licence: AGPL-3.0-or-later.
