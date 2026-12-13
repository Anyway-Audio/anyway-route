# The patch file

Cielo remembers what it receives and where it sends it in one TOML file, `patch.toml`.
The engine reads the file once, when it starts. Changes made to the file while Cielo is
running are not noticed, and the next save from Cielo replaces them. Edit it only with
Cielo stopped. Each save writes a temporary file, copies the current file to `patch.toml.previous`, and
then renames the temporary over `patch.toml`, so `patch.toml` is never missing.

Default places: macOS `~/Library/Application Support/Cielo/patch.toml`; Linux
`$XDG_CONFIG_HOME/cielo/patch.toml` (or `~/.config/cielo/patch.toml`); Windows
`%APPDATA%\Cielo\patch.toml`; elsewhere `patch.toml` in the current folder, unless the
app gives its own path.

**The history log.** `cielo run` also writes its history, one line per event, to the patch's
path with the extension `log` (`patch.log` beside `patch.toml`). Past 1 MiB the file is renamed
with `.1` added (`patch.log.1`, replacing an older one) and a new one is started. A log that
cannot be written is said once in the history; the engine carries on without it.

If the file cannot be read (damaged, written by a newer Cielo, or contradicting itself, for
example two subscriptions on one output, a repeated id, or a channel of 0) Cielo starts empty,
says why in its history, and never saves over it.

**Channel and output numbers start at 1.**

**Limits:** a subscription's `name`, `label` and `identity`, and each name in `outputs`, hold
at most 255 characters; `name`, `label` and `identity` hold no control characters (no newlines
or tabs); a path's `sdp` holds at most 4096 bytes. A file past these limits cannot be read (see
above). Output names longer than 255 characters, as a sound device reports them, are cut when a
patch is first made.

## Top level

| Field | Meaning |
|---|---|
| `version` | File format version. This is 1. A larger number is refused. |
| `name` | The engine's name, shown by the AES70 device manager. |
| `device` | Part of the sound device's name. Left out means the default output. `cielo run` without `--device` opens this one; with a `--device` that differs, it opens that one and saves it here, with a history line. |
| `outputs` | One name per output of the device, fixed when the device was first chosen. |
| `last_id` | The highest endpoint ID ever used. New IDs start above it, so an ID is never reused. If it is missing or too low, Cielo raises it to the highest ID in the file. |

## `[[subscription]]` (at most 32)

| Field | Meaning |
|---|---|
| `id` | 1 and up. The AES70 endpoint ID of path 1. |
| `label` | A name for people. |
| `name` | The stream's session name (the SDP `s=` line), matched exactly. |
| `identity` | Optional. Extra identity of the stream's sender. |
| `enabled` | Whether the engine should receive it. |
| `last_ptp` | Whether it was last timed by PTP. |
| `redundant_set` | 0 = none; subscriptions sharing a number are one redundant stream. |
| `[[subscription.map]]` | One `output` and `channel` per entry: stream channel `channel` is played on output `output`. An output appears in only one subscription, and once per map. |
| `[[subscription.path]]` | One or two paths; the engine runs the first. `endpoint` is its AES70 endpoint ID (path 1's equals `id`); `sdp` is the last known description of the stream. |

## Example

```toml
version = 1
name = "Example Engine"
device = "Example Interface"
outputs = ["Out 1", "Out 2", "Out 3", "Out 4"]
last_id = 2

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
```
