# Anyway Audio for iPhone

Copyright (C) 2026 Chase Fiore. Licensed under the GNU Affero General Public
License, version 3 or later: see [LICENSE](../../LICENSE) and the Licence
section of the [top-level README](../../README.md).

The iPhone app of Anyway Route: see the devices on the network and their
health, patch what each Anyway Route engine receives and sends, and listen to
any AES67 stream on the phone. Listening is packet-timed: the phone never
runs PTP.

## Build

Needs Xcode and [XcodeGen](https://github.com/yonaskolb/XcodeGen).

    ./scripts/gen.sh      # writes AnywayAudio.xcodeproj from project.yml
    ./scripts/test.sh     # unit tests on the iPhone Simulator (SIM=<name> to pick one)

The project file is generated and not kept in git; edit `project.yml`.

To build for a phone, give Xcode your signing team once:

    sed 's/YOURTEAMID/<your team ID>/' Signing.xcconfig.example > Signing.xcconfig
