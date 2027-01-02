// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore
// Its comments are in the source: page/page.mjs.
const SAID = ["title", "aria-label", "placeholder", "alt"];
const KEPT = 20000;
export function namesIn(data, out = new Set(), named = false) {
  if (typeof data === "string") {
    if (named && data) out.add(data.trim());
  } else if (Array.isArray(data)) for (const x of data) namesIn(x, out, named);
  else if (data instanceof Map) for (const x of data.values()) namesIn(x, out, named);
  else if (data && typeof data === "object") {
    for (const [key, x] of Object.entries(data)) namesIn(x, out, /(name|names|label|labels|location|stream)$/i.test(key));
  }
  return out;
}
const MEASURED = /(?<![\d.])(\d+)\.(\d+)(?= (?:ms|µs|ns|s|min|h|dB|dBFS|ppm|ppb|kHz|%)(?!\p{L}))/gu;
export function told(one, t, decimal = ".") {
  const apart = (between, each) => t.split(between).map(each).join(between);
  if (t.includes("\n")) return apart("\n", (x) => told(one, x, decimal));
  if (t.startsWith("· ")) return `· ${told(one, t.slice(2), decimal)}`;
  let own = one(t);
  if (own === t && t.includes(" · ")) own = apart(" · ", one);
  return decimal === "." ? own : own.replace(MEASURED, `$1${decimal}$2`);
}
export const flat = (sentences) => sentences.map((s) => s.join("\0")).join("\0");
export function speak(core, tag, file, root) {
  const sentences = flat(file.sentences);
  core.wordsTake(tag, sentences, "");
  const kept = new Map();
  const made = new Set();
  let named = "";
  const say = (t) => {
    if (typeof t !== "string" || made.has(t) || !/\p{L}/u.test(t)) return t;
    let own = kept.get(t);
    if (own === undefined) {
      const words = t.trim();
      const at = t.indexOf(words);
      own = t.slice(0, at) + told(core.wordsSay, words, file.decimal) + t.slice(at + words.length);
      if (kept.size >= KEPT) {
        kept.clear();
        made.clear();
      }
      kept.set(t, own);
      if (own !== t) made.add(own);
    }
    return own;
  };
  const text = (n) => {
    const own = say(n.data);
    if (own !== n.data) n.data = own;
  };
  const attribute = (e, name) => {
    const v = e.getAttribute(name);
    const own = v && say(v);
    if (own && own !== v) e.setAttribute(name, own);
  };
  const walk = (n) => {
    if (n.nodeType === 3) return text(n);
    if (n.nodeType !== 1) return;
    for (const name of SAID) if (n.hasAttribute(name)) attribute(n, name);
    if (!/^(SCRIPT|STYLE|TEXTAREA)$/.test(n.tagName)) for (const c of n.childNodes) walk(c);
  };
  root.documentElement.lang = tag;
  root.documentElement.dir = file.dir;
  walk(root.documentElement);
  new MutationObserver((all) => {
    for (const m of all) {
      if (m.type === "attributes") attribute(m.target, m.attributeName);
      else if (m.type === "characterData") text(m.target);
      else for (const n of m.addedNodes) walk(n);
    }
  }).observe(root.documentElement, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: SAID });
  const names = (data) => {
    const now = [...namesIn(data)].sort().join("\0");
    if (now === named) return;
    named = now;
    core.wordsTake(tag, sentences, now);
    kept.clear();
  };
  return { say, names };
}
