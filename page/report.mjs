// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The report of several engines in one file: a screen of its own, fetched when it is opened (page.mjs,
// `reportView`). Each engine blanks its own part and gives the codes' values to this page (AES70
// GetReport); the page gives each value one code in all parts. Nothing is sent from here: the file is
// shown, and saved where the person says.

const DEVICE = 3; // AnywayDevice's class level, and its method:
const GET_REPORT = 18;
/** An engine makes its report when it is first asked, and refuses until it is there. */
const [AGAIN_MS, WAIT_MS] = [400, 20_000];
/** So many engines are asked at once. */
const AT_ONCE = 8;

/** GetReport's answer: `{ format, cut, text, codes: [[code, value]] }`. Throws on an answer that is none. */
export function readReport(bytes) {
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const utf8 = new TextDecoder();
  const format = bytes[0];
  if (format !== 1) throw new Error(`report format ${format}, newer than this page reads`);
  let at = 6 + v.getUint32(2);
  const text = utf8.decode(bytes.subarray(6, at));
  // An OCP.1 string counts its characters, not its bytes.
  const string = () => {
    const from = at + 2;
    let left = v.getUint16(at);
    at = from;
    while (left > 0) {
      const b = v.getUint8(at);
      at += b < 0x80 ? 1 : b < 0xe0 ? 2 : b < 0xf0 ? 3 : 4;
      left -= 1;
    }
    return utf8.decode(bytes.subarray(from, at));
  };
  const count = v.getUint16(at);
  at += 2;
  const codes = Array.from({ length: count }, () => [string(), string()]);
  return { format, cut: bytes[1] !== 0, text, codes };
}

/**
 * One numbering for all parts. `code(word, value)`: a value's code, the same wherever it is asked.
 * `part(report)`: a report's text with each of its codes as this numbering has it: by its value, or,
 * where the engine kept that to itself, a number that no other engine's has.
 */
export function numbering() {
  const byValue = new Map();
  const counts = new Map();
  const next = (word) => {
    counts.set(word, (counts.get(word) ?? 0) + 1);
    return `${word}-${counts.get(word)}`;
  };
  const code = (word, value) => {
    if (!byValue.has(value)) byValue.set(value, next(word));
    return byValue.get(value);
  };
  const part = ({ text, codes }) => {
    const values = new Map(codes);
    const own = new Map();
    return text.replace(/\b(name|addr|id|path|person|card|url)-[1-9]\d*\b/g, (all, word) => {
      if (values.has(all)) return code(word, values.get(all));
      if (!own.has(all)) own.set(all, next(word));
      return own.get(all);
    });
  };
  return { code, part, given: () => [...byValue].map(([value, c]) => [c, value]) };
}

const many = (n, one) => `${n} ${one}${n === 1 ? "" : "s"}`;
const size = (text) => `${Math.ceil(new TextEncoder().encode(text).length / 1024)} KB`;

/**
 * The file, of each engine's answer: `{ name, host, asked, answered, report }`, or `{ name, host, why }` for one that
 * gave none. Its head names every engine, by its code. Returns `{ head, parts: [{ title, text }], list }`.
 */
export function makeFile(answers, made) {
  const n = numbering();
  const at = (ms) => new Date(ms).toISOString();
  const rows = [];
  const parts = [];
  for (const a of answers) {
    const who = `${n.code("name", a.name)} at ${n.code("addr", a.host)}`;
    if (!a.report) {
      rows.push(`${who}: no report: ${a.why}`);
      continue;
    }
    const text = n.part(a.report);
    rows.push(`${who}: ${size(text)}${a.report.cut ? ", older log entries left out" : ""}, asked ${at(a.asked)}, answered ${at(a.answered)}`);
    parts.push({ title: `${a.name} · ${size(text)}`, text: `\n######## ${who}\n${text}` });
  }
  const head =
    `Anyway Route report of ${many(parts.length, "engine")} of ${answers.length}, format 1\nmade: ${at(made)}, by the clock of the page's computer, as "asked" and "answered"\n` +
    `the same code is the same name, address or identity in all parts\n\n== Engines\n${rows.join("\n")}\n`;
  const list =
    "Never send this file: it says what the codes in the report stand for. It is for you alone.\nA code that is not here was kept by its engine: people, folders, sound cards, computers' own names.\n\n" +
    n
      .given()
      .map(([c, value]) => `${c}  ${value.replace(/\p{Cc}/gu, "\uFFFD")}\n`)
      .join("");
  return { head, parts, list };
}

const after = (ms, f) => {
  const t = setTimeout(f, ms);
  return () => clearTimeout(t);
};

/** Asks one engine until its report is made. `after(ms, f)` rings later and returns what stops it. */
export async function askReport(ask, { now, after: later } = { now: () => performance.now(), after }) {
  const until = now() + WAIT_MS;
  for (;;) {
    let stop;
    const late = new Promise((_, no) => (stop = later(Math.max(0, until - now()), () => no(new Error("no answer")))));
    try {
      return readReport(await Promise.race([ask(), late]));
    } catch (e) {
      if (!/ProcessingFailed/.test(String(e?.message)) || now() >= until) throw e;
    } finally {
      stop();
    }
    await new Promise((r) => later(AGAIN_MS, r));
  }
}

/** The screen, in the page's own parts (`page`: el, network, refusalText, queueDraw). */
export function reportScreen(page) {
  const { el, network, refusalText, queueDraw } = page;
  /** The engines that are not to be asked, by key. */
  const not = new Set();
  /** How many have answered of those asked; null: none are asked. */
  let busy = null;
  let file = null;
  /** The parts that are open in the panel. */
  const shown = new Set();
  let run = 0;

  const title = (p) => p.identity?.name || p.key;
  const host = (p) => new URL(p.key).hostname.replace(/^\[|\]$/g, "");
  const engines = () =>
    [...network.peers.values()].filter((p) => p.isAnyway !== false).map((p) => ({ key: p.key, name: title(p), host: host(p), why: p.reachable && p.device !== null ? "" : "does not answer" }));

  function open() {
    if (busy === null) file = null;
    queueDraw();
  }

  async function one(e) {
    const { name, host } = e;
    const p = network.peer(e.key);
    if (!p?.reachable) return { name, host, why: "does not answer" };
    const asked = Date.now();
    try {
      const report = await askReport(() => p.raw(p.device, DEVICE, GET_REPORT, 0, new Uint8Array(0)));
      return { name, host, asked, answered: Date.now(), report };
    } catch (err) {
      const why = String(err?.message);
      const old = /NotImplemented|BadMethod|BadONo/.test(why);
      const version = p.identity?.version ?? p.versions?.engine ?? "";
      return { name, host, why: old ? `its version${version ? ` (${version})` : ""} gives no report; needs an update` : /no answer/.test(why) ? "does not answer" : refusalText(why) };
    }
  }

  async function make() {
    const mine = ++run;
    const all = engines().filter((e) => !not.has(e.key));
    // Known, and gone: it is named too.
    const gone = network.goneDevices().map((g) => ({ name: g.name, host: "", why: "does not answer" }));
    const answers = new Array(all.length);
    let next = 0;
    busy = { done: 0, of: all.length };
    queueDraw();
    const worker = async () => {
      while (next < all.length) {
        const i = next++;
        answers[i] = await one(all[i]);
        busy = { ...busy, done: busy.done + 1 };
        queueDraw();
      }
    };
    await Promise.all(Array.from({ length: AT_ONCE }, worker));
    if (mine !== run) return;
    shown.clear();
    const made = Date.now();
    const every = [...answers, ...gone];
    file = { made, ...makeFile(every, made), failed: every.filter((a) => a.why).map((a) => ({ name: a.name, host: a.host, why: a.why })) };
    busy = null;
    queueDraw();
  }

  function save(name, text) {
    const a = el("a");
    a.href = URL.createObjectURL(new Blob(text, { type: "text/plain;charset=utf-8" }));
    a.download = name;
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 60_000);
  }

  /** What the panel shows now: data alone, so that the page draws it anew only when it changes. */
  function data() {
    if (file) return { made: file.made };
    return { busy, engines: engines().map((e) => ({ ...e, on: !not.has(e.key) })) };
  }

  function nodes(v, { steps, button, tools, out }) {
    if (file) {
      const base = `anyway-route-report-${new Date(file.made).toISOString().slice(0, 19).replace(/\D/g, "")}`;
      const all = [file.head, ...file.parts.map((p) => p.text)];
      if (file.failed.length) steps("No report from", file.failed.map((f) => ["", f.name, [f.host, f.why].filter(Boolean).join(" · ")]));
      tools(button("Save report", () => save(`${base}.txt`, all), "box", ""), button("Save code list", () => save(`${base}-names-KEEP-PRIVATE.txt`, [file.list]), "text", ""), button("New report", () => ((file = null), queueDraw()), "text", ""));
      out.push(el("p", "quiet", "Names, addresses and identities are replaced by codes. Code list: what they stand for, not for sending. Nothing is sent by this page."));
      out.push(el("pre", "report", file.head));
      for (const [i, p] of file.parts.entries()) {
        const d = el("details", "report");
        const pre = el("pre", "report");
        // Filled when it is opened: a part may have 256 KB.
        const fill = () => {
          if (d.open) shown.add(i);
          else shown.delete(i);
          if (d.open && !pre.firstChild) pre.textContent = p.text;
        };
        d.append(el("summary", "", p.title), pre);
        d.open = shown.has(i);
        fill();
        d.addEventListener("toggle", fill);
        out.push(d);
      }
      return;
    }
    const chosen = v.engines.filter((e) => e.on).length;
    if (v.busy) out.push(el("p", "name", `${v.busy.done} of ${many(v.busy.of, "engine")} answered`));
    const tick = (e) => {
      const l = el("label", "pick");
      const i = el("input");
      i.type = "checkbox";
      i.checked = e.on;
      i.disabled = v.busy !== null;
      i.addEventListener("change", () => {
        if (i.checked) not.delete(e.key);
        else not.add(e.key);
        queueDraw();
      });
      l.append(i, ` ${e.name}`);
      return l;
    };
    steps("Engines", v.engines.map((e) => ["", tick(e), [e.host, e.why].filter(Boolean).join(" · ")]));
    tools(
      button("Make report", make, "box", v.busy ? "Under way" : chosen ? "" : "No engine chosen"),
      button(chosen ? "None" : "All", () => {
        for (const e of v.engines) chosen ? not.add(e.key) : not.delete(e.key);
        queueDraw();
      }, "text", v.busy ? "Under way" : ""),
    );
    out.push(el("p", "quiet", "Log, versions, computer, network, clock, routes, alerts. Shown here before it is saved. Nothing is sent by this page."));
  }

  return { open, data, nodes };
}
