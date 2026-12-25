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
  const forget = Object.assign(document.createElement("button"), { type: "button", className: "forget", textContent: "Forget" });
  forget.addEventListener("click", () => ask("forget", id));
  li.append(open, forget);
  return { li, open, name, state, forget };
}
function engines(list) {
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
    r.forget.setAttribute("aria-label", `Forget ${e.name}`);
    const there = by("engines").children[i];
    if (there !== r.li) by("engines").insertBefore(r.li, there ?? null);
  });
  // The row that had the focus is gone: the nearest one has it.
  if (focused >= 0 && document.activeElement === document.body) {
    const near = by("engines").children[Math.min(focused, list.length - 1)];
    (near?.querySelector("button") ?? by("address")).focus();
  }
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
  text(by("heading"), s.heading);
  text(by("address-of"), s.address);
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
  engines(s.engines);
  text(by("answered"), s.answered ?? "");
  text(by("gap"), s.gap ?? "");
  text(by("trouble"), s.trouble ?? "");
  // What the page said itself (a press held back) stays until the shell has something else.
  if (s.error !== error) text(by("error"), (error = s.error));
  look();
};
