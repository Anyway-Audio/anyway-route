// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The screen "Join two networks" (docs/networks-file.md): a module of its own, fetched when it is first
// opened. One computer with a port in each network joins them; it is ordered by a text (the object with
// the role ORDER), and says what it knows in another (FACTS). The facts' words are the engine's own.

const [ORDER, FACTS] = ["Networks Order", "Networks"];
/** How often the facts are read while the screen is open. */
const [AGE_MS, BUSY_MS] = [1500, 400];
/** An order not answered in this time is not answered. */
const LOST_MS = 8000;
/** The streams of the other network that are listed until a word is looked for. */
const LISTED = 40;
const IDENTITY = /\b[0-9A-F]{2}(?:-[0-9A-F]{2}){7}\b/g;

/** A text as its OCA string, which the page's raw reads give. */
export function readFacts(bytes) {
  const s = new TextDecoder().decode(bytes.subarray(2));
  return s ? JSON.parse(s) : {};
}

/** `page`: what it takes from page.mjs. */
export function networksScreen(page) {
  const { el, network, inputBytes, refusalText, queueDraw } = page;
  let at = "";
  let facts = null;
  let error = "";
  let asking = "";
  let find = "";
  let names = { here: "", there: "" };
  let ask = false;
  let job = null;
  let number = Math.floor(Math.random() * 1e9);
  let readAt = -Infinity;
  let reading = false;
  let timer = 0;
  const title = (p) => p.identity?.name || new URL(p.key).hostname;
  const able = () => [...network.peers.values()].filter((p) => p.reachable && p.findRole(ORDER) !== null);
  const peer = () => able().find((p) => p.key === at);

  /** A PTP clock by the name of the engine that it is, where that is known. */
  const clocks = () => {
    const all = new Map();
    for (const p of network.peers.values()) {
      const c = p.clock;
      if (c && c.known & 4 && c.own?.identity) all.set(c.own.identity.toUpperCase(), p);
    }
    return all;
  };

  function choose(key) {
    [at, facts, error, asking, job, readAt] = [key, null, "", "", null, -Infinity];
    order({ do: "ports" });
  }

  function open() {
    const all = able();
    if (!all.some((p) => p.key === at)) at = "";
    const home = all.find((p) => p.key === network.homeKey) ?? all[0];
    if (at) order({ do: "ports" });
    else if (home) choose(home.key);
    queueDraw();
  }

  async function read() {
    const p = peer();
    if (!p || reading) return;
    reading = true;
    readAt = performance.now();
    try {
      const got = readFacts(await p.raw(p.findRole(FACTS), 5, 1, 0, new Uint8Array(0)));
      if (p.key === at) take(got);
    } catch (e) {
      error = `Not read: ${refusalText(e?.message)}`;
    }
    reading = false;
    queueDraw();
    clearTimeout(timer);
    timer = setTimeout(queueDraw, job ? BUSY_MS : AGE_MS);
  }

  function take(got) {
    // The names as they were, where a network is known; what a person typed stays.
    if (got.look && !facts?.look) {
      const { home, other } = got.look;
      names = { here: home || names.here, there: other };
    }
    facts = got;
    if (!job) return;
    if (got.said?.n === job.n) {
      error = got.said.ok ? "" : got.said.text.replace(/^./, (c) => c.toUpperCase());
      job = null;
    } else if (performance.now() - job.since > LOST_MS) [error, job] = ["No answer", null];
  }

  /** Gives the computer an order; the answer comes with the facts. */
  function order(what) {
    const p = peer();
    if (!p) return;
    number += 1;
    job = { n: number, since: performance.now() };
    [asking, error] = ["", ""];
    p.raw(p.findRole(ORDER), 5, 2, 1, inputBytes(["s", JSON.stringify({ n: number, ...what })])).then(
      () => {
        readAt = performance.now() - AGE_MS + BUSY_MS;
        setTimeout(queueDraw, BUSY_MS + 20);
      },
      (e) => {
        [error, job] = [`Not done: ${refusalText(e?.message)}`, null];
        queueDraw();
      },
    );
    queueDraw();
  }

  function data(off) {
    if (performance.now() - readAt > (job ? BUSY_MS : AGE_MS)) read();
    const all = able();
    const p = peer();
    const known = clocks();
    // Clocks are told by their PTP identity; an engine's has a name.
    const named = (v) =>
      JSON.parse(JSON.stringify(v ?? null), (_, x) => (typeof x === "string" ? x.replace(IDENTITY, (id) => (known.has(id) ? title(known.get(id)) : id)) : x));
    const primary = facts?.look?.make_primary || facts?.join?.make_primary || "";
    const f = named(facts);
    const words = find.trim().toLowerCase();
    const found = (f?.streams ?? []).filter((s) => !words || `${s.name} ${s.from}`.toLowerCase().includes(words));
    return {
      off,
      at,
      away: Boolean(at && !p),
      engines: all.map((x) => ({ key: x.key, name: title(x) })),
      error,
      asking,
      find,
      ask,
      busy: Boolean(job),
      facts: f && { ...f, said: null, streams: found.slice(0, LISTED) },
      hidden: found.length - Math.min(found.length, LISTED) + (f?.more ?? 0),
      primary: primary && { key: known.get(primary)?.key ?? "", name: known.has(primary) ? title(known.get(primary)) : primary },
    };
  }

  function nodes(v, { steps, button, tools, out }) {
    const f = v.facts;
    const why = v.off || (v.busy ? "Under way" : "");
    const press = (words, go, cls = "text", no = why) => button(words, go, cls, no);
    const say = (words, cls = "sub") => out.push(el("p", cls, words));
    const question = (words, yes, go) => {
      say(words, "what");
      tools(press(yes, go, "box"), press("Cancel", () => ((asking = ""), queueDraw()), "text", ""));
    };
    const field = (label, value, input, limit) => {
      const i = el("input");
      i.type = "text";
      i.maxLength = limit;
      i.value = value;
      i.disabled = v.off !== "";
      i.setAttribute("aria-label", label);
      i.addEventListener("input", () => {
        input(i.value);
        // What was refused is being changed: the refusal no longer holds.
        if (error) [error] = ["", queueDraw()];
      });
      return i;
    };
    const pick = (label, all, value, change, no = why) => {
      const s = el("select");
      s.setAttribute("aria-label", label);
      for (const o of all) {
        const e = el("option", "", o.words);
        e.value = o.value;
        s.append(e);
      }
      s.value = value;
      s.disabled = no !== "";
      s.addEventListener("change", () => change(s.value));
      return s;
    };
    const fact = (r) => [r.label, r.bad ? el("span", "problem", r.text) : r.text];
    if (!v.engines.length) return void say("No computer here can join networks.");
    steps("", [["At", pick("Computer", v.engines.map((e) => ({ value: e.key, words: e.name })), v.at, choose, "")]]);
    if (v.error) say(v.error, "problem");
    if (v.away) return void say("No answer from this computer.", "problem");
    if (!f) return void say("Loading …");
    if (f.why) return void say(f.why);
    const primary = () => {
      if (!v.primary) return;
      if (v.primary.key) {
        const go = () =>
          network.setClockRole(v.primary.key, "primary").then(
            () => queueDraw(),
            (e) => ((error = `Not done: ${refusalText(e?.message)}`), queueDraw()),
          );
        tools(press(`Make ${v.primary.name} the primary clock`, go, "box"));
      } else say(`Set ${v.primary.name} as the preferred leader at the device itself.`);
    };
    if (f.join) joined(f);
    else if (f.look) looked(f.look);
    else {
      if (!f.ports?.length) say(`${f.computer || "This computer"} is in one network. Joining needs a second network port, with a cable to the other network.`);
      for (const p of f.ports ?? []) {
        steps(p.subnet, [["Port", p.name, p.address], ...(p.why ? [["State", p.why]] : [])]);
        if (!p.why) tools(press("Look at this network", () => order({ do: "look", port: p.address }), "box"));
      }
    }

    function looked(l) {
      const rows = (heading, name, x) =>
        steps(heading, [
          ["Name", field(`${heading}: name`, names[name], (t) => (names[name] = t), 32)],
          ...l.both.filter((r) => r[x]).map((r) => [r[0], r[x]]),
        ]);
      rows("This network", "here", 1);
      rows("The other network", "there", 2);
      if (l.why) say(l.why, l.done ? "problem" : "sub");
      else {
        steps("When joined", [
          ...l.then.map(fact),
          ["Later", pick("After a time jump", [{ value: "", words: "Time jump: follows by itself" }, { value: "ask", words: "Time jump: ask first" }], v.ask ? "ask" : "", (x) => ((ask = x !== ""), queueDraw()))],
        ]);
      }
      primary();
      const join = () => order({ do: "join", home: names.here, other: names.there, ask, small: l.small });
      tools(l.why ? null : press("Join", join, "box"), press("Not now", () => order({ do: "cancel" })));
    }

    function joined(f) {
      const j = f.join;
      const { home } = j;
      steps("", j.rows.map(fact));
      if (j.asks) {
        say(j.asks.text, "what");
        tools(press(j.asks.yes, () => order({ do: "yes", question: j.asks.question }), "box"));
      }
      primary();
      const over = f.crossings ?? [];
      if (over.length) say(`Brought over to ${home}`, "name");
      for (const c of over) {
        steps("", [["Stream", c.name, `${c.channels} ch · ${c.group}`, c.bad ? el("span", "problem", c.text) : c.text]].map(([k, w, s, t]) => [k, lines(w, t), s]));
        if (v.asking === c.uid) question(`${c.name} ends. What plays it in ${home} goes silent.`, "Remove", () => order({ do: "drop", uid: c.uid }));
        else tools(c.other_device ? press("Accept this device", () => order({ do: "right", uid: c.uid })) : null, press("Remove", () => ((asking = c.uid), queueDraw())));
      }
      say(`Streams in ${j.other}`, "name");
      steps("", [["Find", field("Find", v.find, (t) => ((find = t), queueDraw()), 64)]]);
      const keys = new Set(over.map((c) => `${c.key} ${c.first}`));
      const full = over.length >= f.most ? `${over.length} of ${f.most} in use` : "";
      for (const s of f.streams) {
        const of = [];
        for (let first = 1; first <= s.channels; first += 8) of.push(first);
        const left = of.filter((first) => !keys.has(`${s.key} ${first}`));
        steps("", [["Stream", s.name, `${s.from} · ${s.channels} ch`, s.why && `Not possible: ${s.why}`]]);
        if (s.why) continue;
        if (!left.length) say("Brought over", "quiet");
        else
          tools(
            ...left.map((first) =>
              press(s.channels > 8 ? `Bring over ${first}–${Math.min(first + 7, s.channels)}` : "Bring over", () => order({ do: "carry", key: s.key, first }), "text", why || full),
            ),
          );
      }
      if (v.hidden) say(`${v.hidden} more`, "quiet");
      else if (!f.streams.length) say(v.find ? "None" : `No streams in ${j.other} yet`, "quiet");
      if (v.asking === "end") question(`${over.length ? `${over.length} brought over from ${j.other} go silent. ` : ""}${j.other} finds a clock of its own again.`, "End join", () => order({ do: "end" }));
      else tools(press("End join", () => ((asking = "end"), queueDraw())));
    }
    function lines(...all) {
      const s = el("span", "");
      all.forEach((x, i) => s.append(...(i ? [el("br", "")] : []), x));
      return s;
    }
  }

  return { open, data, nodes };
}
