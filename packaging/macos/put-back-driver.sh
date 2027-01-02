#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# The driver the preinstall (scripts/preinstall) kept aside: put back when the new one is not in
# place (an install that went wrong), else dropped. Run as root by both installers' postinstalls,
# from the package's own scripts, before restart-core-audio.sh. docs/packaging/macos.md.

set -u
# Only the system's own commands.
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
hal=/Library/Audio/Plug-Ins/HAL
aside=/Library/Audio/Plug-Ins/Anyway.driver.before-install
[ -e "$aside" ] || exit 0
if [ -d "$hal/Anyway.driver/Contents" ]; then
  /bin/rm -rf "$aside"
else
  /bin/rm -rf "$hal/Anyway.driver"
  /bin/mv "$aside" "$hal/Anyway.driver" &&
    echo "anyway-route: the new driver is not in place; the one from before is put back"
fi
exit 0
