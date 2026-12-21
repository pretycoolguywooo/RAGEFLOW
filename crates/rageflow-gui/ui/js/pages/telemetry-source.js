// Where the Memory and Streaming pages get their figures: the running benchmark's
// telemetry, a VODKA-RAGEFLOW game the app is following, or a finished run. All figures
// come from RAGEFLOW Core (telemetry views and system counters); none are computed here
// beyond picking fields to draw.

import { h, clear, invoke, num, select, badge, button } from "../api.js";
import { LineChart, sparkline } from "../chart.js";
import { S, on } from "../app.js";

export const LIVE = "__live__";

/** A stat tile with a sparkline. */
export function tile(label, color) {
  const value = h("div.value");
  const sub = h("div.sub");
  const canvas = h("canvas");
  const el = h("div.stat" + (color === "accent" ? ".accent" : ""), h("div.label", label), value, sub, canvas);
  return {
    el,
    set(v, unit, subText, series, reason, digits = 1) {
      if (v === null || v === undefined || !Number.isFinite(v)) {
        clear(value, "Unavailable"); value.className = "value na"; value.title = reason || "";
      } else {
        clear(value, num(v, digits), unit ? h("small", unit) : null); value.className = "value"; value.title = "";
      }
      sub.textContent = subText || "";
      sparkline(canvas, (series || []).filter((x) => Number.isFinite(x)), color);
    },
  };
}

/** Points of one field over updates: get(update) -> number or null. */
export function pts(updates, get) {
  const t0 = updates.length ? updates[0].t_s : 0;
  return updates.map((u) => [u.t_s - t0, get(u)]).filter((p) => p[1] !== null && p[1] !== undefined && Number.isFinite(p[1]));
}

export function sysPts(samples, field) {
  const t0 = samples.length && Number.isFinite(samples[0].t_s) ? samples[0].t_s : 0;
  return samples.map((s, i) => [(Number.isFinite(s.t_s) ? s.t_s : i) - t0, s[field]]).filter((p) => Number.isFinite(p[1]));
}

/** Draws `series` or a reason when none has two points. */
export function draw(chart, series, why) {
  if (series.every((s) => s.points.length < 2)) { chart.set([]); chart.unavailable("Unavailable", why); }
  else { chart.unavailable(null); chart.set(series.filter((s) => s.points.length)); }
}

/**
 * The source picker and state shared by both pages.
 * render({updates, samples, origin, note}) is called whenever the data changes.
 */
export function source(actions, render) {
  const st = { choice: LIVE, run: null, attach: null };
  const picker = select([[LIVE, "Live"]], LIVE, { onchange: () => { st.choice = picker.value; load(); } });
  const label = h("span.muted.small");
  actions.append(label, picker, button("Refresh", { iconName: "refresh", onclick: () => { loadRuns(); load(); } }));

  async function loadRuns() {
    try {
      const { runs } = await invoke("runs");
      const keep = picker.value;
      clear(picker, h("option", { value: LIVE }, "Live"), ...runs.map((r) => h("option", { value: r.dir }, `Run ${r.report.id}`)));
      picker.value = [...picker.options].some((o) => o.value === keep) ? keep : LIVE;
    } catch (e) { /* the live view still works */ }
  }

  function liveData() {
    const b = S.bench;
    if (b.running) {
      return { updates: b.telemetry || [], samples: b.samples || [], origin: "benchmark",
        note: (b.telemetry || []).length ? null : "The running benchmark has no VODKA-RAGEFLOW telemetry yet. Stock VODKA has none; a VODKA-RAGEFLOW runtime sends its first record about a second after it starts." };
    }
    const a = st.attach || {};
    return { updates: a.history || [], samples: S.monitor || [], origin: a.pid ? `vodka.exe ${a.pid}` : "none",
      note: a.pid ? null : (a.note || "No VODKA-RAGEFLOW game is running.") };
  }

  async function load() {
    if (st.choice === LIVE) {
      try { st.attach = await invoke("telemetry_state"); } catch (e) { st.attach = { note: e.message }; }
      paint();
      return;
    }
    try {
      const t = await invoke("run_telemetry", { dir: st.choice });
      let samples = [];
      try {
        const byT = new Map();
        for (const [name, points] of (await invoke("run_series", { dir: st.choice })).system || []) {
          for (const [t, v] of points) { const o = byT.get(t) || { t_s: t }; o[name] = v; byT.set(t, o); }
        }
        samples = [...byT.values()].sort((a, b) => a.t_s - b.t_s);
      } catch (e) { /* no system series */ }
      st.run = { updates: t.updates, samples, origin: "finished run", note: t.available ? null : t.note, summary: t.summary };
    } catch (e) { st.run = { updates: [], samples: [], origin: "finished run", note: e.message }; }
    paint();
  }

  function paint() {
    const d = st.choice === LIVE ? liveData() : st.run || { updates: [], samples: [], note: "Loading" };
    const last = d.updates[d.updates.length - 1];
    clear(label, d.updates.length ? badge(`telemetry: ${d.origin}`, "accent") : badge("no telemetry", "warn"),
      last && last.overhead && Number.isFinite(last.overhead.frame_write_ns) ? h("span.faint", ` channel cost ${num(last.overhead.frame_write_ns, 0)} ns/frame`) : null);
    render(d);
  }

  let pending = false;
  const schedule = () => { if (!pending) { pending = true; requestAnimationFrame(() => { pending = false; if (st.choice === LIVE) paint(); }); } };
  const offs = [
    on("bench", (e) => { if (["telemetry", "system", "sync", "finished", "repeat"].includes(e.kind)) schedule(); }),
    on("telemetry", (u) => { if (!st.attach) st.attach = { history: [] }; const hist = st.attach.history || (st.attach.history = []); hist.push(u); if (hist.length > 900) hist.shift(); st.attach.pid = u.pid; st.attach.note = null; schedule(); }),
    on("monitor", schedule),
  ];
  const timer = setInterval(() => { if (st.choice === LIVE && !S.bench.running) load(); }, 3000);
  loadRuns();
  load();
  return () => { offs.forEach((f) => f()); clearInterval(timer); };
}

export { LineChart };
