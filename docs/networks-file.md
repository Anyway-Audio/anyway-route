# Two networks joined

One computer with a cable in each of two networks can join them. `networks.toml`, beside the patch file, keeps
what it joined. There is no such file until a person joins two networks, and without it nothing of this runs: no
packet, no thread.

It works on Linux. On macOS and Windows the page says that it does not yet.

## What a join does

- **Home** is the network of the engine's own port (`--interface`). The **other** is at a second wired port, in
  another subnet.
- **Time goes from home to the other network, never back.** The computer follows the clock at home, or leads there,
  and leads in the other network with that time. The other network's own clock follows it. If that one is the
  better clock, nothing is joined: home's has to be made the primary one first. Both use the same PTP domain.
- **Sound comes over stream by stream**, as a person chooses, from the other network to home. Each is sent at home as a
  stream of its own, 8 ms after its time there, sample for sample. Its name has the network in it: `Mic 1 (Theatre)`.
  Its address, session and numbers stay the same over every restart. A stream of more than 8 channels comes over in
  parts of 8. At most 16 streams, or 4 with `--profile small`, among them the Dante output blocks.
- **Everything else stays apart.** The engine's control, its page and its announcements are in the home network
  alone. The same names, addresses and session numbers may be in both networks.

## On the page

While two networks are joined the page has a tab **Networks**, with what the join does and the streams to bring over. In
the matrix each network has its group: what came over stands under the other network and the device that sends it there,
with "+8 ms", not under the computer that joins. Its trace has the step "Over". A device there has the name that it
announces by DNS-SD as an AES70 or a Dante device; else its address. The computer asks for these names there, and
announces nothing.

What is wrong is an alert of the computer that joins (54 to 56, [aes70.md](aes70.md)): no cable, another clock leads
there, time not followed there. Each ends by itself.

## When something is not right

| | |
|---|---|
| The port is in another network | A network is known by its clocks and devices, never by its subnet alone. In one that is not known, nothing is sent; after up to 60 s it asks |
| The clock at home is lost | The computer goes on with the time it had, for both |
| The time at home jumps | The other network follows by itself once the new time has stood for 16 s, or after a person said yes |
| Another clock leads in the other network | Nothing is brought over |
| A stream is on another clock, or gone | It is silent at home, never at the wrong time |
| The computer is gone | The other network finds a clock of its own again. What came over is silent until the computer is back, some 20 s after its start |
| Two computers join the same networks | One gives the time. A stream brought over carries a mark, and is not brought over again |

Start the engine of such a computer with `--interface` and the name of its home port: with `auto`, a start with
the home cable out could take the other port for home. Then nothing is passed on, but its own sends are in the
other network.

A computer that passes packets on between its ports (IP forwarding), or that bridges them, makes one network of two:
turn that off.

## The file

TOML, with a checksum line as in the patch file. `networks.toml.previous` is the one before. The engine writes it whole;
change it only while the engine is stopped, and take the checksum line out.

| | |
|---|---|
| `version` | 1. A newer one is left alone, and nothing is joined |
| `own_id` | The computer's device ID. In a copied folder the file has no effect |
| `[[network]]` | `uid`, `name`, `subnet`, and what was seen there: `leaders`, `devices`, `replaced`, each a list of PTP identities |
| `[join]` | `home` and `other` (the networks' `uid`), the port's name and address, `ask` (before the other network's time jumps), `on` |
| `[[crossing]]` | A stream brought over: `from` and `to` (the networks), its `name` at home; `device`, the name its sender announces there, as last known; `stream`, `source`, `source_session` and `first` say what it is of; `session_id`, `origin`, `group`, `port` and `ssrc` are its own for good |

After "End join" the networks and the streams stay in the file. The same two joined again have them back.

With `--pinned`, or where the folder cannot be written, nothing is joined. The file is not in the system file of
"Replace a computer": the two cables are that computer's own.

## Over AES70

Two objects in the root block, found by their roles. `Networks Order` (OcaStringActuator) takes an order as JSON, and is
empty again once it was taken. `Networks` (OcaStringSensor) has the facts as JSON, and under `said` the answer to the
last order, by its number `n`.

```
{"n": 1, "do": "ports"}
{"n": 2, "do": "look", "port": "198.51.100.11"}
{"n": 3, "do": "join", "home": "Arena", "other": "Theatre", "ask": false}
{"n": 4, "do": "carry", "key": "...", "first": 1}
{"n": 5, "do": "drop", "uid": "..."}
{"n": 6, "do": "right", "uid": "..."}
{"n": 7, "do": "yes", "question": 1}
{"n": 8, "do": "end"}
```

`cancel` ends a look. Whoever may change routes may do this. The two are provisional.

`scripts/test-join-networks.py` tries all this with real packets between network namespaces.
