# Hardware test results

What has been run against real hardware, and what has not. Each entry says what was done and what was seen; nothing here is a guarantee for other networks.

## 2026-12-13: first run against a hardware sender

**Setup.** The engine (`cielo run`, built from main after pull request 3, on `aes70-device` 0.1.0-alpha.4 and Paradiso 0.1.0-alpha.3) on a Mac laptop, playing on the built-in speakers. The sender was a Dante AVIO USB-C adapter in AES67 mode, sending a two-channel L24 48 kHz stream with 1 ms packets, announced over SAP; it was also the PTP grandmaster. One managed switch between them. The laptop was wired through a 2.5 Gb USB adapter, and on 6 GHz Wi-Fi to the same network for the Wi-Fi run. A second stream, a 1 kHz tone at -80 dBFS from `paradiso send` on the same laptop, stood in for a sender that can be stopped and started. The engine was patched with `scripts/bench.py`.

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

### Cable pull (wired)

A network cable was pulled for about a minute and put back, with the engine receiving the adapter's stream. The tone sender was not running.

| Seen | When |
|---|---|
| `missing` | at the pull |
| "clock holdover" | 4 s later |
| "missing for 30 s: joining again, and every 30 s while it stays missing" | 28 s after the pull |
| joins failing with "Can't assign requested address" | while the cable was out: the engine's own interface had lost its address, so the pull took the laptop's link down too |
| "clock locked again", then "receiving again after 65 s" | after the cable was back, with no command and no restart |

The engine tries a missing stream again every 30 s, so up to 30 s of those 65 s may have passed after the cable was back; the moment it went back in was not recorded.

### Wi-Fi (6 GHz)

| Step | Seen |
|---|---|
| Start the engine on the Wi-Fi interface with the same patch | both subscriptions receiving three seconds after the start, timed by the stream's clock (PTP over Wi-Fi is not good enough to time a stream by) |
| Left for a minute | still receiving |

Reported delay: about 311 ms on both subscriptions.

### Not done

- Nobody listened, and no level was measured at the sound device.
- The hardware sender was not powered off, and a pull that takes down only the sender's link (leaving the engine's interface up) was not told apart from the one above.
- No third-party AES70 controller was connected. The device name was set with a hand-written OCP.1 command, the rest with `scripts/bench.py`.
- Nothing ran for longer than a few minutes.
- 2.4 GHz and 5 GHz Wi-Fi, a second switch, a network without multicast, and Linux were not tried.

### Noticed

- At start, the history lines "joining the last known description" are printed before the lines that name the device, the patch file and the AES70 address.
