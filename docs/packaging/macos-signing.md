# macOS signing and notarization: the secrets to add

The release workflow (`.github/workflows/release.yml`, its job `mac-sign`) signs the Mac
program with a Developer ID and the hardened runtime, builds the installer package
`anyway-route-<version>-aarch64-apple-darwin.pkg`, signs it, notarizes it with Apple and
staples the ticket to it, **when the environment `signing` has the five secrets below**.
With any of them missing the job fails, naming them, and nothing is released: a release does
not go out unsigned because a secret was lost. A fork with no Developer ID sets the repository
variable `MACOS_UNSIGNED_RELEASE` to `true` (Settings, Secrets and variables, Actions,
Variables): then those steps are skipped, the program keeps its ad-hoc signature, and no
package is released (an unsigned one is built and tried on a runner only). It signs only on a `v*` tag
push or a run by hand on `main`: on pull requests and on other branches nothing is signed and
no secret is read.

The owner does the steps below once, on a Mac with Xcode or its command-line tools, signed in
to the Apple Developer account. Nothing secret goes into a file in a repository, a chat or an
issue.

## 1. The two Developer ID certificates

Developer ID Application (signs the program) and Developer ID Installer (signs the package).
The Account Holder of the team creates them (Apple limits who may).

1. Xcode, Settings, Accounts, the team, **Manage Certificates...**, **+**: **Developer ID
   Application**, then again **+**: **Developer ID Installer**. (Or developer.apple.com,
   Certificates, Identifiers & Profiles, Certificates, **+**, with a certificate signing
   request from Keychain Access.)
2. Keychain Access, **login** keychain, **My Certificates**: select both
   "Developer ID Application: <name> (<team id>)" and "Developer ID Installer: <name> (<team
   id>)" (each with its private key under it), right-click, **Export 2 items...**, format
   **Personal Information Exchange (.p12)**, save as `anyway-signing.p12`, and give it a new,
   long password.

## 2. An App Store Connect API key for notarytool

1. appstoreconnect.apple.com, **Users and Access**, **Integrations**, **App Store Connect
   API**, **Team Keys**, **+**: name `anyway-route notarization`, access **Developer**.
2. **Download** the key (`AuthKey_<KEY ID>.p8`; it can be downloaded only once). Note the
   **Key ID** beside it and the **Issuer ID** above the list.

## 3. The secrets, in the environment `signing`

The secrets are **environment secrets**, not repository secrets: a repository secret can be
read by any workflow on any branch, so a branch whose copy of a workflow prints it is enough to
lose it. An environment secret is given only to a job that names the environment, and the
environment says which branches and tags may use it and who must approve.

The environment, once (the repository's Settings, Environments, **New environment**, name
`signing`):

- **Deployment branches and tags**: *Selected branches and tags*; add the branch `main` and the
  tag `v*`. Nothing else may use the environment.
- **Required reviewers**: on, with the owner as reviewer (leave *Prevent self-review* off while
  there is one maintainer). Each signing then waits for a person to approve it in the run's
  page.
- **Allow administrators to bypass configured protection rules**: off.

Then the five secrets, with the GitHub CLI, signed in as an owner of Anyway-Audio, in the
folder with the files (`--env signing` is what makes them environment secrets):

    base64 -i anyway-signing.p12 | gh secret set MACOS_CERTIFICATES_P12 --env signing -R Anyway-Audio/anyway-route
    gh secret set MACOS_CERTIFICATES_PASSWORD --env signing -R Anyway-Audio/anyway-route      # prompts: the .p12's password
    gh secret set APPLE_API_KEY_P8 --env signing -R Anyway-Audio/anyway-route < AuthKey_<KEY ID>.p8
    gh secret set APPLE_API_KEY_ID --env signing -R Anyway-Audio/anyway-route                 # prompts: the Key ID
    gh secret set APPLE_API_ISSUER_ID --env signing -R Anyway-Audio/anyway-route              # prompts: the Issuer ID

(Or the environment's page, **Add environment secret**, one by one; for the .p12, paste the
output of `base64 -i anyway-signing.p12`.) No repository secret of these names may be left:
`gh secret list -R Anyway-Audio/anyway-route` must not show them (`gh secret delete <NAME> -R
Anyway-Audio/anyway-route` removes one).

Then delete `anyway-signing.p12` and the `.p8` from the Mac's disk, or keep them only in a
password manager: the certificates stay in the login keychain, and a lost API key is revoked
and replaced in App Store Connect.

## 4. Try it before a release

Actions, **Release**, **Run workflow** on `main` (a run by hand on `main` signs, notarizes and
staples, but makes no release; on another branch it signs nothing). The job "macOS signing and
package" waits for the environment's reviewer: approve it. In the run, its steps "macOS
signing of the binary" and "macOS notarization of the package" must be green, and the artifact
`anyway-route-pkg-aarch64-apple-darwin` holds the package. On a Mac:

    pkgutil --check-signature anyway-route-<version>-aarch64-apple-darwin.pkg   # Developer ID Installer, trusted
    spctl --assess --type install -vv anyway-route-<version>-aarch64-apple-darwin.pkg   # accepted, Notarized Developer ID
    xcrun stapler validate anyway-route-<version>-aarch64-apple-darwin.pkg

The next tag then releases the package with the other files.

## What the workflow does with them

The job `mac-sign` is the only one that reads the secrets (it names the environment `signing`
outright, and runs only on a tag push or a run by hand on `main`; on anything else its
unsigned twin `mac-unsigned` runs instead, with no environment), and it is kept apart from
everything that runs code: it checks out nothing, builds nothing and downloads no tool. The
macOS build job (which runs cargo, so every dependency's build script) hands it files only:
the package's payload and scripts, the archive's folder and the entitlements
(`packaging/macos/build-pkg.sh` with `KIT`). It runs Apple's own programs on them and nothing
from them. The one thing it downloads is Apple's Developer ID intermediate certificate, taken
only if it has the SHA-256 written in the workflow.

On a tag push or a run by hand on `main`, in that job: a temporary keychain, deleted at the end
of the job, takes the .p12; `codesign --force --options runtime --timestamp --identifier
audio.anyway.route` signs `anyway-route` before it is packed (so `SHA256SUMS` is of the signed
file); `pkgbuild --sign "Developer ID Installer: ..." --timestamp` builds the package;
`xcrun notarytool submit --wait` with the API key notarizes it (and with it the program
inside, so Gatekeeper also finds a ticket online for the program from the `.tar.gz`); `xcrun
stapler staple` attaches the ticket to the package. A bare executable cannot be stapled:
`stapler` takes apps, packages and disk images, which is one reason the package is the Mac
download.

Renewal: a Developer ID certificate lasts five years; packages and programs signed with a
timestamp stay valid after it expires. Replace the .p12 secret then.

## Which Mac signs

GitHub's Intel Mac, `macos-26-intel`: always on a tag push, and by default in a run by hand,
where the input `mac_sign_runner` can pick the Apple silicon one, `macos-26`, instead. Both are
GitHub's own machines, and `runs-on` names one of those two labels whatever the input holds.
The reason is waiting: on 2026-12-22 GitHub had no Apple silicon Mac free, and the job, already
approved, was cancelled after 15 minutes. The approval is spent then, and a new try needs
another.

The processor does not matter to this job. `codesign`, `pkgbuild`, `notarytool`, `stapler`,
`security` and `spctl` are Apple's own, at the same macOS and Xcode versions on both images
(26.7.3 and 26.6 on 2026-12-22), and the job runs nothing that it signs. The packages
of 0.1.0-beta.3 made on each Mac have the same package description but for the payload's size,
with no word of the processor in it. What
only an Apple silicon Mac can show is checked after it, by the job "pkg on macOS", which a
release waits for: the package installs, the signed program starts and says its version, and
the driver's signature is valid. **Signing and notarizing on the Intel Mac have not been run
yet** (2026-12-22); packing there has, unsigned, on pull request 143.

Re-running a cancelled job keeps the run's input and its workflow file, so it asks for the same
Mac again. To change the Mac, start a new run by hand. A tag's run always takes the Intel one;
if GitHub has none, re-run the failed jobs later. So sign once by hand on `main` with the
default (section 4) before the tag: a tag's run cannot be moved to the other Mac.

GitHub's documentation lists `macos-26-intel` among the standard runners, free for public
repositories, with no end date of its own. GitHub has said that it ends Intel Macs when the
macOS 15 image is retired, in autumn 2027: move both jobs to `macos-26`'s successor before then.
