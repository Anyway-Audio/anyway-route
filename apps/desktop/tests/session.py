#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
"""A desktop's side of the session bus, for tests/live.mjs: takes the notifications, and is the
panel that shows tray icons ("tray on", "tray off", and "host off" for a panel gone alone). Commands on stdin, one a line; answers and
what the app sends as JSON lines on stdout. Runs on the test's own bus only (dbus-run-session)."""
import json
import sys

from gi.repository import Gio, GLib

NOTIFY = """<node><interface name="org.freedesktop.Notifications">
<method name="Notify"><arg type="s" direction="in"/><arg type="u" direction="in"/><arg type="s" direction="in"/>
<arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="as" direction="in"/>
<arg type="a{sv}" direction="in"/><arg type="i" direction="in"/><arg type="u" direction="out"/></method>
<method name="CloseNotification"><arg type="u" direction="in"/></method>
<method name="GetCapabilities"><arg type="as" direction="out"/></method>
<method name="GetServerInformation"><arg type="s" direction="out"/><arg type="s" direction="out"/>
<arg type="s" direction="out"/><arg type="s" direction="out"/></method>
<signal name="ActionInvoked"><arg type="u"/><arg type="s"/></signal>
<signal name="NotificationClosed"><arg type="u"/><arg type="u"/></signal></interface></node>"""
WATCHER = "org.kde.StatusNotifierWatcher"
WATCH = f"""<node><interface name="{WATCHER}">
<method name="RegisterStatusNotifierItem"><arg type="s" direction="in"/></method>
<method name="RegisterStatusNotifierHost"><arg type="s" direction="in"/></method>
<signal name="StatusNotifierHostRegistered"/><signal name="StatusNotifierHostUnregistered"/>
<property name="RegisteredStatusNotifierItems" type="as" access="read"/>
<property name="IsStatusNotifierHostRegistered" type="b" access="read"/>
<property name="ProtocolVersion" type="i" access="read"/></interface></node>"""

bus = Gio.bus_get_sync(Gio.BusType.SESSION)
items = []
last = 0
owned = None
host = True  # a panel shows the icons
takes = True  # notifications are taken


def say(**what):
    print(json.dumps(what), flush=True)


def notifications(_c, _s, _p, _i, method, args, call):
    global last
    if method == "Notify" and not takes:
        call.return_dbus_error("org.freedesktop.Notifications.Error", "not now")
    elif method == "Notify":
        last += 1
        _app, _r, icon, title, body, actions, _h, _t = args.unpack()
        say(notice={"id": last, "title": title, "body": body, "icon": icon, "actions": actions})
        call.return_value(GLib.Variant("(u)", (last,)))
    elif method == "GetCapabilities":
        call.return_value(GLib.Variant("(as)", (["body", "body-markup", "actions"],)))
    elif method == "GetServerInformation":
        call.return_value(GLib.Variant("(ssss)", ("test", "anyway", "1", "1.2")))
    else:
        call.return_value(None)


def watcher(_c, sender, _p, _i, method, args, call):
    if method == "RegisterStatusNotifierItem":
        name = args.unpack()[0]
        items.append((sender, name if name.startswith("/") else "/StatusNotifierItem"))
        say(tray="registered")
    call.return_value(None)


def watched(_c, _s, _p, _i, prop):
    return {
        "IsStatusNotifierHostRegistered": GLib.Variant("b", host),
        "ProtocolVersion": GLib.Variant("i", 0),
        "RegisteredStatusNotifierItems": GLib.Variant("as", [a + b for a, b in items]),
    }[prop]


def get(item, prop):
    v = bus.call_sync(item[0], item[1], "org.freedesktop.DBus.Properties", "Get",
                      GLib.Variant("(ss)", ("org.kde.StatusNotifierItem", prop)), None, 0, 2000, None)
    return v.unpack()[0]


def menu(item):
    path = get(item, "Menu")
    v = bus.call_sync(item[0], path, "com.canonical.dbusmenu", "GetLayout",
                      GLib.Variant("(iias)", (0, -1, [])), None, 0, 2000, None)
    return path, [(c[0], c[1]) for c in v.unpack()[1][2]]


def command(line):
    global owned, host, takes
    words = line.strip().split(" ", 1)
    if words[0] == "tray":
        if words[1] == "on":
            owned = Gio.bus_own_name_on_connection(bus, WATCHER, 0, None, None)
        elif owned:
            Gio.bus_unown_name(owned)
            owned = None
            items.clear()
        say(done=line.strip())
    elif words[0] == "host":  # the panel alone comes and goes, what keeps the list stays
        host = words[1] == "on"
        name = "StatusNotifierHostRegistered" if host else "StatusNotifierHostUnregistered"
        bus.emit_signal(None, "/StatusNotifierWatcher", WATCHER, name, None)
        say(done=line.strip())
    elif words[0] == "notices":
        takes = words[1] == "on"
        say(done=line.strip())
    elif words[0] == "menu":
        _, entries = menu(items[-1])
        icon = get(items[-1], "IconPixmap")
        tip = get(items[-1], "ToolTip")
        say(menu=[e[1] for e in entries], icon=hash(str(icon)), tip=tip[2] or tip[3])
    elif words[0] == "press":
        path, entries = menu(items[-1])
        n = next(i for i, e in entries if e.get("label", "").replace("__", "_") == words[1])
        bus.call_sync(items[-1][0], path, "com.canonical.dbusmenu", "Event",
                      GLib.Variant("(isvu)", (n, "clicked", GLib.Variant("i", 0), 0)), None, 0, 2000, None)
        say(done=line.strip())
    elif words[0] == "click-notice":
        bus.emit_signal(None, "/org/freedesktop/Notifications", "org.freedesktop.Notifications",
                        "ActionInvoked", GLib.Variant("(us)", (int(words[1]), "default")))
        say(done=line.strip())


def read(source, _condition):
    line = source.readline()
    if not line:
        loop.quit()
        return False
    try:
        command(line)
    except Exception as e:  # said to the test, which fails on it
        say(error=f"{line.strip()}: {e}")
    return True


info = Gio.DBusNodeInfo.new_for_xml(NOTIFY).interfaces[0]
bus.register_object("/org/freedesktop/Notifications", info, notifications, None, None)
info = Gio.DBusNodeInfo.new_for_xml(WATCH).interfaces[0]
bus.register_object("/StatusNotifierWatcher", info, watcher, watched, None)
Gio.bus_own_name_on_connection(bus, "org.freedesktop.Notifications", 0, None, None)
loop = GLib.MainLoop()
GLib.io_add_watch(sys.stdin, GLib.IO_IN | GLib.IO_HUP, read)
say(ready=True)
loop.run()
