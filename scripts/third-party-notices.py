# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

"""Writes the licence notices of the crates linked into the `anyway-route` program.

Usage: python3 scripts/third-party-notices.py --target TRIPLE [--features LIST]
       [--package NAME] [--manifest-path Cargo.toml] [-o FILE]

Run from the repository (it runs `cargo metadata --locked --filter-platform
TRIPLE`, with `--features LIST` when given, e.g. `anyway-route-cli/pipewire`,
which downloads the crates' sources if they are not there yet).
It walks the normal dependencies of `anyway-route-cli` (or of the workspace
package --package names: `anyway-route-mobile` for the iPhone app, whose
licence screen shows the result) for that target (not dev
or build dependencies, and not proc-macro crates or their dependencies,
which run in the compiler and are not linked), and for each crate from a
registry writes its name, version, licence expression and repository, then
the text of every licence file in its package, from its top folder and from below (LICENSE*, LICENCE*, COPYING*,
NOTICE*, COPYRIGHT*, UNLICENSE*, and the manifest's `license-file`), and of
each folder under its `schemas/` (another project's files built into it).
Identical texts are written once, with every crate that carries them.
A crate whose published package has no licence file takes its text from
LICENCE_OVERRIDES below (keyed by crate name and version), copied from the
crate's source or its upstream repository; a new version of such a crate
falls back to "(no licence file in the published package)" until the entry
is checked and updated.
The project's own crates are under LICENSE and are not listed.

Python 3.11 or later, standard library only. Exit status 0 on success, 1
if `cargo metadata` fails or `anyway-route-cli` is not in its output.
"""

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys

ROOT_PACKAGE = "anyway-route-cli"
LICENCE_FILE = re.compile(r"^(licen[cs]e|copying|notice|copyright|unlicense)", re.I)

MIT_PERMISSION = """\
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
"""

# Licence texts for crates whose published package carries no licence file.
LICENCE_OVERRIDES = {
    # MIT, as the header of its src/lib.rs states it (the package has no
    # licence file).
    ("qrcodegen", "1.8.0"): [(
        "MIT, from the header of src/lib.rs",
        "Copyright (c) Project Nayuki. (MIT License)\n"
        "https://www.nayuki.io/page/qr-code-generator-library\n\n"
        + MIT_PERMISSION,
    )],
    # MIT OR Apache-2.0; the MIT text is LICENSE-MIT of the upstream
    # repository (https://github.com/RustAudio/dasp), which the package
    # does not include.
    ("dasp_sample", "0.11.0"): [(
        "LICENSE-MIT, from the upstream repository",
        "The MIT License (MIT)\n\nCopyright (c) 2016 RustAudio Developers\n\n"
        + MIT_PERMISSION,
    )],
}


# Texts kept beside this script (scripts/licence-texts), for crates whose packages carry none.
TEXTS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "licence-texts")


def kept_text(name):
    with open(os.path.join(TEXTS, name), encoding="utf-8") as f:
        return f.read()


# The objc2 crates (https://github.com/madsmtm/objc2), which the iPhone app's core links:
# MIT, or Zlib OR Apache-2.0 OR MIT, of which MIT is taken. The text is LICENSE-MIT.txt of
# the upstream repository, which the packages do not include.
for _name, _version in [
    ("block2", "0.6.2"),
    ("dispatch2", "0.3.1"),
    ("objc2", "0.6.5"),
    ("objc2-audio-toolbox", "0.3.2"),
    ("objc2-avf-audio", "0.3.2"),
    ("objc2-core-audio", "0.3.2"),
    ("objc2-core-audio-types", "0.3.2"),
    ("objc2-core-foundation", "0.3.2"),
    ("objc2-encode", "4.1.0"),
    ("objc2-foundation", "0.3.2"),
]:
    LICENCE_OVERRIDES[(_name, _version)] = [(
        "MIT, LICENSE-MIT.txt of https://github.com/madsmtm/objc2",
        kept_text("objc2-LICENSE-MIT.txt"),
    )]

# UniFFI (https://github.com/mozilla/uniffi-rs), MPL-2.0: the text is LICENSE of the
# upstream repository, which the packages do not include.
for _name, _version in [
    ("uniffi", "0.33.0"),
    ("uniffi_bindgen", "0.33.0"),
    ("uniffi_core", "0.33.0"),
    ("uniffi_meta", "0.33.0"),
    ("uniffi_parse_rs", "0.33.0"),
    ("uniffi_pipeline", "0.33.0"),
    ("uniffi_udl", "0.33.0"),
]:
    LICENCE_OVERRIDES[(_name, _version)] = [(
        "MPL-2.0, LICENSE of https://github.com/mozilla/uniffi-rs",
        kept_text("MPL-2.0.txt"),
    )]

# Crates of the desktop app whose packages carry no licence file: the text is kept beside this script.
for _key, _label, _file in [
    (("alloc-stdlib", "0.3.0"), "BSD-3-Clause, LICENSE of https://github.com/dropbox/rust-alloc-no-stdlib", "alloc-no-stdlib-LICENSE.txt"),
    (("dlopen2", "0.8.2"), "MIT, LICENSE of https://github.com/OpenByteDev/dlopen2", "dlopen2-LICENSE.txt"),
    (("libappindicator-sys", "0.10.0"), "MIT (of MIT OR Apache-2.0), LICENSE-MIT of https://github.com/tauri-apps/libappindicator-rs", "libappindicator-rs-LICENSE-MIT.txt"),
    (("selectors", "0.41.0"), "MPL-2.0 (servo's stylo), the standard text", "MPL-2.0.txt"),
]:
    LICENCE_OVERRIDES[_key] = [(_label, kept_text(_file))]


# The desktop app on Windows and macOS.
for _name in ["objc2-app-kit", "objc2-core-graphics", "objc2-exception-helper", "objc2-io-surface",
              "objc2-quartz-core", "objc2-user-notifications", "objc2-web-kit"]:
    LICENCE_OVERRIDES[(_name, "0.3.2" if _name != "objc2-exception-helper" else "0.1.1")] = [(
        "MIT, LICENSE-MIT.txt of https://github.com/madsmtm/objc2",
        kept_text("objc2-LICENSE-MIT.txt"),
    )]
LICENCE_OVERRIDES[("mac-notification-sys", "0.6.16")] = [(
    "MIT, LICENSE-MIT of https://github.com/h4llow3En/mac-notification-sys",
    kept_text("mac-notification-sys-LICENSE-MIT.txt"),
)]
LICENCE_OVERRIDES[("webview2-com", "0.39.1")] = [(
    "MIT, LICENSE of https://github.com/wravery/webview2-rs",
    kept_text("webview2-rs-LICENSE.txt"),
)]
# This crate carries Microsoft's WebView2 loader (WebView2Loader.dll and the static library, x86,
# x64 and arm64), which the Windows program is linked with: Microsoft's licence of that loader,
# LICENSE.txt of the Microsoft.Web.WebView2 package (a BSD 3-clause licence, which allows
# redistribution in binary form with this notice kept), is given with the crate's own.
LICENCE_OVERRIDES[("webview2-com-sys", "0.39.1")] = [
    ("MIT, LICENSE of https://github.com/wravery/webview2-rs", kept_text("webview2-rs-LICENSE.txt")),
    ("Microsoft's WebView2 loader, which this crate carries: LICENSE.txt of the Microsoft.Web.WebView2 NuGet package",
     kept_text("microsoft-webview2-sdk-LICENSE.txt")),
]


def metadata(target, features=None, manifest=None):
    extra = ["--features", features] if features else []
    if manifest:
        extra += ["--manifest-path", manifest]
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target]
        + extra,
        check=True,
        stdout=subprocess.PIPE,
        stdin=subprocess.DEVNULL,
    ).stdout
    return json.loads(out)


def linked_packages(meta, root=ROOT_PACKAGE):
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    roots = [p["id"] for p in meta["packages"] if p["name"] == root and p["source"] is None]
    if len(roots) != 1:
        raise SystemExit(f"third-party-notices: {root} not found once in cargo metadata")
    seen = set()
    stack = list(roots)
    while stack:
        pid = stack.pop()
        if pid in seen:
            continue
        pkg = packages[pid]
        if any("proc-macro" in t["kind"] for t in pkg["targets"]):
            continue
        seen.add(pid)
        for dep in nodes[pid]["deps"]:
            if any(k["kind"] is None for k in dep["dep_kinds"]):
                stack.append(dep["pkg"])
    return [packages[p] for p in seen if packages[p]["source"] is not None]


SKIP_DIRS = {"target", ".git", "node_modules"}


def licence_texts(pkg):
    """Every licence file of a crate's package, from its top folder and from below (a crate may
    carry a vendored part under its own licence, as ring's third_party/fiat, or another
    project's files, as schemas/<set>/LICENSE). Names are relative to the crate; a file whose
    text is already given for this crate is not given twice."""
    folder = os.path.dirname(pkg["manifest_path"])
    names = set()
    for root, dirs, files in os.walk(folder):
        dirs[:] = sorted(d for d in dirs if d not in SKIP_DIRS)
        for name in files:
            if LICENCE_FILE.match(name) and os.path.isfile(os.path.join(root, name)):
                names.add(os.path.relpath(os.path.join(root, name), folder))
    if pkg.get("license_file"):
        names.add(os.path.normpath(pkg["license_file"]))
    texts = []
    seen = set()
    for name in sorted(names, key=lambda n: (n.count(os.sep), n)):
        path = os.path.join(folder, name)
        try:
            with open(path, "rb") as f:
                text = f.read().decode("utf-8", "replace")
        except OSError:
            continue
        key = hashlib.sha256(text.encode("utf-8")).hexdigest()
        if key in seen:
            continue
        seen.add(key)
        texts.append((name.replace(os.sep, "/"), text))
    return texts


MIT_MUSL = """musl as a whole is licensed under the following standard MIT license:

Copyright (c) 2005-2020 Rich Felker, et al.

Permission is hereby granted, free of charge, to any person obtaining
a copy of this software and associated documentation files (the
"Software"), to deal in the Software without restriction, including
without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to
permit persons to whom the Software is furnished to do so, subject to
the following conditions:

The above copyright notice and this permission notice shall be
included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT,
TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

(The authoritative text is musl's COPYRIGHT file, https://git.musl-libc.org/cgit/musl/tree/COPYRIGHT;
it also lists the licences of a few parts of musl that are not the authors' own.)
"""


def system_entries(target, musl_version=""):
    """What is linked in and is not a crate: (list line, licence text or None, label). Rust's
    standard library, which every Rust program has (its texts are those of the crates below),
    and, for a musl target, musl libc."""
    entries = [(
        "- Rust standard library (std, core, alloc, built with the Rust toolchain): MIT OR Apache-2.0 (https://github.com/rust-lang/rust)",
        None,
        None,
    )]
    if target.endswith("-musl"):
        ver = f" {musl_version}" if musl_version else ""
        entries.append((f"- musl libc{ver}, linked in statically: MIT (https://musl.libc.org)", MIT_MUSL, f"musl libc{ver}"))
    return entries


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--target", required=True)
    ap.add_argument("--features", default=None)
    ap.add_argument("--package", default=ROOT_PACKAGE)
    ap.add_argument("--manifest-path", default=None, help="a workspace of its own (apps/desktop/Cargo.toml, with --package anyway-desktop)")
    ap.add_argument("-o", "--output", default="-")
    ap.add_argument("--musl-version", default="", help="the musl libc version linked in (a *-musl target)")
    args = ap.parse_args()

    try:
        meta = metadata(args.target, args.features, args.manifest_path)
    except subprocess.CalledProcessError as e:
        print(f"third-party-notices: cargo metadata failed ({e.returncode})", file=sys.stderr)
        return 1
    crates = sorted(linked_packages(meta, args.package), key=lambda p: (p["name"], p["version"]))

    what = "the `anyway-route` program" if args.package == ROOT_PACKAGE else f"`{args.package}`"
    lines = [
        f"Third-party software in {what}",
        "",
        f"Target: {args.target}"
        + (f", features {args.features}" if args.features else "")
        + f". {what[0].upper() + what[1:]} is under the GNU",
        "Affero General Public License, version 3 or later (LICENSE). It is linked",
        "with the crates below, each under its own licence. Each crate's licence",
        "expression is as its manifest gives it; the texts follow the list,",
        "each identical text once.",
        "",
    ]
    by_text = {}
    order = []
    for pkg in crates:
        label = f"{pkg['name']} {pkg['version']}"
        lines.append(f"- {label}: {pkg.get('license') or 'see its licence file'}"
                     + (f" ({pkg['repository']})" if pkg.get("repository") else ""))
        texts = licence_texts(pkg) or LICENCE_OVERRIDES.get((pkg["name"], pkg["version"]), [])
        if not texts:
            lines.append("  (no licence file in the published package)")
        for name, text in texts:
            key = hashlib.sha256(text.encode("utf-8")).hexdigest()
            if key not in by_text:
                by_text[key] = (text, [])
                order.append(key)
            by_text[key][1].append(f"{label} ({name})")
    for line, text, label in system_entries(args.target, args.musl_version):
        lines.append(line)
        if text is not None:
            key = hashlib.sha256(text.encode("utf-8")).hexdigest()
            if key not in by_text:
                by_text[key] = (text, [])
                order.append(key)
            by_text[key][1].append(label)
    lines.append("")
    for key in order:
        text, users = by_text[key]
        lines.append("=" * 72)
        lines.append("Used by: " + ", ".join(users))
        lines.append("=" * 72)
        lines.append("")
        lines.append(text.rstrip())
        lines.append("")

    body = "\n".join(lines) + "\n"
    if args.output == "-":
        sys.stdout.write(body)
    else:
        with open(args.output, "w", encoding="utf-8", newline="\n") as f:
            f.write(body)
        print(f"third-party-notices: {len(crates)} crates, {len(order)} distinct texts, wrote {args.output}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
