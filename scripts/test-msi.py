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


def holds(condition, **given):
    """A condition of the kind used here (names, REMOVE~="ALL", NOT, OR), for these properties."""
    words = condition.replace('REMOVE~="ALL"', str(given.get("REMOVE", "").upper() == "ALL"))
    words = re.sub(r"\bREINSTALL\b", str(bool(given.get("REINSTALL"))), words)
    words = words.replace("NOT", "not").replace("OR", "or").replace("AND", "and")
    left = set(re.findall(r"\w+", words)) - {"True", "False", "not", "or", "and"}
    assert not left, f"a condition this test does not know: {condition}"
    return eval(words, {"__builtins__": {}})  # only the words above are left


def faults(text):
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
    if stop is None or stop.get("Before") != "RemoveFiles":
        say("the program is not stopped before files are taken away or replaced")
    else:
        for what, given in {"a repair": {"REINSTALL": "ALL"}, "a removal": {"REMOVE": "ALL"}}.items():
            if not holds(stop.get("Condition"), **given):
                say(f"the program is not stopped at {what}")
        if holds(stop.get("Condition")):
            say("a first install stops a program that is not its own")
    if start is None or not holds(start.get("Condition"), REINSTALL="ALL") or holds(start.get("Condition"), REMOVE="ALL"):
        say("the program is not started again after a repair, or is after a removal")
    if not any(m.get("AllowSameVersionUpgrades") == "yes" for m in root.iter(NS + "MajorUpgrade")):
        say("a rebuilt package cannot replace its first build")
    return out


def main():
    with open(FILE, encoding="utf-8") as f:
        text = f.read()
    found = faults(text)
    # And it finds each of them when it is there.
    for old, new, words in (
        ('Value="ReallySuppress"', 'Value="Suppress"', "restarted"),
        ('Id="MSIRESTARTMANAGERCONTROL" Value="Disable"', 'Id="MSIRESTARTMANAGERCONTROL" Value="0"', "Restart Manager"),
        ('<Custom Action="TaskRemove" Before="RemoveFiles" Condition="REMOVE~=&quot;ALL&quot; OR REINSTALL"',
         '<Custom Action="TaskRemove" Before="RemoveFiles" Condition="REMOVE~=&quot;ALL&quot;"', "a repair"),
    ):
        if old not in text:
            found.append(f"not there any more, look at this test: {old}")
        elif not any(words in f for f in faults(text.replace(old, new))):
            found.append(f"this test does not see: {new}")
    for f in found:
        print(f"test-msi: FAILED: {f}", file=sys.stderr)
    sys.exit(bool(found))


main()
