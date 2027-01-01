# The patch file

Anyway Route remembers what it receives and what it sends in one TOML file, `patch.toml`.
The engine reads the file once, when it starts. Changes made to the file while Anyway Route is
running are not noticed, and the next save from Anyway Route replaces them. Edit it only with
Anyway Route stopped. Each save writes a temporary file and syncs it to the disk; gives the
current file a second name, `patch.toml.previous.tmp` (a hard link, so no bytes are written for
it; on a filesystem without hard links, a synced copy); renames the temporary over
`patch.toml`; then renames `patch.toml.previous.tmp` over `patch.toml.previous`; and syncs the
folder. A power cut leaves either the old file or the new one, whole, and a previous copy, whole
(between the two renames, one save older). `patch.toml` and `.previous` are never two names for
one file: a save that fails before its first rename leaves both as they were. That is two syncs a
save. A temporary left by a save that failed is removed.

**The checksum line.** A save ends the file with one comment line:

```text
# crc32 0be1d82b: written by Anyway Route over the lines above; remove this line if you edit the file by hand
```

the CRC-32 (the zlib one) of every byte above it. Being a TOML comment, it is read past by every
Anyway Route, older ones too. When the file is read, a last line that starts with `# crc32 ` is
checked. A file that does not match it, but still reads as a patch and passes every check below,
is read as it is: almost always it was edited by hand with the line left in. Anyway Route says so
on stderr, in its history and with an alert of level warn ("the patch file was edited by hand
(or damaged and still whole): read as it is"), and the next save writes a fresh line. A file
without the line (written by hand, or by an Anyway Route before it) is read as it is, and says
nothing. Damage that a power cut or a worn card really leaves (a file cut short, a block of
zeros or of garbage) does not read as a patch, and is treated as damaged (below). It is not a
signature.

**One engine to a store.** The engine locks the store when it starts (an advisory lock on
`patch.toml.lock`, beside the file) and keeps the lock until it stops; the system lets it go if
the engine crashes. A second engine on the same patch file refuses to start and says which file.
The lock file is left behind and may be deleted when no engine runs. On Windows the lock is the
file held open, shared with those who only read it. In it stands the version of the engine that
holds it, and its process number, for `anyway-route status`; without the lock held they mean
nothing. With `--read-only` or `--pinned` no lock file is made: one
already there is used, and without one the engine says it is not locked.

**Where it is.** `anyway-route run --state-dir DIR` keeps the patch file, its previous copy and
its lock in `DIR` (`DIR/patch.toml`), in place of `--patch`; `--log-dir DIR` puts the history
log there. See [service.md](service.md).

**Beside it.** A few small files live beside the patch file and are not part of it: `device-id`,
the engine's device ID; `path-interfaces`, the network interfaces the first and the second paths
were last received on (at a start on others, the history says so); `labels.toml`, the Labels a controller set over AES70 on the
engine's three objects ([aes70.md](aes70.md), "Labels"); `speakers.toml`, which output of the computer the
Speakers were; and `ptp-guards.toml`, the
trusted-leader list a controller set over AES70, there only once one was set
([aes70.md](aes70.md), "The PTP guards"). `firewall-noted` (Linux) keeps the one line about
the firewall that the engine cannot settle by itself and so says only once (ufw's rules,
which only root reads); delete it to have the line said again. `dante.toml` holds the Dante
lines, there only once one was made ([dante-lines-file.md](dante-lines-file.md)). `networks.toml` holds two networks that this
computer joins, there only once it did ([networks-file.md](networks-file.md)). None changes the patch
file's format or version.

Default places: macOS `~/Library/Application Support/Anyway Route/patch.toml`; Linux
`$XDG_CONFIG_HOME/anyway-route/patch.toml` (or `~/.config/anyway-route/patch.toml`); Windows
`%APPDATA%\Anyway Route\patch.toml`; elsewhere `patch.toml` in the current folder, unless the
app gives its own path.

**Files for sets and for replacing a computer.** Each is read back from the bytes in
`crates/anyway-route-core/tests/golden/kept/` by the tests.

- `sets/<set ID>.set` (beside a patch file of another name than `patch.toml`, `<name>-sets/<set ID>.set`), a set of routes: the bytes of `AnywaySet` as AES70 carries it, whose first byte
  is its format (1), then their CRC-32 in four bytes, the highest first, in every format. The one
  before it is `<set ID>.set.previous`.
- `place`: which computer this is. TOML: `format` (1), `device_id` (32 hexadecimal digits), `number`
  (how often the place was taken, 0 to 9007199254740991), `seen` (the highest number another computer
  was seen with in this place; left out: none) and `silent` (true: it plays and sends nothing until a
  person says otherwise). Its last line is the patch file's checksum line, and must be there and match.
  A damaged one is not the same as none. `device-id` stays as it is.
- `<name>.anyway`, a whole system, as the page saves it ("Save system"). JSON:
  `format` (1), `made` (UTC milliseconds since 1970), `by`, `devices` (each `id`, `name`, `location`,
  `version`, `number`, `read`: when it was read from that computer, left out where it was not, `patch` and `labels`, the two files as text), `lines` (the Dante lines' document),
  `sets` (each set's file in base64) and `missing` (names of devices not reached). It holds every name,
  address and route, and no password.
- `places/<device ID>.anyway`: the last that this engine read of each other one, in the same format with one
  device in it: read 10 s after the start and then once a minute, 128 at most. Not with `--profile small`, `--pinned` or
  `--read-only`.
- `place-taken`: a place that this computer is to take. Written whole before the engine starts again, carried out by the
  next start, then deleted: after a power cut the computer is the old one or the new one. What it replaces
  stays beside it as `<file>.before-place` (`.before-place.2` and so on for the next ones).

**The log.** `anyway-route run` keeps one log for as long as it runs, named after the patch file:
`patch.engine.log` beside `patch.toml`, or in `--log-dir`; with `--read-only` or `--pinned`, only in
`--log-dir`. A line an entry:

```text
41.000204 2026-12-26T15:04:05.123Z +000123.456 W stream [12] no packets from Desk<tab>name:16-20
```

the run and the entry's number in it (the order, whatever the clocks say); the computer's time, UTC (`~`
in place of `Z` when the system says that its clock is not synchronised, `?` when it does not say); the
seconds since the run began; `E` (sound stopped or may stop), `W` (needs attention) or `I`; what it is
about; the subscription or send, 0 for the engine; and the text. After a tab come its private parts (names,
addresses, identities, paths) by their bytes, so that a report can leave them out; `other` is text whose
parts are not known. A line a controller's change made ends with who made it.

At 4 MiB (1 MiB with `--profile small`) the file becomes `patch.engine.1.log`, in place of an older one.
Of one kind of line 96 a minute are kept and the rest counted (2,000 while an engine starts, and of what a
controller changes). A disk that is full costs entries: the history says that the log cannot be written, and
the log, once it can be, how many are missing. A log that is deleted while the engine runs is begun anew. Two
engines never write one file; the second says so and keeps its log in memory.

Beside the patch file `patch.mark` says which run this is and how it ended, for the next start to tell
(there is a copy beside the log, if that is elsewhere). After five starts within ten minutes that did not end
in order, the ordinary lines of a start's first minute are left out, and the mark beside the patch file is
written once in ten minutes. `patch.crash` holds what broke, if something did. Neither is written with
`--read-only` or `--pinned`.

Earlier versions wrote `patch.log`. It is not written any more, and an old one is left alone.

**A report.** `anyway-route report` makes one text file of the log, the patch, the Dante output blocks
(`dante.toml`, field by field) and what is known of the computer, for whoever looks for a fault; it needs
no running engine, but where the log is in memory (the packages' system unit) make it before you stop the engine. It opens ordinary files only, never a link. Names,
addresses and identities are replaced by codes, the same code for the same one, and text whose private parts
are not known is left out. Made with `sudo`, both files belong to the person who called it.
What the codes stand for is written to a second file, `...-names-KEEP-PRIVATE.txt`, for you alone. Read the
report before you give it to anybody. `--names` leaves the names in.

**Versions.** This is version 3, version 4 for an engine with a virtual sound card, version 5 for an engine with a location, version 6 for an engine that plays on other sound outputs beside its card, or version 7 for one with a chosen delay, a send's channel with no input, or an address that is told of alerts. Version 3
adds one field, `clock_role`, which a person chooses and must not lose: an Anyway Route that
knows only version 2 would read past it and drop it at its next save, so it raised the version
(see Frozen), and such a program refuses the file instead.

Version 4 is version 3 with one table added, `[card]` (below): that the engine's outputs and
inputs are a virtual sound card's, and how many of each a person set. It is written only by a
patch that has a card, so an engine on its hardware still writes version 3, byte for byte as
before, and an older Anyway Route still reads it. A patch with a card is written as version 4,
which a version 3 Anyway Route refuses rather than drop the card and its counts. The first time
a version 3 file is saved as version 4, its exact bytes are kept once as `patch.toml.v3`, as the
`.v1` and `.v2` copies are. A `[card]` table in a version 3 (or older) file is a field that
version does not have, read past.

Version 5 is version 4 with one key added, `location` (below): where the engine is, which a
person chose and must not lose. It is written only by a patch that has a location, as version 4
is written only with a card: an engine with none writes version 3 or 4 byte for byte as before,
and an older Anyway Route still reads it. A patch with a location is written as version 5, which
an Anyway Route that knows only version 4 refuses rather than drop the location. The first time
a version 3 or 4 file is saved as version 5, its exact bytes are kept once as `patch.toml.v3` or
`patch.toml.v4`, as the `.v1` and `.v2` copies are; a copy already there is never touched. A
`location` key in a version 3 or 4 file is a field that version does not have, read past.
Clearing the location writes the file back as version 3 (4 with a card), with no `location`
key.

Version 6 is version 5 with the table `[[known_output]]` added: the computer's sound outputs
beside the engine's card. Each has output numbers of its own for good, 256 of them from
`block` times 256 plus 1 on: the Speakers (the output the computer uses) are block 1, so 257 and
258. Outputs 1 to 256 are the engine's card, as in every version. It is written only by a patch
that has such an output. An Anyway Route that knows only version 5 refuses it rather than drop
the table, or take a route on one of them for damage. The first time an older file is saved as
version 6, its exact bytes are kept once as `patch.toml.v3`, `.v4` or `.v5`, by the version it
was, and the history says where and how to go back. On Linux, where the card's first two outputs
were heard on the speakers, each route on those gets a second one on the Speakers, once, when
they are first known, which is when the computer first shows a sound output (after a login, say);
not after a start with `--no-speakers`. An output found again by its name
alone has the ID it had before in `was`. If a `patch.toml.v3` is there already from an earlier time,
the copy is `patch.toml.v3.2`, and so on to `.9`.

Version 7 is version 6 with three choices of a person added: `delay_us` on a subscription, 0 in a
send's `sources` (that channel has no input, is silent, and the others keep their numbers), and the
table `[message]`. It is written only by a patch that has one of them, and every other rule stands as
it was. (This Anyway Route reads and writes all three; it does not act on `delay_us` or `[message]`
yet, and does not send a stream that has a channel with no input: the send says so.) In an older file
the two keys are read past, and a 0 in `sources` refuses the file, as it always did. The first save as
version 7 keeps the older file's exact bytes as `patch.toml.v3` to `.v6`; once none of the three is
left, the next save writes version 3 to 6 again.

**No key ever changes its type.** An older Anyway Route takes a higher `version` for a newer
program's file only if the rest of it still reads: a key it knows, with a type it does not, is damage
to it, and it would set the file aside. So a new version adds keys, and never gives an old key
another type.

**Never written so that it is refused.** What a save would write is read again first, by the rules
of a start. If it would be refused, nothing is written, the last good file stays, the engine runs
on, and alert 37 says it.

An older file is read as it is, with every field it had unchanged, and the next save writes it as
version 3. A version 1 file (receiving only) has no inputs and no sends; a version 1 or 2 file
has the clock role `auto` (a `clock_role` key in one is a field that version does not have, read
past). That first save keeps the older file as `patch.toml.previous` (a later save replaces it)
and, once, writes its exact bytes to `patch.toml.v1` or `patch.toml.v2` (by the version it was)
beside it, through a temporary file, so the copy is whole or absent. Anything already at that
path is never touched, and the history says the bytes were not copied; if the copy cannot be
written the save fails and `patch.toml` is left as it was. A migrated file is not given a send:
only a patch file made for the first time gets the default send. A file with a version above 7
is refused.

**Going back to an older Anyway Route.** An Anyway Route that knows only version 2 (0.1.0-beta and
earlier releases) cannot read a version 3 file: it starts with an empty patch, says why in its
history, and does not overwrite the file. To return to it, stop Anyway Route and copy
`patch.toml.v2` (the exact version 2 bytes, kept at the first save) over `patch.toml`; whatever
changed since (the clock role, and any change to subscriptions or sends) is lost. An Anyway
Route that knows only version 1 cannot read version 2 or 3 either: copy `patch.toml.v1` back
the same way, losing every send as well.

**Going back from version 7.** An Anyway Route that knows only version 6 (0.1.0-beta.7 to beta.9)
cannot read a version 7 file: it starts with an empty patch, says why in its history, and leaves the
file alone. Stop Anyway Route and copy `patch.toml.v6` (or the `.v3` to `.v5` that is there) over
`patch.toml`; changes made since are lost. Or take the choices back first: the next save is one it
reads, with every route.

**Going back from version 5.** An Anyway Route that knows only version 4 (0.1.0-beta.1) cannot
read a version 5 file: it starts with an empty patch, says why in its history, and leaves the
file alone. Stop Anyway Route and copy `patch.toml.v3` (or `patch.toml.v4`, if the file had a
card) over `patch.toml`; the location, and whatever else changed since, is lost. Or clear the
location first (over AES70 or from a controller: set it to empty), after which the next save
writes version 3 or 4 again.

**Going back from version 4.** An Anyway Route that knows only version 3 (0.1.0-alpha.2 and
earlier) cannot read a version 4 file. Either run this one once with `--card device` (the card
is dropped, the engine goes back to its sound device, and the next save writes version 3, with
every output and input name the card had), or stop it and copy `patch.toml.v3` over
`patch.toml`, losing whatever changed since.

A field this Anyway Route does not know, in a version 3 or 4 file, is read past and dropped at the next
save. That is why a field that may not be dropped raises `version` (see Frozen).

**A damaged file.** If the file cannot be read for damage (it cannot be read from the disk, is
not UTF-8, is not TOML, or contradicts itself: for example two
subscriptions on one output, a repeated id, a channel of 0, two sends with one group, or a send
that takes an input the device does not have), Anyway Route reads `patch.toml.previous` in its
place, which holds the patch as it was before the last save: at most the last change is lost.
It then moves the damaged file aside to `patch.toml.damaged` (or `.damaged.1` up to
`.damaged.8`, never over an earlier one), saves the patch as `patch.toml` again, and says all of
it loudly: on stderr at start, in its history, and as an alert ("the patch file was damaged: the
engine runs on its previous copy") that stands on the routing page until the engine is started
again. With `--read-only` or `--pinned` the previous copy is read the same way but nothing is
moved or written. If the damaged file cannot be moved aside, the engine runs on the previous
copy's patch and refuses every change, so the damaged file is left alone; the alert says so.

If the previous copy cannot be read either, or there is none, Anyway Route starts empty and
takes changes: the damaged file, and a damaged previous copy, are renamed aside (to
`patch.toml.damaged` and `patch.toml.previous.damaged`, or the `.1` to `.8` names, never over an
earlier one and never deleted; the folder is synced after each rename), and a new patch is
saved. It says why in its history and with an alert of level fail ("the patch file cannot be
read"). If the files cannot be renamed aside (no free name, or a read-only folder), or with
`--read-only` or `--pinned`, the file is left alone (with `--read-only` changes are kept in
memory only; with `--pinned` and otherwise, they are refused), and the history says why. A file
that cannot be read for a reason other than its bytes (permission, a disk error) is likewise
left alone. A file from a newer Anyway Route is never moved: see below.

**A missing file.** If `patch.toml` is not there but `patch.toml.previous` is and can be read,
Anyway Route runs on the previous copy and saves it as `patch.toml` again, saying so as for a
damaged file. That is how a recovery cut short (the damaged file moved aside, then the power lost
or the disk full before the patch was written again) still finds the patch, and how a pinned
engine whose image holds only the previous copy runs on it. To start afresh, remove
`patch.toml.previous` too. If the previous copy is there but cannot be read, Anyway Route starts
with a new patch, and leaves that copy as it is (no save replaces it) until the first change a
person makes, so that an empty start never takes the place of a copy someone may still mend.
Each step of a save and of a recovery has been checked to leave one of these states.

**A file from a newer Anyway Route** is not damage: Anyway Route does not read the previous copy
in its place. It starts empty, says why, and never saves over it, so the newer Anyway Route
finds it as it left it. A file that says a newer version but does not match its own checksum
line is taken for damage: its version number is more likely the damage than a newer program's.

**Channel, output and input numbers start at 1.**

**Limits:** a subscription's `name`, `label` and `identity`, and each name in `outputs`, hold
at most 255 characters; `name`, `label` and `identity` hold no control characters (no newlines
or tabs); a send's `name` and `format.encoding` hold at most 255 characters and no control
characters, and the `name` is not empty; each name in `inputs` holds at most 255 characters; a
path's `sdp` holds at most 4096 bytes. A file past these limits cannot be read (see
above). **These are the limits for reading a file.** What is set while the engine runs (over
AES70, from the page) is held to 255 **bytes** of UTF-8, the limit of the AES70 face: 256 bytes
are refused, and a character is never cut in two. A name or label of up to 255 characters that
an earlier release saved (up to 1,020 bytes) still reads, is shown as it is and stays through
changes of anything else; it meets the 255 bytes when it is itself next changed. Output and
input names longer than 255 bytes, as a sound device reports them, are cut between characters
when a patch is first made.

## Frozen

**Versions 2, 3 and 4 are frozen from the first beta, 0.1.0-beta.1.** Each was already held to
these rules from the release that first wrote it; from the beta on they are a promise. Anyway
Route's own tests hold all three to that (see Tests below). Frozen means this, for each; below,
"version 2" reads "version 2 or 3" unless it says otherwise.

*Version 3* is version 2 with one field added, `clock_role` (see the table), and one rule that
refuses a file: in a version 3 file, a `clock_role` that is not `auto`, `primary` or `backup`.
Everything else is as version 2.

*Version 4* is version 3 with one table added, `[card]` (see below), and the rules that refuse a
version 4 file for it: a `kind` that is not `virtual` or `null`, a count above 64 or above the
names its `outputs` or `inputs` hold, or a key the table does not have. Every version 3 rule
stands as it was, in both versions: none is loosened or tightened. A version 4 file is written
only for a patch with a card; one without is written as version 3. Version 4 is frozen as
versions 2 and 3 are.

*Version 5* is version 4 with one key added, `location` (see the table), and the one rule that
refuses a version 5 file for it: a `location` of more than 255 bytes, with a control character,
or of only spaces (empty is no location). Every version 3 and 4 rule stands as it was. A
version 5 file is written only for a patch with a location; one without is written as version 3
or 4.

*Version 7* is version 6 with `delay_us`, 0 in `sources` and `[message]` added, and the rules that
refuse a version 7 file for them: a `delay_us` that is no whole number from 1000 to 250000; `sources`
that are all 0; a `[message]` whose `to` is no http or https address of at most 255 printable ASCII
bytes, whose `level` is not `warn` or `fail`, or that holds another key. The rule that every entry of
`sources` is an input is loosened in version 7 only.

*What never changes in version 2:*

- The name, type, meaning and unit of every field in the tables below, and which of them may
  be left out and what a missing one means (its default).
- The table layout: top-level fields, `[[subscription]]` with its `[[subscription.map]]` and
  `[[subscription.path]]`, `[[send]]` with `[send.format]`. The file is TOML, read as UTF-8.
- Every rule that refuses a file: the limits (255 characters, 4096 bytes of `sdp`, 32
  subscriptions, 16 sends, 8 sources, channel counts), the control-character rule, the
  uniqueness rules (ids, outputs, groups, session ids, uids, names) and the rule that a
  version above 2 is refused. They are not tightened, because a file that loads today must
  keep loading. They are not loosened either, because a file a later Anyway Route wrote under looser
  rules could not be read by an earlier one.
- Any file that this or an earlier Anyway Route can read or write as version 1 or 2 is read by every
  later Anyway Route with the same patch as a result. The fixtures under `crates/anyway-route-core/tests/fixtures/`
  are such files; none is ever edited or removed, and a test pins each one's length and SHA-256.
- The way back: the exact older bytes kept as `patch.toml.v1` or `patch.toml.v2`, and
  `patch.toml.previous`.

*What may be added in a compatible way, still as version 2:* a new optional field (a key with
a default, or a new optional table) whose absence means what every Anyway Route before it did, and
which an earlier Anyway Route can drop at its next save without harm: a hint or a cache, not
something the user chose and would lose. The addition must be written in this document, in
the CHANGELOG, in a new golden file (a new file beside the existing ones; an existing golden
is not edited except to add the new field where the new Anyway Route writes it) and in a fixture that
uses it. Anything else is not compatible and is a new version: a field that must not be
dropped, a changed meaning or range, a new required field, a new refusal rule, or a changed
default.

*How version 3 was introduced* (and how a version 4 would be, one number up). Only when
something cannot be added compatibly. An Anyway Route that writes version 3 must: read versions 1, 2 and 3 (`Patch::migrate` brings each up to
date, and its fixtures stay); keep the exact version 2 bytes as `patch.toml.v2` at the first
save after migrating, once, never touching an existing copy, as it does for `.v1`; add a
`tests/fixtures/v3/` folder and a migration test from version 2 as thorough as the one from
version 1 (`store.rs`, tests on version 1 files); document the way back to an Anyway Route that knows
only version 2, which cannot read a version 3 file and starts empty without overwriting it; and
move the golden "what a save writes" tests to version 3, leaving every version 2 fixture a
load-and-migrate fixture. An Anyway Route that knows only 2 refuses a 3 as it refuses any newer
version, and says so in its history. All of that is done: `Store` keeps `.v1` or `.v2` by the
version read; `tests/fixtures/v3/` holds the version 3 fixtures; `store.rs` tests the migration
from version 2 (every field kept, the `.v2` copy once, whole or absent, never over an existing
file, and the way back) as it does from version 1; and the goldens are version 3.

*What frozen does not cover:* the exact spacing, quoting and key order the TOML writer
produces (they come from the pinned `toml` crate: a change in them that still reads as the same
patch is fine, but it fails the golden test on purpose, so it is looked at and the golden
files are made again by a person); the checksum line at the end (a comment, added in
0.1.0-alpha.2, before the first beta: the goldens were made again for it, and the frozen fixtures, which have none, still
load); the files `patch.engine.log`, `patch.mark`, `patch.crash`, `patch.toml.lock` and `patch.toml.damaged`; and the
AES70 face, which has its own rules in [aes70.md](aes70.md).

*Tests.* `crates/anyway-route-core/tests/patch_file_golden.rs` pins, byte for byte (the goldens, in
`tests/golden/v3/` to `tests/golden/v7/`, the only files a person regenerates), what a save
writes for a new patch, a patch using every field, a pinned clock role, a migrated version 1
and version 2 file, and a virtual card (version 4; a patch without one is still written as
version 3), a location (version 5), other sound outputs (version 6) and a person's choices (version 7); loads every fixture of every version (a version 1 or 2 fixture is loaded and
migrated); and checks each golden round-trips byte for byte. The migrations from version 1 and
2, the `.v1` and `.v2` copies and the way back are tested in `store.rs`. The parser
`Patch::parse_file` is fed hostile input (oversize, deep, duplicate keys, huge arrays,
non-UTF-8 bytes, control characters) in `patch.rs`, and is fuzzed: `fuzz/` (see its README),
which CI runs for 60 s on a seed corpus made from the fixtures.

## Top level

| Field | Meaning |
|---|---|
| `version` | File format version: 3; 4 when the patch has a `[card]`, 5 when it has a `location`, 6 when it has a `[[known_output]]`, 7 when it has a `delay_us`, a 0 in `sources` or a `[message]` (the highest that applies). A larger number is refused; 1 and 2 are migrated (see Versions). |
| `name` | The engine's name, shown by the AES70 device manager. |
| `location` | New in version 5. Where the engine is, as levels split by "/" (`FOH Booth / Rack B`); the engine's name is not part of it. Set over AES70 as the device manager's DeviceRole. Empty or left out: no location. At most 255 bytes, no control character, not only spaces. |
| `device` | Part of the sound device's name. Left out means the default output. `anyway-route run` without `--device` opens this one; with a `--device` that differs, it opens that one and saves it here, with a history line. |
| `outputs` | One name per output of the device, fixed when the device was first chosen. Empty in a patch made while there was no sound device (an engine with none runs headless: the page and control work, nothing is played): the first device opened later gives it its outputs, once, and they are saved. A patch that already has outputs keeps them, and a pinned patch is never changed. |
| `input_device` | Part of the sound input device's name. Left out means the default input. |
| `inputs` | One name per input of the input device, fixed when the device was first chosen. A send's `sources` count these from 1. Empty when the file came from version 1 and no input device has been chosen since. |
| `default_send_decided` | Whether the default send has been settled (see The default send). A file without it reads as `true`. |
| `sends_on_card` | (Optional; a compatible addition to versions 3 and 4: an earlier Anyway Route reads past it and may drop it at its save, after which the next start checks the sends again, failing safe. Fixture `v3/sends-on-card.toml`.) Whether the patch had a virtual card when its sends were last checked against it (at each start and each change of card). Absent in a file from an earlier release. A patch read with no card and this not `false` has every enabled send switched off at its start, said in the history: such a send would carry the sound device's input (a microphone). Written with the next save, or at once when a send was switched off. A pinned or read-only patch is not written, so its sends are switched off in memory at every start, said; put `sends_on_card = false` in the file to keep a send of the sound device on. |
| `last_id` | The highest ID ever used, by a subscription's endpoint or by a send. New IDs start above it, so an ID is never reused, and a send's `id` is never a subscription's. If it is missing or too low, Anyway Route raises it to the highest ID in the file. |
| `clock_role` | New in version 3. The engine's clock role: `auto` (by its true quality, priority1 250; the default, and not written), `primary` (pinned, priority1 1: leads whenever it runs) or `backup` (pinned, priority1 2: leads when the primary is gone). Set from the routing page or over AES70 (SetClockSettings). A version 3 file without it is `auto`; any other value refuses the file. A version 1 or 2 file is `auto`, whatever it holds (see Versions). An Anyway Route that knows only version 2 refuses a version 3 file rather than drop the role. |

## `[card]` (version 4)

The engine's outputs and inputs are a virtual sound card's: programs on the machine play into
its inputs (what the engine sends) and record from its outputs (what it plays), and a person
sets how many of each, 0 to 64, from the device view of the routing page or over AES70
(AddPort and DeletePort; see [aes70.md](aes70.md)). Without the table the outputs and inputs
are the sound device's, fixed (`anyway-route run --card device`, the default).

| Field | Meaning |
|---|---|
| `kind` | `virtual`: the system's own virtual sound card (PipeWire on Linux, in a build with the feature `pipewire`; see [virtual-card.md](virtual-card.md)), seen in the machine's sound settings. `null`: a card in the engine only, heard by nothing, for a machine with no sound at all (a headless Pi); what it is sent is silence. Set by `anyway-route run --card virtual` or `--card null`. |
| `outputs` | How many outputs the card has: the first `outputs` names of the top-level `outputs`. 0 to 64, and at most the names there. |
| `inputs` | How many inputs: the first `inputs` names of `inputs`. 0 to 64, and at most the names there. |

The top-level `outputs` and `inputs` keep a name for every channel the card ever had, so a
channel taken away comes back with its name. A subscription's route to an output past `outputs`
is kept, missing (not played, said in the history, shown so on the routing page) and plays
again when the output is back; so is a send's pick of an input past `inputs` (the send reads
as taking an input the device does not have). Only the last channel is taken away.

## `[message]` (version 7)

Whom the engine tells of its alerts. Left out: nobody. Set only on the engine's own computer, never
over the network.

| Field | Meaning |
|---|---|
| `to` | An http or https address, at most 255 bytes. |
| `level` | The least of the alerts that are told: `warn` or `fail`. |

## `[[subscription]]` (at most 32)

| Field | Meaning |
|---|---|
| `id` | 1 and up. The AES70 endpoint ID of path 1. |
| `label` | A name for people. |
| `name` | The stream's session name (the SDP `s=` line), matched exactly. |
| `identity` | Optional. The unit the stream is known to come from, written by the engine once it plays: `device=<device ID>;from=<address>;session=<origin>/<session id>`, each part when known. Another unit under the name is played and flagged until a person accepts it. `;by=announcement`: an announcement of the name (or the description given, with its source filter) gives the address it sends from; `;by=person`: a person routed the stream while, or just before, that sender played, and it holds until another device is announced by the name or takes its place. Nothing is written because a sender has played for long. A text without `by` is not confirmed: only its `device` counts. `;last=<address>[,<address>]@<group>:<port>` is whom it played last, that unit or not: the sender of each path, taken first when the engine starts again. `;disputed`: the entry fell silent because it could not be told who sends; no sender is known then. `;refused`: another device was found at its address and is not played; an engine started again goes on refusing it until DNS-SD finds the known one there, or nobody for 10 s. Any other text counts as none. |
| `follow` | Optional. What says whose audio is its own. `name`: its stream's name, as the network announces it; a device that announces another name at its address is never played. `address`: an address alone, set by an NMOS controller with neither an SDP nor a `sender_id`: whoever sends there is played, whatever is announced, and it is not moved. `sdp`: a stream given with an SDP that nothing announced then: as `address` until its name is announced at the SDP's group and port, or from its origin with its session, which writes `name`; announced otherwise, the name is another stream's. Left out (older files): as `address` until its name is announced at all, which writes `name`; one with an `identity` was. Any other word counts as left out. |
| `enabled` | Whether the engine should receive it. |
| `last_ptp` | Whether it was last timed by PTP. |
| `redundant_set` | 0 = none; subscriptions sharing a number are one redundant stream. |
| `delay_us` | New in version 7, optional. The delay a person chose for the stream, in microseconds, 1000 to 250000. Left out: automatic. |
| `[[subscription.map]]` | One `output` and `channel` per entry: stream channel `channel` is played on output `output`. An output appears in only one subscription, and once per map. |
| `[[subscription.path]]` | One or two paths; the engine runs the first. `endpoint` is its AES70 endpoint ID (path 1's equals `id`); `sdp` is the last known description of the stream. |

## `[[send]]` (at most 16)

One stream the engine sends from the input device.

| Field | Meaning |
|---|---|
| `id` | 1 and up, from the same counter as the subscriptions' IDs (see `last_id`). |
| `uid` | 32 hexadecimal digits, made once when the send is made and never changed. Two sends never have one. |
| `session_id` | The SDP session id (the number in the `o=` line), 1 to 4294967295, made once and never changed. Two sends never have one. |
| `name` | The stream's session name (the SDP `s=` line). Only a rename changes it; renaming the engine does not. Two sends never have one name. |
| `enabled` | Whether the engine should send it. |
| `group` | The IPv4 multicast group (a file with any other address cannot be read), picked from 239.69.0.1 to 239.69.255.254 so that no other send has it and no stream the engine has seen announced uses it. It never changes by itself: only a person re-picking it (over AES70, see [aes70.md](aes70.md)) gives it a new one, picked the same way. Two sends never have one. |
| `port` | The UDP port, 1 to 65535. Anyway Route makes it 5004. |
| `sources` | The inputs the stream carries, 1-based, in the order of its channels: 1 to 8 of them, each an input in `inputs`. An input may be picked by more than one send, and the same input may appear more than once in one send. From version 7 on, 0 is a channel with no input; not all may be 0. |
| `[send.format]` | `encoding` (`"L24"`), `sample_rate` (48000) and `frames_per_packet` (48, which is 1 ms at 48 kHz). Any field left out takes that value. A format this Anyway Route cannot send is kept as it is, not refused. |

**The default send's address** is picked when the store is made (or when its card is first
given), before discovery has run, so the rule that a group be one no announced stream uses
cannot apply to it: only the groups of the store's own sends are avoided. If another stream is
announced at its address, it reads `conflict` (see [aes70.md](aes70.md)) and is given another
with the re-pick, as any send is.

**The default send.** It is made only of a virtual card's inputs (`--card virtual`: what
programs on the machine play to the card; a `--card null` card's silence), never of a sound
device's input such as a laptop's microphone, which would put the room on the network unasked.
An engine with no virtual card gets no default send; nothing is sent until a person makes one.
One send is made for a store that has never had one, at the first moment all three are known:
the virtual card, its inputs and the computer's name (the send's `name`; the engine's own,
when `--name` gives one; with an AES70 port other than 65000 and no `--name`, the port follows
in brackets, so that two engines on one computer do not send under one name; two given the
same `--name` still do: give each its own). That is when the store
is made, if the program gives them then; otherwise when a later start gives the card (or its
inputs). A store made without a card stays undecided, so a card given at a later start makes it
then. It takes `sources = [1, 2]` (`[1]` if the card has one input) and `enabled = true`. If the store already holds a send
when that moment comes (one a person added first), none is made and nothing is said: the
endpoint is on air already. If the inputs are known and there are none, no send is made and
that is said once in the history. A start that cannot save the change makes none and says so;
the next start that can save makes it, so the send that is used is always the one in the file. A store made while the inputs
are not known (for example by a program that does not know them) has none, and
`default_send_decided = false`, until then. `default_send_decided` is the top-level field that
records this: false only in such a store, and once true it never becomes false, so a default
send that was deleted is not made again. A file without the field (from version 1, or version 2
without it) reads as true: a migrated file is never given a send.

## Example

```toml
version = 3
name = "Example Engine"
device = "Example Interface"
outputs = ["Out 1", "Out 2", "Out 3", "Out 4"]
input_device = "Example Interface"
inputs = ["In 1", "In 2"]
default_send_decided = true
last_id = 3

[[subscription]]
id = 1
label = "Stage left"
name = "Example Stage"
enabled = true
last_ptp = true
redundant_set = 0

[[subscription.map]]
output = 1
channel = 1

[[subscription.map]]
output = 2
channel = 2

[[subscription.path]]
endpoint = 1
sdp = "v=0\r\ns=Example Stage\r\n"

[[subscription]]
id = 2
label = "Talkback"
name = "Example Talkback"
enabled = true
last_ptp = false
redundant_set = 0

[[subscription.map]]
output = 4
channel = 1

[[subscription.path]]
endpoint = 2

[[send]]
id = 3
uid = "00112233445566778899aabbccddeeff"
session_id = 1234567890
name = "example-host"
enabled = true
group = "239.69.12.34"
port = 5004
sources = [1, 2]

[send.format]
encoding = "L24"
sample_rate = 48000
frames_per_packet = 48
```
