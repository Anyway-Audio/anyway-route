<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Chase Fiore -->

# Silent input in the NMOS status (plan)

A plan, 2026-12-22; nothing is built. It waits for a release with the live levels
(`live-levels.md`, on the branch `feat/live-levels`).

**Need.** A Sender whose input is dead sends good packets of silence, and its monitor says all is
well. BCP-008-02 leaves room to say so: a message may give details beside any status, and
"Silence detected on input SDI1" is one of its own examples ("Essence status").

**What it says.** `essenceStatus` stays **Healthy**, and `essenceStatusMessage` and
`overallStatusMessage` say "Silent: channels 1, 2 (Mic 1, Mic 2)". Silence is not a fault by
itself: a muted microphone is silent for hours, and a large site would have a warning for each.
Not measured is not silence: with no reading there is no message.

**When.** A channel is silent once its peak has stayed under -60 dBFS (`SILENT_BELOW_DBFS`, the
page's own limit) for 60 s, and not silent from the first peak above it. The message names
channels and never a time, so it is told only when the set of silent channels changes; at most one
change in 10 s, so that a gate at the limit does not flood hundreds of controllers.

**What it takes.**

1. *Measuring without a watcher.* Levels are measured only while an AES70 session watches. The
   monitors need the sends' peaks for as long as a send is on and `--nmos` is given. The cost is
   one pass over each block on the send's thread: to be measured with 16 sends of 8 channels on the
   smallest machine before it is switched on.
2. *A second reader.* Reading a peak clears it, so two readers would each miss what the other
   took. The engine reads once every 100 ms and hands the same frame to the AES70 face and to the
   NMOS reader.
3. *A message beside Healthy.* Anyway Control's `ncp::monitor` has none but "Just switched on":
   `Reading` gets a healthy value with a note. A fault's message goes before it.
4. *Tests.* The rule with made-up peaks (just under, just over, not measured, one channel of two);
   a whole engine whose card gives silence, then a tone; the AMWA suite BCP-008-02-01 again.

**Not in it.** Silence of a Receiver (its Sender's to say, and the page shows it), a wrong but loud
signal, true peak, loudness.

**For the owner.** Should a site be able to make silence a warning (`PartiallyHealthy`)? (a) no,
message only, until somebody asks [recommended]; (b) a start option for the whole engine; (c) a
setting for each send, on the page.
