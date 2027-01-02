// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The page in another language (e2e.mjs, the scene "words"): chosen in Settings, kept by the browser,
// asked for by it, and back to English; names stay. Then English with an accent on every vowel, in
// which what the language files lack is seen at once: it is counted, and listed into the file
// WORDS_LEFT. And the same laid out from right to left.
import { readFileSync, writeFileSync } from "node:fs";
import { pageOf } from "./e2e-take.mjs";

const pirate = () => JSON.parse(readFileSync(new URL("../../words/en-x-pirate.json", import.meta.url), "utf8"));
const english = () => JSON.parse(readFileSync(new URL("../../words/en.json", import.meta.url), "utf8"));
const ACCENTS = { a: "á", e: "é", i: "í", o: "ó", u: "ú", A: "Á", E: "É", I: "Í", O: "Ó", U: "Ú" };
/** A sentence with its vowels accented, its places and the words of its plural left. */
export function accented(text) {
  let open = 0;
  const plural = /^\{\w+, plural,/.test(text);
  return [...text]
    .map((c) => {
      if (c === "{") open += 1;
      if (c === "}") open -= 1;
      return open === (plural ? 2 : 0) ? (ACCENTS[c] ?? c) : c;
    })
    .join("");
}

export async function otherLanguages(browser, t) {
  const { ok, until, startEngine, freePort, PAGE, SHOTS, screenshot } = t;
  const web = await freePort();
  const allow = ["--page", PAGE, "--allow-page", `http://127.0.0.1:${web}`];
  // A device by the name of a word of the page.
  const A = await startEngine("WA", allow, web, { name: "Matrix" });
  const B = await startEngine("WB", allow, await freePort(), { name: "Truck" });
  const page = pageOf(browser, t, `http://127.0.0.1:${web}/?engine=${encodeURIComponent(B.ws)}`);
  const is = (what) => browser.evaluate(what);
  const words = pirate();
  const heading = `document.querySelector('#clocks-heading').textContent`;
  const root = `(({ lang, dir }) => lang + ' ' + dir)(document.documentElement)`;
  const fetched = `performance.getEntriesByType('resource').filter((r) => /words[^/]*$/.test(r.name)).length`;
  const show = (tab) => is(`location.hash = ${JSON.stringify(tab)}`);
  const choose = async (tag) => {
    await is(`(() => { const s = document.getElementById('tongue'); s.value = ${JSON.stringify(tag)}; s.dispatchEvent(new Event('change')); })()`);
  };

  await page.open(2);
  ok((await is(root)) === "en " && (await is(heading)) === "Clocks" && (await is(fetched)) === 0, "words: English, and no language fetched");
  ok((await is(`[...document.getElementById('tongue').options].map((o) => o.text).join()`)) === "English,Pirate", "words: Settings offers the languages there are");

  await choose("en-x-pirate");
  const there = await until("Pirate", async () => (await is(heading)) === words.page_clocks, 20000).catch(() => false);
  ok(there, `words: chosen, the page is in it (${await is(heading)})`);
  ok((await is(root)) === "en-x-pirate ltr" && (await is(fetched)) === 2, `words: its tag and direction are said, its two files fetched (${await is(root)}, ${await is(fetched)})`);
  await until("the devices", () => is(`document.querySelectorAll('#matrix th.device').length === 2`), 20000);
  ok(await is(`[...document.querySelectorAll('#matrix th.device')].some((t) => /(^|\\n)Matrix/.test(t.textContent.trim()) || t.textContent.includes('Matrix'))`), "words: a device named as a word of the page keeps its name");
  if (SHOTS) await screenshot(browser, `${SHOTS}/pirate.png`);
  await browser.navigate(`http://127.0.0.1:${web}/`);
  ok(await until("Pirate again", async () => (await is(heading)) === words.page_clocks, 20000).catch(() => false), "words: kept by the browser");
  await until("the choice", () => is(`document.getElementById('tongue')?.value === 'en-x-pirate'`), 5000);
  await choose("en");
  ok(await until("English", async () => (await is(heading)) === "Clocks" && (await is(root)) === "en ", 20000).catch(() => false), "words: back to English");

  await is(`localStorage.clear()`);
  const asks = await browser.before(`Object.defineProperty(navigator, 'languages', { get: () => ['xx', 'EN-x-pirate', 'en'] })`);
  await browser.navigate(`http://127.0.0.1:${web}/`);
  ok(await until("as the browser asks", async () => (await is(heading)) === words.page_clocks, 20000).catch(() => false), "words: unchosen, the first the browser asks for that there is");

  // English with an accent, and from right to left.
  const all = Object.entries(english()).map(([, text]) => [text, accented(text)]);
  const instead = (dir) => browser.before(`{ const f = window.fetch; window.fetch = (u, ...x) => String(u).startsWith('words-') ? Promise.resolve(new Response(${JSON.stringify(JSON.stringify({ dir, decimal: ".", sentences: all }))})) : f(u, ...x); }`);
  const left = new Map();
  /** What is seen or spoken and has no accent, but for names, numbers and units. */
  const look = async (where) => {
    await new Promise((r) => setTimeout(r, 1500));
    const found = await is(`(() => {
      const out = new Set();
      const add = (s) => { for (const l of s.split('\\n')) if (/[aeiou]/i.test(l) && /[a-z]{2}/i.test(l)) out.add(l.trim()); };
      const w = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
      while (w.nextNode()) { const e = w.currentNode.parentElement; if (e.checkVisibility() && !e.closest('script,style,textarea,#tongue,.events,.history')) add(w.currentNode.data); }
      for (const e of document.querySelectorAll('[title],[aria-label],[placeholder],[alt]')) if (e.checkVisibility()) for (const a of ['title', 'aria-label', 'placeholder', 'alt']) add(e.getAttribute(a) ?? '');
      return [...out];
    })()`);
    for (const x of found) if (!left.has(x)) left.set(x, where);
  };
  const plain = await instead("ltr");
  await page.open(2);
  await until("the accents", async () => (await is(heading)) === accented("Clocks"), 20000);
  await is(`document.querySelectorAll('details').forEach((d) => (d.open = true))`);
  await look("matrix");
  await is(`document.getElementById('link-sign').click()`);
  await look("link");
  await is(`document.getElementById('link-sign').click(); document.getElementById('ready-go').click()`);
  await look("ready");
  await is(`document.getElementById('trace-close').click(); document.getElementById('sets-go').click()`);
  await look("sets");
  for (const tab of ["tree", "clocks", "networks", "alerts"]) {
    await show(tab);
    await look(tab);
  }
  await is(`document.getElementById('report-go').click()`);
  await look("report");
  await show("matrix");
  await is(`document.querySelector('#matrix th.device a, #matrix a.name, #matrix a')?.click()`);
  await look("device");
  await is(`document.querySelectorAll('details').forEach((d) => (d.open = true))`);
  await look("device, open");
  const names = /^(Matrix|Truck|Anyway Route|Anyway Stream)$/;
  const rest = [...left].filter(([x]) => !names.test(x));
  console.log(`     words: ${rest.length} texts of ${all.length} sentences' page are not in the files yet`);
  if (process.env.WORDS_LEFT) writeFileSync(process.env.WORDS_LEFT, rest.map(([x, where]) => `${where}\t${x}\n`).join(""));
  await plain();

  const mirrored = await instead("rtl");
  await page.open(2);
  ok(await until("from right to left", async () => (await is(root)).endsWith(" rtl") && (await is(heading)) === accented("Clocks"), 20000).catch(() => false), "words: a language from right to left turns the page");
  if (SHOTS) await screenshot(browser, `${SHOTS}/mirrored.png`);
  await mirrored();
  await asks();
  await is(`localStorage.clear()`);
  ok(browser.errors.length === 0, `words: no script errors${browser.errors.length ? `: ${browser.errors.join("; ")}` : ""}`);
  A.child.kill();
  B.child.kill();
}
