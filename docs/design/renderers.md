# What every renderer must guarantee

The core (`anyway-route-core`'s `view`, and `anyway-route-app` for the apps) decides what a screen
says: its content, words, states, order, and what a press does. A renderer draws it. There are
two today, the routing page (`page/`, which the desktop app shows in its window) and the iPhone
app (SwiftUI), and there will be more. This is what a renderer has to do itself, because no core
can: it alone knows what is on the screen, and when.

A new renderer is done when each of these holds and has a test.

## 1. The press guard

Screens are drawn anew while a person aims: another controller adds a send, an engine answers, a
row slides under the finger. **A press acts only on what was there when the person aimed.**

- A control takes a press only if it stood at its place in the window for the last 800 ms
  (`view::PRESS_SETTLE_MS`), apart from the person's own scrolling. Whatever moved it counts: a
  row added above, a longer line of text, a font, the size of the window.
- A crossing also takes none within 800 ms after it went on or off, unless the person's own press
  did that.
- It is judged by what was drawn as the press began, not as it ended.
- A press held back does nothing, and says so: `view::PRESS_MOVED`. It is never carried out later.
- **Every** control is guarded, not only the matrix: buttons, links, menus, offers.
- A press by keyboard, VoiceOver or a switch names its control and aims at no place: it is judged
  by whether that control is still the same one, in the state it was announced in.

What was pressed is handed to the core with what the person saw (`act_to`: the state wanted, not
"toggle"), so that a press that comes late never does the opposite.

**Where the rule is written today: twice.**

| | The page | The core, for the phone |
|---|---|---|
| 800 ms | `PRESS_SETTLE_MS` in `page/page.mjs` | `view::PRESS_SETTLE_MS` (`crates/anyway-route-core/src/view.rs`), to Swift by `press_settle_ms()` |
| The sentence for the matrix | `MOVED` in `page/page.mjs` | `view::PRESS_MOVED`, to Swift by `press_moved()` |
| The sentence for the rest | `MOVED_PAGE` in `page/page.mjs`: "The page moved…" | `words::PAGE_MOVED` in `anyway-route-app`, for the desktop's own list; the phone says the matrix's |
| What moved | measured: `gridPlaces`, `gridMoved`, `cellUnsettled` and the look every 100 ms | worked out from the lines before and after: `view::moved`, to Swift by `moved_keys()`; `ScreenModel.swift` keeps the times |

A test in the core pins its number and its sentence; nothing compares them with the page's. Who
changes one changes both, until the page takes them from its WebAssembly module. How it is found out what moved stays each
renderer's own: a browser can measure, SwiftUI cannot.

## 2. Focus

- A redraw never moves the focus and never loses it. If the control that had it is gone, the
  focus goes to the nearest thing that is still there, never to the top of the window.
- A panel or a sheet takes the focus when it opens, keeps it while it is open, and gives it back
  to what opened it.
- Everything the pointer can do, the keyboard can do. Where the focus is can be seen, in light and
  in dark.

## 3. Names for screen readers

- Every control has a name in full words from the core: a crossing's is "from … to …, playing",
  not "button". What is told by colour or by a mark alone is told in the name too.
- Names that come from the network are shown and spoken as the core gives them
  (`view::display_name`, `view::isolated`): nothing in one can reorder or fake the text around it.
- What changes by itself and matters (a press held back, an engine lost) is announced. What only
  ticks (levels, counters, ages) is not.

## 4. No state without its age

- What is shown as now is confirmed by its device on a connection that is up. The rest says since
  when it is not known, or is a dash. A last known state may be shown greyed, with its time.
- A press shows "on" only when the engine says it is on. Until then it is under way.
- When nothing was watched (asleep, closed, no network), that is said: from when to when.
  `Shown.gap` in `anyway-route-app` is the sentence.
- A connection that is gone says nothing of the engine's sound. No renderer says it stopped.

## 5. Words

No renderer makes a sentence of its own. A text that is missing is added to the core
(`anyway-route-core`'s `view` for the screens, `anyway-route-app`'s `words` for what the apps
tell), so that every app says the same.
