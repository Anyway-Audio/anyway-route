// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// Replace a computer (docs/design/replace-computer.md): a screen of its own, fetched when it is opened
// (page.mjs, `replaceView`). The system file comes from the engine that serves the page, or from a
// file; what a computer's place is, and whether it may be taken, is the engine's to say.

const ROUTES = 3; // AnywayRoutes' class level, and its methods:
const [PUT_SET, TAKE_PLACE, GET_PLACE_STATE, SET_PLACE_PLAYS] = [5, 7, 8, 9];
const PUT_DANTE_DOCUMENT = 27; // AnywayEngine's
const [PLAYS, LOOKS, SILENT] = [1, 2, 3];
const SAME_ID = 25; // the alert's kind
/** The most bytes an engine takes of a page in one message (Anyway Control, `ws.rs`), its header left out. */
const MOST = 64 * 1024 - 64;
const MAX_FILE = 64 * 1024 * 1024;

const join = (...parts) => {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
};
const long = (bytes) => {
  const n = new Uint8Array(4);
  new DataView(n.buffer).setUint32(0, bytes.length);
  return join(n, bytes);
};
const text = (s) => new TextEncoder().encode(s);

/** TakePlace's inputs: the place as the system file has it, and the highest number known of it. */
export function placeBytes(inputBytes, { id, number = 0, version = "", patch, labels = "" }, known) {
  return join(inputBytes(["b", 1], ["a", id], ["Q", number], ["s", version]), long(text(patch)), long(text(labels)), inputBytes(["Q", known]));
}

/** GetPlaceState's answer. */
export function placeState(bytes) {
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  return {
    id: Array.from(bytes.subarray(0, 16), (b) => b.toString(16).padStart(2, "0")).join(""),
    number: Number(v.getBigUint64(16)),
    state: bytes[24],
    other: new TextDecoder().decode(bytes.subarray(27)),
  };
}

/** A system file's text, as far as this screen reads it; the engine checks each patch again. Throws why not. */
export function readSystem(json) {
  let s;
  try {
    s = JSON.parse(json);
  } catch {
    throw new Error("not a system file");
  }
  if (s?.format > 1) throw new Error(`format ${s.format}, newer than this page reads`);
  const good = (d) => /^[0-9a-f]{32}$/.test(d?.id) && typeof d.name === "string" && typeof d.patch === "string";
  if (s?.format !== 1 || !Array.isArray(s.devices) || !s.devices.every(good)) throw new Error("not a system file");
  const list = (x) => (Array.isArray(x) ? x.filter((v) => typeof v === "string") : []);
  return { ...s, sets: list(s.sets), missing: list(s.missing), lines: typeof s.lines === "string" ? s.lines : "" };
}

/** How many sends and received streams a patch's text has. */
export const counts = (patch) => ({
  sends: (patch.match(/^\[\[send\]\]/gm) ?? []).length,
  streams: (patch.match(/^\[\[subscription\]\]/gm) ?? []).length,
});

/** How long an answer of GetPlaceState counts while the screen is open, and while a place is being taken. */
const [AGE_MS, BUSY_MS] = [2000, 500];

const many = (n, one) => `${n} ${one}${n === 1 ? "" : "s"}`;
const when = (ms) => (ms ? new Date(ms).toLocaleString([], { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit", hour12: false }) : "");

/** The screen, in the page's own parts (`page`: el, network, inputBytes,
 * refusalText, queueDraw; `used(peer)`: how many streams it receives). */
export function replaceScreen(page) {
  const { el, network, inputBytes, refusalText, queueDraw, used } = page;
  let system = null;
  let from = "";
  let error = "";
  let asking = "";
  let old = "";
  let to = "";
  /** What is under way, or how it ended: `{ id, name, to, words, bad, done }`. */
  let job = null;
  /** Each engine's place by its key: the last answer; null: it has no such member. */
  const places = new Map();
  let readAt = -Infinity;
  let timer = 0;

  const peers = () => [...network.peers.values()].filter((p) => p.isAnyway !== false);
  const title = (p) => p.identity?.name || p.key;
  const host = (p) => new URL(p.key).hostname;
  const here = () => peers().filter((p) => p.reachable && p.routes != null);

  /** `broken`: the device ID of the computer to be replaced, where the press that opened this named one. */
  async function open(broken = "") {
    if (broken) old = broken;
    from = "";
    system = null;
    error = "";
    try {
      const r = await fetch("/listen/system.anyway", { cache: "no-store" });
      if (!r.ok) throw new Error();
      system = readSystem(await r.text());
      from = `Kept on ${system.by}`;
    } catch {
      error = "No system file from this engine. Load a saved one.";
    }
    queueDraw();
  }

  async function readPlaces() {
    readAt = performance.now();
    await Promise.all(
      here().map(async (p) => {
        try {
          places.set(p.key, placeState(await p.askRoutes(GET_PLACE_STATE)));
        } catch (e) {
          if (/NotImplemented/.test(String(e?.message))) places.set(p.key, null);
          else places.delete(p.key);
        }
      }),
    );
    follow();
    queueDraw();
    clearTimeout(timer);
    timer = setTimeout(queueDraw, job && !job.done ? BUSY_MS : AGE_MS);
  }

  /** How far the computer that takes a place has come. */
  function follow() {
    if (!job || job.done) return;
    const p = network.peer(job.to);
    const s = p?.reachable ? places.get(job.to) : null;
    const end = (words, bad = false) => (job = { ...job, words, bad, done: true });
    if (!s) return;
    if (s.state === LOOKS) job.looked = true;
    else if (s.id === job.id && s.state === PLAYS) end(job.after);
    else if (job.looked && s.other && s.state !== LOOKS) end(`${job.name} answers at ${s.other}. Nothing changed.`, true);
    else if (job.looked && s.state !== LOOKS && performance.now() - job.since > 20000) end("Not done. The reason is in the history of the new computer.", true);
  }

  /** Writes to `peer`; what it refused is said with `what`. */
  async function put(what, call) {
    try {
      await call();
      return "";
    } catch (e) {
      return `${what}: ${refusalText(e?.message)}`;
    }
  }

  function begin(p, place, known, words, after) {
    const bytes = placeBytes(inputBytes, place, known);
    job = { id: place.id, name: place.name, to: p.key, since: performance.now(), words, after };
    asking = "";
    queueDraw();
    if (bytes.length > MOST) {
      job = { ...job, words: `The place has ${bytes.length} bytes; a page can send ${MOST}.`, bad: true, done: true };
      return Promise.resolve();
    }
    return p.askRoutes(TAKE_PLACE, 2, bytes).then(
      () => {
        job.looked = true;
        return readPlaces();
      },
      (e) => {
        job = { ...job, words: `Not done: ${refusalText(e?.message)}`, bad: true, done: true };
        queueDraw();
      },
    );
  }

  async function replace(d, p) {
    const notes = [];
    asking = "";
    job = { id: "", to: "", words: `Sets and Dante output blocks to ${title(p)} …` };
    queueDraw();
    // Those a set was edited on since keep the newer one: a refusal says so, and nothing is lost.
    for (const set of system.sets) {
      const bytes = Uint8Array.from(atob(set), (c) => c.charCodeAt(0));
      // Its file ends with four bytes of checksum.
      if (bytes.length <= MOST) await put("", () => p.askRoutes(PUT_SET, 1, bytes.subarray(0, -4)));
    }
    if (system.lines) {
      const bytes = long(text(system.lines));
      const why = bytes.length > MOST ? "Dante output blocks: too large for a page" : await put("Dante output blocks", () => p.raw(p.engineObject, ROUTES, PUT_DANTE_DOCUMENT, 1, bytes));
      if (why) notes.push(why);
    }
    const known = Math.max(0, ...[...places.values()].filter((s) => s && s.id === d.id).map((s) => s.number));
    const was = title(p);
    await begin(p, d, known, `Looking for ${d.name} on the network`, [`${was} is now ${d.name}`, ...notes].join(" · "));
  }

  const plays = (p, on, words, after) => {
    const s = places.get(p.key);
    job = { id: s.id, name: title(p).replace(/ \(replaced\)$/, ""), to: p.key, since: performance.now(), words, after };
    asking = "";
    queueDraw();
    p.askRoutes(SET_PLACE_PLAYS, 1, inputBytes(["b", on ? 1 : 0])).then(
      () => {
        if (on) job.looked = true;
        else job = { ...job, words: after, done: true };
        return readPlaces();
      },
      (e) => {
        job = { ...job, words: `Not done: ${refusalText(e?.message)}`, bad: true, done: true };
        queueDraw();
      },
    );
  };

  function save() {
    const a = el("a");
    a.href = "/listen/system.anyway";
    a.download = `${system.by.replace(/[^\p{L}\p{N} _-]/gu, "") || "system"}-${new Date().toISOString().slice(0, 10)}.anyway`;
    a.click();
  }
  function load() {
    const i = el("input");
    i.type = "file";
    i.accept = ".anyway";
    i.addEventListener("change", async () => {
      const file = i.files[0];
      if (file) await take(file.name, file.size <= MAX_FILE ? await file.text() : "");
    });
    i.click();
  }
  async function take(name, json) {
    try {
      system = readSystem(json);
      from = `File ${name}`;
      [error, old, asking] = ["", "", ""];
    } catch (e) {
      error = `${name}: ${e.message}`;
    }
    queueDraw();
  }

  /** What the panel shows now: data alone, so that the page draws it anew only when it changes. */
  function data(off) {
    if (performance.now() - readAt > (job && !job.done ? BUSY_MS : AGE_MS)) readPlaces();
    const states = here().map((p) => [p, places.get(p.key)]);
    const on = new Map(states.filter(([, s]) => s && s.state !== SILENT).map(([p, s]) => [s.id, p]));
    const broken = (system?.devices ?? []).map((d) => ({ id: d.id, name: d.name, on: on.has(d.id) }));
    if (!broken.some((d) => d.id === old && !d.on)) old = broken.find((d) => !d.on)?.id ?? "";
    const fresh = states
      .filter(([, s]) => s?.state !== SILENT)
      .map(([p, s]) => {
        const why = s === null ? "needs an update" : s === undefined ? "not read" : used(p) ? "in use" : "";
        return { key: p.key, name: title(p), host: host(p), why };
      });
    if (!fresh.some((p) => p.key === to && !p.why)) to = "";
    const silent = states.filter(([, s]) => s?.state === SILENT).map(([p, s]) => ({ key: p.key, name: title(p), host: host(p), other: s.other }));
    const twins = states.filter(([p, s]) => s?.state === PLAYS && (p.alerts ?? []).some((a) => a.kind === SAME_ID)).map(([p]) => ({ key: p.key, name: title(p), host: host(p) }));
    const d = system?.devices.find((x) => x.id === old);
    return { off, from, made: system?.made ?? 0, missing: system?.missing ?? [], error, asking, old, to, broken, fresh, silent, twins, place: d && { name: d.name, location: d.location ?? "", read: d.read ?? 0, ...counts(d.patch) }, busy: Boolean(job && !job.done), job: job && { words: job.words, bad: Boolean(job.bad) } };
  }

  function nodes(v, { steps, button, tools, out }) {
    const select = (label, all, value, none, change) => {
      const s = el("select");
      s.setAttribute("aria-label", label);
      for (const o of [{ value: "", words: none }, ...all]) {
        const e = el("option", "", o.words);
        e.value = o.value;
        e.disabled = Boolean(o.off);
        s.append(e);
      }
      s.value = value;
      s.disabled = v.off !== "" || v.busy;
      s.addEventListener("change", () => {
        change(s.value);
        asking = "";
        queueDraw();
      });
      return s;
    };
    const why = v.off || (v.busy ? "Under way" : "");
    const press = (words, f, cls = "text", no = why) => button(words, f, cls, no);
    const ask = (key, words, go, yes) => {
      out.push(el("p", "what", words));
      tools(press(yes, go, "box"), press("Cancel", () => ((asking = ""), queueDraw()), "text", ""));
    };
    if (v.from) out.push(el("p", "sub", `${v.from} · ${many(v.broken.length, "computer")} · ${when(v.made)}`));
    if (v.error) out.push(el("p", "problem", v.error));
    if (v.job) out.push(el("p", v.job.bad ? "problem" : "name", v.job.words));
    const target = v.fresh.find((p) => p.key === v.to);
    if (v.broken.length) {
      steps("", [
        ["Broken", select("Broken computer", v.broken.map((d) => ({ value: d.id, words: d.on ? `${d.name} · on` : d.name, off: d.on })), v.old, "None", (x) => (old = x))],
        ["New", select("New computer", v.fresh.map((p) => ({ value: p.key, words: p.why ? `${p.name} · ${p.why}` : p.name, off: p.why })), v.to, "Choose", (x) => (to = x)), target?.host],
      ]);
    }
    if (v.place) {
      steps("Taken over", [
        ["Name", v.place.name, v.place.location],
        ["Audio", `${many(v.place.sends, "send")} · ${many(v.place.streams, "received stream")}`, "with their routes, channel names and delays"],
        ["Role", "PTP role, Dante output blocks, device ID"],
        ["State of", when(v.place.read || v.made)],
      ]);
      steps("Kept on the new computer", [["", "Sound device, start options"]]);
      const go = () => {
        const p = network.peer(v.to);
        const d = system.devices.find((x) => x.id === v.old);
        if (p && d) replace(d, p);
      };
      if (v.asking === "replace" && target) ask("replace", `${target.name} becomes ${v.place.name}. Its own sends end. ${v.place.name} must be switched off.`, go, "Replace");
      else tools(press("Replace", () => ((asking = "replace"), queueDraw()), "box", why || (target ? "" : "No new computer chosen")));
    }
    for (const s of v.silent) {
      steps(s.name, [
        ["State", "Silent", s.host],
        ["Place", "Taken by another computer", s.other || "address not known"],
      ]);
      const p = () => network.peer(s.key);
      const name = s.name.replace(/ \(replaced\)$/, "");
      if (v.asking === `plays ${s.key}`) ask("", `${s.name} plays as ${name} again. The computer at ${s.other || "the other address"} must be switched off.`, () => plays(p(), true, `Looking for ${name} on the network`, `${name} plays`), "Play here");
      else if (v.asking === `new ${s.key}`) {
        const id = Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, "0")).join("");
        ask("", `${s.name} becomes a new computer with no routes. Its files are kept as *.before-place.`, () => begin(p(), { id, name, patch: "" }, 0, "New identity …", `${s.name} is a new computer`), "New identity");
      } else tools(press("Play here", () => ((asking = `plays ${s.key}`), queueDraw())), press("New identity", () => ((asking = `new ${s.key}`), queueDraw())));
    }
    for (const t of v.twins) {
      steps(t.name, [["Fault", "Two computers with one identity", t.host]]);
      if (v.asking === `silent ${t.key}`) ask("", `The computer at ${t.host} stops playing and sending.`, () => plays(network.peer(t.key), false, "", `${t.name} at ${t.host} is silent`), "Silence");
      else tools(press("Silence this one", () => ((asking = `silent ${t.key}`), queueDraw())));
    }
    if (v.missing.length) out.push(el("p", "quiet", `Not in the system file: ${v.missing.join(", ")}`));
    tools(v.from.startsWith("Kept") ? button("Save system", save, "text", "") : null, button("Load system", load, "text", ""));
    out.push(el("p", "quiet", "The file holds all names, addresses and routes."));
  }

  return { open, data, nodes, take };
}
