// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The app's own page: shown while there is no engine's page to show. The shell calls __show with
// what there is; a wish of the person's goes back as a link the shell reads and does not follow
// (src/guard.rs), with this visit's token. What it has to hold to: docs/design/renderers.md.
const token = location.hash.slice(1);
const by = (id) => document.getElementById(id);
const text = (node, t) => {
  if (node.textContent !== t) node.textContent = t;
};

const ask = (what, value) => {
  location.href = `/do?${new URLSearchParams({ token, [what]: value })}`;
};

// --- the press guard: a press by pointer counts on what stood at its place for SETTLE ms

const SETTLE = 800;
let settle = { ms: SETTLE, moved: "" };
/** Where each control stood when last looked at, and since when. */
const places = new Map();
function look() {
  const now = performance.now();
  for (const b of document.querySelectorAll("button")) {
    const r = b.getBoundingClientRect();
    const at = `${Math.round(r.x)} ${Math.round(r.y)} ${Math.round(r.width)} ${Math.round(r.height)}`;
    const was = places.get(b);
    // The first look at a page says nothing of how long it stood: it counts from here.
    if (was?.at !== at) places.set(b, { at, since: now });
  }
  for (const b of places.keys()) if (!b.isConnected) places.delete(b);
}
// Scrolling is the person's own, and moves what they aim at with their knowledge.
addEventListener("scroll", () => {
  const since = new Map([...places].map(([b, p]) => [b, p.since]));
  look();
  for (const [b, p] of places) p.since = since.get(b) ?? p.since;
}, { passive: true });
addEventListener("resize", look);
setInterval(look, 250);

/** The control the pointer went down on, when it had just come there. */
let unsettled = null;
addEventListener("pointerdown", (e) => {
  look();
  const b = e.target.closest("button");
  unsettled = b && performance.now() - places.get(b).since < settle.ms ? b : null;
}, true);
addEventListener("click", (e) => {
  const b = e.target.closest("button");
  // No pointer (a key, a screen reader): it names its control, and aims at no place.
  if (!b || e.detail === 0 || b !== unsettled) return;
  unsettled = null;
  e.preventDefault();
  e.stopPropagation();
  text(by("error"), settle.moved);
}, true);

// --- the list, each row kept as long as its engine is there

const rows = new Map();
function row(id) {
  const li = document.createElement("li");
  const open = Object.assign(document.createElement("button"), { type: "button" });
  open.dataset.id = id;
  const name = document.createElement("span");
  const state = document.createElement("span");
  open.append(name, state);
  open.addEventListener("click", () => ask("choose", id));
  const forget = Object.assign(document.createElement("button"), { type: "button", className: "forget" });
  forget.addEventListener("click", () => ask("forget", id));
  li.append(open, forget);
  return { li, open, name, state, forget };
}
function engines(list, forget) {
  const had = [...by("engines").children];
  const focused = had.findIndex((li) => li.contains(document.activeElement));
  for (const [id, r] of rows) {
    if (list.some((e) => e.id === id)) continue;
    r.li.remove();
    rows.delete(id);
  }
  list.forEach((e, i) => {
    if (!rows.has(e.id)) rows.set(e.id, row(e.id));
    const r = rows.get(e.id);
    text(r.name, e.name);
    text(r.state, e.state);
    r.state.className = e.ok ? "state" : "state bad";
    r.forget.hidden = !e.forget;
    text(r.forget, forget.one);
    r.forget.setAttribute("aria-label", `${forget.one} ${e.name}`);
    const there = by("engines").children[i];
    if (there !== r.li) by("engines").insertBefore(r.li, there ?? null);
  });
  // The row that had the focus is gone: the nearest one has it.
  if (focused >= 0 && document.activeElement === document.body) {
    const near = by("engines").children[Math.min(focused, list.length - 1)];
    (near?.querySelector("button") ?? by("address")).focus();
  }
}

// --- letting go of all that do not answer: asked first, with their number

let lost = 0;
/** The number of the list of them: another engine lost, or one back, is another list. */
let list = 0;
let asking = false;
function forgetting(f) {
  // Another list is another question: the one open is closed, never answered for it.
  const closed = asking && f.list !== list;
  if (closed) asking = false;
  lost = f.lost;
  list = f.list;
  const had = by("forget-ask").contains(document.activeElement);
  text(by("forget-all"), f.all);
  text(by("forget-question"), f.ask);
  text(by("forget-yes"), f.one);
  text(by("forget-no"), f.keep);
  by("forget-lost").hidden = asking || lost < 2;
  by("forget-ask").hidden = !asking;
  if (closed && had) (lost < 2 ? by("address") : by("forget-all")).focus();
}
const askLost = (yes) => {
  asking = yes;
  by("forget-lost").hidden = yes;
  by("forget-ask").hidden = !yes;
  by(yes ? "forget-no" : "forget-all").focus();
  look();
};
by("forget-all").addEventListener("click", () => askLost(true));
by("forget-no").addEventListener("click", () => askLost(false));
by("forget-yes").addEventListener("click", () => {
  askLost(false);
  ask("forget-lost", list);
});

by("alerts-press").addEventListener("click", () => ask("alerts", "yes"));
by("alerts-not").addEventListener("click", () => ask("alerts", "no"));
function alerts(a) {
  const had = by("alerts").contains(document.activeElement);
  by("alerts").hidden = !a;
  text(by("alerts-said"), a?.said ?? "");
  by("alerts-said").className = a?.bad ? "bad" : "";
  for (const [id, words] of [["alerts-press", a?.press], ["alerts-not", a?.not]]) {
    by(id).hidden = !words;
    text(by(id), words ?? "");
  }
  // The button that had the focus is gone.
  if (had && document.activeElement?.closest("#alerts[hidden], #alerts [hidden]")) (a?.press ? by("alerts-press") : by("address")).focus();
}

// --- the clocks: the core's page as it is, every word of it

by("tab-engines").addEventListener("click", () => ask("clocks", "no"));
by("tab-clocks").addEventListener("click", () => ask("clocks", "yes"));

const made = (tag, className, t) => Object.assign(document.createElement(tag), { className, textContent: t });
/** A heading over rows, each a name with its state under it, and how far off it is at the end. */
function part(heading, rows, off = "") {
  const section = document.createElement("section");
  const top = made("h3", "over", "");
  top.append(made("span", "", heading), made("span", "", off));
  const ul = document.createElement("ul");
  for (const r of rows) {
    const li = made("li", r.problem ? "clock bad" : "clock", "");
    const who = document.createElement("div");
    who.append(made("strong", "", r.name));
    if (r.state) who.append(made("p", "state", r.state));
    li.append(who, made("span", "off", r.off));
    ul.append(li);
  }
  section.append(top, ul);
  return section;
}
let clocksDrawn = "";
function clocks(c) {
  // The first of it is a moment away: what was drawn before is of then, and goes.
  if (!c) {
    clocksDrawn = "";
    text(by("clock-title"), "");
    for (const id of ["clock-lines", "clock-rows"]) by(id).replaceChildren();
    return;
  }
  const is = JSON.stringify(c);
  if (is === clocksDrawn) return;
  clocksDrawn = is;
  // Said by a screen reader when it changes, not at each new distance.
  text(by("clock-title"), c.title);
  by("clock-title").className = c.ok || !c.clocks.length && !c.alone.length ? "" : "bad";
  if ([...by("clock-lines").children].map((p) => p.textContent).join("\n") !== c.lines.join("\n")) by("clock-lines").replaceChildren(...c.lines.map((l) => made("p", "", l)));
  const h = c.headings;
  const parts = [];
  for (const l of c.clocks) {
    parts.push(part(h.leads, [{ name: l.name, state: l.said.join(" "), off: l.domain }]));
    if (l.follow.length) parts.push(part(h.follow, l.follow, h.off));
  }
  for (const [heading, rows] of [[h.alone, c.alone], [h.idle, c.idle], [h.silent, c.silent]]) if (rows.length) parts.push(part(heading, rows));
  if (c.note) parts.push(made("p", "note", c.note));
  by("clock-rows").replaceChildren(...parts);
}

let offer = null;
let error = "";
by("offer-button").addEventListener("click", () => offer && ask("choose", offer));
by("by-address").addEventListener("submit", (e) => {
  e.preventDefault();
  text(by("error"), (error = ""));
  const typed = by("address").value.trim();
  if (typed) ask("address", typed);
});

window.__show = (s) => {
  settle = s.settle;
  const on = s.on_clocks;
  for (const [id, words, here] of [["tab-engines", s.tabs[0], !on], ["tab-clocks", s.tabs[1], on]]) {
    text(by(id), words);
    if (here) by(id).setAttribute("aria-current", "page");
    else by(id).removeAttribute("aria-current");
  }
  by("clocks").hidden = !on;
  by("own").hidden = on;
  if (on) clocks(s.clocks);
  text(by("heading"), s.heading);
  text(by("address-of"), s.address);
  text(by("engines-of"), s.list);
  text(by("open"), s.open);
  const lines = by("lines");
  if ([...lines.children].map((p) => p.textContent).join("\n") !== s.lines.join("\n")) {
    lines.replaceChildren(...s.lines.map((l) => Object.assign(document.createElement("p"), { textContent: l })));
  }
  const had = document.activeElement === by("offer-button");
  offer = s.offer?.id ?? null;
  by("offer").hidden = !s.offer;
  text(by("offer-button"), s.offer?.words ?? "");
  if (had && !s.offer) by("address").focus();
  by("found").hidden = s.engines.length === 0;
  engines(s.engines, s.forget);
  forgetting(s.forget);
  text(by("answered"), s.answered ?? "");
  text(by("gap"), s.gap ?? "");
  text(by("trouble"), s.trouble ?? "");
  alerts(s.alerts);
  // What the page said itself (a press held back) stays until the shell has something else.
  if (s.error !== error) text(by("error"), (error = s.error));
  look();
};

// Only now is there somebody to tell: the shell answers with __show.
addEventListener("load", () => setTimeout(() => ask("ready", "")));
