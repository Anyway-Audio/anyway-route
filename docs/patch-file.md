# The patch file

Cielo remembers what it receives and what it sends in one TOML file, `patch.toml`.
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

**Versions.** This is version 2. A version 1 file (receiving only) is read as it is, with every
field it had unchanged and no inputs and no sends, and the next save writes it as version 2;
that save keeps the version 1 file as `patch.toml.previous` (a later save replaces it, so keep
a copy if you want the old one). A migrated file is not given a send: only a patch file made
for the first time gets the default send. A file with a version above 2 is refused.

If the file cannot be read (damaged, written by a newer Cielo, or contradicting itself, for
example two subscriptions on one output, a repeated id, a channel of 0, two sends with one
group, or a send that takes an input the device does not have) Cielo starts empty,
says why in its history, and never saves over it.

**Channel, output and input numbers start at 1.**

**Limits:** a subscription's `name`, `label` and `identity`, and each name in `outputs`, hold
at most 255 characters; `name`, `label` and `identity` hold no control characters (no newlines
or tabs); a send's `name` and `format.encoding` hold at most 255 characters and no control
characters, and the `name` is not empty; each name in `inputs` holds at most 255 characters; a
path's `sdp` holds at most 4096 bytes. A file past these limits cannot be read (see
above). Output names longer than 255 characters, as a sound device reports them, are cut when a
patch is first made.

## Top level

| Field | Meaning |
|---|---|
| `version` | File format version. This is 2. A larger number is refused; 1 is migrated (see Versions). |
| `name` | The engine's name, shown by the AES70 device manager. |
| `device` | Part of the sound device's name. Left out means the default output. `cielo run` without `--device` opens this one; with a `--device` that differs, it opens that one and saves it here, with a history line. |
| `outputs` | One name per output of the device, fixed when the device was first chosen. |
| `input_device` | Part of the sound input device's name. Left out means the default input. |
| `inputs` | One name per input of the input device, fixed when the device was first chosen. A send's `sources` count these from 1. Empty when the file came from version 1 and no input device has been chosen since. |
| `last_id` | The highest ID ever used, by a subscription's endpoint or by a send. New IDs start above it, so an ID is never reused, and a send's `id` is never a subscription's. If it is missing or too low, Cielo raises it to the highest ID in the file. |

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

## `[[send]]` (at most 16)

One stream the engine sends from the input device.

| Field | Meaning |
|---|---|
| `id` | 1 and up, from the same counter as the subscriptions' IDs (see `last_id`). |
| `uid` | 32 hexadecimal digits, made once when the send is made and never changed. Two sends never have one. |
| `session_id` | The SDP session id (the number in the `o=` line), 1 to 4294967295, made once and never changed. Two sends never have one. |
| `name` | The stream's session name (the SDP `s=` line). Only a rename changes it; renaming the engine does not. Two sends never have one name. |
| `enabled` | Whether the engine should send it. |
| `group` | The multicast group, picked once from 239.69.0.1 to 239.69.255.254 so that no other send has it, and never changed. Two sends never have one. |
| `port` | The UDP port. Cielo makes it 5004. |
| `sources` | The inputs the stream carries, 1-based, in the order of its channels: 1 to 8 of them, each an input in `inputs`. An input may be picked by more than one send. |
| `[send.format]` | `encoding` (`"L24"`), `sample_rate` (48000) and `frames_per_packet` (48, which is 1 ms at 48 kHz). Any field left out takes that value. A format this Cielo cannot send is kept as it is, not refused. |

**The default send.** A patch file made for the first time, while the sound input device is
known, gets one send: `sources = [1, 2]` (`[1]` if the device has one input; none, said in the
history, if it has none), `name` the computer's name, `enabled = true`. It is made only then.
Delete it and it is not made again; a file from version 1 is not given one.

## Example

```toml
version = 2
name = "Example Engine"
device = "Example Interface"
outputs = ["Out 1", "Out 2", "Out 3", "Out 4"]
input_device = "Example Interface"
inputs = ["In 1", "In 2"]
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
