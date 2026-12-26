# The Windows installer (MSI) and winget

From 0.1.0-alpha.3, each release has `anyway-route-<version>-x86_64-pc-windows-msvc.msi`,
built by `.github/workflows/release.yml` from [`packaging/windows/`](../../packaging/windows)
with WiX Toolset 5.0.2, and listed in `SHA256SUMS`. Windows is still **not supported**: the
program has not been run on a real audio network on Windows.

## Features: App and Engine (the MSI that has the app)

Built with `build-msi.ps1 -AppExe <anyway-desktop.exe>`. Without `-AppExe` the MSI is the engine alone, with no dialogs, as in the releases before the app (and as the section below describes).

- **Install** has two buttons: **Install** (App and Engine, both on by default) and **Customize** (the list; each can be left out). Settings, Apps, **Modify** opens the list again; `msiexec /i <msi> ADDLOCAL=App` and `REMOVE=Engine` do the same without the screen. The name in Settings, Apps is **Anyway**.
- **App**: `anyway-desktop.exe` in `C:\Program Files\Anyway`, the Start-menu entry **Anyway** with the notification identity (AppUserModelID `audio.anyway.desktop`, also registered under `HKLM\SOFTWARE\Classes\AppUserModelId` with name and icon). The installer never makes it start at sign-in: the app does that, in the current user's Run key, only if the user chooses.
- **Engine**: as before (below). Its Start-menu link **Anyway Route** (the page in the browser) exists only where the engine is installed and the app is not: with the app, one entry, **Anyway**.
- **Sound card**: in the source, not built, not shown, not on by default (below).
- **Update** brings what was there. From beta.6 (engine alone) it is the engine alone; the app is added with Modify or `ADDLOCAL=App`. A new install brings both. The engine is stopped for its file to be replaced and started again by its task (unless `NOSTART=1`); a newer MSI cannot avoid that gap.
- **Changing one feature leaves the other running**: the engine's task is touched only when the Engine feature is added, removed or repaired, and the app is closed only when the App feature is. Removing the app never stops the engine.
- **Repair, update, change and removal stop our own programs before their files are replaced**, so that no file is in use and no restart is needed; the MSI also carries `REBOOT=ReallySuppress` (UNVERIFIED that the property alone is enough: the tests pass it on the command line too). Every test run uses `/norestart`.
- **Uninstall** removes everything but the users' routes (`%APPDATA%\Anyway Route`), and says so: on the last page of the removal, in the log, and in `KEPT-BY-ANYWAY.txt` in that folder. What the app and engine kept per user (`%APPDATA%\audio.anyway.desktop`, `%LOCALAPPDATA%\audio.anyway.desktop`, `%LOCALAPPDATA%\Anyway Route`, and the app's start at sign-in) is removed for every profile on the computer. An update, which is a removal and an install, forgets nothing.

### WebView2

The app's window needs Microsoft's WebView2 Runtime. Windows 11 has it. When the App feature is installed and the runtime is missing (Windows 10), the installer fetches Microsoft's Evergreen Bootstrapper (`https://go.microsoft.com/fwlink/p/?LinkId=2124703`) at install time, runs it only if it is signed by Microsoft, and removes it. Nothing of Microsoft's is in this repository. Without a connection, or if the file is not Microsoft's, the install still succeeds, the log says `WebView2 Runtime NOT installed` and where to get it, and **the app must say so when it opens** (it cannot draw its window), and where to install the runtime. `WEBVIEW2FORCE=1` fetches even when it is there; `WEBVIEW2URL=https://...` names another address (a mirror; still Microsoft-signed).

### The sound card

Not in the installer. Its driver is not signed by Microsoft, and an unsigned or test-signed driver is never shipped or installed, and test signing is never switched on. The source has a feature **SoundCard** (`-d WithCard=1`, `build-msi.ps1 -CardDir`): Level 2 (not on by default) and hidden (not in the Customize list), installed with `pnputil` from `anyway-setup.ps1`. `build-msi.ps1` stops unless the driver's catalog is signed by Microsoft. UNTESTED, and it may need a restart of the computer (UNVERIFIED).

### WiX: staying on 5.0.2

The release uses WiX Toolset 5.0.2 and its firewall, util and UI extensions (same licence). Version 7 (April 2026) asks each user of the tool to accept the Open Source Maintenance Fee terms (a fee only from a revenue of US$10,000 a year, per the study); we accept no new terms. A move would involve: changing the pinned tool and extension versions in `release.yml` and `build-msi.ps1`; accepting the terms in CI (a legal step for the owner); checking that the `Wix4UtilCA_X64` custom-action binary and the `fw:`, `ui:` namespaces still exist under those names; rebuilding and re-running `packaging/windows/test/run-tests.ps1`. UNVERIFIED: the exact command to accept the terms, and the names in 7.

### Tests

`packaging/windows/test/run-tests.ps1` (needs an elevated PowerShell, `wix`, `rustc`): builds stand-ins for the engine and the app, installs, changes, updates and removes them, and compares a snapshot of the computer before and after. `release.yml` runs it in the job `msi-features` (no job waits for it, it publishes nothing). **Run it on a computer in use only with care**: it installs and removes Anyway for real, starts programs from Program Files, and uses `/norestart`. On 2026-12-25 a repair of the released beta.6 MSI with its engine running (`-TryBeta6Repair`, off by default) made a computer restart; beta.6 has that fault.

## What it installs (the engine alone, and the engine's part of the full MSI)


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
`%APPDATA%\Anyway Route`, and with the MSI of the engine alone the program's output (below); with
the full MSI that goes too, and a note says so (above).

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

    msiexec /i anyway-route-<version>-x86_64-pc-windows-msvc.msi REINSTALL=ALL REINSTALLMODE=vamus /qn /norestart   # repair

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

winget: its manifest templates still say the entry is "Anyway Route"; when the MSI with the app ships, the entry is "Anyway" and `winget/templates` must change with it.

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

## Microsoft's WebView2 (licence, and what is shipped)

Two different things, kept apart:

- **The WebView2 Runtime** (the web engine the app's window shows a page in) is not in our installer.
  The MSI's `webview2` step runs Microsoft's own Evergreen Bootstrapper, fetched at install time from
  Microsoft, only when the computer has no runtime (Windows 11 has it). We redistribute nothing of it.
- **The WebView2 loader** (`WebView2Loader.dll`, and the static library `WebView2LoaderStatic.lib`
  that the program is linked with) comes inside the Rust crate `webview2-com-sys` (MIT, which
  Tauri uses), copied from Microsoft's `Microsoft.Web.WebView2` NuGet package. That package's
  `LICENSE.txt` is a BSD 3-clause licence ("Copyright (C) Microsoft Corporation"): redistribution
  in source and in binary form, with or without changes, is allowed if the copyright notice, the
  conditions and the disclaimer are kept (in binary form, in the documentation or other materials
  provided), and Microsoft's name is not used to promote the product. So we may ship the loader inside
  our installer, and the app's `THIRD-PARTY-NOTICES.txt` carries that text (given under
  `webview2-com-sys` by `scripts/third-party-notices.py`; the text is `scripts/licence-texts/microsoft-webview2-sdk-LICENSE.txt`,
  from package version 1.0.3485.44 — read from the package, not from a legal opinion; the crate
  bundles the loader of a version that this text was not checked against byte for byte: UNVERIFIED).
  The package's own `NOTICE.txt` lists the SDK's tooling (ANTLR and others), not the loader.
