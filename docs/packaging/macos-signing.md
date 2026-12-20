# macOS signing and notarization: the secrets to add

The release workflow (`.github/workflows/release.yml`, the macOS build) signs the Mac program
with a Developer ID and the hardened runtime, builds the installer package
`anyway-route-<version>-aarch64-apple-darwin.pkg`, signs it, notarizes it with Apple and
staples the ticket to it, **when the repository has the five secrets below**. Without them
those steps are skipped, the program keeps its ad-hoc signature, and no package is released
(an unsigned one is built and tried on a runner only). On pull requests nothing is signed.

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

## 3. The secrets, on the repository

With the GitHub CLI, signed in as an owner of Anyway-Audio, in the folder with the files:

    base64 -i anyway-signing.p12 | gh secret set MACOS_CERTIFICATES_P12 -R Anyway-Audio/anyway-route
    gh secret set MACOS_CERTIFICATES_PASSWORD -R Anyway-Audio/anyway-route      # prompts: the .p12's password
    gh secret set APPLE_API_KEY_P8 -R Anyway-Audio/anyway-route < AuthKey_<KEY ID>.p8
    gh secret set APPLE_API_KEY_ID -R Anyway-Audio/anyway-route                 # prompts: the Key ID
    gh secret set APPLE_API_ISSUER_ID -R Anyway-Audio/anyway-route              # prompts: the Issuer ID

(Or the repository's Settings, Secrets and variables, Actions, **New repository secret**, one
by one; for the .p12, paste the output of `base64 -i anyway-signing.p12`.)

Then delete `anyway-signing.p12` and the `.p8` from the Mac's disk, or keep them only in a
password manager: the certificates stay in the login keychain, and a lost API key is revoked
and replaced in App Store Connect.

## 4. Try it before a release

Actions, **Release**, **Run workflow** on `main` (a run by hand signs, notarizes and staples,
but makes no release). In the run, the macOS build's steps "macOS signing of the binary" and
"macOS notarization of the package" must be green, and the artifact
`anyway-route-pkg-aarch64-apple-darwin` holds the package. On a Mac:

    pkgutil --check-signature anyway-route-<version>-aarch64-apple-darwin.pkg   # Developer ID Installer, trusted
    spctl --assess --type install -vv anyway-route-<version>-aarch64-apple-darwin.pkg   # accepted, Notarized Developer ID
    xcrun stapler validate anyway-route-<version>-aarch64-apple-darwin.pkg

The next tag then releases the package with the other files.

## What the workflow does with them

On a tag push or a run by hand, in the macOS build: a temporary keychain, deleted at the end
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
