# Anyway Audio for iPhone and iPad

Copyright (C) 2026 Chase Fiore. Licensed under the GNU Affero General Public
License, version 3 or later: see [LICENSE](../../LICENSE) and the Licence
section of the [top-level README](../../README.md).

The iPhone and iPad app of Anyway Route: see the devices on the network and their
health, patch what each Anyway Route engine receives and sends, and listen to
any AES67 stream on the phone. Listening is packet-timed: the phone never
runs PTP.

## The screen

The app has one screen. Its header has the link's state and the lock; under
it, **Matrix │ Tree**, **Alerts** (with their count) and **Devices**.

- **Matrix.** What is sent, down the side, against what receives it, across
  the top, grouped by location and device. The first two columns, **Listen**
  Left and Right, are this phone's ears. Groups fold, a device's name opens
  its page, and the grid scrolls both ways.
- **Tree.** Each send, what takes it and where it goes, with its state;
  **Problems only** and **From here** narrow it.
- **The lock,** the routing page's own rules. The very first start after an
  installation is in **Direct**, and says so, until the lock is touched. From
  then on the app opens **Locked**: a tap on
  a crossing opens its trace and nothing changes. A press on the lock goes to
  **Edit**: taps are planned and change nothing until **Take**, which carries
  all out at once and locks again; **List** says all it does, **Cancel** drops
  it. When iOS closes the app, what was planned is kept, as the page keeps it
  over a reload: the app opens in Edit with it, and nothing of it is done until
  **Take**. So is what a take left undone, until its list was opened. Held for a
  second (the word fills in meanwhile) the lock is **Direct**: each tap switches
  at once, and it ends by itself. A tap on a Listen column waits for **Take** in
  Edit as any other does, and is kept with the rest of the plan.
- **What the finger feels.** Light for a press, the system's success when a take
  is done, its warning when a press is refused, heavy when the lock goes to
  Direct. (An iPad has no haptics, and Settings can turn them off.)
- **Every device that is found can be used at once.** Nothing is added or
  allowed first. The app asks only where another device answers under the name
  or at the address of one this phone has used, and states another device ID:
  "Another device answers as Stage left. Use it?", once, at the tap, before
  anything is planned on it. **Not now** is not asked again; the line says what
  is there, with **Use it** beside it. Until then nothing is changed on it and
  nothing of it is played. A device that states no ID is told by its name.
- **Long press.** A finger held on a crossing names both ends, its state and
  what letting go will do; drag away to do nothing.
- **The trace.** A sheet over the matrix following one signal from end to
  end. For one of the phone's ears it also lists what the listener measures,
  and exports the log.
- **Devices.** The menu has **Search the network**, **Scan engine code**,
  **Add by address** and every device by name. A device's page has its facts,
  inputs, outputs, sends and receives; its groups of channels stand side by
  side, and what does not fit comes with a swipe over that row.
- **Location.** A device's page has a lock of its own, **Locked** or **Edit**:
  there is nothing to take there, and each name is saved when it is done. From
  Edit or Direct in the matrix it opens in Edit; back in the matrix, the lock is
  as it was. In Edit it takes the device's name, location and channel names; a
  touch on one while it is locked points to the lock. Locations in use are offered as you type; one very nearly
  the same as one in use is asked about before it is saved.

- **Turned.** A phone turned shows more columns: the header is one row then. On
  an iPad the app fills its window, every way up and in a split view.

## Build

Needs Xcode and [XcodeGen](https://github.com/yonaskolb/XcodeGen).

    ./scripts/gen.sh      # writes AnywayAudio.xcodeproj from project.yml
    ./scripts/test.sh     # unit tests on the iPhone Simulator (SIM=<name> to pick one)
    ./scripts/uitest.sh   # real touches, and the screens upright and turned (SIM=<an iPad> too)
    ./scripts/shots.sh    # screenshots of the screens beside the mockups, on the same Simulator

The project file is generated and not kept in git; edit `project.yml`.

`shots.sh` runs the app with its sample system and writes
`build/shots/compare.html`, to compare by eye with the mockups in
[docs/design/mockups](../../docs/design/mockups).

To build for a phone, give Xcode your signing team once:

    sed 's/YOURTEAMID/<your team ID>/' Signing.xcconfig.example > Signing.xcconfig

The build number (`CFBundleVersion`) is 1 unless the build is given another.
Each build uploaded to App Store Connect (TestFlight too) needs one higher than
the last one uploaded for that version: give it on the command line, which
wins over Base.xcconfig's 1, for example

    xcodebuild archive -project AnywayAudio.xcodeproj -scheme AnywayAudio \
      -destination generic/platform=iOS CURRENT_PROJECT_VERSION=2 ...

(in Xcode alone, set Current Project Version in the target's build settings
for that build). Before uploading it, check the archive itself for the
debug-only launch argument (it must not be there):

    ./scripts/check-release.sh --archive <path to the .xcarchive> The version shown (`CFBundleShortVersionString`) is
`MARKETING_VERSION` in project.yml.

Debug builds take a launch argument for the Simulator, `-core-loopback-only
YES`: the real core held to 127.0.0.1, with no SAP, no Bonjour and no search,
for runs against an engine on the Mac's loopback. It is compiled out of a
Release build (`scripts/check-release.sh`, which test.sh runs, shows it).

The multicast entitlement (SAP and multicast Listen on a phone) is off until
Apple grants it, because a build that claims it without the grant fails to
sign. Once granted, set `MULTICAST_ENTITLEMENT = YES` in Base.xcconfig, and
turn on the Multicast Networking capability for the App ID in the developer
account, so that automatic signing fetches a profile that carries it.
`test.sh` checks that the switch and the entitlements file agree. The
Simulator does not enforce the entitlement: there the app always counts as
able to receive multicast.
