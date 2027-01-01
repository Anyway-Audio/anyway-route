# Metrics

`anyway-route run --metrics <port>` serves the engine's metrics in the Prometheus text format
(version 0.0.4) at `http://<--interface address>:<port>/metrics`. It is **off unless asked for**.
`curl http://<engine>.local:<port>/metrics` shows them; a Prometheus server scrapes them; no
library is needed on either side (the engine writes the text itself).

[prometheus-alerts.yml](prometheus-alerts.yml) holds example alert rules.

## Why its own port

The web listener of `anyway-control-net` (the page's, 8080) serves a table of files fixed at
start, so `/metrics` cannot be one of its paths. The metrics are served beside it, on a port
of their own, under the same rules. A separate port also lets an installer open the metrics to a
monitoring host without opening the page, and keeps the NMOS listeners (IS-04/05) apart from both.

## Who may read them

There is no login, as for control: anyone the rules let in can read the metrics.

- **Peers**: loopback, and peers on the subnet of the address the connection arrived at (or
  link-local to link-local), as the page's `PeerFilter::LocalSubnets`. Another peer's connection is
  closed unanswered.
- **Host**: every request's `Host` must be a private, link-local or loopback address, a `.local`
  name or `localhost` (the rule against DNS rebinding), else 403. A scrape target is written as an
  address or the engine's `.local` name, not as a name from a DNS server.
- **No browser pages**: a request with an `Origin` is 403. A scraper sends none.
- **Read-only**: `GET` and `HEAD` of `/metrics` only (another method 405, another path 404).
- **Bounded**: one request per connection, its head at most 4 KiB within 5 s, at most 4
  connections at once. The figures are read under the engine's lock in one go and written after it
  is let go.

## Cost and cardinality

Every figure is one the engine already keeps (the receive counts, the send reports, the health
figures); a scrape reads them once and allocates only the text. Nothing is added to the packet
path. A patch holds at most 32 subscriptions and 16 sends, so the series are bounded: about 21
per subscription (8 of them the one-hot `state`) and 5 per send, about 45 fixed (about 800 in all at the most, under 64 KiB). Label
values are endpoint numbers or fixed sets, never free text, unless `--metrics-names` is given.

**Labels carry no private data by default.** A subscription or send is labelled by its endpoint
number (`subscription="3"`), never by its stream name, which people often write their own names
into. The PTP leader's clock identity, often made from a network card's hardware address, is left
out. `--metrics-names` adds `anyway_route_subscription_info{subscription,name}`,
`anyway_route_send_info{send,name}` and `anyway_route_clock_leader_info{leader}`, to join on.

## The metrics

Counters count since the engine started unless said, and fall to zero only at a restart (a send's
since it was last opened, so a send that reopens looks like a counter reset, which `rate()` and
`increase()` handle). A value not known (a clock offset, a headroom, the uptime when nothing set it) is left out, not written as 0; a send's counts are 0 until its first report. `anyway_route_send_packets_sent` was a gauge in earlier builds and is now the counter `anyway_route_send_packets_sent_total`: a dashboard using the old name needs the new one. A send's counts move only when the runner reports, so they step rather than climb smoothly.

### Per receive (label `subscription`)

| Metric | Type | Meaning |
|---|---|---|
| `anyway_route_subscription_packets_received_total` | counter | Packets taken from the stream |
| `anyway_route_subscription_packets_lost_total` | counter | Sequence numbers that never arrived |
| `anyway_route_subscription_packets_late_total` | counter | Packets that arrived too late to be kept |
| `anyway_route_subscription_packets_reordered_total` | counter | Packets that arrived after a later one |
| `anyway_route_subscription_packets_duplicated_total` | counter | Packets whose sequence number had already arrived (among the last 1,024) |
| `anyway_route_subscription_resyncs_total` | counter | Times the playout jumped its position to the stream's |
| `anyway_route_subscription_dropouts_total` | counter | Dropouts: audio not played for 20 ms or more while receiving |
| `anyway_route_subscription_dropout_seconds_total` | counter | Their total length |
| `anyway_route_subscription_unplayed_longest_seconds` | gauge | The longest time in which packets arrived all along and nothing of them was played, since the engine started, one that goes on included, as its passes see it (about 0.1 s apart). From 2 s on the history says it while it lasts. The first moments of a stream, until something of it is played, are in it only from 5 s on |
| `anyway_route_subscription_missing_total` | counter | Times it went missing (no packet for 2 s) |
| `anyway_route_subscription_headroom_seconds` | gauge | The tightest margin over the last 10 s: how much later packets could have come before silence was played. Negative or near 0 means late packets. Left out until a block has played |
| `anyway_route_subscription_silent` | gauge | 1 while the silence alert stands (enabled, no packet for 2 s, held 5 s) |
| `anyway_route_subscription_enabled` | gauge | 1 when enabled |
| `anyway_route_subscription_state` | gauge | Label `state`: 1 for the fine state now (disabled, missing, found, receiving, conflict, format_mismatch, no_output_device, no_outputs, held) |
| `anyway_route_subscription_grade` | gauge | 0 off, 1 OK, 2 warn, 3 fail (the page's grade) |

### Per send (label `send`)

| Metric | Type | Meaning |
|---|---|---|
| `anyway_route_send_sending` | gauge | 1 while sending |
| `anyway_route_send_packets_sent_total` | counter | Packets sent since it was last opened |
| `anyway_route_send_packets_failed_total` | counter | Packets that failed to leave |
| `anyway_route_send_packets_late_total` | counter | Packets the source had too little audio for (late sends: the capture did not deliver in time) |
| `anyway_route_send_resyncs_total` | counter | Times the send jumped its position to the clock's |

### Sound devices

A device opened directly (`--card device`), from 15 s after it was opened; a virtual card counts
none.

| Metric | Type | Meaning |
|---|---|---|
| `anyway_route_input_device_stops_total` | counter | Times the sound device's input stopped for a moment (its buffer ran over): the sends have silence there. 0 for a virtual card |
| `anyway_route_input_device_stopped_seconds_total` | counter | How long those stops were in all, about |
| `anyway_route_output_device_errors_total` | counter | Errors the sound device's output got over (its buffer ran empty, most often). 0 for a virtual card |

### Clock

| Metric | Type | Meaning |
|---|---|---|
| `anyway_route_clock_role` | gauge | Label `role` (none, leading, following, alone): 1 for the role now |
| `anyway_route_clock_locked` | gauge | 1 when the clock has a time to give (following and locked, or leading) |
| `anyway_route_clock_domain` | gauge | The PTP domain |
| `anyway_route_clock_offset_seconds` | gauge | This clock less the leader's; only when known |
| `anyway_route_clock_path_delay_seconds` | gauge | Mean path delay to the leader; only when following |
| `anyway_route_clock_jitter_seconds` | gauge | RMS scatter of the leader's Sync arrivals; only when following and locked |
| `anyway_route_clock_leader_changes_total` | counter | Changes of the leader followed |
| `anyway_route_ptp_received_total` | counter | Datagrams the PTP clock read on its two ports, before any check; while a clock runs |
| `anyway_route_ptp_messages_total` | counter | Label `type` (announce, sync, follow_up, delay_resp): messages of other clocks accepted; while a clock runs |
| `anyway_route_ptp_refused_total` | counter | Label `why` (malformed, other_domain, off_link, not_for_us): datagrams refused before the clock read them; while a clock runs |
| `anyway_route_ptp_delay_reqs_sent_total` | counter | Delay_Reqs the clock sent to the leaders it followed; while a clock runs |
| `anyway_route_ptp_delay_resps_missing_total` | counter | Of those, the ones that got no Delay_Resp within 1 s (counted 1 s after each was sent; a change of leader can add one); while a clock runs |
| `anyway_route_ptp_leader_messages_total` | counter | Label `type` (sync, announce): messages from the port of the leader followed, before any check of their content or rate; while a clock runs |
| `anyway_route_ptp_leader_interval_seconds` | gauge | Label `type` (sync, announce): the interval the leader followed states in its last message of that type; only while following, once it has been heard, and only for a logMessageInterval of -7 to 4 (127 is none stated; any other value is suspect, perhaps forged, and not shown) |
| `anyway_route_ptp_leader_sync_rate_ratio` | gauge | The Syncs from the leader followed over the last 10 s against the rate its Syncs state: 1 as stated; over 1.5 raises the `ptp_excess_traffic` alert; only once a full window was measured while following the same leader at the same stated interval, of -7 to 4 |
| `anyway_route_ptp_master_messages_total` | counter | **Deprecated**, gone after the next release: the same as `anyway_route_ptp_leader_messages_total` |
| `anyway_route_ptp_master_interval_seconds` | gauge | **Deprecated**, gone after the next release: the same as `anyway_route_ptp_leader_interval_seconds` |
| `anyway_route_ptp_master_sync_rate_ratio` | gauge | **Deprecated**, gone after the next release: the same as `anyway_route_ptp_leader_sync_rate_ratio` |
| `anyway_route_ptp_management_received_total` | counter | PTP management messages heard (not the clock's own); while a clock runs |
| `anyway_route_ptp_management_total` | counter | Label `outcome` (answered, not_supported, ignored, rate_limited): how each was taken: answered with the data, answered NOT_SUPPORTED, not answered as no answer is due, not answered for its rate; while a clock runs |
| `anyway_route_ptp_step_held_seconds` | gauge | Label `domain`: the step of the leader's time the step guard (`--ptp-max-step`) holds on that domain's clock, new minus old; only while one is held. Every running clock is read, not only the engine's own domain's |

The PTP counters are SMPTE ER 1009's detection for bad or masked Syncs and denial of service
(5.4 to 5.7): `rate(anyway_route_ptp_messages_total{type="sync"}[1m])` against the leader's stated
Sync rate (AES67's media profile default is 8 a second) shows forged or flooded Syncs, and a
rising `anyway_route_ptp_refused_total` shows traffic the clock throws away. They count from the
clock's start, so a restart of the clock resets them (Prometheus's `rate` allows for it).
`anyway_route_ptp_leader_messages_total{type="sync"}` counts only the port of the leader
followed, so its rate is the one to hold against `1 / anyway_route_ptp_leader_interval_seconds{type="sync"}`;
the engine does that itself over 10 s windows (`anyway_route_ptp_leader_sync_rate_ratio`) and
raises the `ptp_excess_traffic` alert past 1.5 times, or when any management message is refused
for its rate (ER 1009 5.8, 5.9). A rising `anyway_route_ptp_delay_resps_missing_total` against
`_delay_reqs_sent_total` is a leader that leaves its followers' requests unanswered (ER 1009
5.6).

Read `clock_locked` with `clock_role`: `role="following"` and `clock_locked == 1` is following a leader and locked; `role="following"` with `clock_locked == 0` is still settling; `role="leading"` is serving time.

### Engine

| Metric | Type | Meaning |
|---|---|---|
| `anyway_route_info` | gauge | Label `version`; always 1 |
| `anyway_route_received_audio_bytes`, `anyway_route_received_audio_limit_bytes` | gauge | The memory the received audio of all streams takes, and the most it may (`--profile`). A stream that finds no room is held (`anyway_route_subscription_state`, alert 30) |
| `anyway_route_announced_streams`, `anyway_route_announced_streams_limit` | gauge | Streams seen announced, and the most held |
| `anyway_route_devices_found`, `anyway_route_devices_found_limit` | gauge | Other devices listed, and the most |
| `anyway_route_uptime_seconds` | gauge | Seconds since the program started |
| `anyway_route_start_time_seconds` | gauge | When it started (Unix seconds). A change is a restart: `changes(anyway_route_start_time_seconds[1h])` counts them, whether the watchdog, systemd or a person restarted it. On a device with no battery clock the start time can be a stale or 1970 time that repeats, so pair it with `anyway_route_uptime_seconds` (the rules do). Uptime is monotonic and does not count a suspend |
| `anyway_route_patch_state` | gauge | Read from the patch alerts (back to ok when one clears). Label `state`: 1 for ok, recovered (read from its previous copy) or unreadable (an empty patch) |
| `anyway_route_patch_mode` | gauge | Label `mode`: 1 for normal, read_only or pinned |
| `anyway_route_alerts` | gauge | Labels `kind`, `level`: alerts raised now |
| `anyway_route_alerts_raised_total` | counter | Label `kind`: alerts raised. The kind `leader_contested` is written in both families under its **deprecated** name `master_contested` too, until after the next release: a sum over all kinds counts it twice |
| `anyway_route_healthy` | gauge | 1 when no alert of level fail is raised |

The engine keeps no count of its own restarts across runs (it holds nothing across them in
memory, and writes no state for it); the start time is the record of one.

## Alerts

The rules in [prometheus-alerts.yml](prometheus-alerts.yml) are written for a Prometheus server: the engine's own fail alerts (`anyway_route_healthy`), silence, an unlocked clock, packet loss (lost over received, 0.1 %), low headroom, an unreadable patch, a restart, send failures. They are examples: the thresholds
(0.1 % loss over 5 minutes, 0.5 ms headroom) are starting points to tune for the link. Check
them with `promtool check rules docs/prometheus-alerts.yml`.
