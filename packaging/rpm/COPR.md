# The Fedora COPR repository (the owner, once)

[COPR](https://copr.fedorainfracloud.org/) is Fedora's free build service for third-party
repositories. With it set up, a user on Fedora, RHEL 9, AlmaLinux 9 or Rocky Linux 9 runs:

    sudo dnf copr enable anyway-audio/anyway-route     # EL9 first: sudo dnf install 'dnf-command(copr)'
    sudo dnf install anyway-route-desktop              # a desktop; a server: anyway-route

and `dnf upgrade` brings each new release. COPR builds the packages itself, for each Fedora
release and EPEL 9, on x86_64 and aarch64, from this repository's spec
(`packaging/rpm/anyway-route.spec`), and signs the repository with a key of its own for the
project. It needs a Fedora account, which only the owner can make. The owner made the account
`anyway-audio`, the project and the webhook (steps 1 to 4) for `anyway-route`; 0.1.0-alpha.4
is the first release in it. Step 3b (the desktop package and its webhook) was done for
0.1.0-alpha.5, the first release of `anyway-route-desktop` in it (build 11565177). None of it
was done by the project's agents.

## 1. A Fedora account

At <https://accounts.fedoraproject.org/>, *Create an account*, with the Anyway Audio address
(chase@anyway.audio), not a personal one. The username chosen is `anyway-audio` above: it is
in every user's `dnf copr enable` line, so pick one that can stay (for example
`anywayaudio`). Sign the Fedora contributor agreement only if asked (COPR does not need it).

## 2. The COPR project

At <https://copr.fedorainfracloud.org/>, *Log In* (the Fedora account), then *New Project*:

- **Project name:** `anyway-route`.
- **Chroots:** every `fedora-NN-x86_64` and `fedora-NN-aarch64` offered (not rawhide), and
  `epel-9-x86_64` and `epel-9-aarch64`. Everything the build needs on EL9 (rust, cargo,
  alsa-lib-devel, python3.11) is in AppStream.
- **Enable internet access during builds:** on. The build downloads the crates with cargo
  (`--locked`, so exactly those of `Cargo.lock`).
- **Follow Fedora branching:** on (a new Fedora release gets its chroot by itself).
- Description: "Anyway Route, an AES67 audio engine with a web routing page.
  https://github.com/Anyway-Audio/anyway-route". Instructions: the two lines at the top.

## 3. The package

In the project, *Packages*, *New package*, source type **SCM**:

- **Package name:** `anyway-route`.
- **Clone URL:** `https://github.com/Anyway-Audio/anyway-route.git`
- **Committish:** empty (the webhook below gives the tag).
- **Subdirectory:** empty. **Spec File:** `packaging/rpm/anyway-route.spec`
- **Type:** git. **SRPM build method:** `make srpm` (COPR runs `.copr/Makefile`, which runs
  `packaging/rpm/make-srpm.sh`: the source archive and the spec, with the release's version
  written in, as the release workflow builds it).
- **Auto-rebuild:** on.

### 3b. The desktop package, anyway-route-desktop (the owner, once more)

The same again, a second package of the same project, for the program with the Anyway Route
sound card (docs/packaging/rpm.md, "Two packages"): *Packages*, *New package*, **SCM**,

- **Package name:** `anyway-route-desktop`.
- **Clone URL**, **Committish**, **Subdirectory**, **Type**, **SRPM build method**
  (`make srpm`) and **Auto-rebuild**: as for `anyway-route` above.
- **Spec File:** `packaging/rpm/anyway-route-desktop.spec` (a link to `anyway-route.spec`:
  `.copr/Makefile` reads the name and runs `make-srpm.sh ... desktop`, which builds the spec
  `--with desktop`).

Its build needs PipeWire's headers and libclang (`pipewire-devel`, `clang-devel`), in each
Fedora chroot and in EL9's AppStream: nothing to add to the project. It needs a webhook of its
own (step 4): the hook in use names the package `anyway-route` at the end of its URL, so it
builds that one only. Without this package and its hook, `dnf install
anyway-route-desktop` from the COPR finds nothing (the release's `.rpm` files have it).

## 4. Build on each release tag

In the COPR project, *Settings*, *Integrations*: copy the **GitHub** webhook URL. It holds a
secret token: do not paste it into an issue or a file in a repository.

In GitHub, Anyway-Audio/anyway-route, *Settings*, *Webhooks*, *Add webhook*:

- **Payload URL:** that URL **with the package's name added at its end**, `anyway-route/`
  (`…/webhooks/github/<project id>/<secret>/anyway-route/`). **Content type:** `application/json`.
  Without the name, COPR answers a tag 200 OK and builds nothing: it takes a tag for a package
  only when the tag is named like the package with a version (`anyway-route-0.1.0`), or the
  URL names the package (`_tag_belongs_to_package` in COPR's `packages_logic.py`). Our tags are
  `v<version>`. The 0.1.0-alpha.4 tag built nothing for this reason until the URL got the name
  and its delivery was sent again.
- **Which events:** *Let me select individual events*, then only **Branch or tag creation**
  (not *Pushes*: a build for each push to main is not wanted).

A webhook URL that ends in a package's name builds that package only. For
`anyway-route-desktop` (step 3b), add a second webhook the same way, with the same URL but
ending in `anyway-route-desktop` in place of `anyway-route`.

**Every tag builds, not only release tags.** A webhook URL that names the package makes COPR
take any tag as that package's (`_tag_belongs_to_package`): it has no tag filter, and its
documentation names none (read 2026-12-20). *Committish* and *Subdirectory* filter only push events
(`commits_belong_to_package`), which this hook does not send, not a tag's creation. A branch's creation builds nothing (its
event has no commits). So **push no tag but `v<version>` to this repository.** A tag that is
not a release builds both packages from the commit it names, with the version that commit's
`Cargo.toml` carries, so the same N-V-R as the release before it, from what may be other
sources; the later build is the one COPR's repository serves. This happened once: the tag `cla-v0.2`
(pushed after 0.1.0-alpha.5, on a commit of legal files only) built 11565199 and 11565200, and
Fedora's chroots of the COPR then served `0.1.0~alpha.5-1` from those builds (EPEL 9's
failed, so EPEL 9 still serves 11565176 and 11565177). The RPMs were byte-identical to the
tag's this time, since the change touched no packaged file; a tag on a commit that changes
sources would not be. Versions of documents such as the CLA
are named in the documents, or tagged in a repository with no COPR hook. If COPR one day
filters tags, or if the hooks give way to a step in the release workflow that calls COPR's
*custom webhook* only for `v*` tags (its URL then a repository secret), this rule can go. (A URL without the package's name would
filter tags, by `<name>-<version>`, but our tags are `v<version>`: see above.)

From then on, pushing a tag `v<version>` (docs/RELEASING.md) builds that tag in COPR for every
chroot. Releases made before the hook: *Builds*, *New Build*, *Upload*, and give the release's
`anyway-route-<version>.src.rpm` (releases after 0.1.0-alpha.3; the release workflow makes it). The first tag COPR can build is the first one with `.copr/Makefile`, the release after 0.1.0-alpha.3.
The same works with `copr-cli build anyway-route anyway-route-<version>.src.rpm` (and, from the release after 0.1.0-alpha.4,
`anyway-route-desktop-<version>.src.rpm` for the desktop package).

## 5. Check, then tell users

When the first build is green for every chroot, on a Fedora machine or container:

    sudo dnf copr enable anyway-audio/anyway-route
    sudo dnf install anyway-route-desktop      # or anyway-route
    anyway-route --version

Done for `anyway-route` (the project `anyway-audio/anyway-route` is set up); `anyway-route-desktop` waits for step 3b.

If an EPEL 9 build fails because its Rust is older than the workspace's `rust-version`
(1.88; AlmaLinux 9.9 has 1.97), drop the epel chroots until it is not: the `.rpm` in each
GitHub release (built in AlmaLinux 9) installs on EL9 with `dnf install ./<file>.rpm`.
