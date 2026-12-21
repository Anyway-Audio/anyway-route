# Listening on a phone: the relay

A phone on Wi-Fi often cannot hear a multicast stream. Many networks keep multicast off their
Wi-Fi (or a Wi-Fi access point drops it), and an iPhone app may not join a multicast group at
all without Apple's multicast entitlement. Unicast does reach it: the phone already controls an
engine over AES70 by unicast TCP. So the engine forwards the stream to the phone by unicast. It
already receives the stream on its wired port, or can, by joining its group. This needs no
router change and no setting on the network.

The phone is packet-timed: it runs no PTP and plays the stream by its packets' own timing, so
nothing of the clock is relayed.

## What the engine does

A controller asks for a relay over AES70 (AnywayEngine class version 3; numbers in
anyway-control's `NUMBERS.md`; see [aes70.md](aes70.md), "AnywayEngine"):

1. It reads the streams the engine sees, GetStreamsSeen (3.1): every stream announced by SAP
   (a Dante device's AES67 streams among them) or listed the RAVENNA way.
2. It calls **StartRelay** (3.13) with that entry's Origin, SessionID and Destination
   (`a.b.c.d:port`), an address (empty: the session's own) and a UDP port of its own, at least
   1024. The engine answers a relay ID, a lease in seconds (20) and the stream's description
   aimed at the phone: every `c=` line (session and media level) is the phone's address with no
   TTL, the media line's port is the phone's, and the `a=source-filter` and `a=rtcp` lines are
   left out. The description is the engine's writing of the announcement it read: the same
   stream (encoding, rate, channels, packet time, payload type, clock), not the announced bytes.
3. The engine joins the stream's group on its interface, unless a socket of its own already
   has. It sends each RTP datagram that arrives there on to the phone, its bytes unchanged:
   the same RTP header, sequence numbers, timestamps and payload. It does not relay RTCP.
4. The phone calls **RenewRelay** (3.14) before the lease lapses, every third of it (about
   every 7 s), and **StopRelay** (3.15) when it is done.

The relay ends, and the engine leaves the group (if nothing else of the engine holds it), when:

- its lease lapses: the phone went away, or slept;
- a controller stops it;
- its stream is no longer announced (withdrawn, timed out, or announced again at another group
  or port): the phone then sees the relay gone (the Relays property, 3.9, rises) and asks again
  for the stream as it is now announced.

Each start and end is a line in the history (`relay 3 of "Stage" to 192.0.2.77:50004
started`, `... stopped: its lease lapsed`). **GetRelays** (3.16) lists the relays running, each
with the datagrams and bytes it has forwarded, and the seconds left of its lease.

When the engine's interface goes away and comes back with the same address, the relay's group
is joined again, as a subscription's is. A group that cannot be joined is tried again every
second, and said once. An interface that comes back with another address starts the engine
again; its relays end with it, and the phone's next RenewRelay is refused, so it starts again.

## Who may relay, and where to

StartRelay, RenewRelay and StopRelay need Operate, as routing does, and go through the engine's
authorize hook. A session that may not administer the engine may aim a relay only at its own
address (the address it connected from), and renew or stop only a relay aimed there: the rule
the device core keeps for Lightweight notifications. So the engine cannot be made to send a
stream at another host. An admin may name another unicast address. A multicast, broadcast or
unspecified address, or a port below 1024, is refused.

| Refusal | Answered |
|---|---|
| Role below Operate, the hook refuses, another address from a non-admin, renewing or stopping a relay not aimed at the session's own address | PermissionDenied |
| Port below 1024; a multicast, broadcast or unspecified address; a stream the engine does not see; a relay ID not running | ParameterOutOfRange |
| An address that does not parse | BadFormat |
| An empty address from a session that has none | ParameterError |
| 16 relays running, or 4 to that address already | BufferOverflow |
| An IPv6 destination (the engine sends IPv4 only) | NotImplemented |

A StartRelay of a stream already relayed to the same address and port renews that relay and
answers its ID, so a phone may repeat it safely.

## Limits

- 16 relays at once and 4 to one address: each costs the engine one send of the stream's rate
  (a 2-channel 24-bit 48 kHz stream at 1 ms packets is 1000 datagrams a second, about 2.6 Mbit/s with their headers).
- On the Wi-Fi the stream is unicast, so each phone takes the stream's rate of airtime.
- Linux binds the relay's socket to the group, so it hears that group alone. Windows cannot bind a
  group address, so there the socket hears what any group it joined sends to that port.
- Not measured on hardware yet: how far a phone on busy Wi-Fi can keep up, and the lateness the
  hop adds (one forward, in the engine's own thread for the group).
