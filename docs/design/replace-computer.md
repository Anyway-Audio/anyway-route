# Replace a broken computer

The shapes are settled (AnywayRoutes 3.6 to 3.9, the files `place` and `<name>.anyway`, alert 53). This
note says what uses them. A computer's **place** is its device ID and a number that rises each time a
computer takes it.

**Where the dead computer's state comes from.** Each engine reads the place (GetPlace) and the document of the
Dante output blocks of each other engine it finds, 10 s after its start and then once a minute, and keeps the last in
`places/<device ID>.anyway`. So nobody has to have saved a file, and a change is at most a minute from being
kept. `--profile small`, `--pinned` and `--read-only` keep none.

**One file.** `GET /listen/system.anyway` on the page's listener is the whole system as that engine has
it: its own place, the places kept, the blocks, all sets. The page saves it, and takes one back.
(Under `/listen/`, as Control's listener has one source of answers made on request.)

**The new computer takes the old device ID.** Routes elsewhere, the Dante chain, sets and blocks' homes all know
a computer by it: with a new ID each of them would have to be rewritten, on computers that may be off.
It keeps its own sound device, card and start options, and takes the name, location, sends (same
session, group and port), routes, labels, channel names and clock role. Its clock identity is its hardware's: a list of
trusted PTP leaders that names the old one has to be changed by a person.

**Taking it** (TakePlace). Refused where something is routed on the new one, where it has more than its first send, or
where it is in the Dante chain: nothing that plays is stopped. It then looks for 5 s: does a device with that ID
answer, does anybody send to the old sends' addresses? If so, nothing changes (device state 6). Otherwise
everything is written as one file, `place-taken`, and the engine starts again inside the program; the start
carries that file out and deletes it last, so a power cut at any point ends in the old state or the new one. The files
it replaces stay beside it as `<file>.before-place`.

**The old one returns.** Before anything is announced, sent or played, an engine looks 1.5 s for its own ID, and
asks who has it (GetPlaceState). One that plays there, or has a higher number, keeps the place: this engine
then runs **silent**, with an empty patch, another ID for this run, the name "FOH (replaced)", no PTP
lead and no Dante blocks. Alert 53 names the other's address. A higher number is written down: it stays silent at later starts. A record alone never silences
anybody: the other has to answer. Found within 60 s after the start (a switch port that was slow to open), a
higher number has the same effect. After that an engine that plays never gives way by itself: alert 25 stands, and a
person silences one (SetPlacePlays).

**On a silent one** a person chooses **Play here** (looks as above first) or **New identity**.

**Not covered.** Networks that are apart; an old computer that runs an older version; devices that do not find each other (then
only the packets of the old sends are heard).
