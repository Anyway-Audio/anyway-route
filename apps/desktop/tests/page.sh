#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# The routing page's own end-to-end test (page/tests/e2e.mjs) inside the desktop app's window, on
# Linux: a network namespace, a session bus and a screen of its own. From the repository's top:
#   APP=apps/desktop/target/debug/anyway-desktop ANYWAY_ROUTE=target/debug/anyway-route \
#   PAGE=tools/anyway-route-cli/page [E2E_SCENE=<name>,...] apps/desktop/tests/page.sh
# APP is built with --features fake-core.
set -eu
export DRIVER=apps/desktop/tests/page-driver.mjs ANYWAY_E2E_ISOLATED=1 GDK_BACKEND=x11
# In a user namespace the web engine cannot set up its sandbox a second time.
export WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1
exec unshare -rn sh -c 'ip link set lo up && ip link set lo multicast on && ip route add 224.0.0.0/4 dev lo &&
  exec dbus-run-session -- xvfb-run -a -s "-screen 0 1600x1300x24" sh -c "openbox & exec node page/tests/e2e.mjs"'
