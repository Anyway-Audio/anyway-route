# The Windows installer (MSI) and winget

From 0.1.0-alpha.3, each release has `anyway-route-<version>-x86_64-pc-windows-msvc.msi`,
built by `.github/workflows/release.yml` from [`packaging/windows/`](../../packaging/windows)
with WiX Toolset 5.0.2, and listed in `SHA256SUMS`. Windows is still **not supported**: the
program has not been run on a real audio network on Windows.

## What it installs

Per machine (an administrator's consent, one User Account Control prompt):

| What | Where |
|---|---|
| `anyway-route.exe`, `LICENSE`, `README.md`, `CHANGELOG.md`, `COMMERCIAL.md`, `TRADEMARKS.md`, `THIRD-PARTY-NOTICES.txt` | `C:\Program Files\Anyway Route` |
| `route-loop.ps1`, `open-page.ps1`, `setup-task.ps1` | the same folder |
| The Start-menu link **Anyway Route**: starts the program for this user if it is not running, then opens the routing page by its address | Start menu, all users |
| The scheduled task **Anyway Route**: at the sign-in of any user (the Users group), runs `route-loop.ps1` hidden in that user's session, which runs `anyway-route run` and starts it again 2 s after it ends | Task Scheduler |
| Two inbound firewall rules for the program, **Anyway Route (private networks)** and **Anyway Route (domain networks)** (the WiX firewall extension) | Windows Defender Firewall |
| An entry in Settings, Apps, **Anyway Route** by Anyway Audio | |

The installer starts the task at once for the user signed in at the console, so the program
runs straight after an install (seen on Windows 11: the task started from an elevated install
ran in the console user's session, as that user). `NOSTART=1` leaves it to the next sign-in.

Removing it (Settings, Apps, or `msiexec /x`) stops every copy run from that folder, removes
the task, the rules, the link and the files. Kept: each user's patch, in
`%APPDATA%\Anyway Route`, and the program's output, in `%LOCALAPPDATA%\Anyway Route`.

The program's output (with the line `web: http://<address>:8080/ (the routing page by
address ...)`) goes to `%LOCALAPPDATA%\Anyway Route\output.log`, replaced at each start; its
history log is `%APPDATA%\Anyway Route\patch.log`, as before.

## Why a scheduled task, not a Windows service

- The program has no service entry point (the service control manager's start, stop and
  status calls); a service needs one (docs/service.md, "Windows").
- A service runs in session 0 as another account. The engine plays to the signed-in user's
  sound devices, and keeps that user's patch in `%APPDATA%`, the same place the program uses
  when run by hand or by `scripts/install.ps1`.

So the task runs as the user, at sign-in, as `scripts/install.ps1`'s does. The difference:
the MSI's task is for every user of the machine (the group `S-1-5-32-545`, BUILTIN\Users),
not one, and has no time limit (Task Scheduler's default is 72 hours). A PowerShell window
may flash at sign-in as the hidden loop starts. Before a sign-in nothing runs; a task at
boot, as LOCAL SERVICE, is in docs/service.md (not tested).

Do not keep both an `install.ps1` copy and the MSI: both name their task "Anyway Route", and
two engines on one computer contend for the same ports. Remove the script's first
(`install-anyway-route.ps1 -Uninstall`).

## Managed computers

`setup-task.ps1`, `route-loop.ps1` and `open-page.ps1` are not signed, and are run with
`-ExecutionPolicy Bypass`. Where Group Policy sets the PowerShell execution policy
(MachinePolicy or UserPolicy, `AllSigned` say), that is not overridden: the install fails
and rolls back (exit 1603, "setup-task.ps1 cannot be loaded" in an `msiexec /l*v` log), and
the program would not start at sign-in either. Signing the scripts needs a code-signing
certificate (below).

## Command lines

    msiexec /i anyway-route-<version>-x86_64-pc-windows-msvc.msi              # with progress
    msiexec /i anyway-route-<version>-x86_64-pc-windows-msvc.msi /qn          # silent, as winget does
    msiexec /i anyway-route-<version>-x86_64-pc-windows-msvc.msi /qn NOSTART=1
    msiexec /x anyway-route-<version>-x86_64-pc-windows-msvc.msi /qn          # remove

    msiexec /i anyway-route-<version>-x86_64-pc-windows-msvc.msi REINSTALL=ALL REINSTALLMODE=vomus /qn /norestart   # repair

`msiexec /f` takes no properties: `/qn`, `/norestart` and `REBOOT=` after it are ignored, and the
run uses the default restart behaviour. A repair stops the program first (the task removal), so no
file is in use and no restart is needed; the MSI also says `REBOOT=ReallySuppress`. The MSIs of
0.1.0-beta.6 and before do not stop it on a repair: with the program running, a repair replaces its file at
the next restart (exit 3010 with `/norestart`, a restart by itself without).

A newer MSI replaces an older one (one entry in Apps); an older one over a newer one is
refused.

## Version numbers

Windows Installer takes three numbers and compares only those, so the pre-release is folded
into the third (`packaging/windows/build-msi.ps1`): `PATCH * 1000 +` 100 + N for alpha.N,
300 + N for beta.N, 500 + N for rc.N, 900 for the release. Settings, Apps shows 0.1.103 for
0.1.0-alpha.3, 0.1.301 for 0.1.0-beta.1 (so it upgrades every alpha) and 0.1.900 for 0.1.0.

## Not signed: SmartScreen

The MSI is not signed: the project has no code-signing certificate. A browser-downloaded copy
is stopped by Microsoft Defender SmartScreen ("Windows protected your PC"); **More info**,
then **Run anyway**. The User Account Control prompt then names an unknown publisher. The
file can be checked against `SHA256SUMS`:

    (Get-FileHash anyway-route-<version>-x86_64-pc-windows-msvc.msi).Hash   # PowerShell

*A suggestion only, nothing depends on it:* a certificate would remove the "unknown
publisher" and, over time, the SmartScreen warning. The options are an organisation
validation (OV) certificate from a certificate authority, kept on a hardware token or a cloud
signing service, or Microsoft's Azure Trusted Signing (a monthly subscription; for
organisations with a verifiable history). An extended validation (EV) certificate no longer
skips SmartScreen's reputation by itself. If one is bought, `signtool sign /fd SHA256 /tr
<timestamp URL> /td SHA256` on the `.exe` before `build-msi.ps1` and on the `.msi` after it,
in the release workflow's Windows build, with the key never in the repository.

## Tested

- On a Windows 11 computer (PowerShell 5.1, WiX 5.0.2), with the 0.1.0-alpha.2 program:
  `msiexec /i ... /qn` (exit 0): the files, the Start-menu link, the task (group Users,
  sign-in trigger, no time limit, parallel), both firewall rules; the task started: the loop
  and `anyway-route.exe run` ran in the console user's session as that user, with the page's
  address in `output.log`; `msiexec /x ... /qn` (exit 0): no files, link, task, rule, Apps entry
  or process left, and a firewall rule of another program left alone. Upgrade from an
  "alpha.2" MSI to an "alpha.3" one: one Apps entry, 0.1.103; the older one over it refused
  (1603). A failing task step rolled the install back (no files left).
- On every release run and on each pull request that changes the packaging: build, silent
  install with `NOSTART=1`, the same checks, silent removal, nothing left
  (release.yml, job "MSI on windows-latest").
- Not tested: an upgrade while the program runs (the MSI turns Restart Manager off and stops
  the program itself before replacing it), the Start-menu link (needs a signed-in desktop; `open-page.ps1`), a second user
  signing in, an install by a user who is not an administrator (the UAC prompt).

## winget

The manifests for `Anyway.AnywayRoute` are made from a release by
[`winget/make-manifest.sh`](winget/make-manifest.sh) (version, installer, en-US locale;
manifest schema 1.10.0; `InstallerType: wix`, `Scope: machine`, the MSI's UpgradeCode):

    sh docs/packaging/winget/make-manifest.sh 0.1.0-alpha.3

It writes `docs/packaging/winget/manifests/a/Anyway/AnywayRoute/<version>/`, the layout of
[microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs). Check them on Windows with
`winget validate --manifest <that folder>` (the templates passed with winget on Windows 11),
and try them with `winget install --manifest <that folder>` (needs `winget settings
--enable LocalManifestFiles`, as an administrator).

**Submitted (pending):** 0.1.0-alpha.3 is
[microsoft/winget-pkgs#511998](https://github.com/microsoft/winget-pkgs/pull/511998), its
manifests in `winget/manifests/` here. Until Microsoft merges it, `winget install` does not
find the package, and no guide shows that line. Microsoft's CLA bot asks the account that
opened it to agree, in a comment: the owner's step.

Submitting is a pull request to Microsoft's repository (the owner agreed for alpha.3): fork microsoft/winget-pkgs, add the folder, open the pull request (or
`wingetcreate submit <folder>`). Microsoft's validation installs the MSI in a sandbox; an
unsigned MSI is accepted, though SmartScreen-flagged files can be held for manual review.
Each later release is a new folder and a new pull request (`wingetcreate update
Anyway.AnywayRoute --version <v> --urls <msi url> --submit` does both).
