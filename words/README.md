# The sentences, and their languages

Everything a person reads from the engine by number is written here; so far that is the clock's alerts, and that a stream is still heard. The words of the page's panel **Dante** and what the routing page says around its matrix are here too: their keys begin with `dante_` and `page_`, those of the apps with `app_`, they have no number, as no engine sends them, and they go to `words/screen.rs` of the core. They have plain places so far, and no plural. Those that stand in `page/index.html` name their key there (`data-word`), and `page/tests/words.test.mjs` compares the two.

| File | What it is |
|---|---|
| `en.json` | The English, the source of all others. Only we write it. |
| `about.json` | For each sentence: its number, a note for translators, its places with an example, and what stays letter for letter in every language (`keep`). |
| `en-x-pirate.json` | Pirate, ours too. It never goes to a translator. |
| `de.json`, `ja.json` ... | A language a file, with only what is translated. What is missing shows in English. |
| `es.json`, `fr.json` | What two countries share. `es-MX.json`, `es-ES.json`, `fr-CA.json` and `fr-FR.json` hold only what differs. |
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

**To add a sentence**, add it to `en.json`, `about.json` with the next free number, and Pirate; then a constructor in
`crates/anyway-route-core/src/words.rs`. The kinds of a place are `name`, `literal` (an identity or address), `count`,
`duration` (nanoseconds; `how` is `ms1`, `us0`, `s0` or `min0`) and `decimal` (thousandths; `d1`). An example in square
brackets makes the place a list. Once a release has answered GetAlertDetails, a number's places, their order and kind
never change.

**To change Pirate or any translation by hand**, change it in its file. It then counts as made from today's English.

## A language

The thirteen we plan for are known already (`LANGUAGES` in `crates/anyway-route-core/src/words/reader.rs`, with how each
counts and writes numbers): make its file and it is in. Another one needs a line there first.

    scripts/words.sh export de de.xlf      # XLIFF 1.2, for any translator or program
    scripts/words.sh import de de.xlf      # what came back, or the JSON file of a platform

An import takes what is right, names what is not and why, and leaves that out. If the English has changed since a JSON
file went out, name the `en.json` they had: `scripts/words.sh import de de.json their-en.json` (XLIFF says it itself).

Pirate is a joke in its tone only: in an alert every fact, name, number and what to press stays exact.
