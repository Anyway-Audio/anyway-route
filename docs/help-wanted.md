# Help wanted

The engine has been run against one hardware sender on one small network, on a Mac, and nowhere else ([docs/hardware-test-results.md](hardware-test-results.md)). A report of any of the following, working or not, is the most useful thing you can send:

- **Linux, on hardware.** The engine has never been run on Linux against a real device (CI runs its tests there, on loopback only). Receive a stream from a hardware sender and play it; say the distribution, the kernel and the sound device.
- **Controllers other than AES70py.** Every patch so far was made with `scripts/bench.py` (AES70py) and one hand-written OCP.1 command. No other AES70 controller has patched the engine. If yours cannot see its endpoints, or a command is refused, that is the report.
- **Devices not tried.** The only sender tried is one Dante AVIO adapter in AES67 mode, which was also the PTP grandmaster. Other makers' AES67 devices and senders, other grandmasters, other switches (with and without IGMP snooping), and sample rates other than 48 kHz are untried. A hardware receiver of an engine's send has never been tried either.
- **A long run.** The longest was one hour, wired, and it held a gap of about 1.3 s that was never explained. An 8-hour soak with the dropout counts read at the end (`scripts/bench.py <interface address> counters`) has not been done.
