# The extension's numbers

The register of every number Anyway devices use on AES70 (class indices, member IDs, roles, TXT
keys, capability and state bits, fine states, flags, codes) is now the device core's:
anyway-control's `crates/anyway-control-face/NUMBERS.md`, with its constants in `src/numbers.rs`
and `numbers.json` generated from them. Anyway Route serves that face; the routing page keeps a
copy of `numbers.json` in `page/numbers.json`, and a test keeps the copy equal to the register
of the face the engine is built with.

The rule is unchanged there: a number is taken by adding its row in the same pull request that
first uses it; a released number is never reused; a withdrawn row stays.

## AnywayRoutes (class index 7)

Anyway Route's own class, object role `Anyway Routes`, class version 1
([aes70.md](aes70.md#anywayroutes-role-anyway-routes)). Its row in the device core's register
follows; index 7 is taken by it.

| ID | Member | Class version |
|---|---|---|
| m 3.1 | ChangeEndpointChannelMap(Endpoint, Set, Clear) | 1 |

## Withdrawn: AnywayRouteSubscriptions (class index 1)

Anyway Route's own class, released under the old placeholder organisation ID FF FF FF (the
register's organisation ID is now `00 00 00`, undefined authority, AES70-1-2024 6.2.2.5.4), is
withdrawn: its index is never reused. Its members moved to AnywayDevice (class index 2, role
`Anyway Device`) and AnywayEngine (class index 3, role `Anyway Engine`) as below; GetCounters
and Counters are withdrawn for the transport object's standard counter sets. The secure-control
reservations of 3.11 and 3.12 and event 3.2 on this class were never released and are folded
into AnywayDevice (GetHistory with Source, GetMyAccess, HistoryAdded with Source).

| Was | Became |
|---|---|
| m 3.1 GetStates | AnywayDevice m 3.2 |
| m 3.2 GetHistory | AnywayDevice m 3.8 (with Source and OcaTime) |
| m 3.3 GetSendStates | AnywayDevice m 3.3 |
| m 3.4 GetDeviceStates | AnywayDevice m 3.4 |
| m 3.5 RepickSendGroup | AnywayDevice m 3.5 |
| m 3.6 GetCounters | Withdrawn: GetEndpointCounterSet on the transport object |
| m 3.7 GetStreamsSeen | AnywayEngine m 3.1 (paged) |
| m 3.8 GetEngines | AnywayEngine m 3.2 GetDevicesFound (paged, device ID, caps) |
| m 3.9 GetWebURL | AnywayEngine m 3.3 |
| m 3.10 GetClock | AnywayDevice m 3.6 |
| m 3.11 GetAlerts | AnywayEngine m 3.4 |
| m 3.12 GetHealth | AnywayEngine m 3.5 |
| m 3.13 GetClockHistory | AnywayEngine m 3.6 |
| m 3.14 GetEvents | AnywayEngine m 3.7 (paged) |
| p 3.1 States | AnywayDevice p 3.2 |
| p 3.2 SendStates | AnywayDevice p 3.3 |
| p 3.3 DeviceStates | AnywayDevice p 3.4 |
| p 3.4 Counters | Withdrawn |
| p 3.5 StreamsSeen | AnywayEngine p 3.1 (raises the generation) |
| p 3.6 Engines | AnywayEngine p 3.2 DevicesFound (raises the generation) |
| p 3.7 WebURL | AnywayEngine p 3.3 |
| p 3.8 Clock | AnywayDevice p 3.5 |
| p 3.9 Alerts | AnywayEngine p 3.4 |
| p 3.10 Health | AnywayEngine p 3.5 |
| e 3.1 HistoryAdded | AnywayDevice e 3.1 (with Source) |
| e 3.2 EventAdded | AnywayEngine e 3.1 |
| role `Anyway Route`, object 4097 | role `Anyway Device` (4097) and role `Anyway Engine` (4098) |

The rows of the withdrawn class as they were released, kept as the rule asks:

### Methods

| ID | Member | Class version | Taken by |
|---|---|---|---|
| 3.1 | GetStates | 1 | #2 |
| 3.2 | GetHistory | 1 | #2 |
| 3.3 | GetSendStates | 2 | #14 |
| 3.4 | GetDeviceStates | 2 | #14 |
| 3.5 | RepickSendGroup | 2 | #14 |
| 3.6 | GetCounters | 2 | #13 |
| 3.7 | GetStreamsSeen | 3 | #32 |
| 3.8 | GetEngines | 3 | #32 |
| 3.9 | GetWebURL | 3 | #32 |
| 3.10 | GetClock | 3 | #32 |
| 3.11 | GetAlerts | 4 | #33 |
| 3.12 | GetHealth | 4 | #33 |
| 3.13 | GetClockHistory | 4 | #33 |
| 3.14 | GetEvents | 4 | #33 |


### Properties

| ID | Member | Class version | Taken by |
|---|---|---|---|
| 3.1 | States | 1 | #2 |
| 3.2 | SendStates | 2 | #14 |
| 3.3 | DeviceStates | 2 | #14 |
| 3.4 | Counters | 2 | #13 |
| 3.5 | StreamsSeen | 3 | #32 |
| 3.6 | Engines | 3 | #32 |
| 3.7 | WebURL | 3 | #32 |
| 3.8 | Clock | 3 | #32 |
| 3.9 | Alerts | 4 | #33 |
| 3.10 | Health | 4 | #33 |


### Events

| ID | Member | Class version | Taken by |
|---|---|---|---|
| 3.1 | HistoryAdded | 1 | #2 |
| 3.2 | EventAdded | 4 | #33 |

