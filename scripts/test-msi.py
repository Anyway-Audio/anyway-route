# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

"""What packaging/windows/anyway-route.wxs must keep saying, read as XML on any system.

Usage: python3 -I scripts/test-msi.py

An audio computer may be in a show: the installer never restarts it by itself, and stops the
program before its file is replaced (an install, an upgrade, a repair, a removal). Whether Windows
Installer does as it is told is for the release's own run on Windows to show.
"""

import os
import re
import sys
import xml.etree.ElementTree as ET

here = os.path.dirname(os.path.abspath(__file__))
FILE = os.path.join(here, "..", "packaging", "windows", "anyway-route.wxs")
NS = "{http://wixtoolset.org/schemas/v4/wxs}"


# What the installer knows at each of these: which features are there (3) or not (2), what is asked
# for each of them, and the properties. Every feature the same.
FIRST = {"installed": 2, "asked": 3}
REPAIR = {"installed": 3, "asked": 3, "REINSTALL": "ALL"}
REPAIR_ENGINE = {"installed": 3, "asked": 3, "REINSTALL": "Engine"}
REMOVAL = {"installed": 3, "asked": 2, "REMOVE": "ALL"}


def holds(condition, given):
    """A condition of the kind used here (feature states, REMOVE, REINSTALL, NOT, AND, OR)."""
    def fact(m):
        what, name, sign, value = m[1], m[2], m[3], m[4]
        if what:
            return str(given["installed" if what == "!" else "asked"] == int(value))
        have = given.get(name, "").upper()
        if sign == "~=":
            return str(have == value.strip('"').upper())
        if sign == "><":
            return str(value.strip('"').upper() in have and have != "")
        return str(bool(have))
    words = re.sub(r'([!&]?)\b(?!(?:NOT|AND|OR)\b)(\w+)(?:(~=|><|=)("[^"]*"|\d+))?', fact, condition)
    words = words.replace("NOT", "not").replace("OR", "or").replace("AND", "and")
    left = set(re.findall(r"\w+", words)) - {"True", "False", "not", "or", "and"}
    assert not left and not re.search(r"[^\w\s()]", words), f"a condition this test does not know: {condition}"
    return eval(words, {"__builtins__": {}})  # only the words above are left


def built(text, app):
    """The file as it is built with the desktop app in it (AppExe is given), or without."""
    out, on = [], [True]
    for line in text.splitlines():
        word = line.strip()
        if word.startswith("<?ifdef") or word.startswith("<?ifndef"):
            is_app = "AppExe" in word
            on.append((app if word.startswith("<?ifdef") else not app) if is_app else True)
        elif word == "<?else?>":
            on[-1] = not on[-1]
        elif word == "<?endif?>":
            on.pop()
        elif all(on):
            out.append(line)
    assert len(on) == 1
    return "\n".join(out)


def faults(text):
    out = faults_of(built(text, False)) + faults_of(built(text, True))
    # docs/packaging/windows.md: only the MSI that has the app removes what was kept for each user.
    for app in (False, True):
        if ('Action="ForgetData"' in built(text, app)) != app:
            out.append(f"what was kept for each user is {'left by the MSI with the app' if app else 'removed by the MSI of the engine alone'}")
    return out


def faults_of(text):
    root, out = ET.fromstring(text), []
    say = out.append
    values = {p.get("Id"): p.get("Value") for p in root.iter(NS + "Property")}
    if values.get("REBOOT") != "ReallySuppress":
        say("the computer may be restarted: REBOOT is not ReallySuppress")
    if values.get("MSIRESTARTMANAGERCONTROL") != "Disable":
        say("the Restart Manager may shut programs down: it is not disabled")
    if list(root.iter(NS + "ForceReboot")) or list(root.iter(NS + "ScheduleReboot")):
        say("a restart is asked for by the package itself")
    steps = {c.get("Action"): c for c in root.iter(NS + "Custom")}
    stop, start = steps.get("TaskRemove"), steps.get("TaskAdd")
    # Each step says the one it goes before; the last of them, that files are taken away.
    at, seen = stop, []
    while at is not None and at.get("Before") not in seen:
        seen.append(at.get("Before"))
        at = steps.get(seen[-1])
    if "RemoveFiles" not in seen:
        say("the program is not stopped before files are taken away or replaced")
    else:
        for what, given in {"a repair": REPAIR, "a repair of the engine": REPAIR_ENGINE, "a removal": REMOVAL}.items():
            if not holds(stop.get("Condition"), given):
                say(f"the program is not stopped at {what}")
        if holds(stop.get("Condition"), FIRST):
            say("a first install stops a program that is not its own")
    if start is None or not all(holds(start.get("Condition"), g) for g in (FIRST, REPAIR, REPAIR_ENGINE)) or holds(start.get("Condition"), REMOVAL):
        say("the program is not started by an install or again after a repair, or is after a removal")
    if not any(m.get("AllowSameVersionUpgrades") == "yes" for m in root.iter(NS + "MajorUpgrade")):
        say("a rebuilt package cannot replace its first build")
    return out


def main():
    with open(FILE, encoding="utf-8") as f:
        text = f.read()
    found = faults(text)
    # And it finds each of them when it is there.
    again = ' OR REINSTALL~=&quot;ALL&quot; OR REINSTALL&gt;&lt;&quot;Engine&quot;)" />'
    for old, new, words in (
        ('Value="ReallySuppress"', 'Value="Suppress"', "restarted"),
        ('Id="MSIRESTARTMANAGERCONTROL" Value="Disable"', 'Id="MSIRESTARTMANAGERCONTROL" Value="0"', "Restart Manager"),
        (again, ')" />', "stopped at a repair"),
        ('<Custom Action="ForgetData" Before="RemoveFiles"', '<Custom Action="ForgetData" After="RemoveFiles"', "before files"),
        ('<Custom Action="TaskRemove" Before="RemoveFiles"', '<Custom Action="TaskRemove" After="RemoveFiles"', "before files"),
        ('<Custom Action="TaskRemove" Before="RemoveFiles"', '<Custom Action="ForgetData" After="TaskRemove" /><Custom Action="TaskRemove" Before="RemoveFiles"', "engine alone"),
    ):
        if old not in text:
            found.append(f"not there any more, look at this test: {old}")
        elif not any(words in f for f in faults(text.replace(old, new))):
            found.append(f"this test does not see: {new}")
    for f in found:
        print(f"test-msi: FAILED: {f}", file=sys.stderr)
    sys.exit(bool(found))


main()
