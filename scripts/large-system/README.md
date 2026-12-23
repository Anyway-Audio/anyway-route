# A large network, simulated

Measures a real engine (`target/release/anyway-route`, or `ANYWAY_ROUTE`) and its page on a network
of hundreds of devices that come and go. Linux only; needs Node 22, Python 3 and `ip`, and an
unprivileged user namespace: everything runs in network namespaces of its own (a bridge, and one
interface per engine), so nothing reaches this computer's networks.

    node scripts/large-system/run.mjs short      # 15 s: 100 devices come and go; exit 1 when a check fails
    node scripts/large-system/run.mjs sizes      # --devices 50,200,500,1000 --engines 2 --ads 0
    node scripts/large-system/run.mjs turnover   # --crew 300: a load-in and a load-out, twice, 20 min
    node scripts/large-system/run.mjs year       # --rounds 50 --round 90: a crew every 90 s, 80 min
    node scripts/large-system/run.mjs names      # names and addresses taken over, 2 min
    CHROME=... FIREFOX=... node scripts/large-system/run.mjs page   # --devices 500 --engines 10

What is simulated: Dante devices as Dante's own DNS-SD announces them, and AES67 senders by SAP
(devices.mjs): announcements only. The record lifetimes are RFC 6762's (120 s for addresses,
4,500 s for the rest), an assumption for real Dante devices; `--ttl` sets the first. `--engines`
starts that many real engines; `--ads` adds AES70 devices that are announced and nothing more.
`SERVE` is a page folder for the engines to serve in place of the one built in, `SCREENSHOTS` a
folder for a picture of each page, `LARGE_TEMP` where the engines keep their files.
