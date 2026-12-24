# Hardware test results

What has been run against real hardware, and what has not. Each entry says what was done and what was seen; nothing here is a guarantee for other networks.

## 2026-12-22: 0.1.0-beta.1, two engines, wired, an hour with nothing lost

**Setup.** Three engines, all 0.1.0-beta.1, all wired and following a Dante AVIO adapter as PTP
grandmaster: a Linux laptop (`--card virtual`) and two Raspberry Pis (one a Raspberry Pi 5). Two
streams at once, 62 minutes, read with `scripts/bench.py` every 60 s, and the engines' histories.

| From | To | Packets lost | Dropouts said |
|---|---|---|---|
| The laptop's virtual card | A Raspberry Pi 5 | 0 of about 3.6 million | 0 |
| The same Raspberry Pi, the looped file of the run below as its input | The other Raspberry Pi | 379 of 3,631,204 sent | 4 (121, 129 and 129 ms with loss, 63 ms with none) |

So an hour of two engines with no dropout has been seen, from a laptop to a Raspberry Pi. The
second stream's losses fall in the same minutes as its sender's own resyncs, as in the run
below; the first stream crossed the same network in the same hour and lost nothing. That
points at the looped file on the system clock, not the network or the receiver, but a send
from a Pi fed on the PTP clock has not been run.

## 2026-12-21: two engines, wired, about an hour; the sender restarted

**Setup.** An engine on a Raspberry Pi 5 (0.1.0-alpha.4) sending its two-channel test signal
(see "Sending: not yet run to a hardware receiver" below: a 10 s file played in a loop into an
ALSA loopback device, the engine's input device), timed by PTP from a Dante AVIO adapter as
grandmaster; an engine on a Linux laptop (0.1.0-alpha.5, `--card virtual`) subscribed to it,
both wired. Read with `scripts/bench.py` (states and counters every 60 s) and the
engines' histories. Pre-beta builds; run again on 0.1.0-beta.1 the next day (above).

**About an hour.** The laptop's engine received the stream for 58.6 min; the run ended when a
controller on the network (the iPhone app) removed the subscription, not at the hour.

| | Seen |
|---|---|
| Packets | 3,517,230 received, 511 lost, none late or reordered; one receiver resync, with no loss |
| Dropouts | 3, said in the history: 125 ms (125 packets), 261 ms (261), 125 ms (125), at 22, 40 and 58 min |
| The sender | each dropout in the same minute as a resync of the sender's send, with a jump in its source gaps |

The likely cause is the sender's own feed (the looped file on the system clock, into a send
timed by PTP: the Pi's send has about one resync every 21 min over its uptime), not the
network or the receiver, but that is **not confirmed**. A run from a send with no such feed
would settle it (the next day's run, above, had one: nothing lost).

**Sender restart.** With the laptop receiving, the Pi's engine (its service) was restarted
once. The laptop's engine said the stream missing, then "receiving again after 3 s", and played
again 3.4 s after the restart command, with no command sent to it. One run; the Pi itself was
not rebooted, and the laptop's engine was not restarted.

## 2026-12-23: AMWA nmos-testing, IS-12 and BCP-008 (software only, no hardware)

**Setup.** One Linux machine, a network namespace holding only loopback; multicast DNS on it. The
engine headless, a debug build of `475edbfd` with Anyway Control's code for 0.1.0-beta.12
(`5882ace9`): `--card null --interface 127.0.0.1 --send-own-clock --no-serve --nmos 3299
--nmos-allow-origin '*'`, with its default send, a fresh one for each suite. `nmos-testing` at commit
`017b7d8`.

| Suite | Pass | Fail | Not run |
|---|---|---|---|
| BCP-008-01-01 Receiver monitoring v1.0 | 98 | 0 | 4 left to a person, and the tool's own 3 steps |
| BCP-008-02-01 Sender monitoring v1.0 | 94 | 0 | 7 left to a person, and the tool's own 3 steps |
| IS-12-01 Control Protocol v1.0 | 98 | **26** | 13 Could Not Test, 11 Test Disabled, and the tool's own 3 steps |

**The 26 failures have one cause:** the engine refuses user labels (401; `docs/nmos.md`). Two tests
set one: test_11 (subscriptions and notifications, which it tries with a label) and test_ms05_15 (Get
and Set). After test_11 has failed, the tool waits in every later test for a notification that does
not come, and 24 of them fail with its message, "expected notifications not received in time".

**Each of the 26 by itself**, the same day on `f592574f`, in a tool started anew for each
(`--selection`), one engine for all:

| Tests | Result |
|---|---|
| test_ms05_01 to 04, 06, 09, 10, 12 to 14, 16 to 21, 27, 28: the root block, the model against the published classes, the managers, the class manager's methods, blocks and their searches, errors | 18 Pass |
| test_ms05_05, 07, 22, 23, 25, 26 | 6 Could Not Test: the engine has no class of its own, nothing deprecated, and no constraint the tool finds |
| test_11, test_ms05_15 | 2 Fail: the label |

An earlier build changed to take labels, for one run only, had no failure.

| Not run | What it would need |
|---|---|
| BCP-008-01-01 test_04, 11, 15, 16; BCP-008-02-01 test_03 to 07, 11, 15 | A person to cause the fault: a recovery, a new synchronisation source, late packets, a send that fails. Our own tests do so for recovery, a source, counts and resets |
| IS-12-01, 13 tests | Twelve are the classes of feature sets the engine does not have; one finds no property of the kind it looks for |

In the same run IS-04-01, IS-04-03, IS-05-01 (v1.1), IS-08-01 and IS-08-02 had no failure, and
IS-05-02 (v1.1) the four known ones.

**Not done here.** A real network, a second machine, another maker's controller, a sound device, PTP.

## 2026-12-22: AMWA nmos-testing, IS-08 and IS-09 (software only, no hardware)

**Setup.** One Linux machine, a network namespace holding only loopback; multicast DNS on it. The
engine headless: `--card null --interface 127.0.0.1 --send-own-clock --no-serve --nmos 3299
--nmos-allow-origin '*'`, with its default send and one 8-channel stream connected to the first
Receiver over IS-05 beforehand (so that there is a stream to route). `nmos-testing` at commit
`017b7d8`.

Every test the tool ran passed. The last column is what it did not run: none of it is a failure.

| Suite | Ran | Pass | Fail | Warning | Not run |
|---|---|---|---|---|---|
| IS-08-01 Channel Mapping API v1.0 | 32 | 32 | 0 | 0 | 13, and the tool's own 3 steps |
| IS-08-02 Interaction with IS-04 (v1.3) | 41 | 41 | 0 | 0 | 16, and the tool's own 3 steps |
| IS-09-02 System API Discovery | 4 | 4 | 0 | 0 | 3, and the tool's own 3 steps |

| Not run | State | What it would need |
|---|---|---|
| The authorization tests: 7 in IS-08-01, 14 in IS-08-02 (auto_channelmapping_24 to 30, auto_node_17 to 23) | Test Disabled | IS-10 tokens in the engine, and `ENABLE_AUTH` in the tool |
| test_02, test_02_01 (IS-09-02) | Test Disabled | A System API found by unicast DNS, which the engine does not do yet, and `DNS_SD_MODE` `'unicast'` in the tool |
| auto_channelmapping_14, 15 (both IS-08 suites): one waiting activation by its ID, GET and OPTIONS | Could Not Test | An activation that waits while the tool asks: one scheduled by hand just before. Our own tests read one |
| test_14, test_15 (IS-08-01): a map refused because an Input cannot reorder, or moves in blocks | Could Not Test | An Input with such a limit. The engine has none: any channel goes anywhere |
| test_09, test_10 (IS-08-01): names and descriptions a person can read | Manual | A person to look. They read "Stage" and "A stream the engine receives", "Out 1-2" and "Outputs of the engine's sound device" |
| test_05 (IS-09-02): the System API's parameters take effect | Manual | A person to look. The history said "a heartbeat every 8 s", the mock's figure; the heartbeats themselves were not timed |

**Not done here.** Another maker's controller; a sending or playing sound device; a sample-exact
look at when a scheduled map is made.

## 2026-12-22: AMWA nmos-testing on the code of main (software only, no hardware)

**Setup.** One Linux machine, a network namespace holding only loopback, so nothing reached any
network. The engine built from main at `ae62d26` (Anyway Stream and Anyway Control
0.1.0-beta.7), a debug build: `anyway-route run --interface 127.0.0.1 --card null --no-web
--ptp-domain 110 --send-own-clock --send-on-wifi --nmos 3299 --nmos-allow-origin '*'`, a fresh
one for each suite, its one send sending on the engine's own clock. AMWA `nmos-testing` at
commit `017b7d8`, multicast DNS-SD on loopback, its own mock registries; no HTTPS and no
authorization.

| Suite | Pass | Fail | Other |
|---|---|---|---|
| IS-04-01 Node API | 49 | 0 | Not Implemented 11 (test_13, 14: the deprecated `/target`; test_19_01: no LLDP; test_27_1 to 27_8: BCP-004-01). Test Disabled 10 (authorization, unicast DNS-SD, test_12). Manual 1: test_22 |
| IS-04-03 Node API (Peer to Peer) | 17 | 0 | Test Disabled 7 (authorization). Manual 1: test_02 |
| IS-05-01 Connection API, v1.1 and v1.2 | 61 | 0 | Test Disabled 8 (authorization; test_41, SDPoker). The four failures of 2026-12-20 are gone: a description now has `c=` in its media section, where the tool looks |
| IS-05-02 Connection API and Node API, v1.1 / v1.2 | 51 / 51 | 4 / 4 | Could Not Test 1 / 1 (from test_13: test_10 and 11 leave the Sender off, so its transport file is 404). test_07, 08: a Receiver given a `sender_id` the registry does not know and a group nothing is announced on, no SDP: 500. test_10, 11: unicast on the multicast Sender: 400 |

**Run again the same day** on `a5c7b763` and on `5d47a414` (Anyway Stream 0.1.0-beta.9, Anyway Control
0.1.0-beta.9; the second with a Receiver's second leg received), all six suites in the same way: the same
figures, and the same tests failed. On `5d47a414` also IS-05-01, v1.1 and v1.2, on an engine with
`--second-interface`: 61 pass, 0 fail each. IS-04-01 was run four times on it: twice 49 pass, and twice 48
pass and one warning, test_12_01, that the node still advertised itself peer-to-peer after registering. The
tool starts to look at the moment of the registration, and the node's advertisement goes just after it, so we
think the two cross; that was not looked into further.

**Not done here.** A send timed by PTP, a second machine, a controller program, SDPoker through
the tool.

## 2026-12-22: AMWA nmos-testing, IS-05 after two fixes (software only, no hardware)

**Setup.** As on 2026-12-19 and 20: a network namespace holding only loopback, the engine headless
(`--card null --send-own-clock --no-serve --nmos 3299 --nmos-allow-origin '*'`), `nmos-testing` at
commit `017b7d8`; the engine with a Receiver's second leg received, and with an activation that
changes nothing acted on.

| Suite | Pass | Fail | Other |
|---|---|---|---|
| IS-05-01, v1.1 and v1.2 each | 61 | 0 | Test Disabled 8, Not Applicable 12 |
| IS-05-01 v1.1, the engine with `--second-interface` (two legs) | 61 | 0 | Test Disabled 8, Not Applicable 12 |
| IS-05-02, v1.1 and v1.2 each | 51 | 4 | Could Not Test 1, Test Disabled 14, Not Applicable 3 |

- IS-05-02 test_07 and test_08: a Receiver given an address and no transport file, for a stream
  that nothing on the network announces: 500, since only an SDP gives a stream's format.
- IS-05-02 test_10 and test_11: a Sender told to send to a unicast address: refused (400), as its
  transport is `rtp.mcast`. They leave the Sender off, so test_13 finds no transport file.

**The break of an activation repeated**, looked at millisecond by millisecond in the audio an
engine renders (`crates/anyway-route/tests/nmos_connections.rs`, `ANYWAY_TEST_REPEATS=10`), two
engines in one process on loopback, a 1 kHz tone, each send on its own clock (no PTP):

| Set again | Silent | Not at the tone's level (the fades too) |
|---|---|---|
| The Receiver | 180 ms five times, 190 ms five times | 198 and 208 ms |
| The Sender | 71 to 81 ms | 71 to 82 ms |

**A stream sent twice, over two networks** (`scripts/test-two-networks.sh`): two pairs of virtual
interfaces between two network namespaces, the Receiver's legs turned on by the sender's own
description (`a=group:DUP`), and the sender's interface of each network taken down for 5 s in
turn. Three runs: no millisecond off its level and no sample out of place in the 12 s captured. On
one leg, its network down for 2 s: 2.0 s of silence, so the check hears a cut.

**Not done here.** Two real networks, with switches; two sound devices' clocks (the audio is
rendered by the test, at the machine's time); streams timed by PTP.

## 2026-12-20: NMOS against a real registry (software only, no hardware)

**Setup.** One Linux machine. A rootless network namespace holding loopback and one dummy
interface with four addresses, and no route out, so nothing reached any network (no multicast
DNS left the machine). In it: Sony's open-source `nmos-cpp` registry (the `rhastie/nmos-cpp`
container image, registry only, priority 10, garbage collection after 12 s), and two engines
built from main at `4ffe11a`, `--card null`, `--nmos`, `--send-own-clock` (no PTP clock was
needed: the sends ran on the engines' own clocks), `--send-on-wifi` (a dummy interface is not
known to be wired), `--ptp-domain 110`. Engine A was given the registry with `--nmos-registry`;
engine B found it by DNS-SD alone.

| Check | Seen |
|---|---|
| Resources in the registry's Query API | Engine A's node, device, source, flow (`audio/L24`, 48 kHz, 24 bits), sender (`rtp.mcast`, `manifest_href` its transport file) and receiver ("Out 1-2"), the same instant it started; engine B's likewise |
| Heartbeats | Both nodes held for 11 minutes (sampled every 30 s from 1 min after registration), every resource's `version` unchanged throughout, so nothing expired and nothing was registered again |
| Stop | SIGTERM: the node gone from the Query API 0.43 s later, children first (receiver, sender, flow, source, device, node; the registry's log). SIGKILL: gone 12.4 s later, by the registry's garbage collection |
| Registry restart | Stopped for 20 s: each engine said "did not answer" and backed off (5.3 s, then 13.1 s; 3.6, 7.9, 15.7 s). Started again: engine A "forgot this node: registering everything again" 6 s later, engine B 11 s later; every resource back, receiver subscriptions included |
| DNS-SD | Engine B, with no `--nmos-registry`, found `_nmos-register._tcp` and registered at its start; it found the registry again after the restart |
| IS-05 through the registry | A script acting as a controller read engine A's sender, its `manifest_href` and engine B's receiver and its device's `sr-ctrl` control from the Query API, then PATCHed B's receiver with A's SDP and `sender_id`, immediate: 200. B received at once, about 1,000 packets a second, 0 lost over 11 minutes; the registry showed B's receiver `active` with A's `sender_id` |
| IS-05 refusals, a fresh engine | A receiver given `sender_id` and `multicast_ip` but no SDP, with nothing held: 400. A sender given a unicast `destination_ip`: 400. As before |

**AMWA nmos-testing** at commit `017b7d8` (still the latest), in the same namespace. The node
suites ran with the registry stopped, so the node used only the tool's mock registries;
`--nmos-allow-origin '*'` as before.

| Suite | Against | Pass | Fail | Other |
|---|---|---|---|---|
| IS-04-02 Registry APIs | the `nmos-cpp` registry, with both engines registered | 71 | 0 | Could Not Test 4 (no resources of the kinds needed), Not Implemented 1 (ancestry queries), Manual 1 |
| IS-04-01 Node API | engine A, sending | 49 | 0 | test_20_01 now passes (a sending send's `manifest_href`). Not Implemented 11 as before: test_13, 14 (the deprecated `/target`, 501), test_19_01 (no LLDP), test_27_1 to 27_8 (BCP-004-01) |
| IS-04-03 Node API (Peer to Peer) | engine A | 17 | 0 | |
| IS-05-01 v1.1 and v1.2, at `4ffe11a` | engine A, sending | 57 | 4 | test_25, 27: the transport file 404 just after the activation (the send reopening). test_09_01, 29: the tool's exception on a session-level `c=` |
| IS-05-01 v1.1 and v1.2, with the fix below | engine A, sending | 57 | 4 | test_09_01, 25, 27, 29: all four the tool's exception on a session-level `c=`. With only that line of the tool made to read the session level too (a local diagnostic copy, not a result): 61 pass, 0 fail |
| IS-05-02 v1.1 / v1.2, with the fix | engine A, sending | 53 / 49 | 2 / 2 | test_10, 11: unicast on the multicast Sender, 400. test_07, 08 passed here because the receiver held a subscription by then (its own SDP is used); on a fresh engine they are 400 as before. Could Not Test 1 / 5 (test_13; test_13 to 17): test_10/11 leave the Sender disabled, so its transport file is 404; run one at a time with it enabled, all five pass in both versions |

**Fixed from this run.** An activation that reopens a send now answers once the send has opened
again (at most 0.5 s), so the transport file read right after it is the new one; before, it was
404 for about 20 ms. Measured: the PATCH answered in 94 ms, the transport file 200 1 ms after.

**Not done here.** A send timed by a PTP clock (the sends ran on their own clocks); a second
machine; a controller program other than the script.

## 2026-12-19: AMWA nmos-testing, IS-04 (software only, no hardware)

**Setup.** AMWA `nmos-testing` at commit `017b7d8`, non-interactive (`nmos-test.py suite`), on
one Linux machine, in a network namespace holding only loopback (so nothing reached any network):
multicast DNS-SD on loopback, its mock registries on loopback. The engine (`anyway-route run
--interface 127.0.0.1 --nmos 3299 --nmos-allow-origin '*'`) headless on the machine's default
sound device, with the one default send (not sending: no PTP clock in the namespace) and two
outputs (one Receiver). IS-05 rows: the build with the Connection API (the change after the
IS-04 one). `--nmos-allow-origin '*'` because the tool sends `Origin: null` with
every request and checks the CORS answer; with the default, listed-origins policy the tool
cannot start (every request 403), as designed.

| Suite | Pass | Fail | Other |
|---|---|---|---|
| IS-04-01 Node API | 48 | 0 | Not Implemented 11: test_13 and test_14 (IS-05 not yet served), test_19_01 (no `attached_network_device`: no LLDP), test_27_1 to 27_8 (BCP-004-01 receiver capabilities, next phase). Could Not Test 1: test_20_01 (the send was not sending, so its `manifest_href` answered 404). Test Disabled 10: authorization tests (7; not supported), unicast DNS-SD (2; not supported), test_12 (not for v1.3 nodes). Manual 1: test_22. |
| IS-04-03 Node API (Peer to Peer) | 17 | 0 | Test Disabled 7 (authorization). Manual 1: test_02. |
| IS-05-01 Connection API, v1.1 (and v1.2, the same) | 56 | 3 | Fail 3: test_25, 27, 29 (a Sender's transport file matches its parameters after an activation): 404, as the send was not sending (no PTP clock in the namespace). With `--send-own-clock` the send runs, and those tests end in an exception in the tool ("'NoneType' object has no attribute 'group'"): it looks for `c=` in the media section, and the engine's SDP (Anyway Stream's) gives it at session level, which SDP allows. Could Not Test 2 (test_09_01, 42: the same 404). Not Applicable 12, Test Disabled 8 (authorization). |
| IS-05-02 Connection API and Node API together | 47 | 4 | Fail 4: test_07, 08 (a Receiver enabled with `sender_id` and `multicast_ip` but no SDP: refused, 400, as the engine needs the stream's format); test_10, 11 (a Sender sent to a unicast address: refused, 400, the Sender is multicast). Could Not Test 5 (test_13 to 17: the transport file's 404, as above). Test Disabled 14, Not Applicable 3. |

## 2026-12-13: first run against a hardware sender

**Setup.** The engine (`anyway-route run`, built from main after pull request 3, on `anyway-control-device` 0.1.0-alpha.4 and Paradiso 0.1.0-alpha.3) on a Mac laptop, playing on the built-in speakers. The sender was a Dante AVIO USB-C adapter in AES67 mode, sending a two-channel L24 48 kHz stream with 1 ms packets, announced over SAP; it was also the PTP grandmaster. One managed switch between them. The laptop was wired through a 2.5 Gb USB adapter, and on 6 GHz Wi-Fi to the same network for the Wi-Fi run. A second stream, a 1 kHz tone at -80 dBFS from `paradiso send` on the same laptop, stood in for a sender that can be stopped and started. The engine was patched with `scripts/bench.py`.

The adapter's stream carried digital silence, so "receiving" below means the engine's own state and history, not sound that was listened to or measured.

### Wired

| Step | Seen |
|---|---|
| Subscribe to the adapter's stream | found and receiving in the same second; timed by the stream's clock at first, by PTP two seconds later |
| Subscribe to the tone stream on the other output | receiving one second after it was found |
| Stop the tone sender | `missing` two seconds after the last packet; the adapter's stream kept receiving |
| Start the tone sender again | "receiving again after 9 s" |
| SetDeviceName over AES70 | answered OK, GetDeviceName read the new name, the patch file held it, and the history said so |
| SetDeviceName with an empty name | ParameterError; the name stayed |
| Stop the engine and start it with no further command | both subscriptions receiving two seconds after the start, the new name kept |

Reported delay: 34.5 ms on both subscriptions.

### Cable pulls (wired)

Two pulls, each with the engine receiving the adapter's stream and the tone sender not running. No command and no restart in either.

**The sender's cable, out for about 15 s.** The engine's own interface kept its address throughout.

| Seen | When |
|---|---|
| `missing` | at the pull |
| "clock holdover" (the sender is also the grandmaster) | 4 s later |
| "receiving again after 22 s" | once the cable was back |
| "clock locked again" | 8 s after that |

**The engine's own cable, out for about a minute.**

| Seen | When |
|---|---|
| `missing` | at the pull |
| "clock holdover" | 4 s later |
| "missing for 30 s: joining again, and every 30 s while it stays missing" | 28 s after the pull |
| joins failing with "Can't assign requested address" | while the cable was out and the interface had no address |
| "clock locked again", then "receiving again after 65 s" | after the cable was back |

The engine tries a missing stream again every 30 s, so up to 30 s of those 65 s may have passed after the cable was back; the moment it went back in was not recorded.

### One hour (wired)

The engine received the adapter's stream for an hour, playing it on the speakers, with `paradiso receive` counting packets of the same stream on the same machine beside it.

| | Seen |
|---|---|
| Engine history | "receiving" at the start and nothing more for the stream: it was never `missing` |
| Packets counted | 3,598,691 received, 1,284 lost, none late, none reordered |
| The loss | all of it in one gap of about 1.3 s, 47 minutes in |
| PTP | locked throughout; jitter 31 µs on average, 95 µs at worst |

The gap's cause is not known: the sender, the switch and the receiving machine were not told apart. The engine calls a stream missing after about 2 s without packets, so a gap of 1.3 s leaves no line in its history; whether the engine lost the same packets was not read (its counters were not fetched before it stopped), though it was on the same socket group on the same machine.

*Added after this run:* the engine now records such a gap. A gap in which audio was not played for 20 ms or more, while receiving, leaves one history line saying when it began, how long it lasted and how many packets were lost; the engine's own counts (received, lost, late, reordered, resyncs, dropouts) can be read over AES70 while it runs and are said in the history when it stops (see "Dropouts in the history" in [aes70.md](aes70.md)). This has not yet been run against the hardware sender.

### Wi-Fi (6 GHz)

| Step | Seen |
|---|---|
| Start the engine on the Wi-Fi interface with the same patch | both subscriptions receiving three seconds after the start, timed by the stream's clock (PTP over Wi-Fi is not good enough to time a stream by) |
| Left for a minute | still receiving |

Reported delay: about 311 ms on both subscriptions.

### Not done

- Nobody listened, and no level was measured at the sound device.
- The hardware sender was not powered off, and each cable pull was done once.
- No third-party AES70 controller was connected. The device name was set with a hand-written OCP.1 command, the rest with `scripts/bench.py`.
- The hour run was done once, wired only; the gap in it was not explained.
- 2.4 GHz and 5 GHz Wi-Fi, a second switch, a network without multicast, and Linux were not tried.

### Noticed

- At start, the history lines "joining the last known description" were printed before the lines that name the device, the patch file and the AES70 address. Fixed since: `anyway-route run` now prints the device, patch file and AES70 lines first, then the history made so far (a test in `tools/anyway-route-cli` holds the order; not seen again on hardware).

## Sending: not yet run to a hardware receiver

Since 2026-12-20 an engine on a Raspberry Pi 5 has sent across a wired network, with an
AVIO adapter on the same network as PTP grandmaster: a two-channel test signal (a 2 kHz sine at
-20 dBFS on channel 1, pink noise at -20 dBFS RMS on channel 2, L24, 48 kHz, 1 ms packets),
played into an ALSA loopback device (`snd-aloop`) that the engine takes as its input device
(`--card device --input-device`, so through `anyway_stream_audio::Input`). Seen: a second
Raspberry Pi counted 1000 packets of it with none lost and read 2000 Hz; an engine on a Linux
laptop received it (after a restart of the sender it stayed "missing" until it was restarted
itself: the laptop's firewall dropped IGMP, and was opened by hand; since 0.1.0-alpha.4 the
engine names such a firewall at start; that case was not run again); and the iPhone app played it. The iPhone app has also played an engine's
send to the phone's own address (unicast, on Wi-Fi), the longest run 174 s, none lost. These
runs were not timed or recorded as tests are here; the CI tests still send on one machine's own
interface, with a test tone and a second engine on the same machine. Not yet run:

- a send from a sound card's input (only the loopback device above has fed one; the capture
  delay of 25 ms has not been measured on hardware);
- a send whose PTP timing was recorded against a real master, a grandmaster changing, or the
  clock stepping;
- a hardware receiver (a Dante device in AES67 mode, Dante Controller listing the stream);
- the Wi-Fi refusal on a real Wi-Fi interface, and the recovery when a cable is plugged in;
- an input device unplugged and plugged in while sending;
- several sends at once for an hour, and the real-time scheduling of the send threads.

No test at all, on hardware or off it, covers:

- the real input device and its gap counter: `DeviceSource` and the count of source gaps (a
  packet the capture margin fell below zero for, or of the wrong size) have never run. The
  capture delay and the timestamps have, on loopback, from a capture buffer a test fills in real
  time (`a_captured_packet_arrives_as_soon_after_its_timestamp_as_a_tones_on_both_paths`);
- the grandmaster-change path: a new grandmaster updating the description the engine reports
  (`StreamInfo::follow_grandmaster`) and the send machine's Slewed and Stepped handling in the
  engine (the machine's rules are tested alone, the engine's call of them is not);
- the real PTP service of a send: the engine's lock-loss hold and what it holds back are tested
  against a clock the test sets, and a service that cannot start is tested (the engine says so
  and the send waits for a clock), but a `PtpService` that starts, locks and loses its lock is
  not, since PTP binds ports 319 and 320, which needs a capability the tests do not assume; the
  engine's reading of its status (`send_ptp_state` of its role and clock) is tested only as the
  pure mapping;
- the real link kind: the tests read the link through a fake; `net::link_kind` on a real wired,
  Wi-Fi or unknown interface is not tested, nor the change of one while the engine runs.

### What the send thread does that Anyway Route does not control

Anyway Route's own code on a send thread allocates nothing, takes no lock and prints nothing, except
at a caught panic (the reason is stored under a lock). The thread calls Paradiso's
`SendSession::send_next`, which does allocate and lock (read on 0.1.0-alpha.4; not read again
on 0.1.0-beta.2, which Anyway Route is on now):

- it builds each SAP announcement in a new buffer (`sap::write` returns a `Vec`): at 1, 2, 4,
  8 and 16 s after the session opens, then every 30 s;
- on a send timed by PTP it locks the PTP service's status once a second (`PtpService::status()`,
  a `Mutex`), to see the grandmaster;
- when the grandmaster changes it builds a new description (`to_sdp()`) for the next
  announcement;
- its first wait (`sleep_until`) reads the system's sleep-state limits from sysfs once per
  process, through a `OnceLock`;
- the first packet grows its packet buffer (a `Vec`) to its size.

These are Paradiso's to remove; until then a send thread can wait on the allocator or on the
PTP service's lock at those moments.

### Known limits

- An input device that stops delivering audio without reporting a failure is not seen as lost:
  the send goes on sending silence, shown as Sending, with its source gaps rising.
- A rename made twice within one second can announce the second name with the same SDP version
  as the first (Paradiso numbers versions by the second), so a receiver may keep the first name
  until the next change. Paradiso's to fix; Anyway Route does not work round it.
