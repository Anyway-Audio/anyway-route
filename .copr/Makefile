# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Fedora COPR's "make srpm" method (packaging/rpm/COPR.md): COPR runs
#   make -f .copr/Makefile srpm outdir=<dir> spec=<spec>
# as root in a Fedora chroot, at the commit or tag it was told to build.
srpm:
	dnf -y install git rpm-build
	git config --global --add safe.directory "$$(pwd)"
	sh packaging/rpm/make-srpm.sh "$(outdir)"
