# How the routing page is delivered

Backlog F-2026-12-22-pagesplit and F40. Written 2026-12-22, with the change it describes.

The page is `index.html`, `page.css`, `page.mjs`, an icon, and one WebAssembly module with its
wasm-bindgen glue. The module is held to 350,000 bytes at `gzip -9` (`scripts/page.sh`,
`wasm_gzip_max`), a budget that is not raised. Before this change the module weighed 346,522
bytes, every engine carried the page twice (plain and gzipped, about 1.8 MB), a browser fetched
all of it again at every open, and an engine could not run its WebSocket without the page.

## 1. What the module is made of

Measured with twiggy 0.8.0 on the module as rustc links it (`wasm-release`, before wasm-bindgen),
at the base of this change. That module is 1,743,715 bytes, of which 590,713 are names and
wasm-bindgen's own sections that are not shipped. The rest, 1,153,002 bytes, becomes the
1,056,117 bytes shipped (346,522 gzipped). The shares below are of the 1,153,002.

**By crate.** A function is counted under the first crate in its name, so the standard
library's generic code made for our types (a `BTreeMap<String, Subscription>`, say) is under
`alloc` or `core`, not under the crate that asked for it.

| Part | Bytes | Share |
|---|---:|---:|
| `alloc` (collections, strings, vectors, as instantiated) | 296,343 | 25.7% |
| Data (`.rodata`: tables, texts, the OCP.1 class tables) | 207,458 | 18.0% |
| `core` (formatting, float printing, iterators, Unicode) | 181,063 | 15.7% |
| `anyway-route-core` (the views) | 139,510 | 12.1% |
| `anyway-control-client` (the mirror, the connection) | 85,158 | 7.4% |
| `anyway-route-page` (the snapshot reader, the JSON exports) | 63,145 | 5.5% |
| `anyway-control-ocp1` | 36,015 | 3.1% |
| `anyway-control-web` | 29,869 | 2.6% |
| `serde_json`, `serde_core` | 38,663 | 3.4% |
| `wasm-bindgen` and its glue | 21,292 | 1.8% |
| Types, tables, exports | 13,230 | 1.1% |
| `dlmalloc` | 7,766 | 0.7% |
| Everything else | 33,490 | 2.9% |

**By family** (these overlap with the table above and with each other):

| Family | Bytes |
|---|---:|
| `BTreeMap` and `BTreeSet` code, every instantiation | 164,232 |
| serde and serde_json | 66,600 |
| Formatting and float printing | 40,383 |
| The OCP.1 codec | 37,172 |
| `view::clocks` | 21,933 |
| anyway-control-client's JSON | 20,290 |
| `view::matrix` | 17,067 |
| `view::trace_view` and `view::trace` | 26,405 |
| `view::tree` | 13,759 |
| `view::device_page` | 11,841 |
| Drop glue | 10,963 |
| `view::lock` | 8,577 |
| Unicode tables and case | 7,781 |

**By export: what only it reaches** (twiggy's dominator tree; removing the export would remove
this much):

| Export | Bytes |
|---|---:|
| `RouteView::new` (reading the peers) | 40,060 |
| `RouteView::tree` | 28,431 |
| `RouteView::devicePage` | 27,246 |
| `RouteView::traceView` | 23,019 |
| `Engine::objects` | 18,728 |
| `RouteView::clocks` (with the ranking and alarms it shares with the alerts) | about 22,000 |
| `locationSuggest`, `locationQuestion`, `locationParse` | about 13,000 |

**What this says.** Nine tenths of the module is shared: the standard library's collections,
formatting, the AES70 client and the model every screen reads. The screens that are rarely
opened reach about 100 KB of their own, under a tenth. So splitting by screen can win about
30 KB gzipped and no more. The larger weights (the `BTreeMap` instantiations, the data) are not
a screen's; they need a change to the core's model (BACKLOG B24's "next lever"), not a split.

## 2. The split

### What was considered

| Way | What it gives | Why not, or why |
|---|---|---|
| A second `cdylib` for the rare screens | Works with wasm-bindgen as it is | Each module has its own memory, allocator, `std`, serde and model reader. The second would carry the shared nine tenths again (roughly 100 KB gzipped or more) to move 30 KB, and the model would be read twice. **No.** |
| Split the JavaScript (`page.mjs`, 64 KB gzipped) with `import()` | No tool needed | It is outside the module's budget, and the screens' drawing code is interleaved with the first view's. Worth doing later; it does not help the budget. |
| **One module split after linking** (Binaryen's `wasm-split`) | The two parts share one memory, one table and one allocator; nothing is duplicated | A new build tool, pinned. **Chosen.** |
| Shrink the shared code (sorted vectors for maps, fewer generic instantiations) | The only way to a much smaller module | A core model refactor with behaviour risk. Not this change. |

### How it works

`scripts/page.sh` builds one module as before and runs wasm-bindgen on it (the names are kept
at this step). Then, with Binaryen 133:

1. `wasm-metadce` is given a graph whose root reaches every export **except** those named in
   `REST_EXPORTS`. What it keeps is exactly what the first load can reach: by calls, through the
   function table, and by reference. This is Binaryen's own analysis, not a list kept by hand.
2. Every function it did not keep is named to `wasm-split --split-funcs`, which moves them to a
   second module, `anyway_control_web_rest.wasm`. The first module keeps the name
   `anyway_control_web_bg.wasm`, so wasm-bindgen's glue loads it unchanged.
3. `--no-placeholders`: the first module imports nothing new. The exports of `REST_EXPORTS`
   stay exported from it, as stubs that call through a table whose slots are empty until the
   second module is instantiated.

The second module imports the first's memory, tables, stack pointer and the functions it needs
(namespace `first`), and fills the six slots when it is instantiated:

```js
const first = await glue.default();                       // the first load
await WebAssembly.instantiateStreaming(fetch("anyway_control_web_rest.wasm"), { first });
```

**What is in the second part** (`REST_EXPORTS`): the device page (`RouteView::devicePage`), the
trace (`RouteView::traceView`), the signal tree (`RouteView::tree`), the list, view and order of
the Dante output blocks (`RouteView::danteOut`, `blockView`, `blockOrder`), the list of what waits
for TAKE (`Lock::list`), the "Ready check" (`Lock::ready`), and the Location field's editing (`locationParse`, `locationQuestion`,
`locationSuggest`). 374 functions.

**What stays in the first load, and why.** The matrix is the first view (the tree, a tab of its
own, was with it until 2026-12-26). The
clocks and the alerts are computed on every draw (`buildView`): the alert count is on the first
view, and the leader alarms settle over time from the first draw. Moving them would change what
the page shows, so they stay.

### Sizes

| | Raw | gzip -9 |
|---|---:|---:|
| Before: one module (main at edfa539) | 1,056,224 | 346,569 |
| First load (`anyway_control_web_bg.wasm`) | 990,569 | 324,203 |
| On demand (`anyway_control_web_rest.wasm`) | 85,264 | 27,568 |
| Both | 1,075,833 | 351,771 |

The split costs 5,202 bytes in all (the exports and imports between the parts, named by the
build: see "One build" below) and frees 22,366 in the first load. (The ID is in the names, so these move by a few bytes from one build to the next.)

### Budgets (`scripts/page.sh --check`, run by CI)

Since 0.1.0-beta.6 (section 5) they are 327,000 and 354,000 bytes, gzipped with zopfli. Before:

- **First load: 350,000 bytes** gzip -9, `wasm_gzip_max`, unchanged. Headroom is now 25,797.
- **Both parts: 400,000 bytes** gzip -9, `wasm_total_gzip_max`, new. Without it a split would
  hide growth: code could pile up in the part loaded later. Both now weigh 351,771.

### When the second part loads, and what can go wrong

The page loads it the first time a trace or an engine's device page is opened (`needRest` in
`page.mjs`), or 3 s after the first load (`REST_AFTER_MS`), whichever comes first; once. The
view (the device page, or the trace's panel or sheet) says "Loading" until it is there, then
draws.

Why not only when a screen is opened: a page outlives the engine that served it. It goes on
showing and routing the other engines over their own WebSockets, and with the serving engine
gone nothing more can be fetched. Loaded only on demand, a page whose host had just died could
no longer open a trace or a device, which it can today. (Seen in the end-to-end test when a
serving engine went away under load.) So the second part is out of the first load, which is
what the budget and the first paint are about, but it follows within seconds. The cost is that
each open still fetches both parts, until the ETag below makes the second fetch a 304. A load that fails is
said ("This view could not be loaded (HTTP 503). Trying again.") and tried again no sooner than
5 s later. The load the page starts by itself is tried again by itself: 5 s after it failed,
then 10, 20, 40 and every 60 s (`preloadRest`), so a page whose fetch failed once still has
every screen before its host goes. A fetch that has not ended in 20 s (`REST_FETCH_MS`) has
failed (an `AbortController` and a timer: `AbortSignal.timeout` is not in Safari 15).

### One build

The two parts share one memory and one function table, so a second part linked to the first of
another build would run on data laid out otherwise: wrong text at best. That can be asked for:
the engine is updated between the page's load and the fetch of the second part (3 s, or longer
after a fetch that failed). And `wasm-split` names what the parts exchange by number, which
any two builds' parts would match.

So each build has an ID: 16 hex digits of the SHA-256 of what the page is made from (its
sources, the glue, the module before the split) and of how it is split (Binaryen's release, the
list of functions moved), worked out by `scripts/page.sh`. It is in:

- the names the first part exports to the second (`__rest_<id>_…`) and the name the second
  imports them under (`first-<id>`), so parts of two builds do not link (a
  `WebAssembly.LinkError`, before any of the second part has run);
- `page.mjs` (`PAGE_ID`; empty in the source), `index.html` (`<meta name="anyway-page">`) and
  the last line of the glue (`anyway_control_web.js`).

The page checks before anything of the module runs: the glue must carry this build's ID
(`glueFault`), asked before the module is fetched; the first part is compiled by the page, and
must export this build's names (`pairFault`) before the page gives it to the glue to
instantiate; the second part, compiled, must import only from this build's first, or it is not
instantiated. A mismatch at the glue or the first part starts nothing. Either way the page says "This page's files are from
two versions of the engine. Reload the page.", above its tabs with the Reload button and in the
view asked for, and does not try again. `page/tests/rest.test.mjs` makes a second part of
another build (the same bytes under another ID) and checks the refusal, that it does not link
even when given the name it asks for, and that the first part works on afterwards.

`page.css` and `index.html` of another build than `page.mjs` are not refused (they run no
code of the module); `/version.json` then says the page is not the engine's, as for any page
out of date.

Calling one of the six exports before the second part is instantiated traps (a
`WebAssembly.RuntimeError`), and the module goes on working afterwards. Each call site asks
`needRest` first. Three things hold the two lists together:

- `page/tests/rest.test.mjs` fails if `REST_EXPORTS` in `page.mjs` and in `scripts/page.sh`
  differ; it draws the first view with only the first part loaded, checks that the six trap,
  then loads the rest and checks that they answer.
- `page/tests/e2e.mjs` (Chrome and Firefox) checks that the second part is fetched after the
  first load has ended, and once, and that the page, its `index.html` and `/version.json` name
  one build.
- `scripts/page.sh` fails if an export named in `REST_EXPORTS` does not exist, if nothing would
  be moved, or if `wasm-split` says anything at all.

Node's tests instantiate both parts at once (`page/tests/core.mjs`).

### The build tool

Binaryen is Apache-2.0 and is run as a tool; none of it is in the page. `scripts/binaryen.sh`
fetches release `version_133` for Linux (x86_64, aarch64) or macOS (arm64, x86_64), checks
the archive's SHA-256, unpacks it under a temporary name and moves it into place whole.
`page.sh` takes a copy (the cached one, or one on the PATH) only when each tool in it has the
release's SHA-256 (`scripts/binaryen.sh --verify`): a copy that prints the right version may
still be another build, and another build may give other bytes. `BINARYEN_BIN` names a build
of one's own, taken by its version and said. If the release is ever gone from GitHub: building
the engine needs none of this (the page built is checked in); to build the page, build Binaryen
from its source at the tag `version_133`, name it in `BINARYEN_BIN`, and compare with
`scripts/page.sh --check`. Built twice on one machine the two parts are byte for byte the same. That the
macOS build of Binaryen gives the same bytes as the Linux one is **not verified**; CI (Linux)
is the reference.

Browsers: the second part uses more than one table (the reference types proposal), which
Chrome 96, Firefox 79 and Safari 15 have by their makers' tables. Tested here in Chrome 159
and Firefox 162 (the end-to-end test); Safari is **not verified**. The module already needed
bulk memory.

## 3. F40: what the engine carries and serves

| | Before | Now |
|---|---|---|
| Page bytes built into the program | 1,808,415 (each file plain and gzipped) | 450,026 (gzipped; `index.html` plain too) |
| Built without a page | not possible | `--no-default-features` (the feature `page`) |
| Engine with the WebSocket and no page | not possible | `--no-page` |
| Engine whose page is elsewhere | not possible | `--page-at <url>` |
| What the engine says it serves | nothing | `/version.json` |
| A file the browser holds | sent again at every open | `ETag` and 304: needs Anyway Control's next release (below) |

**Gzipped only.** Every browser takes gzip. A client that does not (curl without
`--compressed`, a health check) is answered 406 for every file but `index.html`, which is kept
plain as well (11,384 bytes) so that `GET /` answers anyone.

**`--no-page`.** The web port stays, for AES70 over WebSocket from the pages other engines
serve; no file is served (404). The engine does not stand for `anyway.local` (the name is a
page's), does not announce itself as a page host (capability bit PAGE_HOST), says no page of its own (the extension's WebURL is empty, so its device page links
none), and its start line says so. Which pages may open its WebSocket is unchanged: those
of the engines it finds by DNS-SD, and `--allow-page` origins.

**`--page-at <url>`.** As `--no-page`, and the engine names where its page is: `GET /` answers
one small page that goes there (a link and a refresh, no script), the WebURL is that address,
and that page's origin may open the WebSocket (as `--allow-page` would, for this run). The
address must be `http://host[:port]` with a path of plain characters. An address off the local
network is warned of at start, as `--allow-page` warns. The engine's own address (its web
port at the address it serves; at `localhost` or a name under it when that is loopback; at
the computer's name, bare, with `.local` or as anyway-dns names it with `-mdns` after it; and
for an engine on every interface, at `0.0.0.0` and any loopback address) is refused at start:
the page there would be the one that sends the browser there.

**`/version.json`** is `{"engine": "<version>", "page": "<id>"}`: the program's version and
the ID of the page it serves, the built-in page's or a `--page` folder's: the build's ID above,
read from `index.html` (for a page that carries none, a hash of its files, FNV-1a, 64 bits).
The page reads it when it loads and again each time the engine that served it comes back after
being away, and compares it with its own ID (`PAGE_ID`), not with what it was told first: a
page loaded while the engine was being updated is said at once. If they differ, the page says
so above its tabs, with a Reload button: "The engine serving this page is now 0.1.0-beta.4
(this page is from 0.1.0-beta.3). Reload the page." (without the versions when the page never
saw its own engine's). Nothing is reloaded by itself: a change under way is the
person's to finish. A host that serves no such file (an older engine, a static host) is not
checked. The check is of the page against the engine that serves it; a page driving an older
engine elsewhere is BACKLOG F43.

**ETag and 304.** The listener is anyway-control-net's, so the change is there (Anyway Control,
pull request 81): each file is sent with a strong `ETag` of its bytes, and a request
that names it in `If-None-Match` is answered 304 with no body. Answers stay
`Cache-Control: no-cache`, so the browser asks each time and gets a few hundred bytes for a
file it holds. Route needs no code for it: it arrives with the pin to Anyway Control's next
release. Until then every open fetches the first load again.

## 4. Not done here

- **Long caching** (`Cache-Control: immutable` under names that carry a hash) would save the
  304 round trips as well. It needs the names in `index.html` and in the glue rewritten at
  build, and the listener to send another `Cache-Control` for those paths.
- **`page.mjs`** (66,933 bytes gzipped) is in the first load and has no budget. Its device
  page and trace drawing can move to a module imported on demand.
- **Allowed origins that are kept** across restarts (the constrained-devices review, 6.2 item
  13): `--page-at` and `--allow-page` are for one run, so a small engine's service file names
  them.
- **The shared nine tenths.** See section 1.

## 5. Lighter without less in it (2026-12-23)

Measured on 0.1.0-beta.5's page; gzipped, first load.

| | Bytes |
|---|---:|
| Before | 347,566 |
| Functions of one body kept once, all written in the order of their names; gzipped with zopfli | 314,964 |

- **The order.** gzip looks back 32 KB, so functions of one kind weigh less side by side (5 %).
  `scripts/page.sh` has Binaryen's `wasm-opt` do it before the split. Not `-O` or `-Oz`: they make
  the module 11 % smaller, and its gzipped copy 38,000 bytes heavier, as they inline.
- **zopfli** (`tools/page-gzip`, the crate's version and checksum in `Cargo.lock`) writes gzip as
  any other, 4 % smaller than `gzip -9`, and the same bytes on every Linux machine (glibc and musl; a Mac is
  not tried: zopfli weighs with the system's own `log2`). So `--check` compares
  the gzipped copies byte for byte too.
- **No comments** (2026-12-26): `page.mjs` is written without them, by the same tool. A test compares
  the page built in with the source as that tool leaves it.
- **Tried, and not better:** `opt-level = "s"` (35,500 heavier); moving more screens to the second
  part (at most 39,400 less at first, 1,200 more in all, and each press would wait for it).
- **Left:** the tables of the AES70 classes our devices do not have (21,500; backlog
  F-2026-12-23-pageclasses), and the standard library built for size without panic texts (about
  19,000, with unstable compiler flags).
