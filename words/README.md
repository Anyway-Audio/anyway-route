# The sentences, and their languages

Everything a person reads from the engine by number is written here: all alerts, as GetAlertDetails sends them. What the screens say of themselves is here too: those keys begin with `dante_`, `page_` and `app_`, and have no number, as no engine sends them. The core's views and the page's files hold their English where it is used, letter for letter (a few take it from `words/screen.rs`); `inline.txt` counts what looks like a sentence there and is not here, and may only fall. Those that stand in `page/index.html` name their key there (`data-word`), and `page/tests/words.test.mjs` compares the two.

| File | What it is |
|---|---|
| `en.json` | The English, the source of all others. Only we write it. |
| `about.json` | For each sentence: its number, a note for translators, its places with an example, and what stays letter for letter in every language (`keep`). |
| `en-x-pirate.json` | Pirate, ours too. It never goes to a translator. |
| `de.json`, `ja.json` ... | A language a file, with only what is translated. What is missing shows in English. |
| `es.json`, `fr.json` | What two countries share. `es-MX.json`, `es-ES.json`, `fr-CA.json` and `fr-FR.json` hold only what differs. |
| `sent.txt` | The numbers engines send, and the kinds of their details. Lines are added, never changed. Before its first release a wrong line may be taken out by hand. |
| `inline.txt` | How many texts of each of the page's sources are in no language file. Written for you. |
| `seen/` | Which English each translation was made from. Written for you; never sent to anybody. |

**After any change here, run `scripts/words.sh`.** It checks everything, says in words what is wrong, and writes what is
made from these files. Then `scripts/page.sh --embed`, as after any change in the core, and commit all of it. Nothing
needs a network.

## A sentence

- `{name}` is a place. How its value is written, unit included, stands in `about.json` (`how`), not in the sentence.
- Where a number changes the grammar, one plural goes around the **whole** sentence:
  `{count, plural, one {{count} step} other {{count} steps}}`. How many entries a list has is there too: `{clocks_count}`.
- Write whole sentences. Two different meanings are two sentences.
- Write `’`, not `'`, before a brace.

**To change the English**, change it in `en.json`. Every translation of it then shows in English until it is translated
again. If a translation still says the same (you corrected a spelling), say so: `scripts/words.sh same all KEY`. If the
*meaning* changes, make a new key and a new number instead.

**To add a sentence**, add it to `en.json` and `about.json` with the next free number, and to Pirate if you can. An alert's
text is made with `entry!` as any line is: where its words are a sentence here, its number and details go out by
themselves (`crates/anyway-route-core/src/words/parts.rs`). A line put into another is a sentence of its own. The places
stand in `about.json` in the order of the English; one that stands there twice says `"again": true`. A test fails for an
alert whose words are not here. Only the clock's alerts have constructors in `crates/anyway-route-core/src/words.rs`. The kinds of a place are `name`, `literal` (an identity or address), `count`,
`duration` (nanoseconds; `how` is `ms1`, `us0`, `s0`, `min0` or `len`) and `decimal` (thousandths; `d1` or `d`). An example in square
brackets makes the place a list. Once a release has answered GetAlertDetails, a number's places, their order and kind
never change.

**A sentence of the page** goes where it is used, in English, and here under a key `page_...` with a note. `scripts/words.sh`
refuses a new one that is not here, and `scripts/words.sh inline` lists all that are not. Two that are the same in English
have one translation on a screen, as a screen finds a sentence by its English: word them apart if they mean different things.

**To change Pirate or any translation by hand**, change it in its file. It then counts as made from today's English.

## A language

The thirteen we plan for are known already (`LANGUAGES` in `crates/anyway-route-core/src/words/reader.rs`, with how each
counts and writes numbers): make its file and it is in. Another one needs a line there first.

For the page to offer it: its own name in `TONGUES` (`page/page.mjs`), its file in `NAMES` (`scripts/page.sh`) and in
`EMBEDDED` (`tools/anyway-route-cli/src/page.rs`). A test says which is missing. The browser fetches it only when it is
chosen in Settings, or is the first the browser asks for that there is.

    scripts/words.sh export de de.xlf      # XLIFF 1.2, for any translator or program
    scripts/words.sh import de de.xlf      # what came back, or the JSON file of a platform

An import takes what is right, names what is not and why, and leaves that out. If the English has changed since a JSON
file went out, name the `en.json` they had: `scripts/words.sh import de de.json their-en.json` (XLIFF says it itself).

Pirate is a joke in its tone only: in an alert every fact, name, number and what to press stays exact.
