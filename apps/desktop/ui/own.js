// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The app's own page: shown while there is no engine's page to show. The shell calls __show with
// what there is; a wish of the person's goes back as a link the shell reads and does not follow
// (src/guard.rs), with this visit's token.
const token = location.hash.slice(1);
const by = (id) => document.getElementById(id);

const ask = (what, value) => {
  location.href = `/do?${new URLSearchParams({ token, [what]: value })}`;
};

const button = (engine) => {
  const li = document.createElement("li");
  const b = document.createElement("button");
  b.type = "button";
  b.dataset.id = engine.id;
  b.append(engine.name);
  const state = document.createElement("span");
  state.className = engine.ok ? "state" : "state bad";
  state.textContent = engine.state;
  b.append(state);
  b.addEventListener("click", () => ask("choose", engine.id));
  li.append(b);
  if (engine.forget) {
    const f = document.createElement("button");
    f.type = "button";
    f.className = "forget";
    f.textContent = "Forget";
    f.setAttribute("aria-label", `Forget ${engine.name}`);
    f.addEventListener("click", () => ask("forget", engine.id));
    li.append(f);
  }
  return li;
};

let offer = null;
by("offer-button").addEventListener("click", () => offer && ask("choose", offer));
by("by-address").addEventListener("submit", (e) => {
  e.preventDefault();
  by("error").textContent = "";
  const typed = by("address").value.trim();
  if (typed) ask("address", typed);
});

let last = "";
window.__show = (s) => {
  // The same again changes nothing under the pointer or the screen reader.
  const now = JSON.stringify(s);
  if (now === last) return;
  last = now;
  by("heading").textContent = s.heading;
  by("lines").replaceChildren(
    ...s.lines.map((l) => Object.assign(document.createElement("p"), { textContent: l })),
  );
  offer = s.offer ? s.offer.id : null;
  by("offer").hidden = !s.offer;
  by("offer-button").textContent = s.offer ? s.offer.words : "";
  by("found").hidden = s.engines.length === 0;
  const focused = document.activeElement?.dataset?.id;
  by("engines").replaceChildren(...s.engines.map(button));
  if (focused) [...document.querySelectorAll("#engines button")].find((b) => b.dataset.id === focused)?.focus();
  by("gap").textContent = s.gap ?? "";
  by("trouble").textContent = s.trouble ?? "";
  by("error").textContent = s.error;
};
