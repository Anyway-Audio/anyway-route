# Changelog

What a user of Anyway Route (called Cielo until this release; entries below
that name it Cielo) will notice, release by release. Anyway Route is in beta
(alpha until 0.1.0-beta.1): any release may change how it behaves on the network and over AES70, and
each change of that kind is marked **Changed** or **Breaking**. The rules
of the AES70 face are in `docs/aes70.md`; those still provisional are
listed at its end.

## Unreleased

### Breaking (macOS): the Anyway Card's memory goes to the engine of the user at the screen

- Built on the Anyway Card's layout 3 (Anyway Stream): the card's
  memory goes only to programs of the user at the Mac's screen. The package's agent of another
  user (a background session of fast user switching, say) holds neither the card nor the
  network ports: it says so once, waits, and starts when its user is back at the screen; an
  engine whose user has left the screen for 2 s stops and lets both go. A driver of another layout is said with what to do: update Anyway
  Route (a newer driver) or reinstall it (an older one).
- The package's agent runs `run --wait-for-ports`: a port another program holds (another
  user's Anyway Route) is waited for, not a reason to end and be started again every 2 s. The
  program run by launchd as `audio.anyway.route` does the same without the flag, so an agent an
  older package wrote for another user does too. After a wait for the screen, a named
  interface's address is read again.
- The package restarts Core Audio with `killall coreaudiod` (`launchctl kickstart -k` is refused
  with System Integrity Protection on) and checks, for up to 10 s, that the driver Core Audio
  runs is the new one (`anyway-route card-version`, new); when it is not, its old helpers and
  Core Audio are ended with SIGKILL once, and then the install finishes and asks for a restart
  of the Mac, in the installer's log (`/var/log/install.log`), not its window. The uninstall
  does the same. The driver in place is kept aside during the install and put back if the new
  one is not in place. The package agent of every other user logged in is started again on the
  new program (`launchctl kickstart -k gui/<uid>/…`; when refused, the log says it takes the
  new program at that user's next login).
- The package's scripts and `uninstall.sh` run only the system's own commands (their own
  PATH), and run nothing as a user from a folder another user can write. Uninstall with
  `sudo /bin/sh /usr/local/share/anyway-route/uninstall.sh`.
- Going back to an earlier release: its program does not take `--wait-for-ports`, so stop and
  remove each other user's agent first (`sudo launchctl bootout gui/<uid>/audio.anyway.route`,
  or `uninstall.sh`), else launchd starts it again and again.

### Added: on the page, a send's channel without an input, and one Remove a stream

- Every text an engine gives a controller can be asked for by number, with its details, so that a
  screen can show it in another language: history lines, events, device states, checks and the texts
  of the Dante output blocks (AnywayDevice GetTextDetails, 3.19), and why a command was refused
  (GetRefusal, 3.20). Needs Anyway Control's class version 4 of AnywayDevice; the English reads as
  before. Many history lines have no number yet: for those the English is shown.
- **"No input"** in the choice of a send's channel, on the device's page: the channel sends silence and those who receive
  it keep their channel numbers. Not for the only channel that has an input; on the last channel it drops the channel, asked first.
- **A Remove for each stream on no output** under the matrix ("Console · Organ loft"), and one for all where there are more than
  three on an engine. Asked first, as before; Undo does not bring a removed stream back.

### Added: alerts by number

- Every alert goes to controllers as numbered sentences with typed details beside its English
  (GetAlertDetails, AnywayEngine 3.40), so that a screen can show it in another language. The numbers
  are in `words/sent.txt` and never change.

### Added: a choice of language on the page

- **"Language"** in Settings, on the page. English stays as it was. The only other choice so far is Pirate, a joke in tone only,
  which shows that the page can be read in another language; names, numbers and addresses stay as they are.
- The browser remembers the choice. Without one, the page takes the first language the browser asks for that there is.
  A language is fetched from the engine when it is chosen, so it works without the internet. What an engine writes into
  its history stays in English.

### Changed: clocks are leader and follower

- **Every word of ours says leader and follower:** the page, alerts, the event log, error messages and documents.
  "Grandmaster" stays, and so do names that others fix (NMOS `master_enable`). Alert numbers and AES70 numbers are unchanged.
- **New names in `/metrics`:** `anyway_route_ptp_leader_messages_total`, `anyway_route_ptp_leader_interval_seconds`,
  `anyway_route_ptp_leader_sync_rate_ratio`, and the alert kind `leader_contested`.
- **Deprecated, written beside them for one release:** `anyway_route_ptp_master_messages_total`,
  `anyway_route_ptp_master_interval_seconds`, `anyway_route_ptp_master_sync_rate_ratio` and the kind `master_contested`.
  Change dashboards and alert rules now. While both are written, a sum over all alert kinds counts this one twice.

### Added: a report of all engines from the page

- **"Report"**, in Alerts on the page: one press asks all engines, or those ticked, and puts their reports into one file:
  log, versions, computer, network, state, patch. It is shown first, then saved. An engine that does not answer, or whose version gives no
  report, is named in it.
- **Names, addresses and identities are replaced by codes,** and one device has one code in the parts of all engines. What the codes
  stand for is a second file, for you alone. The page sends nothing anywhere.
- **New over AES70:** GetReport (AnywayDevice 3.18) answers, with at most 256 KiB (64 KiB with `--profile small`).

### Fixed: a sender known only from a gateway's word, taken back

- A gateway's announcement named a stream's sender, and was then corrected or withdrawn. Once a
  device announced that name itself, a receive could go on playing the earlier sender under it.
  It now goes by what is announced.

### Fixed: levels of sound devices opened directly

- **The outputs of a sound device opened directly have levels**: the engine started without `--card`, and every sound output
  beside the card on macOS and Windows. They said "not measured" before.

### Fixed: a stream added by its description

- **It stands under "Added by description"**, not under "Not found", and is red only when it is routed and nothing of it comes.
  Before it is routed it says "No outputs", no longer "No sound arriving".
- **Its last route taken off, it stays,** so that the description need not be pasted again. "Remove" under the matrix takes it away.

### Added: two networks joined by one computer (Linux)

- **"Join two networks"** under "Sets": a computer with a cable in each of two networks gives the other network the time of
  its own, and brings chosen streams over, 8 ms later, sample for sample. The names, addresses and session numbers may be
  the same in both; control and discovery stay apart.
- **Nothing is joined unasked.** Before a join the page shows both networks, their clocks, how far the other network's time
  moves, and why a join is not possible. A network that is not recognised gets nothing until a person said yes.
- **In the matrix it stands under the other network and its own device there,** with "+8 ms", and its trace has the step
  between the networks. While two are joined the page has a tab "Networks".
- **Three alerts:** no cable to the other network, another clock leads there, time not followed there. Each ends by itself.
- **A stream brought over keeps its address and numbers**, also over a restart. Without a join, nothing of it runs and no
  file is made. The file is `networks.toml` ([docs/networks-file.md](docs/networks-file.md)).
- **Not yet:** a second computer that stands by, macOS and Windows, alerts of its own. Tried between simulated networks
  only, not with real switches or other makers' devices.

### Added: a Dante source in steps

- **"Receive steps"** on a Dante device's page: what to set in Dante Controller so that it can be received, and the route,
  one step after the other. A step is done only when an engine has seen it: the device found, its AES67 flow announced,
  its route playing. AES67 mode and the restart say "Not visible from here".
- **No real Dante device has been tried** with these steps.
- **Maker, model and firmware** of a Dante device stand on its page, as far as the device announces them by DNS-SD and word for
  word ("Audinate", "DIOUSBC", "4.3.0"). Over AES70: the object `Dante Devices`.

### Added: a stream's description (SDP), copied and pasted

- **"SDP"** at a send on its device's page shows its description, and "Copy" copies it: for devices that do not find the send
  by themselves.
- **A description can be pasted** under "Receives" of a device: the stream is then in the matrix with all its channels,
  though nobody announces it, for that device alone. A text that cannot be read is refused with the line and the fault.
- **Changed:** a stream under "Not found" shows all the channels its description has, not only those routed.

### Changed: a USB card's inputs are sent sooner on Linux

- **Changed:** the inputs of a USB sound card that is opened directly (`--card device --input-device hw:...`) are sent 12 ms
  after their capture; it was 25. Every other input is sent after 25 ms as before: through PipeWire, on a Mac, on Windows.
  A USB card that does not keep up at that is opened again and sent after 25.
  So two microphones on two computers, one of each kind, are 13 ms apart. `--inputs-in-step` sends the card's after 25
  as well.
- **What a device receives plays 4 ms sooner**, on every engine alike: the network is allowed 5 ms and the packet's
  length, 6 ms for packets of 1 ms, not 10. Late audio raises it, with one short gap, as before. Two paths keep what they
  had. An engine of an older version plays 4 ms later than one of this: update those that play together.
- **GetLatencies** says it: for each send, how long after its capture its audio leaves. It answered nothing until
  now. The device's page shows it: "Input delay", "12 ms".

### Added: a headless box in one command

- **`sudo anyway-route headless`** sets up a computer nobody logs in to (Linux with systemd): the engine runs from the
  computer's start, a frozen computer is started again by its hardware watchdog, the journal stays in memory, security updates
  come in and stop nothing. An engine that ran as your own service is taken along with its routes, name and device ID. No
  sound card unless you ask (`--card`). `--undo` puts back what was there. (docs/service.md, "A headless box")
- **With no login at all:** a cloud-init file for Ubuntu Server, on a Raspberry Pi or any computer: it installs Anyway Route at the
  first start and names the box `anyway-` and four characters of its hardware address. Tested in containers, not yet on a Raspberry Pi.

### Added: is there a newer version?

- **One computer of a system asks anyway.audio once a day** which version is the newest, through the system's `curl`. It sends
  nothing about you, and nothing is downloaded or installed. The page then says "0.1.0-beta.6 is out. This system runs
  0.1.0-beta.5." Off for the whole system: Settings on the page, "Look for new versions". Off for one computer:
  `--no-version-check`. A program you built yourself never asks. (docs/service.md)
- **Which computer first:** the details at the page's header give the order of updating and what to type on each: the
  engine that sends the Dante lines last.
- AES70: two objects, `Version Check` and `Newest Version`; the announcement has the keys `look=` and `newest=`.

### Added: replace a broken computer

- **"Replace a computer"**, in Sets on the page: choose the broken computer and a new one, press Replace. The new one gets the
  name, location, sends with their addresses, routes, channel names, PTP role and Dante output blocks' place of the old
  one, and its device ID, so the routes of all others go on. It keeps its own sound device and start options.
- **Nobody has to have saved anything:** every engine keeps a copy of every other one, a minute old at most. "Save system" puts
  the whole system in one file, and "Load system" reads it.
- **Nothing that plays is stopped:** a computer with a route or more than one send is not taken as the new one, and the place of a computer
  that still answers or sends is not given away.
- **When the old computer comes back** it stays silent, sends nothing, and says so (alert 53, with the address of the one that
  has its place). A person chooses "Play here" or "New identity" on it.
- **Changed:** an engine looks for 1.5 s, at each start, whether another computer has its place, before it sends or plays. Not with
  `--no-announce` or without DNS-SD.
- **Not changed by it:** a list of trusted PTP leaders that names the old computer's clock. Change it by hand.
- **New over AES70:** GetPlace, TakePlace, GetPlaceState and SetPlacePlays (AnywayRoutes 3.6 to 3.9), device states 5 to 7, alert 53.

### Added: Ready check

- **"Ready check"**, beside "Sets" on the page, answers "Ready for the show?" from what all devices say: every route plays,
  with no late packets; every send sends; one PTP leader; nothing waits for TAKE; the Dante spare stands by; one version;
  no alerts. Each line names the fault, the devices and what to do.
- **Three answers:** "Not ready: 2 things", "Ready, 3 things not checked", "Ready: 6 devices seen". It is never plain
  "Ready" while a device is out of reach or was not read, or anything was not looked at. At the end stands what no
  device can see: Dante receivers, receivers of other makers, loudspeakers.
- **Who must be there** comes from the set last opened in Sets: a device of it that is missing is a fault.
- **An engine checks itself** (AES70: GetChecks): multicast, cable, PTP clock, sound card, patch file, discovery. Not
  checked yet: the IGMP querier, the energy saving of the cable's port (EEE), the message address. So with these engines the
  best answer there can be today is "Ready, 2 things not checked". An engine of an older version reads "Own checks: update needed".

### Added: the delay, the address, and which computer it is

- **A delay for each route.** On a device's page, "Delay" of a receive takes 1 to 250 ms; empty is automatic, as before. In grey
  stands what it plays at now. It is kept over a restart, and a change is heard without a gap. Where the sound output or the
  network needs more, it plays at that, and the history says so. Over AES70: SetLinkOffset and GetLatencies.
- **A send's address can be typed** on its device's page, beside "New". It is asked first: what receives it is silent until it
  follows. An address another device announces, or one of the engine's own, is refused.
- **Identify**, a button on a device's page: for 10 s the page which that computer serves shows its name large. A computer
  with no page sounds a quiet tone, only on outputs with no route, and only after a question. It is the standard AES70 object.
- **A computer's own input on its own output** goes there directly, and no longer by the network.
- **A channel can be taken out of a send** over AES70; the others keep their numbers, and that one is silent.
- **Listen in the browser** to the sends of the computer that serves the page: one at a time, one press starts and stops it.

### Changed: a device you accepted plays on

- **Changed:** when a spare device stands in for a stream's own and you press "Accept this unit", it plays on when the old
  one comes back, also after a restart. Until now the sound jumped back within a second. Alert 24 names both devices, with
  two buttons: "Change over" and "It is right". If the accepted one falls silent, the announced one plays after 2 s.
  An older engine that reads the patch ignores the word and does as before.

### Added: the Listen page in the apps' core

- **Listen**, a page of its own for the iPhone app: a row for each channel or stereo pair that can be heard, under the
  device that sends it, and what plays now. One press plays it, in every state of the lock. Two channels are a pair by
  their names ("Keys L", "Keys R"), or as the only two of a stream that nobody named. (The app does not show it yet.)

### Changed: clearer screens in the iPhone and iPad app

- **Start screen** while no device is known: what to install and where, this phone's network, when it last searched, and
  the ways to add a device. When the system refuses the local network, a screen says so and opens Settings.
- What waits for **Take** is one line at the bottom, with **Cancel** and **List**.
- **Device page:** each channel with where it is played and each output with its source, with their levels; name and location, clock and details below, closed until pressed.
- **Alerts** say the fault, the device and output, since when, and the source, each with one button. After a take that
  failed in part, the list says first what failed and why, with **Plan again** under it.

### Added: Undo after a take, and a take that is whole on each device

- **Undo**, beside the line that says how a take went: one press puts back what the take changed, on every device.
  An output that somebody changed since is left as it is, and counted ("Undone · 1 changed since").
- **Changed:** each engine is given its part of a take in one call (AnywayRoutes Take): all of it is made there, or
  none. (An output that somebody else changed before the press is left out of it, and named.) An engine from before this release gets the separate calls as until now, and so do outputs on Dante output
  blocks; those have no Undo.
- Two engines on one computer have one address. A take no longer reads one's sends as the other's.

### Added: saved sets

- **Sets**, beside the matrix: what plays now saved under a name, for all devices, one location, one device, or only
  what is planned. The list says which set is what plays now, and how many outputs the others would change; a set
  names each of them. **Recall** plans the set in **Edit**: nothing changes before **Take**. A device, output or
  source that is not there is left out and named.
- Every engine that keeps sets keeps all of them (at most 64). One that was off is given what it missed when a page
  with Sets open and unlocked sees it again. A set changed on two screens at once is kept twice: "Show open (2)".
- A set can be replaced, renamed, protected (it asks once more) and deleted; replacing and deleting can be undone.
  All sets can be downloaded as one file, and loaded from it. The iPhone and iPad app has them too, but for the file and protecting.

### Added: the clocks in the apps

- **Clock**, a page of the desktop app beside its engines (and in the menu **Engine**), and in the core for the
  iPhone app: one sentence says whether everyone is in step, or who is not; then the clock that leads and what it
  says of itself, each device that follows it with how far off it is, and those that do not say. Two clocks that
  lead at once, and devices on separate clocks, are said plainly. A device is never called locked while it says
  that it is not.

### Added: levels in the apps' core

- Every send and receive on the screen has a level, as on the routing page, and so have this phone's two ears. The
  engines are asked only for what is on the screen, and for nothing while the matrix is not shown. (The iPhone
  app does not draw them yet. The desktop app shows the engine's page, which has them at its sends.)

### Changed: the iPhone and iPad app

- **Every device that is found can be used at once.** Nothing has to be added or allowed first: no "Add as
  mine", no "Allow changes". Nor does the app ask about a device
  that has another's address or name by now: that is a row of its own, and works at once. One you added or used
  stays, grey, "not found", with its routes; nothing planned for it goes to the other, and it lives again when
  it is back, at any address. **Remove** takes it away. A device that was only found leaves the list after ten
  silent minutes. The desktop app does the same.
- **A device's page has a lock of its own, Locked or Edit, never Direct.** A touch on a field while it is
  locked points to the lock. Its model, version, page, metrics, state and access are read now; what a device
  does not say has no line. Its groups of channels stand side by side, each numbered from 1, and scroll with a
  swipe.
- **The app turns**, on an iPhone and on an iPad, where it fills its window, in a split view too.
- The header says how many devices are there, "3 of 4 live", where a cross stood beside "Live". Names over the
  columns have two lines. An output that something is routed to stands beside the fold of a computer's other
  outputs, not in it. The matrix comes to rest on whole rows and columns.
- What cannot be routed (a pinned engine, one that another controller has locked, a viewer's access) is said at
  the tap, not after Take. The tags over the columns follow the routing page: Apps, and no JACK.

### Fixed: in Edit, listening on the iPhone waits for Take

- A press on **This phone** in Edit played at once, and could have an engine start a send to the phone.
  It is planned now, marked, counted and carried out by **Take**, as every other crossing.
- **Changed:** **Direct** is the lock held for a second, not 0.6 s; the word fills in while it is held, and
  the button blinks while it is on, as on the routing page.
- **Changed:** the first start after an installation is in Direct, and says so, until the lock is touched.
  An app that is updated opens Locked as before.
- The iPhone answers the finger: a press, a take done, a refusal, Direct.

### Added: Dante output blocks in the apps

- A Dante output block is a Receive section on the iPhone as on the routing page, routed in Direct and by
  Take. What a Dante device plays is not reported. A block is set up on the routing page, under
  **Dante out**. The desktop app shows the engine's own page, with all of it.
- **Changed:** the iPhone app keeps one log of its listening, `listen.engine.log`, in two files of 1 MiB at
  most, in the engine's form. `listen-history.log` is not written any more; an old one is left alone.

### Added: packages of the desktop app

- `anyway` for Linux (deb, rpm, pacman; x86-64 and arm64) and a macOS installer with choices (App,
  Engine, Sound card), and an MSI with the App feature. The engine and the sound card are
  recommended, never required, and removing one never touches the other or the user's routes.
  The app's licence notices (`THIRD-PARTY-NOTICES.txt`) are made from its own workspace for each
  system. Not released by any job; see `docs/packaging/desktop-parity.md`.

### Changed: the engine's Debian package

- `anyway-route` for Debian and Ubuntu adds `/etc/apt/apt.conf.d/60anyway-route`: `apt autoremove` never
  takes the engine. It would have, once the app that recommended it is removed. Removing it by name
  works as before.

### Added: when a device on the phone last answered

- The iPhone app's core notes when each device the person added last answered, to the hour,
  beside it in its list. `silent_devices` gives those that do not answer now. Only those
  tried from here in vain, on a network the phone is on, while another of the person's
  own there answered,
  are offered to be forgotten together (`forget_silent`), the longest silent first; those with
  no answer noted, and those of which it cannot be told from here (a site the phone is not at,
  or just after the start), are listed apart. One that has answered since the person read the
  list is kept, and that is said. (The app does not show it yet.)

### Changed: the phone's lock is the routing page's: Edit, Take, Direct

- **Unlocked is gone on the iPhone too.** A press on **Locked** goes to **Edit**: presses in the matrix
  are planned and change nothing until **Take**, which carries all out at once and locks again.
  **Direct**, the button held, is what Unlocked was. The rules, the words, the list of what waits and the
  marks are the page's: they are the same code.
- What is planned, and what a take left undone, is kept when iOS closes the app, as the page keeps it
  over a reload. Nothing of it is carried out by itself.
- A take in which one engine receives and also sends to another one of the take is made whole. A part
  could be left out ("Stagebox is being read"), more often the more unequal the ways were.
- Of two entries with one device ID (a copied card, or one engine at two addresses) both are planned
  and taken. The second was said to be "another device now".
- A crossing of a device that is not one's own is refused at the tap in Edit, not after **Take**.
- When an engine that gave no answer to a take answers again, the list says what it plays.
- Listening is the phone's own: its two columns are switched at once in Edit too.
- Of two sends of one name the phone asks for the one pressed, by its address; where an engine cannot
  tell them apart, that is said and nothing is changed. Before, either could play.
- A computer's sound outputs stand in the phone's matrix as on the page, the others behind their fold.
- When a change was sent and had no answer, the phone says what the page says: "No answer: maybe made.
  Look before you press again."

### Changed: the phone

- **A change the phone has given up is not made later by itself.** One picked while the Wi-Fi was
  away was said to be unreachable, and then made when it came back, over what somebody had set
  since. Now the engine is asked a question first, and nothing is sent without its answer. Where
  the way goes just after, the connection is ended so that nothing more of it arrives, and the
  phone says that the change may have been made and reads the engine anew. An engine has 3 s for
  each answer (it was 3 s for everything, the wait for the picks before it included), so quick
  picks and slow ways work.
- **A pick on the phone does not undo somebody else's change.** It was planned from what the phone
  had last heard: with a stream on outputs 1 and 2, taken off 1 by somebody while the phone's
  Wi-Fi was away, taking it off 2 on the phone put it back on 1. Now the phone reads the engine's
  routes first and changes only the output pressed. Listening asks for the inputs the stream
  carries now. When the engine does not answer a pick, those waiting behind it are not made
  later either.
- **An engine that is connected and does not answer is said so.** One whose AES70 side went on
  sending keep-alives while the engine behind it stood still was shown as it had been, with
  nothing said. After 3 s without an answer it now says "Not answering. Shown as of 14:05." until
  the next answer, and the connection is kept. An engine that is asked nothing else is asked one
  small question about every 10 s, on the phone only while the app is on show. One that stands
  still again and again says "Answers only now and then." The iPhone's header shows a cross for
  such an engine, and says "No answer" when none answers. The desktop app tells one that does not
  answer by the rules it has for an engine that is lost.
- **"Somebody changed this at the same moment. Look."** is said when the engine reports a change
  of somebody else's to the same stream or output just as a pick is made: which of the two holds
  is to be seen.
- A pick ends 20 s after its turn at the latest, and waits 10 s at most for the picks before it.
- A device a person added is saved before it is shown as reached: an app closed in that instant
  did not find it again.
- **The phone keeps every device a person added.** Only IPv4 addresses that had answered once
  were saved: one typed by its host name, paired by an IPv6 address or never reached did not
  come back after a restart. Each is now saved the moment it is added, as it was typed; a name
  is looked up again at each connection, each of its addresses tried in turn. A device added by
  its name and found at its address is listed once. A damaged list keeps what can be read of
  it, where one bad byte lost it all. None is ever dropped for another: past 256 the app says
  that a new one is not saved. `forget` lets go of a device; the app offers it on the
  device's page.
- **An address is not a device.** The phone saves which device each one a person added or used is (its
  device ID and name). When another answers there one day, that is a row of its own: nothing done to the old
  one's row reaches it. Every act a person is asked about (Forget, pair) takes the device as they read about
  it, and does nothing but say so when another is there by then.
- **What the phone's own Bonjour browser hears is held to the rule for found devices.** The iPhone app
  gives it to the core (`found_nearby`) by the service's name, and tells it again of what it
  still hears every 20 s; it learns each address by DNS-SD and no longer opens a connection to
  every device that announces itself before the rule is asked.
- **No device takes another's place on the phone for what it says of itself.** One found that
  claims the device ID of one the person added is listed beside it, and a line says so; so are
  two of the person's own that answer at once with one ID (cards cloned from one image).
### Fixed

- **Two people who change one stream's outputs at the same instant both get what they pressed.** Before, one of the
  two changes was lost, and both were told that it was made. The same goes for a TAKE beside somebody's single press,
  and for two channels of one send. If both change the same output, the later press holds, and both see it.
- This takes the new version on the engine, and the new page or phone app. An older one works as before: it still sends
  all outputs of a stream at once, and can undo what somebody else changed a moment earlier.
- **For AES70 controllers:** a new object, `Anyway Routes`, changes single entries of a channel map
  ([docs/aes70.md](docs/aes70.md#anywayroutes-role-anyway-routes)). SetEndpointChannelMap is as it was.

### Changed: the page

- **The matrix shows what each output receives:** a level over its number, as the iPhone app does.
- **A stream a phone listens to is listed once,** not a second time as "(phone 50004)".
- **Scrolled down, the matrix keeps a short header** on every screen, not only on a phone: each device's
  name over its outputs' levels and numbers. The grid's lines no longer show through beside it.

### Fixed: who plays on the second path

- **A stream over two paths no longer plays the wrong device.** This mends the known limit of 0.1.0-beta.9 of that
  name. While a stream's device was off and another device was heard on the second path alone, that one could play on
  after the right device had come back. Now the device that announces the stream itself takes its place within 3 s.
- **The right device is no longer thrown off** when its first network port fails and another device of the same name
  comes. It plays on by its second port. If the other one did take its place, the right one is back as soon as that
  one is gone.
- **A device that you accepted while it played on the second path alone plays on,** also when another one is
  announced under the name. An alert says at once that both send. Your answer holds until the stream moves to another
  address, or the engine starts again.
- **Another device is no longer taken for the right one** because it once played on the second path in its place, or
  because it announces the stream for the device that sends it.
- **When only the second path is heard and nothing says whose it is,** the output is silent and the page says why.

Known limits:

- **One device that announces two names at one address,** without taking the first back, cannot be told from one that
  was renamed: the newest name counts.
- **A device renamed without announcing it** plays on under the old name: nothing on the network tells.

### Fixed: small faults

- **A patch file written by a newer version is left alone, as such.** It was taken for a damaged one when a newer version had changed the type of a field; its routes are neither lost nor overwritten.
- **`anyway-route status` after a step back to an older release** no longer calls the older program in place "ready"; it says the engine that runs is the later version.
- **The engine names the version that is ready on Fedora too.** The version mark in the program is now used, so a packager's linker cannot drop it.
- **While the disk hangs, the log's own notes about what was left out no longer pile up in memory;** they are counted into the one "left out" line.

## 0.1.0-beta.9 (2026-12-28)

What a user notices first:

- **Choosing another source no longer silences the output.** What plays goes on until the new sound is there.
- **Dante output blocks.** A block is a stream of 1, 2, 4 or 8 channels that Dante Controller lists as a device of its
  own, under the name you give it. You route to it in the matrix. It replaces 0.1.0-beta.8's Dante lines.
- **Several computers can carry the blocks for each other.** If the one that sends goes away, another takes over.
- **The page says how to begin and what its squares mean,** with fewer words and tags.
- **Less memory:** `--profile small` keeps within its 32 MB again.

Before the update:

- **Update all computers together,** as with every beta.
- **The patch file stays as it is.** To go back to 0.1.0-beta.8, install it (on Windows,
  remove this version first); it reads the same files.
- **On Linux, a computer in two networks hears streams only by the network it was started on** (`--interface`, and
  `--second-interface` for a second path). A stream that reached 0.1.0-beta.8 by the other network, as the same
  multicast group was in use in both, is silent now. Start the engine on the network that the stream comes by.
- **The Dante lines you have become blocks,** at the same addresses, so nothing has to be set up again in Dante Controller.
  On a Raspberry Pi the sound was away for 3.4 s at the update. The file of the lines stays, and 0.1.0-beta.8 reads it.
- **On the page, "Dante lines" is now "Dante out",** and "Focus" is "Show".

Known limits:

- **Dante Controller shows the numbers of a block's channels, never their labels.**
- **A block is silent for about 5 s at most when the computer that sends it goes away without a word:** 3.8 s when it was
  killed, 2.1 s when it was stopped, on the bench.
- **A sound device plays 64 sources at a time at most,** those that play on for an output still waiting for its new
  one counted too. If you chose and hear all 64, which takes a device with more than 64 outputs, a new one stays
  silent until you take one of them away, and an output you switch off can play on until then.
- **The times below were measured on a PC with a simulated sound card,** not on a Raspberry Pi or another small
  board, and not at the output of a real device. The memory of `--profile small` was measured on a PC too; the
  figures for a Raspberry Pi in [docs/running.md](docs/running.md) are those of an earlier version.
- **Two unicast streams that are both sent to one address and port of this computer** cannot be told apart by it: while
  both are sent, either may be heard under the name of the one you chose. Give each a port of its own.
- **A stream over two paths can play the wrong device, very rarely.** It takes all of this: the stream's device is off;
  another device, heard on the second path only, was renamed and is still announced under the old name; and somebody
  routes the stream again just then. When the right device comes back, the wrong one plays on. An alert says so after
  some three minutes, and routing the stream again cures it. 0.1.0-beta.8 has it too.
- **After a restart of the engine** an output is silent until its source comes: what it played before is not kept.
- **PTP by address was not tried with a grandmaster of another make.**
- **No screen offers another language yet,** though the alerts are ready for it.
- **Dante was tried with one make of receiver,** Audinate's AVIO adapters.
- **Those of 0.1.0-beta.8 stand:** no sound output on a real Mac or Windows computer has been tried, and the others
  listed there but three: Dante devices have been tried now, a change of source on a Dante device has no gap now (but see "a unicast
  stream" below), and a pair plays whichever path has another format.

### Breaking: Dante output blocks over AES70 (AnywayEngine class version 7)

- **A block is made by its name, size and home** (AddDanteBlock, method 3.30): 1, 2, 4 or 8
  channels, silent until something is routed to it, with no receiver chosen. Renamed (3.31), labelled
  channel by channel (3.32), given a home (3.34); GetDanteBlocks (3.29) lists them in their order, 8 a
  page. Its address, session and SSRC never change.
- **The lines' own members answer NotImplemented:** GetDanteLines, AddDanteLine, AcceptDanteReceiver,
  SetDanteDelay and SetDanteSetUp. A page made for beta.8's lines has to be updated with the engine.
- **A rename or a label is heard without a gap:** the block's send is described anew (a new version
  of the same session, announced at once) and goes on sending; its relay keeps what it carries.
  This is new in Anyway Stream 0.1.0-beta.18 (`SendSession::describe`).
- **Each block has its own delay, 5 or 10 ms** (SetDanteBlockDelay, 3.33): the one block is opened
  again, the others play on. A line of beta.8 keeps the delay its file had. "choose 10 ms" is said
  of the channel of the block that needs it.
- **Limits by profile:** 16 blocks and 128 channels on the ordinary profile, 4 and 32 on the small
  one; the 17th is refused in words ("16 of 16 Dante output blocks on Pi 2. Add a conductor, or put
  the block on another engine").
- **Alert 40 (line receiver) is withdrawn;** its number is not given again. **Alert 43** is raised
  for another system's block named like one of this system's (by its description, the same but for
  case and spaces), or for two of this system's named alike.

### Changed: which engine sends a Dante output block

- A chain of several engines is followed in a release now; the cargo feature `two-computers` is
  gone. One rule, computed alike on every engine from the document and the engines heard, seats
  each block: it stays on the engine that sends it while that one is heard (sticky), and moves only
  off one that went away, to the first engine of its order with room (its home, then the one where
  its sources arrive in time, the primary conductor, then the secondary, the one that receives most
  of its sources, the chain's order). Blocks are placed top first; what does not fit is silent, from
  the bottom up, with alert 41: "Stage amps is silent: Pi 2 is offline, no other engine can carry
  it", or "... and the engines left have no room for it".
- Of two engines that send one block, the later in its order stops at once. The audio no longer
  decides who sends (the 0.3 s and 6 s rules are gone). A backup listens every 5 s. When the engine
  that sends is gone (its presence not read for 3.5 s) the next one is seated and opens at once: the
  block is silent for about 5 s at most. A backup that is not seated opens after (k + 2) x 5 s with
  nobody heard, k its place. An engine back from down opens nothing until it has read another
  engine's document (or waited 2.5 s).
- An engine with the small profile holds the whole document of its chain, also with more blocks or
  sources than it can carry itself, and sends the blocks seated on it before it backs up others.
- **Take over now, Rebalance and the order of blocks** (methods 3.35, 3.38 and 3.37). Take over now
  makes an engine the home of every block it can carry; Rebalance puts each block back on its home, the
  rest where they fit best. A new order moves nothing that plays, unless a silent block is dragged above
  one that plays and the person says yes: then that one takes over, the lowest goes silent, and no other
  moves. The engine that sends a block stops before the other starts: about half a second of silence
  (median of 6 in the lab: 0.48 s), never two senders. No block is given to an engine that has no PTP
  clock or no wired network, nor to one with no room for the block's sources: that is refused, with words.
- `--kind node|conductor` says what kind of engine this is (default: conductor on macOS, Windows
  and Linux on x86_64 with the ordinary profile; node otherwise).
- SetDanteChain and SetDanteBlockChain take a chain of up to 16 engines with ranks; one that leaves
  out the home of a block, or the only engine that can carry one, is refused, naming the blocks.
- An engine that runs but cannot send any more (its PTP clock or its wired network is lost) gives its
  blocks to the engines that can, at once. One that has just started has 10 s to find its clock first. Small
  nodes no longer all stand by for the same four blocks while others are silent.
- Take over now and Rebalance no longer wait 3.5 s for an engine whose power went.
- A backup says that packets of the engine that sends are lost on the way (alert 48) also while it listens
  only every 5 s: within 20 s, once two of its looks together miss more than one packet in ten.
  It no longer says so right after a block has moved, with nothing lost.
- An engine that stands by and begins to listen closely no longer says for a moment that a block it hears
  is silent ("nothing listens there").

### Changed: Dante out on the page

- **Blocks are columns of the matrix,** after all devices, one per channel, under the block's name;
  the **+** after the last adds one. They are routed as any other column is.
- **Dante out, under the matrix,** replaces the panel of Dante devices: the blocks in their order of
  priority (drag, Alt with an arrow key, or ↑ ↓) and who sends each, the engines that send, **Take over
  now** and **Rebalance**. A block's name opens its own view: name, home, delay, labels, Remove, and the
  settings to make once in Dante Controller. Every change reaches the other engines without the page.
- A question that is open when the page locks is closed unanswered. A Dante device with no AES67 flow is
  listed under **Not sending** as any other device.
- **An engine added from a page is what it says it is:** its kind and its room come from the engine
  itself. It was taken for a node with room for 16 blocks.
- **An engine that holds a copy of the blocks can add itself** under Engines, to send them in place of one
  that is gone for good. This replaces "Send from this computer".
- **An engine without a wired network or a PTP clock says of itself that it cannot send,** so Rebalance is
  not offered where it would do nothing.
- The words of the alerts, refusals and the report say "Dante output block" where they said "Dante line".
- **A page is told when another engine takes a block over** (GetDanteBlocks is raised): it went on
  showing the engine that sent it before.

### Changed: a Dante output block is told by its description, not by its name

- **A block's description says what it is:** `a=keywds:Anyway out`. Its session is announced
  under the block's own name (`s=Stage amps`), and its channels are named as a Dante device names its
  own (`i=8 channels: Amp L, 2, 3, …`; a channel with no label, or one the line cannot hold, by its
  number).
- **Another system's block is found by those words,** whatever it is called: it is refused as a
  source (no loop), and an engine that has none of its own says that the other one carries the blocks.
- **A stream of another make named "Anyway Out 3"** whose description says something else is
  anybody's stream, and may be routed.
- **Legacy rule (F9):** a stream whose description has no keywords is a block only by beta.8's name
  "Anyway Out 3". This rule is for 0.1.0-beta.8's lines, and goes in the release after the next.
- **The log's privacy blanking:** a block's name is a name a person gave, and is blanked like any
  other. Only "Anyway Out 3", which nobody gave, is shown as it is.

### Changed: what plays goes on until what you chose is there

- **A press no longer silences the output.** The old sound is heard until the new one has come, and the two cross
  over in 5 ms. Before, the output was silent for 190 ms where the new stream was received already, and for 199 ms
  where it was not. A stream that is received already, or another channel of it, is now heard at once.
- **If the new one never comes, the old one plays on, however long.** After 2 s an alert (49) says so: what was
  chosen, for which outputs, and what is still heard there.
- **The output is still silent at once** when you switch it off, or when a stream is left because another device has
  its address.
- **A unicast stream to the same address and port as the new one stops first** (5004 is the usual port), as the computer
  could hand the packets of either to the other. The output is silent for a moment, some 0.2 s, until the new one is
  heard. The same holds where a unicast stream that plays is described anew, and for a Dante device's source.
  If the new one is announced and nothing comes to that port, the output stays silent, and its square says that no
  sound arrives: choose the old one again. A new one that is not announced yet silences nothing.
- **It plays on only while it is itself.** Once the old one has brought nothing for 2 s, or another name is
  announced at its address, it is let go of, so that no other device is heard in its place.
- **An output is silent when the new stream is there without the channel you chose.** The alert about its channels
  says which is missing.
- Where there is no memory for both (`--profile small`, full), the old one stops first, as before.
- The same holds for a stream chosen by a controller over AES70 or NMOS, and for Listen on the phone.
- **When a sound device is full** (64 sources at a time):
  - A new source that is there is heard within half a second. An old one makes room for it: the one on the output
    where the new one is to play, which is silent for 50 ms, or else the one heard on the fewest outputs, which are
    silent until what you chose for them comes.
  - Outputs that you switch off are silent within 109 ms, and no other falls silent for it, as long as one of the 64
    places is held for a source that has not come. If all 64 are heard, it takes up to 359 ms, and one old source
    makes room.
  - A stream that had left entirely and is chosen again can be silent for 50 ms where it was still heard.

### Changed: the page

- **Dante devices are listed only under Dante,** also those that only another computer finds. Other devices that send
  nothing are last on the Send side, under **Not sending**.
- **"Press LOCKED to edit"** stands on the line under the tabs while there is nothing else to say.
- **One line under the matrix names every square:** plays, not confirmed, fault, same device. **Level sent** stands
  over the bars, and **Receive** and **Send** are together at the corner, larger. A computer's own sends are no
  longer shaded on the Dante devices it sends to.
- **Fewer tags over the columns.** APP is **Apps** (programs on that computer), JACK is gone, and an output that
  nobody named is "1". Its title, a screen reader, the trace and the alerts still say "Out 1".
- **A stream that nobody sees is "Not found"** everywhere, on the page and the phone. It was "Not seen". One that is
  announced, and whose packets do not come, is said to be found and not playing: look at the cable and the switch.
- **After a TAKE that failed in part,** the list says "Stays on" what the output was set to, not "Plays": that may
  never have come.
- The alert about too much PTP traffic says "1 management message", not "1 management messages".

### Changed: on Anyway Stream 0.1.0-beta.18

It was 0.1.0-beta.15. Beside what stands above:

- **Two networks on one computer are kept apart** (Linux; see "Before the update"). With the same group in both, a device
  of the wrong one could be played or listed.
- **A network port that was made again, or whose address moved to another one,** is followed within about a second, by what
  is received and by the PTP clock. Some of these were silent for good.
- **The thread that takes a sound input asks for real-time priority** (Linux), so that a busy computer delays it less. Not
  tried with a real sound card.
- **One sender with very many announcements no longer keeps new devices off the list.**

### Added

- Engines of one chain pass the Dante output blocks to each other over AES70, with no page open:
  each reads the others' presence (GetDantePresence, now answered) once a second, pulls a document
  that differs and pushes its own where another holds less (PutDanteDocument now joins the document
  given, from an engine or a page, and answers whose holds). An engine that was off at a change gets
  it from any engine when back; what a document takes away is alert 46, what was changed apart alert
  47 (the order of blocks included), both live now. Versions of a block that say the same become one
  when the chain changes, so changes made apart again and again never fill the document.

- **PTP by address**, for a network that passes no multicast (IPv4 only, off by default). `--ptp-unicast-leader ADDRESS`
  follows the clock at that address. `--ptp-unicast-serve` gives time to computers that ask for it, and
  `--ptp-unicast-client ADDRESS` to one on another subnet. They are options of the program; the page does not show
  them. They work for one PTP domain: an engine that follows by address has no clock in any other, and one that
  serves does so by multicast alone, and says so, where another domain's clock ran first
  ([docs/aes70.md](docs/aes70.md)).
- **An alert (50) when another PTP program runs on the same computer** (Linux).
- **The numbered alerts can be translated.** Their sentences are in `words/`, with Pirate as the first language.

### Fixed

- **After a short break of the cable the sound is back within about 3 s.** On a network switch that forgets which streams
  were asked for, a cable that was out for up to some 1.5 s could cost 10 to 30 s of silence, as Route itself kept the
  computer from asking again. 0.1.0-beta.7 and beta.8 have the fault. Measured with 300 breaks of 5 to 1,500 ms on
  a simulated switch: back after 3.1 s at the latest, half of them within about 1 s.
- **A Dante device's change of source has no gap,** but between two unicast streams to one port. It was 2 to 210 ms.
- **A stream on two unicast paths is not taken over by another sender** in a silence, nor when it is joined again. The
  alert says who sends there; route it again to play that one. The same device at a new address plays by itself once
  only that address is announced.
- **A pair plays when one of its paths, whichever, comes in another format.** It was silent when that was the first.
- **What you answered about another sender stands when you route again.** If that device was off, the answer was
  forgotten, and the same alert came once more when it was back.
- **`--profile small` takes 31.7 MB at the peak,** where 0.1.0-beta.8 took 34.4 and its limit is 32 (measured by
  `scripts/test-memory.sh`). The program's file is 13.5 MB, not 18.8 (Linux, x86-64).
- **With more than 1,024 streams announced on the network** a new one could stay missing until it was announced anew.
  There is room for all that discovery holds.

## 0.1.0-beta.8 (2026-12-27)

What a user notices first:

- **A Dante device in AES67 mode can be a destination.** Add it once under **Dante lines** on the routing
  page, subscribe it once in Dante Controller, and from then on choose what it plays in the matrix. Tried
  with a receiver we wrote ourselves, **not yet with a real Dante device.**
- **`anyway-route report`** makes one text file about a fault, with codes in place of names and addresses.
  The engine's log survives a crash. Nothing is sent anywhere.
- **A full disk no longer ends the engine,** nor does an output that nobody reads.
- **Silence for good is mended** where a sender's packets are longer than its description says.
- **The page opens with some 30,000 bytes less.**

Before the update:

- **Update all computers together,** as with every beta. An engine and a page of 0.1.0-beta.7 work beside
  this version; only the Dante lines are not there.
- **Nothing new is switched on.** With no Dante line made, nothing more is sent or asked for on the network.
- **The log has a new name.** `patch.log` is not written any more: the log is `patch.engine.log` in the same
  folder. A script that read the old one, or the program's output in a file, has to be changed.
- **The patch file stays as it is** (version 6 at most). To go back to 0.1.0-beta.7, install it; it reads the same
  patch file. It leaves the Dante lines alone: they are silent until this version runs again.

Known limits:

- **No real Dante device has been tried.** The steps for Dante Controller are from Audinate's guide.
- **Dante lines take 48 kHz sources timed by the same PTP leader** and nothing else, and one computer carries
  them all. More below.
- **A log of what happened, not of what was heard:** a fault in a sound card or in another device is not in
  the report.
- **Late packets under load, not measured on a real computer:** on a virtual machine with 32 streams received,
  16 sent and 16 Dante lines, and the engine at real-time priority, about one packet in a hundred of the lines
  left up to 18 ms late, too late for a Dante receiver. At ordinary priority hardly any did. The sends of
  0.1.0-beta.7 wake up late there in the same way.
- **Dante lines were not tried on a real Mac.** On a hosted virtual one, over loopback, 15,000 packets of a
  line all left within 0.6 ms of their time; with several engines at once about one in 200 was later, by up to
  16 ms.
- **After the whole computer stood still for a moment** (heavy overload) sound was not back within 5 s in
  some runs of a test, as in 0.1.0-beta.7.
- **Those of 0.1.0-beta.7 stand:** no sound output was tried on a real Mac or Windows computer, a pair whose
  first path comes in another format is silent, and the others listed there.

### New: Dante lines

- **A Dante device in AES67 mode can be a destination.** Under the matrix, **Dante lines**: choose the
  device, press Add, and subscribe it once in Dante Controller as the page says. From then on it is a
  Receive column like any other, and what it plays is chosen in the matrix, with Take or Direct. The
  address of its line never changes, also after a restart. Up to 16 lines of 1 to 8 channels.
- **What a Dante device plays is not reported,** so its crosspoints are grey, never white: "sent on". Red
  is a source that is missing, late or on another clock, with the reason.
- **5 or 10 ms** from the source to the Dante device's output, for all lines. A source with packets of
  4 ms needs 10; the page says so.
- **After a power cut a line goes back to the device that was picked,** not to another of its name that
  was up first.
- An engine with no lines does nothing new. Over AES70: AnywayEngine class version 5, methods 3.19 to
  3.27 ([docs/aes70.md](docs/aes70.md)); the file is `dante.toml` ([docs/dante-lines-file.md](docs/dante-lines-file.md)).
- **One computer carries the lines.** A line added on a second one is refused while the first one's are
  announced, with its address.
- **Keep a copy of `dante.toml`:** it is the way back when that computer is gone. On another computer that
  has the copy, **Carry them on this computer** under Dante lines brings the lines back at the same
  addresses, with the routes of the copy, which the page lists first: nothing changes in Dante Controller.
  [How to make one](docs/dante-lines-file.md#a-copy-for-another-computer): copy the file, by hand, after
  each change of the lines. **Without a copy** the lines are made anew, five minutes after the computer
  went, at new addresses, and every receiver is subscribed again.
- **Known limits of the lines:**
  - Only 48 kHz sources timed by the same PTP leader.
  - A change of source has a gap: 2 to 7 ms where a line has the new source already, else 47 to 210 ms
    (measured between network namespaces; a switch may add its own time).
  - Where an old computer still has the lines, it may send them, with its old routes, after a power cut, a
    restart or a loss of the clock of the one that is to: whoever sends first goes on. The other says so,
    and whom to switch off (alert 39). When the old one is back, the page offers to have it give them up.
  - If two computers with the lines did not hear each other when they started, or the network was cut
    between them, both send until one is switched off; both say so (alert 39).
  - A source behind a gateway that gets another address is silent until a person says that it is the right
    one.
  - Any announcement named "Anyway Out", also an old one, keeps another computer from adding its first line
    for as long as it stands: five minutes after its last word.
- **Changed:** when the file `device-id` is missing or damaged, the engine's ID is taken from `dante.toml`
  where there is one. To give a copied disk an ID of its own, delete both
  ([docs/aes70.md](docs/aes70.md), alert 25).

### Changed

- **The page is some 30,000 bytes lighter to open:** it is served without its comments, and the Signal
  tree's code comes a moment later, or when it is opened.

### Added: a log that survives a crash, and a report to hand over

- The program keeps one log, `patch.engine.log`, in two files of 4 MiB at most. Each line is in it at once,
  also when the program is killed the next moment. The next start says how the run before ended: stopped,
  ended with an error, by the watchdog or by a fault, or without a word.
- `anyway-route report` makes one text file about a fault, also when the engine does not start. Names and
  addresses are replaced by codes; what they stand for is in a second file that stays with you.
- New in the log: an address that changed, a slow disk, memory and real-time priority asked for and refused,
  the computer's clock set, and once an hour how things stand.
- **Changed:** `patch.log` is not written any more. An old one is left alone.

### Fixed: silence for good from a sender whose packets are longer than its description says

- A stream described with packets of 0.125 ms and sent in packets of 1 ms was not played by a new
  subscription, after a start of the engine, or after a silence. It said "missing", though the packets
  came. The same held for a program that gives no packet time and sends packets of more than 5 ms.
  Now who sends is told by the packets that come, whatever the description says of their length.

### Fixed: an output that went for a moment, several times in a row, was silent for up to a minute

- On Linux with an older PipeWire (0.3.65, as in Debian 12), an output that is gone for an instant ends its
  stream, and the engine opened it again after 5 s, then 10, 20, 40 and at most 60 s when it happened again
  soon after. Now it is 5 s each time.

### Fixed: an output that cannot be written ended the engine, or kept a hung one alive

- With the output on a full disk the engine ended at its next line; with one that nobody read it stood
  still, and the watchdog could not end it. Now what cannot be printed is left out, and counted. On a Mac
  both could come from one full disk.
- **Changed:** when the output goes to a file, as on a Mac and with the Windows installer, the file gets
  the start lines, alerts and faults, no longer every event. From 4 MB on it gets only the routing page's
  address and why the program ends. The events are in the log beside the patch file;
  while none is written (`--read-only`, `--pinned`, a full disk) they go into the file.
- One connection from another network ended control and the page the same way.

### Changed: on Anyway Control 0.1.0-beta.14

- A controller, or a page, that was there all the time could be closed for silence when the engine had been
  busy with another one's long command. Now only its own silence counts. On Windows the runtime looks three
  times before it judges silence, as one look can miss bytes that are waiting.
- The standing alerts have numbers and details for controllers in other languages later (GetAlertDetails);
  this engine does not answer it yet. Every sentence stays as it was.

## 0.1.0-beta.7 (2026-12-26)

What a user notices first:

- **Edit and Take on the routing page.** A press on Locked goes to Edit: presses in the matrix are
  planned, and **Take** carries them all out at once. **Direct**, the button held, is what Unlocked was.
- **Every sound output of a computer is in the matrix**: its Speakers, and each other one. One that is
  pulled out is silent and red.
- **The right device plays, or it is said.** Of two sends of one name the picked one plays, also after a
  restart; a spare plays at once and says so; another device at a known address is refused.
- **A send that loses channels plays on with those that are left.**
- **A device whose address changes** is followed within seconds, where its receivers were silent for 5
  minutes. A cable that was out for a moment costs about a second.

Before the update:

- **Update all computers together.** Every page opens Locked, the desktop too.
- **Linux, with `--no-speakers`:** start this version once with it before you take it out (below, "a
  computer's sound outputs").
- **The patch file becomes version 6** once a computer's sound outputs are known; an older Anyway Route
  refuses it. The file as it was is kept beside it.

Known limits:

- **The sound outputs were not tried on a real Mac or Windows computer**, nor with a real sound card that
  has several, nor with a real plug pulled out.
- **A device that takes over the address, the name and the group of another with no gap** plays on: it
  can't be told from it.
- **In rare cases another device plays at the known one's address** though DNS-SD names it there: when the
  engine goes back, while it runs, from a device of the same name to the known address. Found by reading and
  once in 3,000 random networks with many restarts; no rule covers it yet.
- **A pair whose first path comes in another format is silent**, though the second is right. It says
  "format mismatch".
- **On Fedora** the engine says "another version is ready" without its number.

### Fixed: silence after a short cable pull, a pair's pitch, and the Windows repair

- **A cable that was out for a few seconds no longer costs half a minute of silence.** A network
  switch forgets, when a cable is pulled, which streams were asked for there; the engine now asks
  again as soon as the cable is back. On virtual cables with such a switch: sound
  after 0.5 to 1.3 s, where beta.6 took up to 16 s. On macOS and Windows it is not tested with a
  real cable, and a pull under a second can be missed there.
- **A stream on two paths keeps its pitch when a path is lost or comes back.** Without PTP it
  played up to 0.05 % too fast or too slow for some seconds.
- **Fixed** the licence notices of the prebuilt programs (`scripts/third-party-notices.py`): a crate's licence files are read from below its top folder too (a vendored part under its own licence was missing), each text once; the Rust standard library is named, and in the static musl build musl libc, with its licence text.
- **Fixed** Windows: repairing the installation while Anyway Route runs no longer needs a restart of the computer.
- **Docs:** the install pages say that a browser installed as a Flatpak cannot open `.local` names (use the address), and the Windows page says what was sent from Windows and heard right.

### Fixed: a click about 2 s after one path of a redundant pair was lost

- When a pair was routed from a description without the source filter that its sender announces, the
  engine opened the stream anew 2 s after a path was lost, and crossed over to it: a click, though the other
  path played on. Now nothing is opened for that while one path plays, and the lost path is there again
  by itself when it comes back.
- **Changed:** a path whose sender has a new address is joined once that sender is heard with the same
  packets as the path that plays, not 2 s after the announcement.
- A source filter that an NMOS controller set stands for a lost path too, and `/active` names the sender a
  path went over to.

### Fixed: a packet in a device's name no longer moves or silences its route

- A SAP packet that names a device as its sender, and comes from another address, changes nothing for a
  stream that the device announces itself. Before, one such packet moved or silenced a route until the
  device's next announcement (the known limit of beta.6), and a deletion by anybody ended a stream.
- A stream that only another host announces (a gateway) plays as before, and the history says who
  announces it; not once the device itself announces another name there. "Streams seen" gives that
  address as the host. A stream that one device announces from its two addresses is one entry.
- A stream that only a gateway announces, and whose channels or media clock offset were changed while
  the engine was off, is followed once its packets are seen not to fit the description kept.
- It stops mistakes, and hosts that can't forge their own address; not one that can.

### Fixed: "receiving", with a sender in another format than its description

- Between a sender's change of channels, encoding or packet time and its new description, the sound was
  garbled, for good from a device that only lists its streams the RAVENNA way. It is silent now, says
  "format mismatch", and asks such a device for its description every 5 s. If the device has listed the
  stream anew meanwhile, that is followed at once. Not told: another sampling
  rate, or a format whose packets are as long.
- **Known limit:** a pair whose first path comes in another format is silent, though the second is right.
  That is said ("format mismatch").

### Fixed: silence for good after a sender came back with another media clock offset

- A sender timed by PTP that started again within about 5 s may count its audio from another point (a new
  `mediaclk:direct=` in its description). The receiving engine read it as before: silent for good, and
  "receiving". It now follows the new description. Found by reading, then repeated.

### Changed: on Anyway Stream 0.1.0-beta.15

- **Changed:** one stream changes over to another on an output, starts and stops in a smooth crossfade of
  5 ms, where it was a straight one of 10 ms: a softer change. A change within the one before it no longer
  swells.
- **Fixed** a double click in a send of a sound input when the computer was busy for a moment. When a sound
  card really loses audio, that is followed a little later than before, and the send is silent for
  longer (16 ms instead of 8 in one case).
- **Fixed** streams missing from the list: two streams of one device whose announcements have the same
  number (SAP's 16-bit hash; an older device may write 0 in all) are both found now.
- **Fixed:** a send no longer says that its time is traceable (to GPS, say) once the PTP leader it
  had that from is gone and no other took over.
- Anyway Base's crates are at 0.1.0-beta.15. Who may reach the page, the AES70 port and the metrics is as
  before.

### Changed: on Anyway Control 0.1.0-beta.13

- NMOS: a request that is refused as it is activated at once leaves `/staged` as it was. Before, its
  addresses stayed there, and a later request that did not name any used them.
- A controller can tell one engine at two addresses from two engines with one device ID: `GetInstance`
  on the AES70 face gives a random number drawn at each start.

### Fixed: two devices of one name, one of them renamed

- A device that gives the address it sends to another name, in its RAVENNA listing or by SAP, is no longer
  played on under the old name while its old announcement is held. Before, only two SAP announcements
  were compared.
- A device plays that no announcement gives, and another is announced under the name and sends there too:
  "unit replaced" now says both addresses. The first may have been renamed or replaced; its old
  announcement stands for up to 5 minutes. Before, only the state "another source has this name" showed.
- The engine's looks at who sends to a stream's address are spread over the second. With 64 streams
  looked at, all came in one pass (47 ms at worst).

### Changed: a send that loses channels plays on with those that are left

- A send in use gets fewer channels than a route uses: the channels that are left play, and the alert
  "channels not sent" says which numbers are missing. When they come back they play by themselves.
  Before, the whole route was silent ("format mismatch"). It still is when none of its channels is left.
- **Routes go by a channel's number.** If a send loses a channel that is not its last, the others move up,
  and an output may play another one than before. The alert says to check that, and the history says each
  change of a send's channels.
- **Changed, AES70:** alert 34, and flag 1024 in a subscription's state. NMOS: the Receiver's stream
  status is "partially healthy".

### Changed: a spare plays, and that is said at once

- A device is gone, and another with its name at its address, with no device ID, plays: a spare. "Unit
  replaced" now comes with its first sound. Before, it came with the spare's own announcement (19 s
  later in one measurement). "Accept this unit" ends it.
- If the device lost its power, DNS-SD names it for up to two minutes more; until then the alert
  comes with the spare's announcement.
- The device itself, back after its cable was out, is not said to be another. Started again, it may be
  for a second or two, until DNS-SD finds it.
- **One that states another device ID at that address is not played.** The alert says so, and "Play it"
  plays it. Before, it played, with "unit replaced".

### Fixed: a restart of the engine forgot that another device is refused

- DNS-SD finds another device at the address of the one a route is known by: that is not played, and an
  alert says so. After a restart of the engine it played all the same, for good and with no alert (also
  in beta.6). It stays refused now. If it took the address while the engine was off, it is left once DNS-SD has
  found it there, and it alone, for 3 s.
- The known device is played as soon after a start as before.

### Fixed: after a restart of the engine another device of the same name played

- Two devices send streams of one name, one of them picked. After a restart the engine played whichever it
  heard of first, so now and then the other one, with "unit replaced", for good (also in beta.5 and beta.6).
  Now the picked one plays. The other plays, with the alert, only if the picked one is not heard within 2 s.
- After a power cut the picked device may take longer to start than its namesake. Within 5 minutes of the
  engine's start the engine goes back to it once it has sent for 2 s, with a break of a fraction of a second,
  or press "Accept this unit" to keep the other. After the 5 minutes the namesake plays on until you pick again.

### Fixed: five minutes of silence after a device's address changed

- When a running engine got another address (a DHCP renewal), the others were silent on its
  streams until its old announcement ran out, 300 s, and the alert said "no packets". They now
  follow it within seconds, if DNS-SD finds the device ID they know it by at the new address.
- Once its stream has been announced or played from the new address, nobody at the old one is
  played for it, whatever its name. Before, a device that took over address and name was played.
- **Known limit:** a device that takes over the old address, the name and the group with no gap,
  before the one that moved has announced its stream anew, plays on: it can't be told from it. A
  device with two network cards is never cut because DNS-SD names the other card.
- **New alert, "another device may be playing":** a stream plays from the old address as a new
  session, and its device is found elsewhere. It may be another device, or the same one with two
  addresses, started again. "Change over" goes to the address found, "It is right" keeps what
  plays; nothing changes until one is pressed.
- If it can't be told that it is the same device, the alert says which address sends now, and
  "Play it" plays it at once.
- An engine that plays its own stream no longer says "unit replaced" when its own address changes.

### Changed: the lock on the routing page: Edit, Take, Direct

- **Unlocked is gone.** A press on **Locked** goes to **Edit**: presses in the matrix are planned, seen
  in the grid, and change nothing until **Take**, which carries all out at once and locks again.
  An edit is dropped by pressing it again, all by **Cancel**.
- **Direct**, the button held for 0.6 s, is what Unlocked was: each press switches at once. The
  button blinks, and it ends by itself after 5 minutes without a press, and when the computer or
  the phone wakes from a sleep. So does Edit with nothing planned.
- **A send's input, picked on a device's page in Edit, is asked about first** ("Changes the sound
  now": Change or Cancel), under the select itself. In Direct it changes at once, as before.
- Every screen opens Locked, the desktop too.
- **A take does what its list says, or not.** What somebody else changed since it was planned is
  marked and not taken: an output, the input that a send's channel carries, a send renamed or made
  anew, another device at the same address (known by its device ID). When part of a take fails, the
  page says which, why, and what plays now.
- **A grey Take says why**, and no device holds the others for more than 10 s.
- **What was not taken is not carried out later.** A device whose link was lost for some seconds
  carried out a given-up take or press when it was back, over whatever was set meanwhile. It is asked
  first whether it answers; if it does not within 1.5 s, nothing is sent, and that is said.
  When a link goes just as a change is on its way, nobody can know, and the page says that too:
  "No answer: maybe made. Look before you press again."
- **Two devices with a send of the same name: the picked one plays.** An engine finds a stream by its
  name, so a route could play the other device's send and be called taken. It is given the picked
  one's address now, the list and the line name its device, and when an engine cannot tell the two
  apart, the route is refused and that is said. A backup keeps its place: when the picked device goes,
  its namesake takes over, flagged.
- **A key held down is one press**: Enter held on a crosspoint switched the route on and off again
  and again.
- What takes an edit out is said: somebody else's change ("changed since"), or that it is done
  already.
- A stopped subscription is started whole. The list says so before the take ("also starts: Out 2"),
  and in Direct the line does.
- **On a phone** the matrix's header shrinks to 48 px while one scrolls, and the line above it is
  one row and stays in sight. Held sideways, a phone has the same page: no crosspoint could be
  reached there. Below 390 px the logo is smaller, so that the link's word stays in sight.
- The page draws its matrix once its own device is read: the first column no longer comes in
  before the others under a finger.

### Changed: a network port with nothing on it is not chosen

- With no `--interface`, a network card that has only a 169.254 address (no cable, or no DHCP server)
  is used only when no other card has a real one. Two computers on one cable go on finding each
  other. Started on such a port, the engine moves to the card that gets a real address, after 30 s;
  a cable that brings a real address is changed over to at once, as before.

### Fixed: the phone app, a pick after one that got no answer, and a device just added

- When an engine did not answer a pick in time, the next pick could be taken by the engine and still
  not be heard: it was made from what the app had read before. Now the app reads first what the
  engine holds.
- A device you added is saved before it is shown as reached. An app closed in that instant did not
  find it again.

### New: a computer's sound outputs in the matrix

- **Hear a stream where you want it: every sound output of a computer is in the matrix.** Beside App
  (the card for programs) stand its **Speakers**, the output the computer uses, and behind one narrow
  column all the others, each with its own channels. The Mac plays what it receives on its speakers
  for the first time. Not yet tried on a real Mac or Windows computer. On Linux it needs the
  PipeWire build, as the card does.
- **A device that is pulled out is silent, and red.** Nothing is played on another in its place, and
  it plays again when it is back. The Speakers follow the output you pick in your sound settings.
  When theirs is pulled out they stay with it, whatever the system uses next and also if the engine
  starts again; "Use" with an output's name at the alert sends them on. On Linux another profile of
  the same sound card (analog or HDMI) picked in the sound settings is followed; the HDMI cable
  pulled out of it is not, nor headphones, where PipeWire knows what is plugged in. (Never tried
  with a real cable yet.)
- **A spare plays.** Is the device gone, and exactly one other of its name there, that one plays in
  its place and is marked "(spare)". When the first one is back nothing moves by itself; "Use the
  first one" at the alert gives it its routes.
- **A device back with fewer channels** says so, and what is routed to the others is red.
- **Changed, Linux: App 1 and 2 are no longer heard on the speakers by themselves.** What you meet:
  - *You had the card and heard it on your speakers:* at the update each route on App 1 and 2 gets
    a second one on Speakers 1 and 2, once, so you hear what you heard.
  - *You run with `--no-speakers`:* nothing changes, and no route is made for you, also when you
    take the option out later. **Start this version once with it before you take it out**: taken out
    together with the update, Route can't know, and what plays on App is on your speakers too.
  - *You had moved "Anyway Route: network to speakers" to another output* (in the sound settings or
    with `pw-metadata`): the sound is back on the output your computer uses. Route to the other
    output itself, in its own columns. Moving a stream of Route is taken back now.
  - *Route's card is your system's default output:* the Speakers are silent, with an alert, until
    you press "Use" there or choose another output in the sound settings.
  - *No sound output is there after the update* (nobody has logged in yet, a television that is
    off): the history and an alert say so, and those routes are made when the first output comes.
    On a computer that never has one, `--no-speakers` ends the alert.
  - *You use `--card device`, a Mac or Windows:* no route is made for you; what you route to the
    Speakers or another output is heard there.
- **Changed: the patch file is version 6 once a computer's sound outputs are known.** An older
  Anyway Route refuses it. The file as it was is kept beside it (`patch.toml.v3`, `.v4` or `.v5`),
  and the history says how to go back.
- **The patch file is never written so that the next start refuses it.** The last good file stays, and
  an alert says that changes are not saved.
- **`--no-speakers`** now leaves out all of the computer's own sound outputs, on every system.
- **A new route of a stream that failed is tried at once**, not up to 5 s later.
- **Fixed, where the memory for received audio is all taken:** a stream that started again could lose
  its memory in that moment to another that waited, and stay silent.
- **AES70**: these outputs are ports from 257 on, with gaps in their numbers; AnywayEngine is class
  version 4 (GetOutputGroups, MoveSpeakers); alerts 35 (output away), 36 (output failed), 37 (patch
  not saved) and 38 (spare plays).
- **A sound card that goes away silences what is routed to it, and nothing else**, where the computer
  has other outputs: streams are received on.

## 0.1.0-beta.6 (2026-12-24)

What a user notices first:

- **When the computer that leads the clock goes, the others play on.** On a network whose only PTP
  clocks are Route engines, the streams of those left could fall silent for minutes.
- **A send that gets more or fewer channels is heard right again within 0.3 s.** The engines that
  played it had garbled sound for good.
- **The matrix begins with the device you are on**, before every location.
- **The page says who runs an older version**, in one line under the matrix.
- **NMOS** (with `--nmos`): a controller can route single channels (IS-08) and see whether each
  Receiver and Sender works (IS-12, BCP-008); the engine reads a System API (IS-09).
- **The engine says when an audio thread stands still**, and with `--watchdog-sound` starts again for
  it. One send that hangs no longer holds up the rest.
- **Memory**: `--profile small` for devices with little of it; received audio is bounded; on Linux
  the engine's memory stays in place where the system allows it.

Known limits:

- **A running computer whose address changes** (a new one from the router): its receivers are silent
  for about 5 minutes or longer, and the alert says "no packets".
- **A send changed within the first 30 s of a receiving engine's start** can still be read in the old
  format, and so can one of a device that only lists the RAVENNA way.
- **A forged SAP packet** that names a device as its sender can move or silence a route of that
  device, until the device's own next announcement.
- **Timed by the stream's own packets (as on Wi-Fi)**: if the sound output becomes slower while
  playing, as when you change to Bluetooth, and the network later too, or the other way round, the
  sound can stay off. Mended in the next Anyway Stream.
- **On Fedora** the engine says "another version is ready" without its number.

### Fixed: minutes of silence on the other engines after the engine that led the clock was gone

- On a network whose only PTP clocks are Route engines, the leader's cable out or its program
  ended: the engines left took the leader's name in old announcements for a grandmaster hidden by
  a firewall, gave up the lead one after the other, and their streams fell silent. Now one of them
  takes the lead and keeps it, and the streams between them go on. The same when a grandmaster of
  another make dies.
- An engine that has never heard another clock, while a stream names one, still follows only. The
  history line now says both causes: a firewall, or a grandmaster that is gone.
- **Known limit:** where PTP stops reaching a running engine but its own messages still come back
  (a switch that drops the PTP group, on any system; firewalls on Windows and macOS), it can take
  the lead beside a living grandmaster, until a stream is announced anew. Until then its own
  streams are on another time, and it plays the grandmaster's streams by a clock that drifts from
  it.

### Fixed: garbled sound for good after a send got more or fewer channels

- An engine that played a send went on reading its packets in the old format when the number of
  channels was changed at the sender, and showed "receiving". Switching it off and on did not help.
  It now follows each change of channels, encoding or packet time. Measured, 40 changes: up to
  0.04 s of broken sound, 0.17 s of silence, and right within 0.3 s.
- If a map plays a channel the stream no longer has, the whole subscription is silent and shows
  "format mismatch" with the channel, as before.
- **Known limits:** a device that announces only in its RAVENNA listing, and doesn't list a changed
  stream anew, is still read in the old format. The same holds if this engine never heard the
  device's SAP announcement and its listing agree before the change, as when the change comes
  within 30 s of this engine's start. And a SAP packet that names a device as its announcer can
  move or silence a route of a device that both lists and announces, until the device's own next
  announcement, as it could before for a device known by SAP alone. The real sender is checked
  from the next version of Anyway Stream.

### Changed: the matrix begins with the device you are on

- **The device the page is connected to is the first column and the first rows**, in a section "This
  device", before every location; in the tree it is first too. It stays there when it is renamed or
  moved, and is not listed under its location as well. Everything else keeps its order.

### Fixed: the matrix could jump when a device was renamed or moved

- It scrolled to the crossing pressed last. It now stays where it is.

### Added: the engine says when an audio thread stands still

- The sound card's, for 2 s: said in the history while it lasts, and when it ends. Only said:
  nothing is ended or started again for it.

### Added: `--watchdog-sound`: a sound that stands still can start the engine again

- Off by default. With it the engine ends when the sound card's thread has stood still for so many
  seconds, so that its supervisor (systemd, launchd) starts it again. After 3 times it goes on
  without, and an alert says so, until the sound has gone well for 10 minutes.

### Fixed: one send that hangs no longer holds up the engine

- A send whose thread was held by its input or by the system was closed after a second, as one that
  sends nothing, and the engine waited for that thread for as long as it took. Now it waits half a
  second at most, leaves the thread behind and says so, and the send goes on with a new one. Two
  are left behind at most.

### Added: the engine's memory stays in place (Linux)

- On a machine short of memory the kernel takes parts of a program back and reads them again from
  the disk, and an audio thread that needs one waits for it. The engine now locks the memory it
  uses, where the system sets no limit to that: as the system service (`LimitMEMLOCK=infinity`),
  and for a user who is allowed it (docs/service.md). It takes no more memory for that. Held 2 MB
  under what it uses, the engine sent nothing for 40 s; locked, it was never silent for longer
  than 0.13 s (measured in a virtual machine with a disk as slow as an SD card).
- **Changed:** where it may not lock, which is so for most users, it says so once at the start.

### Added: NMOS channel mapping (IS-08) and system parameters (IS-09)

- **An NMOS controller can route single channels** of an engine started with `--nmos`: the
  Channel Mapping API v1.0, a view of the same patch the page shows. A change is one edit of the
  patch, all of it or none, with its lines in the history; scheduled changes wait for their time.
- The engine reads an NMOS System API once at start, if one is found. It takes the heartbeat
  interval from it. A PTP domain that differs, another system than last time (named, new and old)
  and a heartbeat interval above 60 s are alerts on the page. Nothing a person has set is changed
  by it. See docs/nmos.md.

### Changed: the page says who made a change, and from where

- A change over NMOS is "NMOS 192.0.2.99" in the history and the events, and one a controller
  scheduled is "NMOS, scheduled"; a person with no name is "anonymous 192.0.2.7". Before, all
  three were "anonymous".
- The history says when an NMOS controller schedules a change (IS-05 or IS-08), of what and for
  when, when it is deleted, and, when it is made, who had scheduled it. A change of a Receiver
  names what its outputs played before, and a channel map the inputs a send had.
- **Changed:** the changes one address may make over NMOS (IS-05 and IS-08) are bounded: enough at
  once to connect and map every Sender and Receiver twice (at least 64), then 20 a second; one
  more is answered 503 with `Retry-After`. After 600 in ten minutes, or ten for each Sender and
  Receiver if that is more, 2 a second. Of a minute's changes from one address 5 have their lines
  in the history, the rest are counted. Before, one controller could empty the history in a
  second, and write the patch file over a thousand times a second. The numbers are in
  docs/nmos.md.
- **Changed:** an engine started with `--pinned` answers 423 to an NMOS change that is scheduled or
  staged. Before, it took it, and it failed when it was due.

### Added: what an NMOS registry refuses is an alert

- When a registry refuses the engine or one of its entries, the page says so while it lasts, by
  name and with what it means: controllers there do not see it. Before, only a line in the history
  said it, with an ID nobody could place.

### Changed: on Anyway Control 0.1.0-beta.12

- **An NMOS registry that comes back is registered with at once**, also when another one listed is
  dead: it could take up to 64 seconds (a known limit of 0.1.0-beta.4).
- What a registry refused because it did not have the engine's node yet is sent again as soon as it
  has it, not only when it changes.
- A change that was on its way to a registry when that one went away is sent to the next.

### Added: a profile for devices with little memory

- `anyway-route run --profile small`: one switch for how much the engine holds. Up to 8
  streams played and 4 sent (32 and 16 ordinarily), 256 announcements (1,024), 128 devices
  listed (1,024), and 6 controllers at once with 256 KiB waiting for each (16, 1 MiB). What
  is past a limit is refused with the number, and controllers are told the limits. Of a
  patch that has more (made on a larger engine, say) the first streams and sends that fit
  run; an alert (30) names the others and says what to switch off, in the log, on the page
  and over AES70, and the patch file is left as it is. Those are "held", a state of their own
  (never "disabled"), and over NMOS not active. One that is switched off lets the next one
  run; nothing that runs is cut off for another, and switching on one that cannot run is
  refused with the limit, so a restart runs the same ones. Without the switch nothing changes but the bound below.
- The memory of received audio is bounded: 8 MB with `--profile small`, 128 MB ordinarily, all
  streams together. What counts is the channels used here, not those a stream announces: a
  stream takes 0.5 MB and 0.25 MB for each channel used, so eight stereo streams fit a small
  device, also where each has 64 channels. What would take more is refused, with the numbers; a
  stream that finds no room when it is joined is held ("no room for its audio: 64 channels are
  used here"), and plays by itself once there is some.
- A change never takes away sound it does not ask to. Where a stream's new channels find no
  room for all, the outputs that keep their channel play on, those that are given another or
  none stop at once, and of what the change adds as much plays as fits; the rest waits, an alert
  says so, and the history again after 30 s. With all the memory taken, a change that
  fits in what the stream has is made there: the outputs that keep their channel play on
  without a break; one given another channel stops without a fade and is silent for about
  0.2 s.
- A stream whose packets have stopped for 5 s keeps its memory only until another needs it.
  When its packets come back it takes it again, or is held if there is none left.
- **Changed**: a stream's channels that no output plays take no memory and no time any more. A
  stream of 64 channels of which one is played took 21 MB and takes 1.
- With everything it holds at its limit (every stream and send, more streams and devices
  announced than are held, long names and texts, controllers that never read) the program
  takes 30 to 31 MB on a PC and 30 MB on a Raspberry Pi 5 with `--profile small`; its budget is
  32. Ordinarily: 213 to 221 MB and 213 MB, of 256. `scripts/test-memory.sh` measures it.
- `/metrics`: the memory of received audio, the streams announced and the devices found, each
  with its limit.

### Changed: a quick correction is heard as soon as a first change

- A change that comes before the last one was heard takes its place at once, so a correction is
  heard 0.2 to 0.4 s after it, mostly as soon as a first change, and going straight back changes
  nothing. Until now up to three changes waited for one another, and a correction could take 2 s.
  While changes go on without a pause, one is heard about every half second.

### Added: the page says who runs an older version

- In one line under the matrix ("2 of 5 computers run an older version"); **Show** lists each
  computer with its version. It compares what the engines say of themselves; nothing on the
  internet is asked.

### Changed: the page is lighter to load

- The same page, packed better: a browser fetches 420 KB to open it, where it was 458 KB.

### Added: status monitoring for NMOS controllers

- **Any NMOS controller can see whether each Receiver and Sender works** (with `--nmos`):
  IS-12, with the monitors of BCP-008-01 and BCP-008-02: the link, the packets, the
  synchronisation, the stream or the input, and one overall status, told as it changes, with
  the cause in words and counts of lost and late packets. What the engine cannot measure is
  never shown as healthy: it reads partially healthy, "Not measured: ...". A sound card that
  stands still while packets come reads unhealthy after 2 s, and one held over the device's limit
  reads inactive. A take shows healthy for 3 s, then what is true; the same take again within
  30 s does not. See `docs/nmos.md`, "Status monitoring".

## 0.1.0-beta.5 (2026-12-23)

**0.1.0-beta.4 is on crates.io only: its programs and packages never came out.** This is the first
release whose programs have its changes too, so read what a user notices first there as well, with
`MemoryHigh=` at the head of it.

### Fixed: all sends from a sound card could fall silent for about a second, on Linux

- **Several sends from a sound card opened directly (ALSA)** fell silent together for about a
  second, every few minutes, and came back by themselves (a known limit of 0.1.0-beta.4; earlier
  versions have it too). It took an engine that may use real-time priority, as the installed
  service does. Now no send waits for the sound card's own thread, whatever the priority of
  either (Anyway Stream 0.1.0-beta.13).

### Fixed: the speakers' sound could be sent back into the card, on Linux

- **With the virtual sound card (PipeWire), the stream to the speakers, moved into the card
  itself** by a person or a program, was moved back, but a link into the card could stay beside the
  right one (WirePlumber 0.5): what the engine received could then go back out to the network, until
  the stream was made again. The stream is no longer linked there, and is made afresh when somebody tries.

### Changed: an update never stops a running engine (Linux; the install line on macOS too)

- **Changed: the packages (apt, dnf, pacman) and the install line put the new version in place and
  leave an engine that runs alone.** It was started again at once, also by an `apt upgrade` typed
  for something else, and its sound stopped for a few seconds. Now each update names the engines
  that still run the version before, and the command that changes them over. The macOS installer
  package and the Windows installer still stop the engine.
- **`anyway-route status`**, new, says in one line which version runs, whether a newer one is
  ready, and what to type. The engine says it as well, in its history and in `systemctl status`.
- **Fixed: Ubuntu's own security updates no longer start the engine again.** On Ubuntu 24.04 and
  later `needrestart` did so after an update of a library, by itself, each morning, when the engine
  ran as a system service. The Debian and RPM packages tell it not to.

### Added: the engine says when a sound device was interrupted

- **"the input device stopped for about 950 ms"**: a sound device whose buffer ran over is started
  again, and the sends have silence for that time. Nothing said so before. The history has it from
  5 ms on, at most one line in 10 s, with the rest counted in the next; for the output device it says
  how often it ran out of sound.
  A device just opened is not counted for 15 s: its start is no alarm. If 100 ms or more of the
  input were lost by then, one plain line says so ("settled after 11 s").
- `/metrics` counts them: `anyway_route_input_device_stops_total`,
  `anyway_route_input_device_stopped_seconds_total` and `anyway_route_output_device_errors_total`.
- For a device opened directly (`--card device`), not a virtual card.

### Fixed: silence while packets arrive was not counted, nor said

- **"no dropouts" after seconds of silence:** when the sound card stopped taking sound, or stayed
  in one block for seconds, the engine counted nothing, and its counts said "no dropouts". Time in
  which a stream's packets arrive and nothing of them is played counts as a dropout now, from half
  a second on.
- **It is said while it lasts:** a line in the history after 2 s, and another when it ends. Streams
  that fall silent at once share a line, which then says which are played again and which are not.
  It goes by packets, never by how loud they are, and leaves alone what is silent for a reason the
  engine knows.
- `/metrics` has the longest such time (`anyway_route_subscription_unplayed_longest_seconds`), also
  when it was too short to be said.

## 0.1.0-beta.4 (2026-12-23)

On crates.io only; its programs and packages are those of 0.1.0-beta.5.

What a user notices first:

- **If you set `MemoryHigh=` for the service** (the documentation advised it for boards with
  256 MB or less), **take it out**: the engine can fall silent for good. `MemoryMax=` stays.
- **A press can no longer make another route than the one shown under the pointer.** When the
  matrix moves just before a press, nothing changes and the page says so; press again.
- **A subscription made by name never plays another device's stream.** When its device is gone
  and the address is used by another, it is silent and says so; when its unit was replaced, it
  says so until you accept the new one. **One press settles it**, beside the engine's own words.
  Two devices with one name: the one that plays goes on; give each its own name. Its limits: a
  device that nothing has announced yet and that is the only sender at the address may be heard
  until its announcement comes; a stream
  sent to one computer's own address (unicast) is not told apart; and a stream set by an
  NMOS controller with an address alone plays whatever that address brings.
- **Live levels** beside each send channel, and in words at each step of a trace.
- **The header names the device the page is connected to**, with one sign: a dot when every
  device answers, a cross when one does not. Press it for the list.
- **Security**, only with `--dns-server` and `--dns-domain` (off unless given): somebody on the
  network could forge the DNS server's answers and slip in a stream. They are checked now.
- **Large sites**: more than 128 devices are all listed, and the page draws two to five times
  faster (from 200 to 1,000 devices). It no longer stands still while devices come and go: with 200
  of them the longest stop was 5 s in Firefox 150, and is under 1 s.
- **The matrix's lines** are drawn over grey cells too, are darker, and run through in the header
  when the matrix is scrolled, on a phone too.
- **Playing takes about half the processor time**, and a change of a map much less than a
  millisecond (3 ms before; measured on one x86-64 machine, not on ARM).
- **Sound is stamped when it is sent**, so that a receiver with a short fixed delay, such as a
  Dante device in AES67 mode, can play it. **Tried with two Dante AVIO adapters** in AES67 mode:
  four mono streams from a Raspberry Pi 5, 60 s without a break, with a development version of
  22 December.
- **Many route changes in quick succession** no longer cut another output that plays.
- **NMOS**: a second path is the same stream's or none, and setting a playing Receiver again
  does not cut its sound for longer than one short break.

Known limits:

- **Two computers made from one disk image** state one device ID, and the page still shows
  them as one. Alert 25 names the other. Give one of them its own ID: stop its engine, delete
  the file `device-id` beside its patch file (`patch.toml`), and start it again.
- **A unit that gets another name without withdrawing the old one** can stay silent for up to 5
  minutes after a break, until its old name has timed out; the alert says so. Another sender in the
  place of a known one waits 35 s, and so does a device whose announcement does not give the address
  it sends from, at each engine start after another was announced at its address. Routing the
  stream again plays it at once.
- **A device whose power was pulled, and that comes back at another multicast address**, stays
  silent for up to 5 minutes while another device of the same name, gone too, is still announced
  elsewhere: until the old announcements have timed out. Routing the stream again plays it at once.
- **Linux, a sound card opened directly (ALSA) as an input, and several sends from it:** all of
  them can fall silent for about a second, every few minutes, and come back by themselves; the log
  does not say so. It needs an engine that is allowed real-time priority, as the installed service
  is. Seen on a Raspberry Pi 5 with a virtual sound card and six sends; earlier versions have it
  too. The next version mends it.
- **Live levels are shown for at most 16 engines at a time**; the page says for how many.
- **On sites of several hundred devices the page can still stand still for a moment**: with 500
  devices, 100 of them coming and going, for up to 1.3 s in Firefox 150, and 0.2 s in Chrome
  (simulated network, 10 engines).
- **From input to output takes 4 to 7 ms longer** between two Route computers on PTP than in
  beta.3 (47 to 51 ms, and 39 to 46 ms; one run each, on loopback). An engine of an older
  release is 25 ms out of step with one of this release: update them together.
- When many changes of one subscription come at once, the page and an NMOS controller may say
  that they are done up to about 2 s before the last one is heard.
- **On an overloaded computer** an output can click or go silent for a moment; keep heavy work off
  a computer that plays. When some 30 streams all change ten times a second, the outputs that
  change can go silent together for up to 0.3 s (seen on a loaded machine; the cause is open).
- **NMOS with more than one registry:** with one registry dead, and the one in use gone and back,
  it can take up to 64 seconds until Route is registered again. Anyway Control 0.1.0-beta.12
  shortens that.
- When a device is found above the first row on the screen, the page scrolls to keep the
  crossings in their place, and at the top of the page the header slides out of the window.
- A device's name written right to left can put the words of a whole sentence (the status
  line, an alert, a tooltip) in another order.

### Take `MemoryHigh=` out of your service, if you set it

- The service's documentation advised a `MemoryHigh=` for a board with 256 MB or less. **Whoever
  followed it should take that line out of the drop-in** (`systemctl edit anyway-route`): an
  engine that needs a little more than that is not ended but held up, and can fall silent for
  good. `MemoryMax=` stays: past it the engine is ended and started again. On such a board it can
  be lowered, not under `160M` (docs/service.md).

### Fixed: a node left without a registry though one was there

With two NMOS registries, the node went to the second when the first failed; when the second went
away, the first was never asked again, however long it had been back, and nothing said so.

### Fixed: a registry that holds the node at another version

- A registry that answered 409 (it holds the node at another API version, from another build, say)
  was asked again about every second and never took the node. The node is now unregistered at the
  version the registry names, then registered again, as IS-04 requires; and a registry that goes
  on refusing is asked ever less often, once in 64 s at most.

### Changed: the page rests when nothing changes, and is faster again on a large network

The page drew everything again at each read of an engine's clock, health and events, every 2 s
for each engine. It now draws at once what matters (a route, a device lost, an alert), at most
once a second what moves all the time, and nothing when nothing changed; long lists are read
once, and crossings are touched only when one of them changed. With 1,000 devices and 10
engines (simulated, Chrome) the page is whole in about 3 s and uses 6 % of a processor core
when left alone, where it used a whole one.

### Fixed: a subscription never plays another device's stream

- **A device that got the multicast address of one that is gone was played under the old name**,
  with no word of it. Now the announcements for an address say first whose audio it is. While only
  another name is announced there the subscription is silent, with an alert that names both:
  "Pulpit is gone; its address is now used by Dressing room".
- **Each session takes the packets of one sender**, by source address, from the first packet on:
  what another sends to the same address is not heard. A device is known by an announcement that
  gives the address it sends from, or by a person who routes the stream while it plays; that is
  kept in the patch file, and a person is not asked twice. How long a device has played says
  nothing: the one that is announced as the stream plays as soon as it sends.
- **A sender that is new in the place of the known one waits 35 s**, with an alert that says who
  sends, unless an announcement gives it: a unit whose power was pulled stays announced for up to
  5 minutes, and another device in its place announces itself within 30 s. Routing the stream
  again plays it at once. While it plays unconfirmed the alert "unit replaced" is up.
- **What plays is not cut by another device's announcement.** Audio confirmed as the stream's own
  plays on, with the alert "two devices share an address", unless that announcement gives its
  very address, or it is the same device renamed.
- **Two devices are never joined as one stream**: a second path (SMPTE ST 2022-7) is taken only
  from a sender whose packets are the first path's. One that starts late, by seconds or hours, or
  from an address its description does not give, is found and joined with no break of the other.
- When two or more use a stream's address and nothing tells which is its own, none is played, and
  an alert says so. Give the stream an address of its own, or a source filter in its description;
  routing it again does not help.
- **Two devices with one name:** the one that plays goes on. Give each its own name.
- **"Unit replaced" is shown**: when a spare, or a unit that cannot be told to be the same, takes
  over a stream's name, it is played, with a flag and an alert that stay until a person accepts it.
- A unit that is renamed is no longer kept under its new name by itself; it needs a person. The
  alert says when the other name may be the same device's: taking that name keeps the outputs.
- **The price:** a unit given another name without withdrawing the old one is played, but after a
  break of more than 2 s it stays silent until the old name has timed out, 5 minutes at most. The
  alert says so, and routing it again plays it at once. A device whose announcement does not give
  the address it sends from is known only once a person has routed the stream while it plays; until
  then, after another device was announced at its address, it waits 35 s at each engine start. And
  the device announced under the name plays as soon as it sends, also in the place of one that a
  person accepted.
- An address an NMOS controller sets with neither an SDP nor a `sender_id` is played by its
  address, whoever sends there, and stays there. A stream given with an SDP is played by its
  address until its name is announced there or by the same session, and from then on by its name;
  when the name is announced elsewhere, a silent entry says where, and routing it again takes it
  there. The patch file keeps which it is (`follow`, an optional field of version 3, which an
  older Anyway Route drops).
- **A device that moves or swaps its streams' addresses is followed**, each stream by its own name,
  in whatever order the announcements come.
- **An engine started again is as silent as it was**: who sent while that was in doubt is not
  written to the patch, and an entry silent for that reason stays so until its stream is announced
  and heard, or a person routes it. Every silence says why.
- When a second path cannot be opened beside the first, what plays goes on, and the change waits
  and is tried again.

### Added: a statement for AMWA NMOS

- docs/conformance/nmos.md answers IS-04 v1.3, IS-05 v1.1 and v1.2 and BCP-002 requirement by
  requirement, with the evidence for each. It is our own assessment: no outside body has tested
  or certified it. It says what is not kept, among it: an activation repeated within 30 s is not
  always applied again, CORS headers go only to the pages listed, and there is no TLS and no
  authorization.
- AMWA's `nmos-testing` run again: IS-05-01 now passes 61 of 61
  (docs/hardware-test-results.md).

### Fixed: an NMOS Sender names no Receiver

- A controller that gives a Sender a `receiver_id` over IS-05 finds it in `/active`, as before,
  but IS-04 now shows null: only a unicast Sender may name its Receiver there, and the engine's
  NMOS Senders are multicast. Registries and controllers were shown one Receiver as subscribed
  where any number may listen.

### Fixed: many map changes in a row no longer cut an output that plays

- Changes of a subscription's map in quick succession (from the page or by NMOS, 150 ms apart or
  less) could stop a subscription that played, with "the output already holds 64 feeds". What a
  change replaces now goes as soon as something after it is heard, and at most 2 s after it was
  replaced, each by its own time.
- **Changed**: changes made faster than they can be heard come down to the newest: a
  subscription has at most three replaced feeds waiting to go, and a change beyond that waits
  for one of them (2 s at most), then the map as it is by then is played. So when many come
  at once, the page and an NMOS controller may be told "done" up to about 2 s before a change
  is heard.
- A mixer with no room left never stops or refuses a subscription. One that plays goes on by its
  old map until there is room; a new one waits, and has the room that comes before any change.
  The history says "waits for room" once for each subscription, and how often it waited in one
  line more when it has not for 10 s.

### Fixed: a busy page could close an engine for good

When the lists of an engine's objects were not answered in time, twice (a page or a network too
busy, several hundred devices in Firefox, say), the page took the half-read engine for a device
that is no Anyway device and closed it for good, also the engine that served the page; only
loading the page again brought it back. A device that could not be read whole is now read again.

### Added: what the engine asks about a stream is settled by one press

- When a subscription plays another unit than the one it is known by, or is silent because the
  engine cannot tell whose sound it would play, the page says so with the engine's sentence in
  Alerts, on the engine's page and in the trace, and offers one press (Unlocked, or on the
  engine's page): **Accept this unit**, **Play it**, or, for a device whose stream has a new name,
  **It's the same device: play it**, with the new name beside it. The subscription keeps its
  outputs: no route is lost.
- Alert 25: "Another device has this device's ID: Laptop (2) at 192.0.2.7:65001", for two
  computers made from one disk image. To give the copy its own ID, stop its engine, delete
  the `device-id` file beside its patch file and start it.

### Fixed: the matrix's header keeps its lines when it is scrolled

With the matrix scrolled, the lines between devices and channels in its header stood in pieces
and at the wrong heights, on an iPhone above all. They run through now, wherever it is scrolled.

### Fixed: the matrix's lines stand over its grey cells

The grid's lines stopped at a grey cell (a device's own sends on its own receives, a cell
that cannot be routed, folded or not). They are now drawn over every cell alike, light and
dark, on the desktop and the phone. They are darker, too: black at 25 % (12 % before), in dark
mode white at 30 % (16 %). No cell moves.

### Changed: sound is stamped when it is sent, so that a short fixed delay can play it

- **Changed: a send of a sound device's or the card's inputs gives each packet the time it is
  sent, not the time its audio was captured** (`anyway_route::source::captured`; a sound device,
  the PipeWire card and the Mac card alike). The engine holds captured audio for 25 ms before
  it is sent, and a packet used to arrive 26 ms after its timestamp: a receiver with a fixed
  delay shorter than that, such as a Dante device in AES67 mode with its 2 ms, had nowhere to
  play it. It arrives 1 ms after its timestamp now (measured on loopback). Two Dante
  AVIO adapters in AES67 mode played four mono streams from a Raspberry Pi 5 for 60 s without a
  break, with a development version of 22 December: what stamps the sound is the same in this
  release, while Anyway Stream, which sends it, is newer (0.1.0-beta.12, where it was beta.9).
  The audio in the packets is the same, bit for bit.
- What it costs: a stream says when a sound was sent, no longer when it was captured. Inputs of
  several engines stay in step with each other, as all are late by the same 25 ms, once all of
  them run this release; an engine of an earlier one is 25 ms out of step with them.
- An engine that receives such a send, timed by PTP, plays it at the delay it starts with. It
  used to raise its delay once or twice in the first seconds, with a gap each time. **From
  capture to output it takes a little longer now**: 51 ms where it was 47 with an output that
  takes 10 ms at a time, 46 where it was 39 with one that takes 5.3 ms (one short run of each,
  on loopback). The phone and any receiver without PTP time a stream by its arrivals: nothing
  changes for them.

### Changed: the routing page is several times faster on a large network

Each draw asked for the words of every crosspoint one at a time, and each asking went over
every row and column. A draw now asks once. With 500 devices found and 10 engines, unfolding
everything takes about 0.5 s where it took 2 s, and a scroll no longer stalls. A site of
many hundred devices is still slow to open.

### Added: live levels over AES70 (docs/design/live-levels.md)

- The engine measures a sample peak and an RMS (over 100 ms, in dBFS) of each input of the card,
  each channel it sends, what it receives for each output, and what a virtual card's outputs
  play, and tells them by the standard's classes: a new block `Meters` with
  OcaAudioLevelSensor objects and four OcaNumericObserverList objects, one a group, each told in
  one notification ten times a second whatever the number of channels.
- It measures only while a controller is subscribed (or has read a meter in the last 5 s). On the
  audio threads that costs no allocation, no lock and no system call.
- A channel that is not measured says so (state Unknown, NaN in a list), never silence: nothing
  received, a send that is off, inputs no send takes. **The outputs of a sound device opened
  directly (not a virtual card) are not measured yet**; what is received for them is.
- The page shows them: a mark by each send channel (what it sends), with a line under the matrix
  that says what the marks mean; and in words at each step of an open trace, what is received for
  the output too, where the card's input and output said "level —" before. An output's own column
  has no mark.

### Added: the header names the device the page is connected to

To the left of the link sign the routing page writes the name of the engine it is
connected to, as the matrix writes it; the name opens that engine's page and starts
the browser tab's title. The sign is a dot with "Live" when every device the page
knows answers, a cross with "Live" when one does not, and a cross with "Lost" when
the page's own link is gone. A device asked for 10 s with no answer, or not heard for 20 s,
counts as one that does not answer. One that vanished without a goodbye stays listed, and
keeps the cross, until it is back or you remove it there. Pressing the sign slides out the count ("3 of 4 live")
and each device with its state, the missing ones first and since when. If another
engine answers at the page's address after a break, the page says so once. The
words come from the core (`view::link::link_summary`), for the phone too.

### Changed: the Mac files are signed on an Intel Mac

- The release workflow signs, packs and notarizes the Mac files on GitHub's Intel Mac
  (`macos-26-intel`), since on some days no Apple silicon one starts; a run by hand can pick
  either (`mac_sign_runner`). The program is still for Apple silicon, and the package is still
  installed and run on an Apple silicon Mac before a release
  (`docs/packaging/macos-signing.md`, "Which Mac signs").

### Changed: on Anyway Control 0.1.0-beta.11

- Every Anyway Control pin is `=0.1.0-beta.11`, whose `anyway-control-face` has the level meters.
- An NMOS controller's request that would take more than 8 MiB of memory to read is refused (413).
- What changed while a registry was away is registered again when it is back.

### Changed: on Anyway Stream 0.1.0-beta.12 and Anyway Base 0.1.0-beta.13

- **Security**: with `--dns-server` and `--dns-domain` (off unless given) somebody on the network
  could forge the DNS server's answers and slip in a stream, which a route by name could play.
  Answers are now checked by a random number, the port and the question.
- With `--dns-domain`, streams that dnsmasq serves are found.
- A virtual card's send at a high rate goes silent less easily on a busy machine, and the silence
  sent for what the card itself had lost is counted.
- Playing a stream takes a quarter to a half of the processor time it took, with the same bits
  (measured in Anyway Stream on x86-64; not on ARM).
- A stream timed by PTP no longer stalls while a sleep of the computer is being recorded.
- A PTP clock that serves wakes when it has something to send, not every 2 ms.
- On a busy network, devices that lost their power no longer keep new ones from being found: an
  entry that has not resolved for 10 s gives way when the table of found devices is full.
- On a Mac the Anyway Card, its plug-in (0.1.1) and the engine must all come from this release;
  the package brings all three. The card's memory goes to the console user's engine only.
- Every Anyway Stream pin is `=0.1.0-beta.12`; the crates of Anyway Base come at 0.1.0-beta.13
  (one version of each, by `Cargo.lock`). The macOS package's Anyway Card driver is built from Anyway Stream's
  `v0.1.0-beta.12` (`packaging/macos/anyway-stream.pin`).

### Changed: a name or label holds at most 255 bytes

- **Changed: the limit for a stream's name, a label, an identity and an output's or input's
  name is 255 bytes of UTF-8, not 255 characters.** One limit everywhere, the AES70 face's:
  the engine, the page and the device name now agree. Only text outside ASCII is affected (a
  name of 100 Thai or 70 emoji characters is too long now); 256 bytes are refused with
  ParameterOutOfRange and nothing is stored, and a character is never cut in two. A longer
  name saved by an earlier release still loads, is shown as it was and stays through changes
  of anything else; it has to fit when it is itself next changed.

### Fixed: two faults of the NMOS connection API (IS-05)

- **A Receiver's second leg is received.** With `--second-interface` a Receiver showed two legs
  and answered 200 to a controller that turned the second on, and the stream came in on the
  first alone: there was no protection. Now the second leg is the subscription's second path
  (SMPTE ST 2022-7), taken from a transport file with `a=group:DUP` or from the leg's own
  parameters; one that says nowhere to receive from is refused.
- **The same activation again acts**: the stream is joined again (a Sender's send opened again), a
  short break, and the history says so. Before, it was answered 200 and nothing happened, so a
  controller could not restart a stuck stream. A controller that repeats itself breaks a playing
  stream once, not each time (docs/nmos.md).
- **An address a controller gives is joined**, also when the stream is announced at another one,
  and `/active` shows what is joined. Before, the announced address was joined, with a 200. A
  changed source filter alone now joins the stream again; it was shown and not used.
- A Receiver moved to another stream by `sender_id` alone, then set again, no longer goes to the
  address of the stream before.
- **A stream whose announcements change only its source filter plays on.** Each change joined it
  again, a short break each time, on every subscription; the new filter is now used once the
  stream, or one path of two, has been silent for 2 s.
- A Receiver that had followed its sender to another address, and was set to the one before with
  no other change, stayed where it was, with a 200. It now goes there at once.
- **Said at start**: when the interfaces changed since the last start (`--interface` and
  `--second-interface` swapped, say) and a subscription has two paths, since each path is then
  received on the other network.

### Fixed: a press could make another route than the one aimed at

- **A press on the matrix acts only on the crossing aimed at.** When another controller
  added or removed a send, or an engine was still being read, the page drew its matrix anew
  and rows moved under a pointer already aimed: the press then made another route, or
  switched a playing one off, and said "done". In every release since 0.1.0-alpha.2. Now a
  crossing whose row or column moved less than 800 ms before the press takes none, and the
  page says "The matrix moved as you pressed. Nothing changed; press again."; a crossing is
  fixed when the pointer goes down and acted on when it comes up, only if the pointer is
  still on it (mouse, finger and pen alike); and the matrix is scrolled, where it can be, so
  that the crossing under the pointer stays where it is. The page's other controls (an
  alert's link, a switch on the device page, a clock's role) are held back the same way when
  another control was at that point a moment before.
- **A press never undoes a route another controller has just made.** A crossing that went
  on or off less than 800 ms before the press, other than by this page's own press, takes
  none, and a press is dropped at its release if the route is no longer as it was when the
  pointer went down: "This route changed as you pressed. Nothing changed; press again."
- **The status line never moves the matrix.** It has one height whatever it says (one line,
  three on a phone); what does not fit is cut, and whole in its title.
- **Whatever moves the matrix holds a press back, not only a draw.** The page looks where
  its rows, columns and controls stand in the window ten times a second and at every press;
  anything that is not where it stood less than 800 ms before takes no press, whether a draw
  moved it, a line that grew, the window, or the browser scrolling by itself when the page
  got shorter. Your own scrolling (wheel, finger, keys, scrollbar) holds nothing back.
- **Changed**: the status line says what a press did, not "done": "on", "off", or "on,
  replaced Booth mic 1" when the output played another channel. The made route's row and
  column are outlined for a moment.

### Fixed: a large site's devices were left out of the list, and nothing said so

- **The engine lists 1,024 devices, as it says it does.** Its browse of multicast DNS held 256
  services, and an AES70 or a Dante device announces two: past about 128 devices of a kind new
  ones were not listed, with no alert. It now holds every service of 1,024 devices of each
  kind, and is told of as many that go at once (past 1,024 services some stayed listed that were
  gone). A test ties the two limits together.
- Devices that lose their power without a goodbye hold their places in the browse for up to 75
  minutes. When they and those found may fill it, the history says so.
- The list is told once for a burst of changes (100 ms of quiet, 1 s at most), not once for each
  service, and the history names the first 20 devices that come or go at once and counts the
  rest.
- The web listener lets in the pages of every engine counted, not of the first 85 or so.
- The history says when 256 RAVENNA sessions are found, the most Anyway Stream's browse holds.

### Fixed: small faults

- **`anyway.local` answers again within seconds after two parts of a network join.** Each part
  may have an engine that holds the name; one could lose it while the other gave it up, and
  then nobody answered for up to 5 minutes. A lost claim is now tried again after 10 s, then
  20 s, 40 s and so on up to 5 minutes.
- **Two engines on one computer no longer make their default sends under one name**, so a
  subscription to one cannot take the other's. **Changed**: a new patch's default send takes the
  engine's name when `--name` gives one, and with another `--port` than 65000 and no
  `--name`, `<computer> (<port>)`. A patch made before keeps its send's name. Two engines given the
  same `--name` still share one.
- **"Resyncing" counts every jump of a new player.** One whose first count seen was already
  at or past the old player's was taken for the same, and its jumps were undercounted; a
  moment with no player counted the same player's old jumps again.
- **macOS: an Anyway Card thread that hangs no longer holds the engine up.** Opening and
  letting go of the card's sides waited for room in that thread's channel, without bound.
  The history now says when that thread has hung for a second, and when it runs again.
### Changed: how the routing page is delivered (F40, docs/design/page-delivery.md)

- **The page's first load is smaller, and the rest comes when it is needed.** The page's
  WebAssembly module is in two parts: the first load (324,203 bytes gzipped, was 346,569),
  and the device page, the trace and the Location field's editing (27,568 bytes), fetched the
  first time one of them is opened, or 3 s after the page loads. A view that waits for it says "Loading"; a load that
  fails is said and tried again.
- **Changed**: the program has the page's files built in gzipped only (450,026 bytes, was
  1,808,415 with the plain copies). Every browser takes gzip. A client that does not (curl
  without `--compressed`) is answered 406 for every file but `index.html`, which is still
  served plain as well.
- **The page says when it is out of date.** Each build of the page has an ID, in the page
  and in both parts of its module. The engine serves `/version.json` (its version and the ID
  of its page). The page reads it when it loads and when the engine that served it comes
  back; if the engine serves another page than the one open (it was updated under an open
  tab, or while the page loaded), the page says so above its tabs, with a Reload button.
  Nothing reloads by itself. The module's second part is linked only to the first part of its
  own build: one from another build is refused ("This page's files are from two versions of
  the engine. Reload the page.") and not tried again.

### Added

- **`--no-page`**: the engine serves no routing page and keeps its web port for AES70 over
  WebSocket, for the pages other engines serve. For a small device: a bigger machine's page
  shows and routes it. It does not stand for `anyway.local`.
- **`--page-at <url>`**: as `--no-page`, and the engine names where its page is: its own
  address answers with a link there, that page may open its WebSocket (for this run, as
  `--allow-page`), and the address is what it says as its page (WebURL). The engine's own
  address is refused at start.
- **A program with no page in it**: `cargo build -p anyway-route-cli --no-default-features`
  (the new feature `page`, on by default). It runs as with `--no-page` unless `--page <dir>`
  gives it one.
- Building the page needs Binaryen 133 as well (`scripts/binaryen.sh` fetches it, SHA-256
  checked). `scripts/page.sh --check` holds the first load to 350,000 bytes gzipped, as
  before, and both parts together to 400,000.

### Changed: Anyway Control 0.1.0-beta.8

- **The engine says that control is open.** Its start line now reads "AES70: <address>
  (control is open to everyone on this network: any controller that reaches the engine can
  change it)", and docs/aes70.md says the same. Nothing changed in who may connect: Anyway
  Control 0.1.0-beta.8 makes a server say it (`Server::open_to_everyone`), and has secure
  control (approved controllers only), which the engine does not turn on yet.
- **NMOS, security**: a web page of any site could change the node through the IS-05 bulk
  `POST` (fixed in anyway-control-nmos 0.1.0-beta.8, which checks `Host`, `Origin` and
  `Content-Type` before anything is done). The engine's listener now passes the request's
  `Host` and `Content-Type` on; a `PATCH` of `/staged` or a bulk `POST` whose `Content-Type`
  is not `application/json` is answered 415, and two `Content-Type` headers 400.
- **NMOS, changed**: of `.local` names the listener answers only to the computer's own
  (`<name>.local`, the `<name>-mdns` the engine's own mDNS answers for, and either renamed
  after a conflict, with `-2` and so on after it),
  and only on a connection that came in on a network address. Before, any name ending in
  `.local` was served, so a host of the network that answered for a `.local` name of its own
  choosing could point a browser at the engine under it (DNS rebinding). docs/nmos.md.
- Under a controller's lock against reading (AES70 `LockNoReadWrite`) the engine no longer
  sends the locked object's changes to other controllers; they read again when it ends.
- Who made a change is no longer in the `HistoryAdded` event, which every subscriber gets;
  a controller that may see it (Operator or above) reads the line with `GetHistory`.

### Changed: anyway-dns and anyway-stream-proto come from Anyway Base, by range

- `anyway-dns` and `anyway-stream-proto` are now released from Anyway Base
  (https://github.com/Anyway-Audio/anyway-base), the repository of the crates the Anyway
  products share; their names on crates.io are the same. `anyway-route-core`, `anyway-route`
  and `anyway-route-cli` require them as `0.1.0-beta.7` and `0.1.0-beta.4` (that version or
  any later `0.1`), no longer with `=`. Nothing changes in behaviour, and `Cargo.lock` holds
  the same versions as before. Dependabot now proposes their updates.

### Changed: the routing page draws the approved screens, from the shared core

- The routing page's matrix, clicks, channel states, grouping, folds, trace, tree, location
  rules, alerts and device page are anyway-route-core's, the phone's, in the page's
  WebAssembly module (under its 350 KB budget, gzip -9); the page's JavaScript reads the
  engines and draws what the core returns. The host page (Dante followers, link-health words)
  and the events list are still the page's own.
- The page shows the location (the DeviceRole) it reads of each AES70 device it opens, and
  an engine's location is set from its device page.
- A device page's crumb reads "Matrix / <device>", and its sections go as the mockup has
  them: the device, its inputs, outputs, sends and receives, then its clock and history.
- A send's row says only its channel count ("4 ch"); its format (L24 · 48 kHz) moves into its
  tooltip. Each channel row names the input it carries ("1 Kick").
- A crosspoint where a device's own send meets its own receive is shaded, as the mockups'
  n/a cells, and still routes (a loopback, for tests).

### Added

- **The routing page's approved screens** (docs/design/ux-standard.md, mockups in
  docs/design/mockups/): **Locked and Unlocked**, a word in the header (Locked, a tap looks:
  a crosspoint, a name or a value opens its trace, device, clock or alert; Unlocked, a click
  patches), a phone opening Locked and a wider screen Unlocked, each kept per screen;
  **tabs** Matrix, Tree, Clocks, Alerts (with the count standing); the matrix **grouped by
  location** (Location → Device → Send in the rows, Location → Device → JACK │ APP in the
  columns, each location folding); **Focus** on one device and what it is connected to; the
  **trace** of a send or a receive, a panel at the matrix's right on the desktop and a sheet
  on narrower screens, its path lit in the matrix; the **signal tree** (sends by location,
  the devices that receive them, where each plays; Problems only; From here); and the
  **Location** field in a device's page, with the locations in use suggested and a near
  duplicate asked about before anything is written. On a phone, the matrix in a grid that
  scrolls both ways, a tap on the nearest crosspoint and a long press that says the crossing
  first.

- **The PTP guards over AES70** (AnywayEngine class version 3, Anyway Control 0.1.0-beta.7;
  docs/aes70.md, "The PTP guards"). **The trusted-leader list**, off by default:
  SetTrustedLeaders (Administer) gives the grandmasters the engine's clocks may follow, by
  clock identity; it is saved in `ptp-guards.toml` beside the patch file, given to every clock
  the engine runs without restarting it, and read at the next start. New alert 22, **leader
  refused** (warn), names a grandmaster heard that the list refuses. A pinned engine refuses
  the edit (Locked). A `ptp-guards.toml` that does not read leaves the list on and empty
  (only the engine's own clock may lead) until it is set again or the file removed; a key
  this version does not know (a later version's file, after a downgrade) is read past and
  said, and the list stays as the file gives it.
  **A held step** (`--ptp-max-step`) is read with GetHeldStep and accepted with
  AcceptHeldStep (Administer), which until now needed a restart of the engine; a pinned
  engine refuses the accept (Locked), and still needs the restart.
- The AES70 control network object (OcaControlNetwork, object 4099, Anyway Control
  0.1.0-beta.7) says the AES70 port, the interface the engine serves on (its address, prefix,
  and on Linux its hardware address, link and speed) and the DNS-SD name announced.
- The start-time firewall line also reads ufw (whether IGMP is let in, where its rules can be
  read) and, run as root, a bare nftables ruleset.

- Fuzz targets for what the engine and the phone read from the network and from files beside
  the patch: the request heads of the metrics and NMOS listeners, the SDP an NMOS controller
  gives, `ptp-guards.toml`, and the pairing code with the rule for what a phone may connect
  to (`fuzz/README.md`); CI runs each for 30 s on a pull request and for 10 minutes a night.
- The phone's core says how many found devices it does not follow when the engines found
  more than 64 (`devices_note`, worded by `view::found_not_shown_line`): they were dropped
  without a word.
- CI on macOS runs the tests that send and hear streams on loopback where the runner's
  loopback carries multicast (it is given a route for it), and installs the Anyway Card's
  driver and opens the card with the engine's own code. The tests left out by name on macOS
  and Windows are one list with a reason each (`.github/test-skips.txt`).

- **DisableNotifications is refused** (OcaSubscriptionManager 3.3: PermissionDenied, to every
  session). Any program on the network could silence an engine for every page and phone
  with that one command. A declared departure (docs/aes70.md, "A departure:
  DisableNotifications is refused").

### Removed

- The routing page's phone picker list (each engine's receive channels as a list of
  pickers): a phone draws the matrix.

### Added: a download can be checked against who built it

- Every file of a release, and its `SHA256SUMS`, now has a build attestation (GitHub artifact
  attestations): a signed statement that this repository's release workflow built that file,
  for that version's tag. `gh attestation verify` checks it; `docs/verifying-downloads.md` says
  how, and what is still trusted. Releases up to 0.1.0-beta.3 have none.
- `scripts/install.sh` checks it where the GitHub CLI (`gh`) is installed and signed in (and
  that the version's tag is on `main`), and then installs nothing that does not pass. Without
  `gh` it says the check was not made and goes on with `SHA256SUMS`, as before. New:
  `--require-attestation`, `--no-attestation`, `ANYWAY_ROUTE_ATTESTATION`.
- For the releases up to 0.1.0-beta.3, `scripts/install.sh` now installs only the archives
  that were in them on 2026-12-22 (it holds their SHA-256): a mirror
  (`ANYWAY_ROUTE_RELEASES_URL`) with other files for those versions needs `--no-attestation`.
- A release whose macOS signing secrets are missing now fails instead of going out with
  unsigned Mac files. A fork with no Developer ID sets the repository variable
  `MACOS_UNSIGNED_RELEASE` to `true`.
- The apt and pacman repositories sign a package only when its attestation passes (the packages
  already released are pinned by SHA-256), and a person approves each signing.

### Changed

- **A phone's pairing code lists only addresses the phone takes.** The code lists the engine's
  private, shared (100.64.0.0/10) and IPv6 unique-local addresses, and its public IPv4 or
  global IPv6 addresses only when it has no other; the phone takes a public address only on a
  subnet it is on itself (Wi-Fi or wired, never cellular). Before, a network numbered with
  public addresses got "the code gives no address to connect to", and elsewhere global IPv6
  addresses only made the code larger.
- **The phone mirrors a device an engine found only at an address written out on one of the
  phone's own subnets** (never a name, which it would have resolved through DNS; never
  another subnet's address, a router's or a VPN host's, whatever its range; a link-local
  IPv6 address only with no zone or its own interface's), at most 64 of them and four at
  one address (those that do not answer take turns, in the order first named), and drops one that no engine lists a minute after it last answered.
  A found device is listed once it has answered; how many are not is said under the list.
  The rule holds after a restart and a change of network too: a device only found is not saved
  as the person's own, and is judged again at every look at the engines' lists and before every
  connection, and when the phone's network changes; one the rule refuses is dropped, though an
  engine still lists it. A list held of
  an engine the phone does not reach no longer keeps its devices. A device the person added
  or paired with still comes back on any network. **A list saved by an earlier version**
  did not say which devices were only found: all of them stay listed, and each is connected to
  only on a network the phone is on, until it is added again.
  What the phone's own Bonjour browser hears is held to the same rule and the same limit of 64
  through a call of its own in the phone's core (`found_nearby`), where it was taken as the
  person's; the app does not call it yet.
- **A search on the phone finds engines, it does not choose them.** What it finds is held to the
  same rule and is not saved, where it was taken as the person's own; the name an engine
  claims is followed only to an address the rule takes, and only what answers as an engine is mirrored.
  After a restart the same engines are there once they are found anew on that network; to have
  one on any network, add it by its address or pair with it. An engine paired with is saved
  before the phone says so, not once it is read.
- A patch file over 8 MiB is not read (it is left alone, and said).

### Fixed

- **A second copy of the engine started on the same patch file no longer changes it.** It took
  the store's lock only once its engine started, after it had saved what its options change
  (`--card`), so the running engine read another card, with its sends switched off, at its
  next start. The lock is now taken before the file is read, and before a patch file kept
  under the program's old name is brought forward; the program holds it from start to end,
  so the store is no longer free between one engine and the next when its interface's
  address changes. When the lock cannot be taken for another reason than another engine
  holding it, the old patch file is left where it is and a start line says so; the copy is
  not tried again in that run, even when the engine takes the lock later, so the engine
  starts with an empty patch and the old file can be copied by hand.
- **A request line with a line break or another control character in it is refused (400)**
  by the NMOS and metrics listeners, and so is a header line with a control character
  other than a tab (NUL, ESC, a bare CR or LF); the Origin and Access-Control-Request-Headers
  values, which the NMOS listener writes back in its answer, take no control character at
  all. The request's target could carry a bare CR or LF. Found by the new fuzz target.
- ufw's rules cannot be read by an engine that is not root, so the line "its rules cannot be
  read from here" was said at every start: it is now said once for a store (kept in
  `firewall-noted` beside the patch file), and again only if it changes.
- macOS: the engine and `start-agent.sh` say it when both the package's launchd agent and
  Homebrew's service are set to run (the second engine stopped and was started again every
  few seconds, in silence).
- **ufw: the lines the packages, the installer and the READMEs print now let IGMP in**
  (`sudo ufw allow in proto igmp from any to 224.0.0.0/4`). With the ports alone, a stream
  stopped about 70 s after it was joined on a switch with IGMP snooping. If you opened the
  ports from the earlier lines, run that one line too.
- `device-id`, `labels.toml` and the phone's kept files are synced to the disk with their
  folder, as the patch file is: a loss of power just after a first start no longer brings
  back an engine with a new device ID.
- Engines of one name are ordered by their addresses in the order of names (the core's
  `view::engines`), as the routing page orders them.
- `scripts/page.sh --check` compares each `.gz` copy of the page by what it unpacks to, so a
  page embedded on a Mac and checked on Linux (another gzip) no longer fails.
- **`--card null`: the engine is no longer held up, and ended by its watchdog, by its own
  card.** The null card (no sound hardware: what `scripts/install.sh` picks where there is no
  PipeWire, a Raspberry Pi OS Lite among them) played its outputs under a lock the engine's pass
  also takes. When the card could not play as fast as real time, the pass got the lock seldom or
  never: after 30 s the watchdog ended the engine ("the engine's pass has not gone round for
  30 s", status 70), and its sends and receives with it. The pass now reaches the card without
  waiting for it, as with the PipeWire and Mac cards. Seen whole in debug builds (three engines
  on a busy desktop). A release build does the same work with about a twentieth of the
  processor, so there it takes many streams or a small or busy machine: held to 12 % of a
  desktop core with 8 streams of 8 channels, one wait of the pass was 20 s before and under 1 ms
  now. In every release since 0.1.0-alpha.3.
- **`--card null`: the card keeps to the time after a stall and past 107 hours.** What it was
  more than 100 ms late for was skipped, but its clock was not moved on, so its receives stayed
  that much late; and its clock, counted in 64 bits, jumped back after 107 hours of playing.
  After a stall it now plays what is due in blocks of 10 ms: one block of 100 ms made its
  receives keep about 60 ms more delay for good.
- **`--card null`: a card whose thread ended by a fault is opened again**, and the fault said;
  the engine kept it, and played nothing on it.
- **The watchdog's line names the part of the pass that hangs**, and for how long it has: "the
  engine's pass has not gone round for 30 s (it is at: checking the output device, for 30 s)". A
  short time there means a pass slow in many places, not stuck in one.

## 0.1.0-beta.3 (2026-12-22)

The routing page now runs the phone's routing model (anyway-route-core's shared UX models),
the engine gains PTP counters and alerts and an opt-in step guard, and Arch Linux gets pacman
packages and a signed pacman repository; the engine has a location (the patch file is version 5
when one is set), on Anyway Control 0.1.0-beta.7. This release has been run only in CI; the hardware not yet run is as listed under 0.1.0-beta.1.

### Changed: the routing page runs the phone's routing model

- The routing page's matrix, clicks and channel states are now anyway-route-core's, the
  phone's, in the page's WebAssembly module; what is drawn is the same, apart from:
  - A blank name (only spaces, or a byte order mark) reads "(no name)" everywhere: a stream,
    a subscription (no longer "subscription 2"), a device found with no name (no longer a
    dash: its address, else "(no name)"); an engine with none is shown by its address.
  - Names sort the same on every screen (by their Unicode lowercase, then as written).
  - The engine serving the page is no longer listed first: it takes its place by name.
- The page reads the DeviceRole (AES70 OcaDeviceManager, property 3.6), its location, of
  every AES70 device it opens, an engine or not (a device that is no Anyway device is closed
  once it has answered, or after 5 s without an answer: no location), and shows nothing of it
  yet.

### Added

- **PTP counters and alerts a user can see** (SMPTE ER 1009 5.4 to 5.9, 5.12): /metrics gains
  the follower's Delay_Reqs sent and Delay_Resps missing, the Syncs and Announces from the
  master followed with the intervals it states, the measured Sync rate against the stated one
  (`anyway_route_ptp_master_sync_rate_ratio`), the PTP management messages received and how
  each was taken, and a held step (see `docs/metrics.md`). New alert 20, **PTP excess
  traffic** (warn): Syncs from the master at more than 1.5 times its stated rate over 10 s, or
  management messages refused for their rate. Only a stated interval of -7 to 4 is judged
  (127 is none stated; other values are suspect), and a change of master or of its interval
  starts the window again.
- **`--ptp-max-step <MS>`**, an opt-in step guard, off by default: a step of the leader's
  time beyond it, while the leader stays the same, is held, not followed; the engine keeps
  its old time and raises alert 21, **step held** (fail), until the step is accepted. The
  guard is on every clock the engine runs, and each domain holding a step has its own alert
  (`anyway_route_ptp_step_held_seconds{domain}`). With `--ptp never` it says it has no
  effect. The
  AES70 way to accept it comes with the next Anyway Control release; until then a restart of
  the engine follows it.

- **Arch Linux: pacman packages and a signed pacman repository** (`packaging/arch/`,
  docs/packaging/pacman.md, docs/getting-started/arch.md). Each release has
  `anyway-route-desktop` and `anyway-route` `.pkg.tar.zst` packages for x86_64 and aarch64,
  made from the release's own programs, the same two as the `.deb` and `.rpm`:
  `sudo pacman -S anyway-route-desktop` installs the engine with its sound card and the
  routing page, gives it its capabilities, and starts it for the user who ran it. Anyway
  Audio's pacman repository, `anyway`, serves them signed once it is open; the AUR
  package is kept for when the AUR is back.

- The patch file is version 5 for an engine with a location (`location`, where the engine is, levels split by "/"); one without a location is written as version 3 or 4 as before, and the first save as version 5 keeps the older bytes as `patch.toml.v3` or `.v4`. See docs/patch-file.md.
- The engine's location is the AES70 device manager's DeviceRole (3.6): a controller with Administer sets it with SetDeviceRole, any controller reads it, it is saved in the patch and served again after a restart. Docs: docs/aes70.md.

### Fixed

- A master contested for a long time no longer fills the 256-event log: Anyway Stream says it
  again each minute, and a repeat its standing alert already says only holds the alert again.
- A path delay that wanders (some Wi-Fi) no longer fills the event log: while the "path delay
  jumped" alert stands, a change is held in it (newest, count, lowest and highest) and logged
  only when it moves more than 1 ms beyond every delay already logged.
- The "leader stepped" alert said only the newest step, so a 200 ms step followed within its
  10 minutes by a 1.5 ms relock read "by 1.5 ms": it now says the largest step, how many and
  the last.
- Tests only: the phone's listen tests and the `--ptp never` tests wait on conditions, not on
  fixed times, so a slow runner no longer fails them (#127).

## 0.1.0-beta.2 (2026-12-21)

Fixes since 0.1.0-beta.1, the first of them for anyone who runs `--card virtual` on a Linux
desktop: the speakers no longer play the card's outputs back into the card's own send. The
card now also works on Debian 12 (PipeWire 0.3, WirePlumber 0.4), the phone's listening
has two fixes, and an NMOS Sender's constraints name its multicast group. No change to the patch file or to the AES70 face. The hardware not yet run is
as listed under 0.1.0-beta.1; this release has been run only in CI (Linux, macOS, and a
private PipeWire and WirePlumber on Debian 12).

### Fixed

- **Linux: the card's outputs are never played back into the card.** On a desktop the virtual card could play its outputs back into its own network send; it now plays to one real sound output and never to itself. With `--card virtual`
  the outputs are also played to the speakers (`anyway_route.speakers`), which followed the
  default output: when a person made the card's own "Anyway Route (*name*): to network" sink
  the default output, what the engine received was played into the card's inputs and sent
  back to the network, and nothing played on the speakers. The speakers stream now plays to
  a real sound output the engine picks: the default output when it is not the card's, else
  the one before it, else the best ranked real sink; it follows sinks coming and going, plays
  nowhere when there is no real sink (said once on standard error), and a move into the card
  is undone. See `docs/virtual-card.md`. Checked by a new test on a private PipeWire and
  WirePlumber in CI.
- **Linux: the speakers' loopback no longer leaves freed memory on the engine's PipeWire
  connection.** PipeWire's loopback module, loaded in the engine's context, used the
  engine's connection and left two listeners on it when taken down (each time the speakers
  moved to another output), which an error of that connection or its closing would have
  read. It is now loaded in a context of its own, with its own connection, closed with it.
- **Linux, on Debian 12's PipeWire 0.3.65 and WirePlumber 0.4.13** (found by a run there;
  now checked in CI there too, "Linux (pipewire, Debian 12)"):
  - The speakers stream no longer links into the card's own sink for a moment when the
    sink it played to goes (WirePlumber 0.4 has no `node.dont-fallback`): it now also says
    `node.dont-reconnect`, so WirePlumber destroys it instead and the engine loads it again
    for its next pick (for one pick at most 3 times in a row, each within 10 s of the one
    before; it says once when it stops, and tries again on the next change after that
    quiet time, so take-downs far apart never stop the speakers). A person's move of the stream to another output is now followed by
    the engine (WirePlumber does not move such a stream), until that output goes or the
    default output changes.
  - The card is never made the default output or input on its own: its priority is now -2,
    below WirePlumber 0.4's -1 for a node that sets none (at -1 the two tied, and the older
    card stayed the default).
  - The card's nodes and the speakers' capture side are at unity gain whatever WirePlumber
    0.4 remembers (it does not read `state.restore-props = false`): the nodes say
    `device.routes = 1`, which its volume store passes over, and the engine puts the capture
    side back at 1.0.
  - The card's nodes are never suspended when idle (`session.suspend-timeout-seconds = 0`):
    WirePlumber 0.4.13 crashed suspending a node taken away within 5 s of going idle.
  - The test script's private WirePlumber 0.4 starts (it exited: it reads Lua
    configuration, and wanted D-Bus for the flatpak portal and logind), and its tests play
    a WAV file (0.3.65's pw-cat has no `--raw`).
- The phone core: a send to the phone asked for again while listening, whose listen then
  failed to start, is now ended and the listening stopped (the send was held by the engine
  with nothing playing it until the next end). A stop (or an interrupt) landing between the ask for a send and the listen it is
  for no longer leaves the listener playing: the listen, the stop and a re-start of the
  listening now take turns, each looking at the listening's generation in its turn.
- **The phone app no longer reads as stopped for a moment while it listens.** When a send to
  the phone was asked for again (the engine had ended it), the listen restarted on the new
  send, and between the old listen's end and the new one's start (290 ms in one local run) the
  core said nothing was playing. The old listen now stays in place until the new one has
  started (it goes if the new one fails to start). This was the cause of the macOS CI failure
  "still listening" in `a_send_asked_for_again_that_does_not_open_is_asked_for_again_later`;
  that test now watches every millisecond from the listen to the stop and fails on any idle
  reading.
- The phone core's keeping of a send to the phone is not started at all when the listening
  stopped or moved on between the ask and the keep (it used to start and end at its first
  look).
- Tests (no change in behaviour): new tests that fail with each surviving mutant from the
  #92 and #109 reviews: a keep after a cancel since the ask keeps nothing; an answer that is
  not a send to the phone is deleted on that engine; a new listen ends the send held before
  the listener stops (the sound output, as it is let go, sees no send to the phone left on the
  engine); and a read of an engine's endpoints asked for before a write began is not kept even
  when it answers during the write (over a test relay that holds the engine's answers back).
  The phone's send keeper takes its engines through a trait (`phone_send::Engines`) so that a
  test can stand in for them. `a_fault_in_a_pass_is_said_and_the_engine_carries_on` now starts
  its card 400 ms after its sink is made, as a slow runner did when it heard
  "output 3 at -inf dBFS" (B-2026-12-20-a, fixed at its cause by `TestSink::start_clock_at` in
  0.1.0-beta.1; the test fails without that).
- **NMOS: a Sender's `/constraints` give `destination_ip` as a multicast group** (a `pattern`), the rule the face already applies, so a controller sees it before it patches (`docs/nmos.md`). A timing test on Windows was made steady, and the macOS getting-started guide's note on the `.pkg` was corrected.

## 0.1.0-beta.1 (2026-12-21)

The first beta. Since 0.1.0-alpha.6: pairing a phone by QR code, sends to a phone's own
address, no default send of a microphone (the input device held only while a send takes it,
and no longer opened at start), the macOS package's engine on the Anyway Card
(`--card virtual`), the iPhone app, flaky CI tests fixed at their causes, and Anyway Stream
0.1.0-beta.7 with Anyway Control 0.1.0-beta.6. From this release the patch file's versions 2,
3 and 4 are frozen (docs/patch-file.md, "Frozen").

**Not yet run on hardware:** a hardware receiver (a Dante AVIO adapter) playing an
engine's send (sends have been received only by other engines and the iPhone app;
docs/hardware-test-results.md, "Sending: not yet run to a hardware receiver"); two engines
recovering after a power loss; recovery from sleep; an hour of two engines with no dropout
(a run on 2026-12-21, a Raspberry Pi 5's engine sending to a Linux laptop's engine, wired,
pre-beta builds, lasted 58.6 min and had 3 dropouts of 125, 261 and 125 ms, each in the
minute of a resync of the sender's own test feed, the cause not confirmed); and an install on
a fresh user account. A restart of the sending engine was run once: the receiving engine
played again 3.4 s after it, with no command (docs/hardware-test-results.md, 2026-12-21).
docs/help-wanted.md lists the rest.

The iPhone app's entries from #92 (listening by a send to the phone, the 250 ms start, the
stream list, pairing-code checks and the rest) were written by mistake under 0.1.0-alpha.6's
"Added (the iPhone app's core)"; they are in this release, not in 0.1.0-alpha.6.

### Changed: on Anyway Stream 0.1.0-beta.7 and Anyway Control 0.1.0-beta.6

- Every Anyway Stream pin is `=0.1.0-beta.7` (`anyway-stream`, `anyway-stream-audio`,
  `anyway-stream-proto`, `anyway-card-bridge`; `anyway-ptp-servo` 0.1.0-beta.7 comes in
  through `anyway-stream`), `anyway-dns` is `=0.1.0-beta.4` (no source change from beta.3)
  and every `anyway-control-*` pin is `=0.1.0-beta.6`. Control had to move first: cargo takes
  one `0.1.0` pre-release of `anyway-dns` per build, and Control 0.1.0-beta.5 pinned
  `=0.1.0-beta.3`. The macOS package's Anyway Card driver is built from Anyway Stream's
  `v0.1.0-beta.7` (`packaging/macos/anyway-stream.pin`).
- The routing page built into the program is rebuilt from anyway-control-web 0.1.0-beta.6
  (`scripts/page.sh --embed`).
- docs/hardware-test-results.md, docs/status.md and docs/help-wanted.md say what has run since:
  an engine on a Raspberry Pi 5 sending across a wired network to another Raspberry Pi, an
  engine on a Linux laptop and the iPhone app; and list as untried Windows on hardware, sends
  to a phone beyond one 174 s run, sends from the virtual card, and ST 2022-7 on two real
  networks.
- Stream's one breaking change (`PtpService` and `SendSession` no longer `UnwindSafe`) needs
  nothing here: the engine already wraps each in `AssertUnwindSafe` where it catches a panic.
- **The input device is no longer opened at start to learn its inputs**: they are read with
  Anyway Stream's `Input::probe`, which builds and starts no stream, and the engine takes the
  inputs so read (a patch with none takes them, as it would from the first device opened) and
  does not open the device until an enabled send takes it, so its input (on
  a Mac, the microphone indicator) stays off. Before, it was opened at start and its capture
  handed to the first send, or let go of within a moment when no send took it. The start line
  names the device as before; a device not found, with no input channels or that will not
  give its configuration still reads "input device: not available (...); trying again".
  Limits: a device not there at start is still looked for by opening it, and let go of at the
  next pass when no send takes it; and a device whose sample format the engine cannot capture
  (other than float and 16-, 24- and 32-bit integer) is probed as usable and fails only when a
  send opens it (`Input::probe` does not check the format).

### Changed: the macOS package's engine runs on the Anyway Card

- **The .pkg's launchd agent runs `anyway-route run --card virtual`**: the engine plays what it
  receives to the "Anyway Card" and sends what programs play to it, from the first start, with
  nothing to set. Before, the package installed the card but its engine ran on the Mac's sound
  device (and, before this release, made a send of the built-in microphone). Only the package
  does this; Homebrew and `scripts/install.sh` still run on the sound device unless told
  `--card virtual`. With the card's driver missing, the engine says "the Anyway Card is not
  installed on this Mac" and keeps running. Installing the package rewrites
  `~/Library/LaunchAgents/audio.anyway.route.plist`, so a change made there by hand is undone
  (docs/packaging/macos.md).

### Changed: no default send of a microphone; the input device held only while a send takes it

- **The default send is made only of a virtual card's inputs** (`--card virtual`, what programs
  play to the card, or `--card null`), on every platform. An engine with no virtual card gets
  **no default send**: before, a new patch sent the input device's inputs 1 and 2, which on a
  laptop is its built-in microphone, put on the network at the first start without anyone
  asking. A patch made without a card gets the default send when a later start gives one.
- **At the first start of this version, a patch with no virtual card has every enabled send
  switched off, once**, said in the history and on the routing page: such a send, the default
  send an earlier release made, carries the sound device's input (a laptop's microphone). If you
  made a send of your sound device on purpose, switch it on again once; it then stays on. The
  same happens if a patch loses its card outside the engine (`[card]` deleted by hand, or a
  copy from before the card read back). The file records the check
  (`sends_on_card`). An earlier Anyway Route saving the file drops it, and so does running
  on a `patch.toml.previous` from before the upgrade: such a send is then switched off once
  more. A pinned patch is switched off in memory at every start; to keep a send of the sound
  device in one, put `sends_on_card = false` in it.
- **Going back from a virtual card to the sound device switches every enabled send off**, said
  in the history: such a send would now carry the device's input (a microphone). A person
  switches on what is to be sent.
- **The input device is let go of while no enabled send takes it**, so its input stops (on a
  Mac, the orange microphone indicator goes off), and opened again when a send is enabled. Its
  inputs stay known meanwhile, so sends can still be made and edited. A virtual card is held
  as before. (Its inputs are now read at start without opening it: see above.)
- `NewPatch` (`anyway-route-core`) has a `card` field: the virtual card a new patch starts with.

### Changed: building needs Rust 1.95

- **Building needs Rust 1.95 or later** (the workspace's `rust-version`; it was 1.88), the
  same in every Anyway repository. The RPM spec asks for `rust >= 1.95` and `cargo >= 1.95`,
  and the page built into the program is now built with 1.95 (same page, other bytes).
  `windows-sys` 0.101.0 for the Windows host name (was 0.61.2). Nothing changes in behaviour.

### Added

- **Pairing a phone by QR code.** The routing page shows, under "Pair a phone", a QR code of
  the link `anyway://engine?v=1&name=<name>&a=<ip>:<port>...`: the engine's name and every
  address its AES70 listener is reached at (loopback and link-local left out), for the Anyway
  app to connect by unicast TCP with no multicast DNS and no router change. `anyway-route pair`
  prints the same code in the terminal, and the link; the start lines say the link. See
  docs/running.md, "Pairing a phone". New dependencies: `qrcodegen` (MIT, no dependencies) and
  `if-addrs` (already built, through Anyway Stream); for the tests only, `rqrr`
  (`(MIT OR Apache-2.0) AND ISC`), which reads the code back; cargo-deny now allows Zlib, for
  its dependency `foldhash`. The licence notices now carry the MIT texts of `qrcodegen` and
  `dasp_sample`, whose packages have no licence file (`scripts/third-party-notices.py`).
  `anyway-route pair --port` takes 49152 to 65535.

### Added: a send to a phone's own address

- **A controller may ask for a send to its own unicast address** (a phone whose Wi-Fi passes no
  multicast to it, or whose app may not join a group): AddEndpoint for an output, as for any
  send, with adaptation data `anyway-route-send 1`, `name: ...` and `group: <its address>:<port>`.
  It is an ordinary send of the engine's inputs, its destination the phone: nothing is relayed.
  A session names only its own peer address, whatever its role (any other is PermissionDenied),
  and must have set a keep-alive of at most 10 s (else ParameterError), and keep it: a session
  that later turns it off or past 10 s loses the send within a second, said. The send lasts while
  that AES70 session is open and ends within a second of it closing or timing out (said in the
  history). It is kept in memory only: never written to the patch file, and adding or ending it
  saves nothing, so it ends even when the file cannot be written. It is not announced over SAP,
  listed the RAVENNA way or over NMOS. It is packet-timed on the engine's own clock, and opens on
  Wi-Fi without `--send-on-wifi` and with no PTP lock (multicast sends keep today's rules). Its
  description, with `c=` the phone's address and no time to live, is in the endpoint's
  adaptation data once it is open, and at `GET /sdp/<endpoint>`. At most 4 at once. A pinned
  engine answers Locked, as for any send. See docs/aes70.md, "A send to a phone". Needs Anyway
  Control 0.1.0-beta.5 (`Host::takes_unicast_send_address`, `Context::keep_alive_ms`,
  `Device::keep_alive_ms`, `Device::grants`).

### Changed (sends to a phone)

- On **Anyway Control 0.1.0-beta.5** (was 0.1.0-beta.4): every `anyway-control-*` pin is
  `=0.1.0-beta.5`, and the routing page built into the program is rebuilt from
  anyway-control-web 0.1.0-beta.5 (toolchain 1.95).
- docs/routing-page.md links Anyway Stream's network guide for operators, with its note on
  Flatpak browsers, which do not resolve `.local` names (open the page by address there).
- AddEndpoint for a send whose adaptation data asks for a unicast address is now read and
  answered as above (before, all adaptation data was ignored and the engine picked a multicast
  group). Other adaptation data is still ignored.
- A send found in the patch file going to a unicast address is now dropped as the engine opens,
  with a history line (before, the file was unreadable: a send's group had to be multicast).
- Reworded refusals, same statuses: a send's group refused reads `<address> is not a group or
  address a send may use` (was `<address> is not a multicast group`); too many sends reads `too
  many sends (at most 16, 4 of them to unicast addresses)` (was `too many sends (at most 16)`).
- IS-05: a PATCH naming a send to a unicast address is answered as for an unknown Sender (the
  send is not listed over NMOS).

### Fixed

- **The phone app no longer shows a route undone just after it was made.** A read of an engine
  that began before a change could finish after the change's own read and put the old
  endpoints back in the phone's view, until the engine's next change notice. Such a read now
  leaves the endpoints alone.
- Tests (no change in behaviour): the test sound device's clock starts with the test's card,
  not when it is made, so a test no longer hears silence after "playing" when the engine took a
  while to start (the cause of the flaky `whole_engine.rs:271` and of the runner's
  "output 1 silent" on macOS and Windows; the runner test checks the sound on Windows again).
  The NMOS registration test no longer depends on which child the registrar deletes first, nor
  checks the registrations before all are made. The browser end-to-end test makes the sends it
  needs (an engine on a sound device makes no default send since the change above) and waits
  for a bare engine's row to be read before reading it. The known-loss test allows the line to
  say less than the counters only when the test's own sender stalled after the gap.

## 0.1.0-alpha.6 (2026-12-20)

### Added (the sound card on macOS)

- **On macOS `--card virtual` drives the Anyway Card**, Anyway Stream's Core Audio plug-in
  (`Anyway.driver`), which every program on the Mac sees as a sound device named "Anyway Card".
  It ran the null card before, saying nothing. What programs play to the card is what the
  engine sends; what the engine receives, mixed, programs record from it. 32-bit float end to
  end at unity gain (samples clamped to ±1, NaN made silence), 48 kHz on the Mac's own clock,
  2 to 256 channels a side (a patch wider than 256 opens as wide as the card). A card that is
  missing, taken by another program (an `anyway card`) or of another shared-memory layout is
  said in the history in those words and tried again. The macOS package carries the driver,
  built from the Anyway Stream release the program is built on, and restarts Core Audio when it
  is installed or removed. See docs/virtual-card.md, "macOS: the Anyway Card", and
  docs/packaging/macos.md. Not yet: the device named after the engine, channel names, and the
  card's outputs played to the speakers as well.

### Added (the iPhone app's core)

- **`anyway-route-mobile`**, the Rust core of the iPhone app (not on crates.io): one UniFFI
  object, `MobileCore`, with the routing model, an OCP.1 connection to each device, the streams
  found (SAP only, and every engine's StreamsSeen), and listening to one stream on the phone's
  sound output, packet-timed with no PTP (`PtpPolicy::Never`, below). See
  crates/anyway-route-mobile/README.md.
- **The phone hears an Anyway engine's stream on a Wi-Fi that keeps multicast off the air**:
  it asks that engine for a send of the same inputs to the phone's own address (an AES70 send to
  a phone, for the life of the phone's session), plays it from the description the engine
  gives, and ends it when the listening stops. Any other stream (a Dante device's) is heard by
  multicast; nothing heard after 4 s is said, with the likely reason. An engine that does not
  make sends to a phone is not left holding one: what it made instead is deleted at once.
  While the phone listens, a send the engine no longer holds (the phone's session closed and
  opened again) is asked for again, waiting from 1 s up to 30 s while asking fails.
- **Listening on the phone starts 250 ms behind the stream** (`START_ALLOWANCE_MS`), beyond
  the sound output's own delay, and still rises on Wi-Fi stalls. Measured on an iPhone on Wi-Fi
  with an engine's send to the phone, over 2.5 minutes: 1000 packets a second, 0.15 % lost, none
  late or out of order; with the receiver's own 60 ms it started 116 ms behind, and three stalls
  of 123 to 233 ms were heard as gaps (0.26 s in all) before the offset rose to about 350 ms.
- **The phone's stream list shows only what can be listened to now.** A send of an engine that
  no longer answers, and a stream the engines see from such an engine, is shown "not sent now"
  and goes from the list after 30 s (`GONE_AFTER`); it is not kept for the next start. A send
  switched off reads "off" and cannot be played. A send to a phone (unicast, made for one
  listener) is not listed. A stream that is not heard is said to be "not being sent" when the
  phone knows it is not, and the Wi-Fi is blamed only for one that is.
- **The phone app no longer freezes on quick taps.** Listening starts and stops off the main
  thread, one at a time: a pick shows "starting…" at once, and one made while another is still
  starting replaces it and cuts it short (`MobileCore::interrupt`: the wait for an engine's
  send to the phone ends within a poll, and the send it was being given is deleted). A routing
  change waits for the engine off the main thread too, shown as "applying…".
- **The phone's search looks only where it should.** It tries the rest of the phone's own
  subnet (its netmask, never wider than a /24), and only from Wi-Fi or a wired adapter with a
  private (RFC 1918) address: never on the cellular link, a carrier's or a public network.
  Where the phone is is read again at each search, listen and send asked for, so a change of
  network is followed without a restart. A send to the phone that does not open in time is
  deleted and asked for again (it no longer ends the listening's keeping), and a new listen
  ends the keeping of the last before it stops it.
- **Pairing codes** may not point the phone at itself (loopback), nor at an IPv6 link-local
  address with no scope id; a name is cut to 64 characters (`MOST_NAME`).
- **The phone's files are written off the screens' paths**: the stream list's file on a thread
  of its own, the devices reached after the lock the screens read through is let go. Its state
  folder is kept out of iCloud and computer backups.
- **The app's signing team is not kept in git**: `apps/ios/Signing.xcconfig` (from
  `Signing.xcconfig.example`), included by `Base.xcconfig`; without it the app builds for the
  Simulator only. New dependency of `anyway-route-mobile`: `if-addrs` (already built, through
  Anyway Stream), for the netmasks.
- **The routing model's presentation rules are shared** (`anyway-route-core`'s `view`), so the
  phone, the desktop and the routing page follow one copy: a name is shown whole, or as
  "(no name)" when blank, and a blank name is passed over wherever a name falls back (a
  subscription's, a send's, a Dante device's merged across engines); devices and streams that
  only SAP announces are ordered by the name shown, without regard to case; listening plays one
  channel in both outputs until a second is chosen, then the two as left and right.

### Changed (on Anyway Stream 0.1.0-beta.6 and Anyway Control 0.1.0-beta.4)

- **Built on Anyway Stream 0.1.0-beta.6** (`anyway-stream`, `-audio`, `-proto`,
  `anyway-card-bridge`), **Anyway Control 0.1.0-beta.4** and **anyway-dns 0.1.0-beta.3**; the
  routing page is rebuilt from anyway-control-web 0.1.0-beta.4. Stream beta.6 is the first that
  builds for iOS, so the engine and the phone's core now build for `aarch64-apple-ios` and
  `aarch64-apple-ios-sim`, and CI checks it. What else they change is in their CHANGELOGs.

### Changed (finding streams sooner)

- **Changed: each send is listed the RAVENNA way as well as announced over SAP**: a multicast
  DNS service (`_rtsp._tcp`, subtype `_ravenna_session`, named as the send) whose description
  is served over RTSP and HTTP by Anyway Stream's describe server, on the engine's interface
  at a free port. SAP is heard only when it repeats (every 30 s once a send's first burst is
  over), so another engine subscribing later waited up to 30 s; multicast DNS is asked, and
  another Anyway Route engine or a RAVENNA device finds the send within about a second. The
  description served is the text SAP announces, served again at each new version (a new
  grandmaster, its time traceable or no longer). The listing is on the engine's own multicast
  DNS responder, the AES70 announcements' (one responder per engine). A send that cannot be
  listed is still announced over SAP, and the engine says why once; on every interface
  (`--interface 0.0.0.0`) sends are not listed, and that is said.
- **`--no-announce` also leaves the sends unlisted.** It still looks for RAVENNA sessions.
- **Added: `--discovery sap`** (values `all`, the default, and `sap`): streams are looked for over
  SAP only, and the engine keeps off multicast DNS altogether, so UDP 5353 is never opened: no
  RAVENNA sessions found, no sends listed, no DNS-SD, no NMOS registries looked for by DNS-SD.
  For a small or quiet network, and for the tests, which all run with it.
- **A subscription with no description says `missing: not announced yet; still looking`**
  while no stream of its name is announced, in place of a bare `missing`. It keeps looking for
  as long as it is enabled, and joins the first sighting, however late.

### Fixed (the virtual sound card on Linux)

- **The card is at unity gain (100 %, 0 dB) both ways each time it is made.** WirePlumber
  gave the "to network" sink the volume it remembered for it, 40 % (-23.88 dB) on one laptop,
  so everything sent was that much quieter (a -20 dBFS tone arrived at -43.88). Both nodes,
  and the capture side of the speakers' loopback, now carry `state.restore-props = false`:
  WirePlumber 0.5 neither applies a remembered or default volume to them nor remembers a new
  one. A person can still turn them down; they are at 100 % again when the card is made again.
  Nothing to do after upgrading. The speakers' playing side keeps its volume as any program's
  sound does. See docs/virtual-card.md.

### Added: PTP can be left out (for the iPhone app's core)

- **`PtpPolicy::Never`**, a runner option (`Runner::set_ptp_policy`): no PTP clock is ever
  started, so no PTP socket is opened and nothing is sent to UDP 319 or 320. Every join starts
  at once on the stream's own packets, with no wait for a lock and no line about PTP, for a
  stream that names a PTP clock or traceable time as for any other. A send timed by PTP cannot
  open; give the engine `SendClock::Own`. `PtpPolicy::Auto`, the default, is the engine as
  before. `PtpPolicy` is `#[non_exhaustive]`: its variants depend on the feature `ptp`
  below.
- **`anyway-route run --ptp never`** runs the engine so (and its sends on its own clock, as
  `--send-own-clock`); `--ptp auto` is the default. See docs/running.md.
- **The feature `ptp`** of the anyway-route crate, on by default. Off (`default-features =
  false`, as the phone's build has it), the code that starts a PTP clock is not compiled in and
  `PtpPolicy::Never` is the only policy.
- The engine builds for `aarch64-apple-ios` and `aarch64-apple-ios-sim` (on
  Anyway Stream 0.1.0-beta.6, the first Stream release that builds for iOS).

### Fixed (NMOS, from a test against a real registry)

- **Changed: an IS-05 Receiver enabled with transport parameters and no transport file looks
  for the file** instead of refusing with 400. With a `sender_id`, while registered, the
  Sender's `manifest_href` is read through the registry's Query API (at most 2 s, used only if
  the stream is at the group and port given); else the stream discovery holds at the group,
  port and source given. If neither has one, the answer is 500 (IS-05's code for a failure not
  caused by the request), saying where it looked; no format is assumed. Parking with
  parameters only is allowed as before. See docs/nmos.md.

- **An IS-05 activation of a Sender answers once its send has reopened**, so the transport file
  read right after it is the new one. It answered at once, and the transport file was 404 for
  the tens of milliseconds the send took to open again (AMWA nmos-testing IS-05-01 test_25 and
  test_27). The answer now waits for the send to leave "opening", at most 0.5 s; a send that
  cannot open (disabled, no network, no clock) is not waited for. A scheduled activation waits
  the same way, off the program's main thread.

### Changed (AES70 conformance: anyway-control 0.1.0-beta.3)

- **Breaking: the class IDs of AnywayDevice and AnywayEngine change once on the wire.** The
  organisation ID in them is now `00 00 00`, the value AES70-1-2024 6.2.2.5.4 defines as
  undefined authority, in place of the placeholder `FF FF FF`: AnywayDevice is
  `1.2.65535.0.0.2`, AnywayEngine `1.2.65535.0.0.3`. The routing page finds the objects by role
  and is not affected; a controller keyed on the old class ID must take the new one.
  `page/numbers.json` is the new register.
- **SetLabel works on the transport object (Streams), AnywayDevice and AnywayEngine**
  (AES70-1-2024 8.3.2), where it answered NotImplemented. It needs Administer, raises the Label
  property, and is kept in `labels.toml` beside the patch file, so a label survives a restart
  (the patch file is not changed). See `docs/aes70.md`, "Labels".
- **The page's listener (8080) is private** (anyway-control-net's `WebOptions::private`): the
  engine's own page's channel, not an AES70 transport, so it keeps port 8080 outside AES70-3's
  WebSocket port range and is never announced. Third-party controllers use 65001 (WebSocket) or
  65000 (TCP), as before. Nothing changes for the page.
- From anyway-control 0.1.0-beta.3 also: the transport object answers GetAdaptationIdentifier
  (`Anyway1`); an undecodable parameter answers BadFormat (was ParameterError); the AES70
  listeners must use ports 49152 to 65535 (`--port` and `--ws-port` below 49152 now stop the
  engine at start, saying why); and the rest of that release's fixes (its CHANGELOG).

### Fixed (the page's icon)

- **The routing page's icon loads.** It was a `data:` image, which the page's own
  Content-Security-Policy (`default-src 'self'`) blocks; it is now a file the engine serves,
  `favicon.svg`, built into the program with the page.

### Added (PTP security alarms, from the SMPTE ER 1009 review)

Detection only: the best clock still leads. Sections are SMPTE ER 1009:2023's.

- **Unknown leader and leader by priority** (5.2, 5.14, 6.4), fails the routing page raises
  under Clocks and in Alerts: a leader that is not an engine, a Dante device found or a clock
  you trust, saying whether it won by priority or by quality; and a known leader that wins by
  priority1 under 128 without being a pin. **Trust leaders** adds the leaders seen now to the
  clocks this browser trusts (the Anyway Clock appliance, say).
- **Engine alerts 15 to 19:** leader thrashing (3 or more changes in 10 min, fail; 5.11),
  master contested (another host sends as the master followed, fail; 5.4, 5.5), the leader's
  time stepped and the path delay jumped (warn; 5.12, 5.13), and the clock role set from another
  host, naming the session and its address (warn, 1 h; 5.14 over AES70, until secure control).
  The event log is version 3: kinds 8 to 10 for the PTP events.
- **PTP counters in /metrics:** `anyway_route_ptp_received_total`,
  `anyway_route_ptp_messages_total{type}` and `anyway_route_ptp_refused_total{why}`.

## 0.1.0-alpha.5 (2026-12-20)

### Added (the sound card through dnf and apt)

- **`anyway-route-desktop`, a package with the Anyway Route sound card,** as `.rpm` (Fedora,
  RHEL 9 and its rebuilds; also in the COPR `anyway-audio/anyway-route`) and `.deb` (Debian,
  Ubuntu, Raspberry Pi OS; also in the apt repository). It is the program built with PipeWire,
  as the `-pipewire` archives, and needs libpipewire. Installed with sudo it chooses the card for
  you as the install line does (`--card virtual` where PipeWire is your sound server, else
  `--card null`; a `--card` you chose is kept) and starts the service. The plain package
  `anyway-route` stays as it was, for servers and Raspberry Pi OS Lite; installing one replaces
  the other. Both warn when an install of the install line is still in a home folder, so there
  are not two engines. See `docs/packaging/rpm.md` and `docs/packaging/apt.md`.

## 0.1.0-alpha.4 (2026-12-20)

### Fixed (firewalld lines)

- **The `firewall-cmd` lines that open the ports work.** firewall-cmd refuses `--add-port`,
  `--add-service` and `--add-protocol` in one call ("argument --add-port: not allowed with
  argument --add-protocol"), and the start-up `firewall:` line, the installer, the RPM and Debian
  notes gave exactly that. Each kind is a call of its own now; the installer says when firewalld
  was not opened and prints the lines to run by hand.

### Changed (truthful clock leader)

- **An engine that cannot hear the network's PTP no longer serves as a second master.** On a
  machine whose firewall does not let UDP 319 and 320 in, the engine's clock heard no master,
  served beside the network's grandmaster, and never gave way to it. Now, after 5 s of serving,
  a clock that has received nothing on its ports (Linux: not even its own messages back), or
  that hears no other clock while a stream on the network names another grandmaster, is started
  again to follow only, with a history line that says why and how to open the firewall; its
  sends wait for a clock. It may lead again once it hears another clock. See `docs/aes70.md`.
- **The routing page's Clocks say Leader only for the grandmaster the engines follow.** A clock
  that serves beside it is a **Rival** (a second master), with a warning; a clock no engine is
  (a Dante unit) that the engines follow is shown as the Leader, and its rank is "n/total" as
  the others' are. An engine's clock view says "leading: it serves as a PTP master" (it said
  "the grandmaster" of any clock that served).

### Changed (the routing page's cells)

- **Every cell of the matrix is a 24 px square, the same in every column.** A device's name
  wider than its columns widened them before. Device names over the columns now stand on end,
  as the channels' do (as in Dante Controller and Q-SYS), in full, with the fold under them; a
  name past 160 px is cut short with "…", and its header's tooltip says it whole. A folded
  device's row draws its cells square too.

### Fixed (a computer on one network twice)

- **An engine on a computer with two interfaces on one network (wired and Wi-Fi, say) is
  reached on the one it serves.** Its multicast DNS ran on every interface, and each answered
  for the engine's host name (anyway-dns's, the SRV target) with its own address:
  the other engines took whichever came last, often the address nothing listens on, and the
  engine dropped off their routing pages. Multicast DNS (the AES70 announcement, the browse
  for engines and Dante devices) now runs on the engine's interface only, as its NMOS node's
  and the page name's election did. Engines and Dante devices on another network, reachable only
  through another interface of this computer (the `--second-interface` network of ST 2022-7, a
  Dante secondary network), are no longer browsed or announced to (nothing of the engine
  listens there; a Dante device is found on its primary network). A loopback engine's multicast
  DNS is on loopback only; `--interface 0.0.0.0` keeps every interface. A start line names the other interface on the same network.
- **A firewall that drops IGMP or PTP is said at start** (Linux, firewalld): a line
  "firewall: firewalld's zone ... does not let in IGMP, PTP 319/udp, ..." with the
  `firewall-cmd` lines that open them, for the engine's ports too. Dropped IGMP queries make a
  switch with IGMP snooping stop each multicast group about 70 s after it is joined: a stream
  stops ("stopped receiving after 72 s ... 0 lost"), and comes back only when the engine joins
  again 30 s later; and the SAP announcements stop, so a stream announced later (a send added
  on another engine, or one restarted) is not found until the engine restarts. Dropped PTP
  keeps the other clocks from being heard, so the engine may lead the clock itself. The
  troubleshooting section says the same.

### Added (more Linux packages)

- **An RPM package for Fedora, RHEL 9, AlmaLinux 9 and Rocky Linux 9**, x86-64 and arm64:
  `anyway-route-<version>-<target>.rpm` in each release, and its source package. The plain
  program, as the Debian package: no virtual sound card (on a desktop, the card comes from the
  install line). Installed with sudo, it starts the engine as that user's service, as
  `install.sh` does. A Fedora COPR repository for `dnf copr enable` is described, not set up
  yet. See docs/packaging/rpm.md.
- **The AUR package `anyway-route-bin`** for Arch Linux (packaging/aur/), from the release's
  archives; not published yet.
- **A static musl program for Alpine, containers and small boards**, x86-64 and arm64:
  `anyway-route-<version>-<arch>-unknown-linux-musl.tar.gz`, with no library to install and no
  virtual sound card (9.8 MB on x86-64, 8.7 MB on arm64). **Changed:** `scripts/install.sh` installs it on a musl system,
  where it stopped before. See docs/packaging/musl.md.

### Fixed (no pop on the Linux card when the network changes)

- **The virtual card no longer pops when a stream breaks off or jumps.** A cable pulled or
  plugged in stopped a stream dead mid-block (its received audio ran out, or its interface went
  away), and a resync (the clock stepped: a new PTP leader, or the timing moving between PTP and
  the stream's packets) or a moved link offset spliced it: each a step in what the card played.
  The card now holds its output back 5 ms and fades a feed's outputs out over that when it
  breaks, keeps them silent while it lasts, and fades them in over 5 ms once it plays whole
  again. **Changed:** the card's own delay is 5 ms more, so a link offset chosen automatically
  is 5 ms longer; the outputs stay in time with the network. In steady state nothing is
  scaled. A sound device the engine opens itself is not changed.

### Changed (the virtual card follow-ups)

- **The Linux card is never made the default output or input by itself** (while there is
  another one). WirePlumber could
  pick the card's output as the computer's default (between outputs with no priority it took
  the older, which could be the card), so everything the computer played went into the card,
  and the speakers stream fed it back. Its nodes now have a priority below every ordinary
  device's; a person can still choose the card in the sound settings. A card chosen by hand
  before stays in WirePlumber's memory of chosen outputs: choose your speakers once to put
  them first again.
- **The Linux card's names say which way the sound goes**, for an engine named "studio":
  the output programs play into is "Anyway Route (studio): to network", the input programs
  record from "Anyway Route (studio): from network", and the stream to the speakers
  "Anyway Route (studio): network to speakers" (it was "Anyway Route (studio)" for both and
  "Anyway Route (studio) to speakers"). The PipeWire node names (`anyway_route.inputs`,
  `anyway_route.outputs`, `anyway_route.speakers`) are unchanged.
- **The Linux card is also heard on the speakers.** With `--card virtual` on PipeWire, the
  card's outputs are also played to the default sound output, as the engine played before the
  card (its first two outputs, left and right): a stream "Anyway Route (*engine name*): network
  to speakers", which can be moved to another output in the sound settings.
  `anyway-route run --no-speakers` turns it off (for the service, in `service.env`). The
  `pw-loopback` step the docs gave before is no longer needed (with it, the sound is doubled:
  remove it or use `--no-speakers`).
- **The start-up lines no longer say "device: not available (a virtual card); trying again"**
  with `--card virtual` or `--card null`: they name the card, and nothing of a device.
- **The routing page's Clocks have no "+":** a clock's name opens its view, which has every
  detail (as it did before); the row keeps role, state, offset and rank.

## 0.1.0-alpha.3 (2026-12-20)

### Changed (on crates.io again)

- **`cargo install anyway-route-cli --version 0.1.0-alpha.3 --locked` builds the program
  from crates.io.** Every Anyway Control crate now comes from crates.io at `=0.1.0-beta.2`
  (`anyway-control-nmos` included): no git dependency is left, and deny.toml allows no git
  source. The crates are published through `publish.yml` (trusted publishing) for the first
  time. The guide's new section "From crates.io (developers)" says what a build needs.

### Added (a virtual sound card, its channel counts set by a person)

- **`anyway-route run --card virtual`**: the engine's outputs and inputs are a virtual sound
  card's, not a device's. Programs on the machine play into its inputs (what the engine sends)
  and record from its outputs (what it plays); a person sets how many of each, 0 to 64 (2 and 2
  to start), in the device view of the routing page or over AES70. On Linux it is PipeWire's
  (the build with the `pipewire` feature); `--card null` is a card in the engine only, heard by
  nothing, for a machine with no sound at all (a headless Pi). `--card device` (the default)
  goes back to the sound device. The choice is kept in the patch.
- **The Linux card in PipeWire** (`--features pipewire`): two nodes named "Anyway Route
  (*engine name*)", an `Audio/Source` with the card's outputs and an `Audio/Sink` with its
  inputs, 32-bit float at 48 kHz, following the graph's driver; a direction with no channels has
  no node; a count changed makes that node again; PipeWire restarting is followed. The release
  has a second Linux archive per processor, `...-pipewire.tar.gz`, with it (linked to
  libpipewire 0.3.49 or later; the plain one is unchanged). See docs/virtual-card.md.
- **Changed: `scripts/install.sh` chooses the sound card on Linux.** Where PipeWire is the
  user's sound server it installs the `-pipewire` program and writes `--card virtual` to
  `~/.config/anyway-route/service.env`; where it is not, `--card null` (a new install only).
  `--card device|virtual|null` (or `ANYWAY_ROUTE_CARD`) chooses. An update of an install
  whose `service.env` names no card moves a PipeWire desktop to `--card virtual` (said; the old
  file kept as `service.env.bak`); `--card device` keeps the sound device. The patch is kept.
- **Patch file version 4,** written only by a patch with a card: one table, `[card]`, with the
  kind and the two counts. A patch without one is still written as version 3, byte for byte as
  before. A version 3 Anyway Route refuses a version 4 file; the first version 4 save keeps the
  version 3 bytes as `patch.toml.v3`, and `--card device` writes version 3 again (see
  docs/patch-file.md).
- **AES70: AddPort and DeletePort** on the transport object, with capability bit 17 (the
  register's new `SETTABLE_PORTS`) while the engine runs a virtual card; Administer. On the
  hardware the outputs and inputs are fixed: InvalidRequest. A channel taken away keeps its name
  in the patch, and a route on it is kept, missing (said in the history and on the page), until
  the channel is back.
- **The device view** of the routing page: an engine with a virtual card has a count for its
  Inputs and its Outputs; one on its hardware says the count, "(hardware)". A send's pick of
  inputs is made there, one select a channel, and a new send is made there (its name, how many
  channels, the first input).

### Changed (the routing page's matrix)

- **The matrix's columns are outputs only.** A send's channels are no longer Receive columns,
  an engine's inputs are no longer Send rows, and there is no "+" column: a send appears once,
  as its stream's Send rows, and its channels are picked in the device view. An engine that
  sends nothing says "no sends".

### Added (installers)

- **A Windows installer**, `anyway-route-<version>-x86_64-pc-windows-msvc.msi`, in each
  release: per machine into `C:\Program Files\Anyway Route`, a Start-menu link that opens the
  routing page, a scheduled task that runs the program hidden at each user's sign-in and starts
  it again when it ends, the firewall rules, and a clean removal from Settings, Apps (each
  user's patch is kept). Not signed, so SmartScreen warns. winget manifests are made from a
  release (`docs/packaging/winget/`). See `docs/packaging/windows.md`. Windows is still not
  supported.
- **macOS: the program carries an Info.plist** (embedded in the executable): its identity
  `audio.anyway.route` and the reason macOS shows when it asks for Local Network access, which
  a launchd agent needs on macOS 15 (Apple TN3179). See `docs/packaging/macos.md`.
- **A macOS installer package**, `anyway-route-<version>-aarch64-apple-darwin.pkg`, signed
  with a Developer ID, notarized and stapled, in a release made once the signing secrets are
  on the repository (`docs/packaging/macos-signing.md`); the Mac program in the archive is then
  signed and notarized too. It installs `/usr/local/bin/anyway-route` and starts the launchd
  agent; `/usr/local/share/anyway-route/uninstall.sh` removes it.
- **Debian packages** for amd64 and arm64, `anyway-route-<version>-<target>.deb`, in each
  release (Debian 12 and later, Ubuntu 22.04 and later, Raspberry Pi OS 64-bit):
  `/usr/bin/anyway-route` with its capabilities set, the user service enabled and started for
  the person who installed it (lingering, as `install.sh` does), and a system service for a box
  with no sound server. A signed apt repository, Anyway-Audio/apt on GitHub Pages, serves them
  once its signing key is made (`docs/packaging/apt.md`).
- **Homebrew**: `brew install anyway-audio/tap/anyway-route` (macOS on Apple silicon, Linux),
  from the tap Anyway-Audio/homebrew-tap, which follows each release by itself.

### Added (every Dante device on the page)

- **Every Dante device on the network is listed, by its name,** not only those sending an
  AES67 stream. The engine browses Dante's own DNS-SD (`_netaudio-arc._udp`,
  `_netaudio-cmc._udp`) with its own multicast DNS, browse and resolve only (nothing of
  Dante's own protocols is sent), and lists each device in AnywayEngine's DevicesFound with
  capability bit 16 (the register's new `DANTE_FOUND`), no WebSocket URL, its bare address, and
  its cmc `id=` as its device ID. Additive: a controller that does not know the bit sees a
  device it cannot open. The engine's history says each one found with its maker, model and
  version.
- On the page, a Dante device with no AES67 stream says "Dante only" (a link to its view; the
  whole hint, "turn on AES67 and add a multicast flow in Dante Controller", is its tooltip and is
  in the view); a stream from a Dante device is under the device's name
  (not its address); its view (read only) gives its address, name, the streams seen from it,
  and its clock when an engine follows it; in Clocks a Dante leader is named by its device.

## 0.1.0-alpha.2 (2026-12-19)

The first release with programs: `anyway-route` for Linux x86-64 and arm64 (a
Raspberry Pi with the 64-bit Raspberry Pi OS), macOS on Apple silicon and Windows
x86-64 (not supported, try only), each installed with one command
(`docs/getting-started`). It serves the routing page. Not published to crates.io:
`anyway-route-core` takes `anyway-control-nmos` from Anyway Control's git, which
crates.io refuses (`docs/RELEASING.md`); the crates there stay at 0.1.0-alpha.1.

### Changed (the routing page: a mono crosspoint matrix, Swiss style)

- **Every channel is routed on its own, as on a matrix mixer.** The routing page is one
  crosspoint matrix: rows are **Send** (each stream's channels, by the device that sends it,
  and each engine's inputs), columns are **Receive** (each engine's outputs, and each of its
  sends' channels, with a "+" column to add one). One click turns a crosspoint on or off. No
  stereo pairs and no refusals: an engine with one output has one column. A route is one
  entry of a subscription's channel map (one subscription per engine and stream); a click
  that empties a subscription removes it. An input picked for a send's channel is its
  channel map. Nothing changed in the engine, the patch file (still version 3) or AES70: the
  maps were already per channel. Design: docs/design/routing-page-v2.md.
- **"Send" and "Receive"** replace "Source" and "Player" on the page.
- **Less on the page:** values, not sentences; "—" where a value is not known; clocks one row
  each (role, state, offset, rank) with their details on demand; alerts one quiet line when
  there are none; events folded. Below 700 px wide, each engine's receive channels are a list
  with a picker each, in place of the matrix.
- **A device opens.** An engine's name (in the matrix's headers, or in Clocks) opens it in
  place of the page (`#device=...`; back with the crumb, Escape or the browser): its name,
  each send's name, channel count, address (a new one, picked by the engine) and on/off, each
  subscription's label and on/off, and the clock role, each changed over AES70 and said done
  or not done; its facts (version, device ID, address, page, uptime, device-wide faults, your
  access), its inputs and outputs, the clock in full with its last five minutes, and its
  history. Turning a send or a subscription off, renaming a send, changing its channel count
  and a new address ask first: what receives them goes silent, at least briefly. A viewer, a pinned engine or one being read shows
  the controls disabled, saying why. An address streams come from (an AVIO, any AES67
  sender) and a clock that is no engine's open read-only. What the engine cannot change yet
  (channel labels, a chosen address or port, latency, the PTP domain) is not on the page.
- **Every device found is on the page, on the desktop and on a phone.** An engine with no
  outputs, inputs or sends (no sound device) is a Receive column that routes nothing and a
  Send device saying "no inputs"; each AES70 device found by DNS-SD and each address streams
  come from is a Send device, saying "no streams" when it sends none. On a phone the Send
  side is listed under the receive pickers, and every device's name is a link (44 px tall)
  that opens it. A Dante device with no AES67 flow announces nothing and is not listed.
- **A clock that runs no PTP says "Idle"** (GetClock's role 0: the engine starts its PTP clock
  for its first stream received or sent, or when pinned), not a dash.
- **Clear, for alerts and events.** Alerts: Clear acknowledges those standing, which then sit
  under "n acknowledged" (never hidden without a trace) until their text changes or they are
  raised again; an alert that ended stays listed, greyed, until cleared. Events: Clear hides
  those shown; newer ones come as before, and the engine's log is untouched. Both are kept by
  this browser (AES70 has no place for them yet; see the design).

### Added (the device view's gaps closed)

- **Channel names.** An engine's inputs and outputs are named in its device view (Administer),
  over AES70 with the transport object's SetPortName: kept in the patch file (`inputs`,
  `outputs`; no version change), said in the history, and raised (Ports) so every page's
  matrix headers follow.
- **Alerts and events cleared on the engine.** AnywayEngine is class version 2:
  AcknowledgeAlert and ClearEvents (Operate) keep what was acknowledged and the events'
  cutoff on the engine, so every browser agrees; the log is never cut. The page uses them,
  and keeps its own (localStorage) only for an engine without them.
- **A second path (SMPTE ST 2022-7)** for a receive: the device view's "Path 2" gives one
  (`a.b.c.d:port`, AddEndpoint in the subscription's redundant set) or removes it
  (DeleteEndpoint), and its state says which path is down. Subscriptions the page makes now
  have a redundant set of their own; an older one is made again in one to take a second path.
- **A metrics link.** AnywayEngine's MetricsURL (read-only) says where `--metrics` serves;
  the device view links it.

### Added (installing it as a user)

- **Prebuilt programs and install scripts.** `.github/workflows/release.yml` builds
  `anyway-route` for Linux x86-64 and arm64 (glibc 2.35 or later, Raspberry Pi OS 64-bit
  included), macOS on Apple silicon and Windows x86-64 on each tag, with `SHA256SUMS`, and makes
  the GitHub release (docs/RELEASING.md, "Programs"). `scripts/install.sh` (Linux, macOS)
  downloads and checks the program, installs it in `~/.local/bin`, gives it its two rights with
  one `sudo setcap` (Linux; it says why first; `--no-sudo` prints the line instead), opens the
  firewall where firewalld runs, starts it as a systemd user service with lingering or a launchd
  agent, and prints the page's address; `--uninstall` removes it and keeps the patch.
  `scripts/install.ps1` does the same on Windows with a scheduled task at logon (Windows is not
  supported yet).
- **Guides for users**, one per computer: [docs/getting-started](docs/getting-started/README.md).

### Changed (first-run defaults)

- **`anyway-route` with no command runs the engine** (`run` with every option at its default).
- **`--interface` may be left out** (`auto`): the program chooses one at start, a wired one
  first, then the one the default route leaves by, never loopback, a container's, a VM's, a
  VPN's or a bridge's, says which, and follows it by its name. The user unit
  (`dist/systemd/user`) and the launchd plist no longer name an interface.
- **A new patch is named after the computer** (its host name; on a Mac its computer name), not
  "Anyway Route engine", so that two engines installed with no options are told apart.
  `--name` still names it; a patch that exists keeps its name.

### Fixed

- **The history log on a first run.** The log beside a new patch file could not be opened
  because its folder did not exist yet ("logging is off" until the next start); the folder is
  now made first.
- **Windows**: `anyway-route-core` builds on Windows (`libc` is now a
  Unix-only dependency).
- **Windows**: the patch file saved under the old name and place
  (`%APPDATA%\Cielo\patch.toml`) is brought forward to
  `%APPDATA%\Anyway Route\patch.toml` on first run. It failed with "Access
  is denied" (os error 5): the copy was synced to disk through a handle
  opened for reading only, which Windows refuses. Linux and macOS are
  unchanged.
- **Windows**: a second engine on one patch file is refused, as on Linux
  and macOS; on Windows there was no lock and both ran. The lock is the
  `.lock` file beside the patch file, held open with no sharing.
- A new CI job, "Windows (not required)", runs the workspace's tests on
  Windows.
- A stream whose sender falls silent for more than 2 s while another
  announcement carries its name (a spare that does not send, say) is played
  again about 2 s after the other is found silent, once the sender is back.
  The engine tries the other address, and now goes back to the first at
  once; it waited 30 s before. After that first return, two silent
  addresses are still tried in turn at most every 30 s. The history says
  "back to" and the address for the return.
- A newer session from the same announcer and name that goes away gives
  back the session it replaced, when that one is still announced. Before,
  the replaced session was forgotten until its sender changed its
  description, so one announcement with a forged origin could hide a real
  stream from the engine for good; now only while the forged one lasts
  (300 s after its last packet). A new version of a replaced session no
  longer replaces the newer one.

### Changed (dependencies)

- Anyway Stream `=0.1.0-beta.5` (from beta.4) and Anyway Control `=0.1.0-beta.1` (from
  alpha.10), all from crates.io; `anyway-control-nmos` stays pinned to Anyway Control's git
  (commit 56b8439) until it is published. `anyway-control-model`, `-ocp1`, `-device` and `-face` are
  taken from Anyway Control's git (commit ae5e215) for SetPortName and AnywayEngine version 2,
  until Anyway Control's next release. With Stream beta.5 every PTP message is sent at
  version 2.1 (controlField 0), and a clock that serves by quality keeps the network card's
  identity across restarts, as one serving by preference did.

- `anyway-control-device`, `anyway-control-net` and
  `anyway-control-client` move to `=0.1.0-alpha.8` (no change to their API),
  the release that publishes `anyway-control-discovery`;
  `anyway-control-net` now with its feature `web`, which brings
  `tokio-tungstenite` 0.30.0 and `httparse`. `anyway-route-cli` depends on
  `anyway-control-net` itself, for the web listener's options.

### Added (NMOS: IS-05 connection management)

- **The IS-05 Connection API** (v1.1 and v1.2) on the `--nmos` port: a controller routes a
  stream to an output pair by giving its Receiver the stream's SDP (a subscription is made or
  re-pointed, saved and in the history as made over NMOS), parks it, or enables and disables a
  send and sends it to another multicast group and port. Immediate and scheduled activations.
  A Receiver with nothing to receive can be parked but not enabled without an SDP. A Sender's
  `source_port` is shown as its destination port (the engine does not read the port it sends
  from yet). See docs/nmos.md, "Connection management".

### Added (NMOS: the engine as an IS-04 node)

- **`--nmos [PORT]`** (off by default; port 3212): the engine serves the AMWA NMOS IS-04 v1.3
  Node API on its own port of the `--interface` address: one Node and Device, a Source, Flow
  and Sender per send, a Receiver per output pair ("Out 1-2", ...), with BCP-002-01 group hints
  and BCP-002-02 asset tags. The resources are computed from the patch; a change made from the
  page or over AES70 shows, with a new version, within 250 ms. IDs are kept across restarts,
  renames and format changes.
- **Registration** with an NMOS registry given with `--nmos-registry` or found by multicast DNS
  on the `--interface` (IS-04 "Behaviour: Registration": order, heartbeats, failover, backoff,
  unregistration on stop), and **peer-to-peer** advertisement (`_nmos-node._tcp`) while none
  holds the node. `--nmos-allow`, `--nmos-allow-origin` and `--nmos-dev` widen what is let in.
- No TLS and no authorization (said in the README's trust line). IS-05 connection management
  comes next. See docs/nmos.md.
- Built on Anyway Control's `anyway-control-nmos`, pinned to a commit of its main until its
  first release on crates.io (deny.toml lets in that one git source).

### Added (clock roles: pinned primary and backup, by quality otherwise)

- **Clock roles.** An engine's clock is automatic (by its true quality), pinned primary or
  pinned backup. A pinned primary announces priority1 1 and a pinned backup 2, so they lead
  ahead of every clock left at a default, whatever its quality: Dante units at 249, computers
  at 250, the IEEE 1588 default of 128. The role is set from the routing page or over AES70
  (AnywayDevice SetClockSettings, priority1 1, 2 or 250; anything else is ParameterOutOfRange)
  and kept in the patch file. Setting it writes a history line and an event of the new kind 7,
  "clock role set", which takes the event log to version 2. A pinned engine runs its clock
  even with no send enabled. A pinned clock takes the lead only once locked (the owner's
  ruling): it starts automatic, follows the clock serving until locked (or serves, alone), then
  takes its role carrying the time on, so nothing steps; a role that lowers it is taken at once.
  This uses Anyway Stream 0.1.0-beta.5's run-time priority1 (anyway-stream#110): a role
  changed while the clock runs is taken while it runs, and the clock is never restarted for a
  role. Tested against two clocks on the loopback with Stream's own setter. An engine started with `--no-serve`
  or `--send-own-clock` refuses a pinned role (NotImplemented) and reports itself automatic.
- **The patch file is version 3** (**Breaking** for going back: docs/patch-file.md, Versions).
  Version 3 adds `clock_role`, written only when pinned (`primary` or `backup`); in a version 3
  file any other value refuses the file. It raised the version, by the owner's ruling, so that
  an Anyway Route that knows only version 2 refuses the file rather than drop a pin someone
  chose. A version 1 or 2 file is read as before, with the clock role automatic, and the first
  save writes version 3 and keeps the old bytes, once, as `patch.toml.v2` (or `.v1`, as
  before); copying that back is the way to an older Anyway Route. The goldens moved to
  `tests/golden/v3/` (adding a pinned role and a migrated version 2 file), version 3 fixtures
  are in `tests/fixtures/v3/` and seed the fuzzer, and `store.rs` tests the migration from
  version 2 as thoroughly as the one from version 1.
- **Serving by quality (F19).** With a send enabled, the send domain's clock now serves by its
  true quality (Anyway Stream's `serve_by_quality`: priority1 250, clockClass 248). Before, it
  served as a clock of last resort at priority1 255. A Dante unit (249) or a clock at the
  default 128 still leads it, and a clock of last resort now follows it.
- **The clock property carries the engine's own dataset**: the priorities and true quality its
  clock announces, from Anyway Stream's `PtpService::advertised`.
- **The routing page ranks the clocks.** Each engine's clock shows its role, its rank among the
  clocks the page sees (in best master clock order) and its true quality, with a role
  selector. There is one primary and one backup: pinning a role the page sees another engine
  holding sets that engine to automatic first. A clock an engine follows that is not an engine
  (a Dante unit, the Anyway grandmaster appliance) is listed with its rank and how to set it by
  hand. The page warns when two engines are pinned to one role, and when another clock
  announces a pin's priority1.

### Changed (self-healing)

- **A patch file and its previous copy that are both unreadable no longer leave the engine
  refusing every change.** The bad files are renamed aside (`patch.toml.damaged`, never
  deleted), the engine starts empty and takes changes. The folder is synced after each such
  rename and after bringing a legacy file forward, and `patch.toml.previous` is synced after a
  save. **Changed:** `--wait-interface` is not bounded by default (it was 60 s): the engine waits
  for its address until it comes. The unit files' `TimeoutStartSec` is `infinity` for that.

### Changed (the device core's face)

- **Breaking: the AES70 face is the device core's.** The transport object, the classes beside
  it, the adaptation data and the send rules move out of `anyway-route-core` into
  anyway-control's `anyway-control-face`, which every Anyway device serves; the engine is its
  host. Every edit is one change the face checks (its input, then the session's role, then the
  host's hook) and the engine applies and saves before it answers.
- **Breaking: new objects, roles and numbers**, those of the device core's register
  (anyway-control-face's `NUMBERS.md`): `Streams` (4096) as before, **AnywayDevice** (role
  `Anyway Device`, 4097, class index 2) and **AnywayEngine** (role `Anyway Engine`, 4098, class
  index 3), both class version 1. The extension class AnywayRouteSubscriptions (role `Anyway
  Route`, class index 1) is withdrawn and its numbers are never reused; where each member went
  is in `docs/aes70-numbers.md`. Controllers find the objects by role.
- **Breaking: GetCounters and Counters are withdrawn.** A subscription's lost, late, gaps played
  and resyncs are read from the transport object's standard counter sets
  (GetEndpointCounterSet). The engine's own counts across sessions stay in its history lines
  and its metrics.
- **Breaking: paged lists.** GetStreamsSeen, GetDevicesFound (was GetEngines) and GetEvents take
  `(start, count)` and answer `(total, generation, items)`, at most 64 items a page; their
  properties are raised with the new generation only. A device found carries its device ID and
  capability bits from its TXT record.
- **Breaking: history lines and events say who made them**, as a structured Source (kind,
  principal, name, way in, peer) in place of the event's `aes70`, `patch-file` or `engine`, and
  their times are an OcaTime with its source (the system clock's, UTC). GetHistory answers at
  most 16 KiB a call.
- **AnywayDevice's new members**: GetDeviceInfo and DeviceInfo (the device ID, capability bits,
  limits, uptime), GetMyAccess, GetLatencies and the device core's settings (clock settings,
  link offset, power-loss restore, restart, factory reset), which the engine does not do.
  GetClock adds the clock's settings.
- **A device ID**, 16 random bytes made once and kept in the file `device-id` beside the patch
  file, said at start when it is made. The capability bits are 0, 1, 2, 4 and 14, and 3 while
  the engine serves the page.
- **The device core's WebSocket listener**, on port 65001 (`--ws-port <port>`): AES70 over
  WebSocket for every controller, letting in any page of the local network, and each send's
  description at `GET /sdp/<endpoint>`. **Changed:** it is what `_ocaws._tcp` now announces;
  the page's listener on 8080 keeps its WebSocket for the engine's own page and is no longer
  announced.
- **The device core's TXT keys are announced** on `_oca._tcp` and `_ocaws._tcp`: `anyway=1`,
  the device ID, the capability bits, the state bits (locked while pinned) and `fw=` as
  `major.minor.build` (the build from `ANYWAY_BUILD` at build time, which the CI and publish
  workflows set to `GITHUB_RUN_NUMBER`; 0 for a local build), updated in place
  when the bits change. `st=` and GetDeviceInfo set bit 3 (the store fell back) while the patch
  file was read from its previous copy or could not be read. Keys that cannot be announced
  raise alert 14 (keys not announced) until good keys go out. Devices found carry the device ID
  and capability bits they announce.
- **The routing page reads the new classes**: it finds the objects by role, reads each device's
  counter sets every 2 s with a new dropout rule (`DROPOUT_RULE` in `page/page.mjs`), reads the
  paged lists, opens every device at its core listener, once by device ID, and asks each for a
  10 s keep-alive. Any device with `Anyway Device` is a player; one without `Anyway Engine`
  shows no health rows. Its copy of the register, `page/numbers.json`, is checked against the
  face's by a test.
- **No list of the network stops at a cap unsaid.** The streams seen list every stream of the
  1024 announcements held (no longer cut at 256), and the devices found the first 1024 (was 256).
  Past either, a new alert stands and says the count: 12 (streams seen full) and 13 (devices
  found full). Announcements past the cap wait (up to 1024) and are listed as room comes.
  Alert 12 also stands while the SAP directory is full or has dropped a session in the last
  300 s, in place of the one history line said before.
- **A pinned engine reads as locked**: state bit 1 in GetDeviceInfo, and GetMyAccess says locked.
- **The history log says who made a line** a controller's change made; a line is left out as the
  same as the last only when the same source made it.
- **`--allow-page` applies to the device core's listener too**: the hosts of its origins are let
  in there beside the local network.
- **Built against anyway-control from git** (one commit of its main branch) until its next
  alpha publishes `anyway-control-face`.

### Added (self-healing: supervision, watchdog, address, storage)

- **Service units**, in `dist/`: a systemd system unit (restarted always, its own user, the
  capabilities for PTP's ports and real-time priority set in the unit in place of `setcap`, the
  state in `/var/lib/anyway-route`, the log in RAM in `/run/anyway-route`, kept across
  restarts), a systemd user unit, and a launchd plist.
  How to install each, and the interim way on Windows, in `docs/service.md`.
- **A watchdog**: the program ends with status 70 when the engine's pass has not been done, or
  the main loop has not gone round, for `--watchdog` seconds (30; 0 for none), when the engine
  thread has ended, or when no engine has run for that long between two (an address changed),
  so that its supervisor starts it again. Under systemd (`Type=notify`) it says `READY=1`,
  `STATUS=`, `STOPPING=1`, and `WATCHDOG=1` only while healthy by half systemd's period (with
  `--watchdog 0` too, so systemd ends a hung program within one `WatchdogSec`), with no new dependency.
- **`--interface` takes a name** (`--interface eth0`) as well as an address. **Changed:** at
  start the engine waits for the address (with no end by default, looking at longer and longer
  intervals; `--wait-interface SECONDS` bounds it, 0 not to wait), saying so once, where it used to fail at once. By name it follows the interface's address (a DHCP
  renewal, a link-local fallback) and starts the engine again on the new one.
- **`--state-dir`**, **`--log-dir`**, **`--read-only`** (changes kept in memory only, said as an
  alert) and **`--pinned`** (the patch file decides; changes answer Locked). See
  `docs/service.md`.
- **Five alerts about the patch file**, kinds 7 to 11: patch recovered, patch unreadable
  (fail), changes not kept, pinned (level 0, **info**, new: not a fault, and grades nothing),
  patch edited. They stand from the start; the routing page shows them as about the patch file.

### Changed (the patch file)

- **A damaged patch file is read from `patch.toml.previous`**, where it used to start empty and
  refuse every change: the damaged file is moved aside to `patch.toml.damaged` (never over an
  earlier one), the patch is saved again, and all of it is said on stderr, in the history and
  as an alert. **A missing `patch.toml`** beside a readable previous copy is read from it the
  same way (a recovery cut short, or a pinned image). An empty start never replaces a previous
  copy until a person changes the patch. A file from a newer Anyway Route is still never
  replaced. See `docs/patch-file.md`, "A damaged file" and "A missing file".
- **A checksum line** ends each saved file (`# crc32 ...`, a TOML comment that older versions
  read past). A file that does not match it but still reads whole is read as it is, with a
  warning (edited by hand with the line left in); one that does not read is damage, as before.
- **Each save** gives the old file the name `patch.toml.previous` by a hard link renamed into
  place (no bytes written; a synced copy where links cannot be made), so the previous copy is
  whole at every moment, and syncs the folder after the rename: two syncs a save. A temporary
  left by a failed save is removed.

### Added (network health, alerts, events and metrics)

- **Network health.** The engine keeps a short history, a point a second for the last 5
  minutes, of its PTP clock (role, lock, offset, path delay, jitter, the leader) and of each
  subscription (lost, late, resyncs, missing, its tightest headroom), in rings allocated once;
  nothing is kept per packet.
- **Alerts with hysteresis**: clock unlocked, leader changed, silence on a subscription, sync
  lost, resyncing, and margin low (headroom under 1 ms). Each is said in the history and raised
  over AES70 (the extension's new GetAlerts and Alerts). The times and thresholds are in
  `docs/aes70.md`, "Health and alerts", and are provisional.
- **An event log**: the newest 256 typed events (engine started and stopping, route changes
  with who made them, `aes70` or `patch-file`, leader changes, alerts raised and cleared), with
  a versioned numbering of kinds, read with GetEvents and raised as EventAdded. See
  `docs/aes70.md`, "The event log".
- The extension is **class version 4**: GetAlerts (3.11) and Alerts (3.9), GetHealth (3.12)
  and Health (3.10), GetClockHistory (3.13), GetEvents (3.14) and EventAdded (event 3.2), all
  provisional.
- **The routing page** shows, under each player, each link's health as OK, WARN or FAIL with
  its losses and headroom; under each clock, the path delay, the jitter's range and the
  leader's changes; and lists the alerts (fail first) and the newest events.
- **`--metrics <port>`** serves the engine's metrics in the Prometheus text format at
  `/metrics` on that port of the `--interface` address: read-only, to the local network only,
  with the web listener's Host rule, and refusing browser pages (an `Origin`). Off unless asked
  for. Labels carry endpoint numbers, not stream names or clock identities;
  `--metrics-names` adds those. The names are in `docs/aes70.md`, "Metrics".

### Changed (the routing page on by default, and who may open it)

- **A new port is open by default: TCP 8080, the routing page and its
  WebSocket.** `anyway-route run` now serves them on port 8080 of the
  `--interface` address unless `--no-web` is given (before, only with
  `--web <port>`). An existing install opens this port at upgrade: a
  firewall that allows the engine by port needs 8080 too, or `--no-web`.
  The page is answered only to peers of the interface's subnet and
  loopback, under the Host and origin rules below.

- **Control comes only from pages served by engines.** The web listener
  lets in its own page and the pages of the engines it finds by DNS-SD
  (anyway-control-net 0.1.0-alpha.9's `OriginPolicy::Listed` on an
  `OriginList` of at most 256, set again in one `set_lossy` at each change
  of the engines found: each engine's page by address, by its SRV host and
  by the computer's `.local` name; and `anyway.local:8080` while this
  engine holds that name or an engine found announces that it does), on
  the port the listener is bound to. Only hosts of the local network are
  listed, by the same rule as the Host check less loopback (private and
  link-local addresses, `.local` names): an engine announced with a
  public, loopback or `localhost` address or SRV host is left out and
  said once in the history. Before, any page of the local network could open it
  (`OriginPolicy::LocalNetwork`): a router's page now gets 403. Origins
  left out (the list full, a name that is not ASCII) are said in the
  history. DNS-SD is not authenticated:
  a host that announces itself as an engine is let in. Every
  anyway-control pin is now `=0.1.0-alpha.9`, and the page built in is
  rebuilt with it.

### Added (the routing page, DNS-SD, one name for every page, a second path)

- **`http://anyway.local:8080/` reaches some engine** (provisional;
  `docs/aes70.md`, "anyway.local"). Each engine serving its page on port
  8080 stands (an `_http._tcp` service with `anyway-route=1`); the one
  with the lowest name claims `anyway.local` after 3 s, while no other
  announces that it holds it, through a multicast DNS responder of its
  own on its interface (probing and conflicts as RFC 6762 §8 and §9). A
  holder keeps the name until it stops; then the next claims (5.6 s
  measured on two engines on one laptop). A claim lost to holders that
  were announced then or in the 5 s before is tried again as soon as they
  have all gone (two halves of a network rejoining), not after 5 minutes.
  An engine stands under its DNS-SD instance name (clipped to 63 bytes as
  `_oca._tcp`'s); a name the responder refuses is said once, and tried
  again every 60 s. Any host on the network can
  answer `anyway.local` or announce itself its holder, and so take or
  block the name (see `docs/aes70.md`). anyway-dns needed no change.

- **`--allow-page <origin>`** (`anyway-route run`, repeatable, for this
  run only) lets a page DNS-SD does not find open the engine's WebSocket:
  the origin (`http://host[:port]`, checked as well formed) is kept on the
  web listener's list whatever DNS-SD finds. For engines on loopback, with
  `--no-announce`, or on a network that drops multicast. Each one is said
  at start, in the history, with a warning when its host is not of the
  local network by the Host rule. `page/tests/e2e.mjs` passes the serving
  engine's origin to the others.

- **The routing page is built into the program, and on by default.**
  `anyway-route run` serves it on port 8080 of the `--interface` address
  (`--web <port>` for another, `--no-web` for none; `--page <dir>` still
  serves a folder in its place) and prints its link at start, by the
  computer's `.local` name and by address. Port 8080 taken, and not asked
  for, the engine says so and goes on without the page. The built page is
  checked in (`tools/anyway-route-cli/page`, included with
  `include_bytes!`), since `cargo install` cannot build WebAssembly with
  wasm-bindgen; `scripts/page.sh --embed` writes it and `--check`, a new CI
  job, builds it again from the source and fails when a byte differs. The
  build is reproducible (toolchain 1.88, the wasm-bindgen CLI of the
  version in Cargo.lock, source paths remapped, `gzip -n`). Before, the
  page needed `--web <port> --page <dir>` and a page built by hand.

- **The routing page** (`page/`, built by `scripts/page.sh` into
  `target/page`, served by `anyway-route run --web <port> --page <dir>`;
  README, "The routing page"). Sources (the streams the engines see
  announced and each engine's send of its inputs) on the left, players
  (Anyway Route engines, by their device manager's model) on the right, a
  line from each source to every player it feeds. Tap a source, then a
  player, to make that player play it on its outputs 1 and 2 in place of
  what it played there (its one subscription there is pointed at the new
  stream; with none, one is added); drag with a mouse; tap a line, or a
  player's Disconnect button, and confirm to remove it. Stereo pairs only.
  Each player says playing; playing with dropouts, with their count over
  the last minute and each counter in words (GetCounters, read every 2 s
  while a subscription receives: a resync, a dropout, or ten packets lost
  or late in the last 2 s, held while the minute had a resync or dropout); no sound arriving (with the engine's reason);
  silent; or state unknown (an engine the page cannot reach, its lines
  dotted: never shown as playing); each computer shows its PTP clock, each
  field it does not know as "unknown". One live AES70 connection per
  engine (anyway-control-web's `Engine`, over WebSocket), opened from the
  serving engine's GetEngines list, plus any named in the page's address
  (`?engine=ws://...`); only local hosts (loopback, private, link-local,
  `.local`) are opened, any other said and left. Changes run one at a time
  per player, each from endpoints that show what the last one did (none
  from stale ones; if the engine has not said within 1.5 s, a tap made
  meanwhile is not carried out); a subscription that plays on no output
  is left alone, whoever made it, and counted on its player, with a Remove
  button that asks first. Plain HTML, CSS and one module beside the
  WebAssembly module; nothing loaded from the internet; no secure-context
  feature. No level meter yet. New crate `anyway-route-page` (not
  published): the module, anyway-control-web `=0.1.0-alpha.8` with feature
  `wasm`, so that `Cargo.lock` fixes it and wasm-bindgen; new profile
  `wasm-release`. Tests: `node --test page/tests/*.test.mjs` (CI, Linux
  job) and `page/tests/e2e.mjs` (three engines on loopback and a headless
  Chrome or Firefox, checked by the engines' AES70 state; run by hand).

- **A subscription that resyncs says so** (Provisional; `docs/aes70.md`,
  "Resyncing"): flag 512 of a subscription's state, set while it is
  receiving when its playout jumped 3 times or more in the last 10 s (a
  window of 10 to 11 s, as sampled), with the history line `resyncing: N
  resyncs in the last 10 s`. It is held until no jump is left in the window
  (`no longer resyncing: no resyncs in the last 10 s`), so a playout that
  jumps every few seconds does not flap, and cleared when it stops
  receiving. A new session while receiving is counted on top of the old
  one's jumps still in the window. The endpoint state stays Running. States
  is raised both ways, so a controller sees a stream that is received but
  broken up without polling GetCounters. Found on ALSA's `null` device,
  which has no clock: thousands of resyncs a minute with every packet
  received, while the state said only receiving. In the core, resolver
  rule 18 and `Flags::resyncing`.

- **The engine announces itself by DNS-SD** (gate C-B-05), with
  `anyway-control-discovery` `=0.1.0-alpha.8` (feature `server-web`, over
  `anyway-dns`'s own responder beside the system's): OCP.1 over TCP as
  `_oca._tcp` and, with `--web`, the WebSocket as `_ocaws._tcp`, on the
  `--interface` address, under the device name, followed when it is
  renamed, withdrawn when the program stops (multicast DNS is stopped on
  every way out once started, an error included, so the goodbyes go out
  before it ends). It browses for the other AES70
  devices on the network and says in the history who is found (with the
  WebSocket URL and TCP address) and who goes; it lists nothing until its
  own announced name is known (so it never lists itself), and empties the
  list when the browse ends. `--no-announce` turns both off; when
  multicast DNS cannot start, a start line says why and the engine runs
  on. Tested by unit tests of the list, its lines, and the announcement's
  and the browse's tasks over a fake browse.

- **`anyway-route run --web <port>`** serves a web listener on that port
  of the `--interface` address (anyway-control-net's, feature `web`): the
  routing page's files from `--page <dir>` (read once at start, from
  memory after; `.gz` files served gzipped; symbolic links left out, not
  followed; without `--page`, a page that says how to get the real one) and AES70 over WebSocket at `/`, one more
  session of the same device. Peers: loopback and the local subnet
  (anyway-control-net's default). The WebSocket opens for any `http://`
  page of the local network (`OriginPolicy::LocalNetwork`), so that a page
  served by one engine reaches the others: anyway-control-net takes a list
  of allowed origins only once, at start, while engines come and go
  (Provisional). A start line gives the page's address. In the core,
  `control::serve_on` serves the face on a `control::Listen` (TCP and an
  optional web listener) and answers a `control::Served`, with the device's
  handle.

- **What the routing page needs, on the extension** (class version 3,
  Provisional; `docs/aes70.md`, "What the engine sees on the network"):
  GetStreamsSeen and StreamsSeen (every stream the engine sees announced,
  its own sends marked, raised when the list changes), GetEngines and
  Engines (the other AES70 devices found by DNS-SD, with their WebSocket
  URL and TCP address, raised when the list changes), GetWebURL (the
  engine's own page) and GetClock and Clock (the engine's PTP clock: role,
  leader, own dataset, offset, jitter, steadiness, timestamping, each
  marked known or unknown). The engine fills them from what discovery and the
  DNS-SD browse report, from the web listener's address, and, at each pass,
  from the status of the PTP clock running in its domain (role, lock,
  leader identity and quality, own identity, jitter; timestamping is
  software; the own dataset, the offset and the steadiness read unknown
  until Anyway Stream gives them); in the core,
  `Core::seen_announced`, `seen_withdrawn`, `streams_seen`, `set_engines`,
  `set_web_url` and `set_clock` (module `network`), and `Host` gains
  `streams_seen`, `engines`, `web_url` and `clock`, with defaults that say
  nothing. A host that matches every `Notice` must add `StreamsSeen`,
  `Engines` and `Clock`.

- **A second path is played** (SMPTE ST 2022-7). A subscription with two
  paths (two endpoints with one redundant set ID) is received on both and
  played as one stream, whichever copy of each packet comes first, so one
  path failing is neither heard nor counted as loss. Until now only the
  first path was played. The second path comes in on `--interface`, or on
  the new `anyway-route run --second-interface <address>` (for this run
  only; 0.0.0.0 and the --interface address are refused, an address the
  machine does not have yet is said at start and tried until it has). The
  second path follows the sender: the second section of an `a=group:DUP`
  announcement when there is one (stored once it brings the stream), else
  the stored address with the format of the first path as announced now.
  A second path that cannot be taken at the join is tried again (5 s,
  doubling to 60 s) while one path plays; when the first path's interface
  cannot be used, the second plays alone. On the extension, flag 32 now
  means "second path not played" (its description cannot be read, or
  Anyway Stream refuses the two as one stream; the history says why), and
  flags 128 and 256 say "first path down" and "second path down" (nothing
  from it for 1 s while the other brings the stream; the history says when
  it brings packets that disagree). Each path's endpoint reads as the
  subscription's while that path brings the stream and Ready while it is
  down; the second path's reads NotReady only while it is not played. Tested on loopback only, against
  Anyway Stream's own two-leg sender. `docs/aes70.md`, "A second path".

## 0.1.0-alpha.1 (2026-12-18)

Published to crates.io only (`anyway-route-core`, `anyway-route`,
`anyway-route-cli`); no programs were built for it.

### Renamed

- **Cielo is now Anyway Route**, a part of Anyway Audio. The repository is
  Anyway-Audio/anyway-route (the old address redirects). The crates are
  renamed, and none was ever published: `cielo` is `anyway-route`,
  `cielo-core` is `anyway-route-core`, `cielo-cli` is `anyway-route-cli`
  (the program `cielo` is now `anyway-route`, and `anyway route ...` runs it
  once the `anyway` command is installed), and the fuzz package `cielo-fuzz`
  is `anyway-route-fuzz`. Rust code names them `anyway_route` and
  `anyway_route_core`. The AES70 extension classes are renamed to match
  (`CieloState` is `AnywayRouteState`, and so on). `face-on-loopback` keeps
  its name.

### Publishing

- **First publish to crates.io, `0.1.0-alpha.1`**: `anyway-route-core`,
  `anyway-route` and `anyway-route-cli` (the program `anyway-route`;
  install with `cargo install anyway-route-cli --version 0.1.0-alpha.1`).
  `face-on-loopback` stays unpublished. How it is made, and how later
  releases are published by trusted publishing, is in `docs/RELEASING.md`.

### Changed (dependencies)

- The dependencies move to the new names: `paradiso` is `anyway-stream`,
  `paradiso-audio` is `anyway-stream-audio` and `paradiso-proto` is
  `anyway-stream-proto`, all `=0.1.0-beta.3` (from beta.2); `aes70-device`,
  `aes70-net` and `aes70-controller` are `anyway-control-device`,
  `anyway-control-net` and `anyway-control-client`, `=0.1.0-alpha.7` (from
  alpha.6). Rust code names them `anyway_stream`, `anyway_stream_audio`,
  `anyway_stream_proto`, `anyway_control_device`, `anyway_control_net` and
  `anyway_control_client`. Anyway Stream 0.1.0-beta.3 marks more types
  `#[non_exhaustive]` and widens its resampler to 96 taps, so a feed's
  resampler reach is now read from the player's own resampler
  (`Playout::reach_ahead`) for the stream and device rates, so a stream
  that is halved to be played (96 kHz to 48 kHz, say) no longer counts a
  late margin the resampler could still cover as a dropout.

### Changed (names a user or a script sees)

Each old name below is still accepted for one release; the new one is what
is written or looked for first.

- **Patch file place.** The default moves from `Cielo/patch.toml` to
  `Anyway Route/patch.toml` (macOS Application Support, Windows `%APPDATA%`)
  and from `cielo/` to `anyway-route/` (Linux, under `$XDG_CONFIG_HOME` or
  `~/.config`). With no `--patch`, a file only at the old place is copied to
  the new place at the first start, said once in the start lines, and the old
  file is left where it was. A patch file saved by an earlier build loads
  unchanged: its contents carry no name.
- **Adaptation data.** The first lines `cielo-stream 1` and `cielo-send 1`
  become `anyway-route-stream 1` and `anyway-route-send 1`. The engine writes
  the new ones and reads both. Controller scripts may keep the old lines; the
  change is only visible to one that compares what it reads back.
- **Environment variables.** `ANYWAY_ROUTE_REQUIRE_MULTICAST` and
  `ANYWAY_ROUTE_PRIVACY_DENYLIST` replace `CIELO_REQUIRE_MULTICAST` and
  `CIELO_PRIVACY_DENYLIST`. The old ones are read when the new is not set,
  with a warning on stderr.
- **AES70 identity.** The device's model is "Anyway Route engine" (was
  "Cielo engine"), its manufacturer "Anyway Audio" (was "Cielo"), and the
  extension's role and label "Anyway Route" (was "Cielo"). A controller that
  finds the extension by role must look for the new one. The class ID on the
  wire is unchanged.
- **Names shown.** The default engine name of `run` is "Anyway Route engine",
  and the name of a send on a computer with no host name is "Anyway Route".
  The engine thread is `route-engine` and each send's `route-send-N` (a Linux
  thread name holds 15 characters).
- **The program** is `anyway-route`; `anyway route ...` runs it where the
  `anyway` command is installed (git-style dispatch). No program named
  `cielo` is installed any more.

### Changed (licence)

- **Cielo is licensed under AGPL-3.0-or-later** (the GNU Affero General
  Public License, version 3 or later) from its first release on, not
  MPL-2.0. Its source as published in this repository before the change
  stays under MPL-2.0. What the AGPL asks of someone who ships Cielo or
  serves a changed version over a network: the README's "Licence".
  Commercial licences, under conditions that keep AES70 control open:
  `COMMERCIAL.md`. New: `CLA.md` (a contributor licence agreement, signed
  by adding a GitHub login to `CLA-SIGNATURES`, checked by a new CI job,
  "CLA signatures"), `TRADEMARKS.md` (what "Cielo compatible" requires).
  Every source file's header is now `SPDX-License-Identifier:
  AGPL-3.0-or-later` and a copyright line; `scripts/check-mpl-notice.sh` is
  now `scripts/check-licence-notice.sh`. `cielo run` prints a line
  `source (AGPL-3.0-or-later): <address>` after the AES70 address, and
  `cielo --help` ends with the same offer of the source.

### Fixed

- `cielo devices | head` ends quietly; it panicked about a broken pipe.

### Changed

- Cielo is built on Primo Mobile 0.1.0-alpha.6 (`aes70-device`, `aes70-net`, and for
  the tests `aes70-controller`, each pinned at `=0.1.0-alpha.6`; it was on alpha.5). No
  source change was needed. On the wire, the four OCP.1 encodings the release corrects
  (variants, 2D arrays and lists, unsized arrays) are not used by Cielo's face. What a
  controller sees: the root block (object 100) has an empty role, not "Root"; a
  subscriber context over 4 bytes is refused; a PDU with no messages is refused. Find the
  face's objects by role in the root block, as before. What a controller can lock is
  unchanged: aes70-device now makes the device manager, the subscription manager and the
  root block lockable, and Cielo keeps them not lockable, as before, so no controller can
  lock the whole device; the engine's own objects lock as before.
- `cielo run` prints the lines naming the devices, the patch file and the AES70 address
  before the history made while opening the patch (it printed the history first). A
  message that the patch file could not be read still goes to stderr, first.
- Cielo is built on Paradiso 0.1.0-beta.2 (`paradiso`, `paradiso-audio`
  and `paradiso-proto`, each pinned at `=0.1.0-beta.2`; it was on
  0.1.0-beta.1). Nothing in Cielo's own API changed with it. What the
  move changes on the network is in the next two entries; Paradiso's
  CHANGELOG, under 0.1.0-beta.2, has the rest.
- **On the wire: PTP version 2.1.** Every PTP message Cielo's clock sends
  now has 0x12 as the header's second octet (IEEE 1588-2019,
  minorVersionPTP 1): Delay_Req while it follows a master, and Announce,
  Sync, Follow_Up and Delay_Resp while it serves as the master of last
  resort. It was
  2.0 before. This is Paradiso's default from beta.2, and Cielo keeps it:
  Paradiso tried 2.1 with Dante AVIO adapters on Linux and macOS (an
  AVIO's grandmaster answered its 2.1 Delay_Reqs, and AVIOs followed
  Paradiso serving at 2.1). Other makers' gear at 2.1 is untested; gear
  that drops 2.1 messages would not lock to Cielo's clock or answer it.
  2.0 and 2.1 messages are both taken. Two kinds of incoming PTP message
  are now dropped, by the follower and by the serving clock alike: any
  message whose majorSdoId (the high nibble of the first octet) is not 0
  (IEEE 1588-2019 7.1.3.1), and an Announce, Sync, Follow_Up or
  Delay_Resp marked as from an alternate master (flagField bit
  alternateMasterFlag; 1588 9.3.2.2 e). Before, both were used.
- **On the wire: a source filter in each send's description.** A send's
  SDP, and so its SAP announcement, carries
  `a=source-filter: incl IN IP4 <group> <sender address>` (RFC 4570;
  ST 2110-10 clause 8.4), added by Paradiso beta.2. A receiver that
  honours it takes the stream from Cielo's address only.

### Added

- The patch file, version 2, is frozen from the first beta (`docs/patch-file.md`, "Frozen"):
  what never changes, what may be added without a new version, and how a version 3 would be
  introduced. Tests hold it: golden files pin the bytes a save writes, every fixture of every
  version (`crates/cielo-core/tests/fixtures/`) must keep loading, and the parser
  (`Patch::parse_file`, now the one door for a patch file's text) is tested with hostile input
  and has a fuzz target (`fuzz/`, with a 60 s CI job). Nothing in the format changed.

- The AES70 face is shared: the transport object, the extension and the
  device name are served to a `cielo_core::control::Host`, a trait Cielo's
  engine (its `Core`) implements, so that Paradiso's sound card service
  can serve the same rules and one controller patches both alike. With
  it, in `cielo_core::control`: `Access`, asked with the session before
  every call that changes what a controller sees (`Open`, which allows
  everything, is what Cielo's engine uses; `build_with` takes another);
  `sending`, the output-endpoint rules in one place; and
  `adaptation::parse_send`, which reads `anyway-route-send 1` adaptation data
  (optional group, port and session) for a host that lets a controller
  name a send's address. Cielo's engine does not read it, as before.
  Nothing a controller sees from Cielo's engine changed: `scripts/bench.py`
  answers the same, command for command.
- A send's states gain two values, both the sound card's: flag 16 (another
  origin announces a stream of the send's name; the send goes on) and
  fine state 11 (the send halted for that, on a host asked for strict
  names), shown by the endpoint as ErrorHalt with error code 5. Cielo's
  engine never sets them. A controller that does not know them should show
  them as unknown.
- `tools/face-on-loopback`: serves the AES70 face over a bare core on
  127.0.0.1 (no engine, no sound device, no streams), so
  `scripts/bench.py` can be run against it anywhere.
