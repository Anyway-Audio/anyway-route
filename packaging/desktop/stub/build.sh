#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Builds the stand-in program (anyway-desktop-stub.c) as OUT, for the machine it runs on. Needs
# gcc and the development files of GTK 3 and WebKitGTK 4.1 (pkg-config: gtk+-3.0,
# webkit2gtk-4.1). Link it on the oldest system that is to run it: its glibc is the program's.
# Usage: sh packaging/desktop/stub/build.sh VERSION OUT
set -eu
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck disable=SC2046
gcc -O1 -Wall -DVERSION="\"$1\"" "$here/anyway-desktop-stub.c" -o "$2" $(pkg-config --cflags --libs gtk+-3.0 webkit2gtk-4.1) -ldl
