// RAGEFLOW app shell: navigation, shared state and event wiring.

import { h, clear, icon, invoke, listen, toast, badge } from "./api.js";
import dashboard from "./pages/dashboard.js";
import runtimes from "./pages/runtimes.js";
import benchmark from "./pages/benchmark.js";
import optimize from "./pages/optimize.js";
import memory from "./pages/memory.js";
import streaming from "./pages/streaming.js";

const PAGES = { dashboard, runtimes, benchmark, memory, streaming, optimize };
const NAV = [
  ["dashboard", "Dashboard", "dashboard"],
  ["runtimes", "Runtimes", "runtime"],
  ["benchmark", "Benchmark", "bench"],
  ["memory", "Memory", "layers"],
  ["streaming", "Streaming", "download"],
  ["optimize", "Optimization", "tune"],
];

// ---------------------------------------------------------------- shared state

const subs = new Map();
export const S = {
  info: null,
  registry: null,
  bench: { running: false, frames: [], samples: [], telemetry: [], log: [], completed: [], notes: [] },
  monitor: [],
};

export function on(topic, fn) {
  if (!subs.has(topic)) subs.set(topic, new Set());
  subs.get(topic).add(fn);
  return () => subs.get(topic).delete(fn);
}

export function emit(topic, data) {
  for (const fn of subs.get(topic) || []) {
    try { fn(data); } catch (e) { console.error(e); }
  }
}

export async function refreshRegistry() {
  try {
    S.registry = await invoke("runtimes");
  } catch (e) {
    S.registry = { runtimes: [], active: null, error: e.message };
  }
  emit("registry", S.registry);
  renderStatus();
  return S.registry;
}

export function activeRuntime() {
  const r = S.registry;
  if (!r || !r.active) return null;
  return r.runtimes.find((x) => x.name === r.active) || null;
}

const MAX = 900;
function push(arr, v) { arr.push(v); if (arr.length > MAX) arr.shift(); }

function onBench(e) {
  const b = S.bench;
  switch (e.kind) {
    case "started": b.running = true; b.repeats = e.repeats; break;
    case "repeat": b.repeat = e.repeat; b.repeats = e.repeats; b.frames = []; b.samples = []; b.telemetry = []; b.status = null; break;
    case "status": b.status = e.status; break;
    case "frame": push(b.frames, e.frame); break;
    case "system": push(b.samples, e.sample); break;
    case "telemetry": push(b.telemetry || (b.telemetry = []), e.update); break;
    case "log": push(b.log, e.line); break;
    case "run-done": b.completed.push(e.run); break;
    case "finished":
      b.running = false; b.stop_requested = false; b.error = e.error;
      if (e.error) toast(`Benchmark ended with an error: ${e.error}`, "bad");
      else toast(e.stopped ? "Benchmark stopped. Runs already finished are saved." : "Benchmark finished. Runs are saved.", e.stopped ? "" : "ok");
      break;
  }
  emit("bench", e);
  if (["started", "repeat", "status", "finished", "run-done"].includes(e.kind)) renderStatus();
}

export async function syncBench() {
  try {
    const s = await invoke("benchmark_state");
    S.bench = { ...s, frames: [...s.frames], samples: [...s.samples], telemetry: [...(s.telemetry || [])], log: [...s.log], completed: [...s.completed] };
    emit("bench", { kind: "sync" });
    renderStatus();
  } catch (e) { /* the shell still works without it */ }
}

// ---------------------------------------------------------------- shell

const statusBox = h("div.side-status");
const versionBox = h("div.side-version");
const title = h("h1");
const subtitle = h("div.subtitle");
const actions = h("div.actions");
const content = h("div.content");
const navEls = {};
let current = null;
let cleanup = null;

function renderStatus() {
  const rt = activeRuntime();
  const b = S.bench;
  const phase = b.running
    ? (b.stop_requested ? "Stopping" : b.status ? { starting: "Starting", "warming-up": "Warming up", measuring: "Measuring", finishing: "Finishing" }[b.status.phase] : "Preparing")
    : "Idle";
  clear(
    statusBox,
    h("div.row", h("span.label", "Runtime"), rt ? h("span.ellipsis", rt.name) : h("span.faint", "none selected")),
    h("div.row", h("span.label", "Session"), h("span.row", h(`span.dot${b.running ? ".live" : ""}`), phase)),
    b.running && b.repeats ? h("div.row", h("span.label", "Run"), `${b.repeat || 0} of ${b.repeats}`) : null,
  );
}

function go(name) {
  if (!PAGES[name]) name = "dashboard";
  if (current === name && cleanup) return;
  if (cleanup) { try { cleanup(); } catch (e) { console.error(e); } }
  current = name;
  for (const [k, el] of Object.entries(navEls)) el.classList.toggle("active", k === name);
  const page = PAGES[name];
  title.textContent = page.title;
  subtitle.textContent = page.subtitle || "";
  clear(actions);
  const root = h("div.page");
  clear(content, root);
  content.scrollTop = 0;
  cleanup = page.mount(root, { actions, go: (n) => { location.hash = n; } }) || null;
}

function shell() {
  const nav = h("nav.nav");
  for (const [key, label, ic] of NAV) {
    const item = h("div.nav-item", { onclick: () => { location.hash = key; } }, icon(ic), label);
    navEls[key] = item;
    nav.appendChild(item);
  }
  const brand = h("div.brand",
    h("div.brand-mark", (() => { const i = icon("bench"); i.setAttribute("width", "20"); i.setAttribute("height", "20"); i.style.color = "#ff6b4a"; return i; })()),
    h("div", h("div.brand-name", "RAGE", h("span", "FLOW")), h("div.brand-sub", "Performance launcher")));
  document.body.appendChild(
    h("div.app",
      h("aside.sidebar", brand, h("div.nav-section", "Workspace"), nav, statusBox, versionBox),
      h("main.main", h("header.topbar", h("div", title, subtitle), actions), content)),
  );
}

async function start() {
  shell();
  renderStatus();
  window.addEventListener("hashchange", () => go(location.hash.slice(1)));
  listen("bench", onBench);
  listen("monitor-sample", (s) => { push(S.monitor, s.sample); emit("monitor", s.sample); });
  listen("telemetry", (u) => emit("telemetry", u));
  try {
    S.info = await invoke("app_info");
    clear(versionBox, `RAGEFLOW ${S.info.version}`, S.info.windows ? null : badge("not Windows", "warn"));
    if (S.info.home_error) toast(`RAGEFLOW's folder is unavailable: ${S.info.home_error}`, "bad");
  } catch (e) {
    clear(versionBox, "backend unavailable");
    toast(e.message, "bad");
  }
  try { const m = await invoke("monitor_history"); S.monitor = m.samples; } catch (e) { /* none yet */ }
  await Promise.all([refreshRegistry(), syncBench()]);
  go(location.hash.slice(1) || "dashboard");
}

start();
