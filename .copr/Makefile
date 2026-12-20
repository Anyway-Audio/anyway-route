# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Fedora COPR's "make srpm" method (packaging/rpm/COPR.md): COPR runs
#   make -f .copr/Makefile srpm outdir=<dir> spec=<spec>
# as root in a Fedora chroot, at the commit or tag it was told to build. Two COPR packages
# build from this repository: anyway-route (spec packaging/rpm/anyway-route.spec) and
# anyway-route-desktop (spec packaging/rpm/anyway-route-desktop.spec, a link to the same
# spec): the spec's name chooses which source package make-srpm.sh makes.
srpm:
	dnf -y install git rpm-build
	git config --global --add safe.directory "$$(pwd)"
	case "$(spec)" in \
	  *anyway-route-desktop.spec) sh packaging/rpm/make-srpm.sh "$(outdir)" desktop ;; \
	  *) sh packaging/rpm/make-srpm.sh "$(outdir)" ;; \
	esac
