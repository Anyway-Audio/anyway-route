// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The screen "Join two networks" (docs/networks-file.md): a module of its own, fetched when it is first
// opened. One computer with a port in each network joins them; it is ordered by a text (the object with
// the role ORDER), and says what it knows in another (FACTS). The facts' words are the engine's own.
//
// While two are joined the page has this module at hand: it puts what came over into the matrix's rows
// under a group of the other network (rows), and the step between the networks into a trace (trace).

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

/** What stands between a stream there and the same at home. */
const LATE = "+8 ms";
const SEP = "\u0001";
/** How the matrix's rows of a stream brought over begin (view::matrix::row_key). */
const rowHead = (c) => `s${SEP}${c.name}\u0000${c.group}${SEP}`;
const clock = (ms) => new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false });
const counted = (n, what) => `${n} ${what}${n === 1 ? "" : "s"}`;
/** The name there; of a stream that came over in parts, its channels too. */
const partName = (c) => (c.first > 1 || c.name.startsWith(`${c.stream} ${c.first} (`) ? `${c.stream} ${c.first}–${c.first + c.channels - 1}` : c.stream);
const senderOf = (c) => c.device || c.from;

/**
 * The matrix's rows with two networks joined. Home's stand under its name; what came over stands under
 * the other network's and its own device there, not under the computer that brought it.
 * `all`: the rows of the focus with nothing folded, where the matrix is focused on a device.
 */
export function joinedRows(v, list, folded, all, joins) {
  const shown = all && new Set(all.filter((r) => r.type === "group").map((r) => r.device + SEP + r.group));
  const groups = new Map();
  for (const d of v.sends) for (const g of d.groups) groups.set(`${g.name}${SEP}${g.destination}`, [d, g]);
  const moved = new Set();
  const gone = new Set();
  const nets = [];
  for (const { join, crossings } of joins) {
    const devices = new Map();
    for (const c of crossings) {
      const [d, g] = groups.get(`${c.name}${SEP}${c.group}`) ?? [];
      if (!g || (shown && !shown.has(d.key + SEP + g.key))) continue;
      moved.add(d.key + SEP + g.key);
      for (const ch of g.channels) gone.add(ch.key);
      const at = devices.get(c.from) ?? devices.set(c.from, { name: senderOf(c), list: [] }).get(c.from);
      at.list.push([c, g]);
    }
    nets.push({ join, crossings, devices });
  }
  // What stands at home: without what came over, and without a device or a place that had nothing else.
  const empty = new Map();
  for (const d of v.sends) {
    if (d.groups.length && d.groups.every((g) => moved.has(d.key + SEP + g.key))) empty.set(d.key, v.receives.some((r) => r.key === d.key));
  }
  const home = [];
  for (const r of list) {
    if (r.group && moved.has(r.device + SEP + r.group.key)) continue;
    const fold = r.fold && r.fold.filter((c) => !gone.has(c.key));
    if (r.type !== "device" || !empty.has(r.device)) home.push(fold ? { ...r, fold } : r);
    else if (empty.get(r.device)) home.push({ ...r, fold: null, note: "no sends", noteTitle: "" });
  }
  const filled = home.filter((r, i) => r.type !== "location" || (r.fold ? r.fold.length > 0 || !list.find((x) => x.key === r.key).fold.length : (home[i + 1]?.type ?? "location") !== "location"));
  const out = [];
  const head = (key, name, more, channels, rows) => {
    const shut = folded.has(key);
    out.push({ type: "location", net: true, key, name, ...more, fold: shut ? channels : null });
    if (!shut) out.push(...rows);
  };
  const homes = new Set(v.sends.filter((d) => d.groups.some((g) => !g.missing && !moved.has(d.key + SEP + g.key))).map((d) => d.key));
  for (const d of v.receives) if (!d.dante) homes.add(d.key);
  const ofHome = v.sends.flatMap((d) => d.groups.filter((g) => !moved.has(d.key + SEP + g.key) && (!shown || shown.has(d.key + SEP + g.key))).flatMap((g) => g.channels));
  const [{ join: { home: here } }] = nets;
  head("r:net:", here, { note: counted(homes.size, "device") }, ofHome, filled);
  for (const { join, devices } of nets) {
    const key = `r:net:${join.other}`;
    const rows = [];
    for (const [from, d] of [...devices].sort(([, a], [, b]) => a.name.localeCompare(b.name))) {
      const device = key + SEP + from;
      const at = `r:${device}`;
      const shut = folded.has(at);
      rows.push({ type: "device", key: at, device, name: d.name, place: "", located: "", fold: shut ? d.list.flatMap(([, g]) => g.channels) : null });
      if (shut) continue;
      for (const [c, g] of d.list) {
        const group = { ...g, name: partName(c), title: `${c.name}\nfrom ${c.from} in ${join.other}`, late: LATE };
        const gk = `${at}${SEP}${g.key}`;
        const closed = folded.has(gk);
        rows.push({ type: "group", key: gk, device, group, fold: closed ? g.channels : null });
        if (!closed) for (const ch of g.channels) rows.push({ type: "channel", key: ch.key, device, group, ch });
      }
    }
    const others = join.devices - devices.size;
    if (others > 0 && !shown) rows.push({ type: "device", key: `r:${key}${SEP}`, device: `${key}${SEP}`, name: counted(others, "other device"), href: "#networks", place: "", located: "", note: "streams", noteTitle: "", fold: null });
    const channels = [...devices.values()].flatMap((d) => d.list.flatMap(([, g]) => g.channels));
    head(key, join.other, { ...netNote(join), noteTitle: "Networks", href: "#networks" }, channels, rows);
  }
  return out;
}

/** What is said beside the other network's name. */
function netNote({ devices, leader, accuracy, fault }) {
  if (fault) return { note: `${fault.text} since ${clock(fault.since_ms)}`, bad: true };
  const time = leader ? `time from ${leader}${accuracy && `, ${accuracy}`}` : "";
  return { note: [counted(devices, "device"), time].filter(Boolean).join(" · ") };
}

/** A trace with what stands between its send and what hears it, where that came over. */
export function joinedTrace(tv, joins) {
  for (const { computer, join, crossings } of joins) {
    const { home, other } = join;
    for (const c of crossings) {
      if (!tv.rows.some((k) => k.startsWith(rowHead(c)))) continue;
      const over = { kind: "Over", what: [{ words: `${computer} · ${other} to ${home}` }], lines: [{ mark: null, problem: false, parts: [{ words: LATE }] }] };
      if (c.bad) over.lines.push({ mark: null, problem: true, parts: [{ words: c.text }] });
      const sections = tv.sections.map((s) => {
        const at = s.steps.findIndex((x) => x.kind === "Send");
        if (at < 0) return s;
        const steps = [...s.steps];
        const [, ...rest] = steps[at].what;
        steps[at] = { ...steps[at], what: [{ words: senderOf(c) }, ...rest] };
        steps.splice(at + 1, 0, over);
        return { ...s, steps };
      });
      return { ...tv, sections };
    }
  }
  return tv;
}

/** `page`: what it takes from page.mjs. */
export function networksScreen(page) {
  const { el, network, inputBytes, refusalText, queueDraw, joins = new Map(), view = () => null } = page;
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
    const joined = all.find((p) => joins.has(p.key));
    if (!all.some((p) => p.key === at) && !joins.has(at)) at = "";
    if (joined && !joins.has(at)) return choose(joined.key);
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
    // The matrix and a trace say the same as this screen.
    if (got.join) joins.set(at, got);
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

  // Clocks are told by their PTP identity; an engine's has a name.
  function named(v) {
    const known = clocks();
    return JSON.parse(JSON.stringify(v ?? null), (_, x) => (typeof x === "string" ? x.replace(IDENTITY, (id) => (known.has(id) ? title(known.get(id)) : id)) : x));
  }
  /** What the matrix and a trace need of each join; the computer by the name it has here. */
  const told = () => [...joins].map(([key, f]) => ({ ...named({ join: f.join, crossings: f.crossings }), computer: network.peers.has(key) ? title(network.peers.get(key)) : f.computer }));

  /** The outputs at home that play what came over, in few words: "Booth 1, 2". */
  function heardAt(c) {
    const v = view();
    if (!v) return "";
    const head = rowHead(c);
    const on = new Set();
    for (const [row, cols] of v.routes) if (row.startsWith(head)) for (const col of cols.keys()) on.add(col);
    const all = v.receives.map((d) => [d.name, d.blocks.flatMap((b) => b.channels).filter((ch) => on.has(ch.key)).map((ch) => ch.short || ch.label)]);
    return all.filter(([, of]) => of.length).map(([name, of]) => `${name} ${of.join(", ")}`).join("; ");
  }

  function data(off) {
    if (performance.now() - readAt > (job ? BUSY_MS : AGE_MS)) read();
    const all = able();
    const p = peer();
    const known = clocks();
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
      facts: f && { ...f, said: null, streams: found.slice(0, LISTED), crossings: (f.crossings ?? []).map((c) => ({ ...c, to: heardAt(c) })) },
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
      const since = j.fault ? [["Since", clock(j.fault.since_ms)]] : [];
      steps("", [...j.rows.slice(0, 2).map(fact), ...since, ...j.rows.slice(2).map(fact), ...(j.fault?.kind === "cable" ? [["To do", `Plug in the cable: ${f.computer}, ${j.port.split(",")[0]}`]] : [])]);
      if (j.asks) {
        say(j.asks.text, "what");
        tools(press(j.asks.yes, () => order({ do: "yes", question: j.asks.question }), "box"));
      }
      primary();
      const over = f.crossings ?? [];
      if (over.length) say(`Brought over to ${home}`, "name");
      for (const c of over) {
        steps("", [["Stream", c.name, [c.device, c.from, `${c.channels} ch`, c.group].filter(Boolean).join(" · "), c.bad ? el("span", "problem", c.text) : c.text]].map(([k, w, s, t]) => [k, lines(w, t), s, c.to && `${c.bad ? "Silent" : "Plays"}: ${c.to}`]));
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

  /** The first join that is broken, in a few words: "Theatre: no cable since 14:03". */
  function fault() {
    const f = told().find((j) => j.join.fault);
    return f ? `${f.join.other}: ${netNote(f.join).note}` : "";
  }

  return { open, data, nodes, fault, rows: (v, list, folded, all) => joinedRows(v, list, folded, all, told()), trace: (tv) => joinedTrace(tv, told()) };
}
