// Benchmark: scenarios, live sessions, completed runs and comparisons.
// Every statistic shown comes from RAGEFLOW Core (run.json, compare results).

import { h, clear, invoke, panel, badge, button, field, input, select, pathField, toast, showError, modal, when, fmt, num, pick } from "../api.js";
import { LineChart } from "../chart.js";
import { S, on, activeRuntime, syncBench } from "../app.js";

const PHASES = [["starting", "Starting"], ["warming-up", "Warm-up"], ["measuring", "Measuring"], ["finishing", "Finishing"]];

const ui = { tab: "session", selected: new Set(), compare: null, detail: null, editing: null };

function kvText(map) {
  return Object.entries(map || {}).map(([k, v]) => `${k} = ${v}`).join("\n");
}

function parseKv(text, what) {
  const out = {};
  for (const [i, raw] of text.split(/\r?\n/).entries()) {
    const line = raw.trim();
    if (!line || line.startsWith("#")) continue;
    const at = line.indexOf("=");
    if (at < 1) throw new Error(`${what}, line ${i + 1}: write key = value`);
    out[line.slice(0, at).trim()] = line.slice(at + 1).trim();
  }
  return out;
}

function scoredBadge(r) {
  return r.scored ? badge("scored", "ok") : badge("not scored", "warn");
}

// ---------------------------------------------------------------- session

function sessionTab(box) {
  const charts = {
    fps: new LineChart({ unit: "fps", digits: 1, size: "short" }),
    ft: new LineChart({ unit: "ms", digits: 1, size: "short" }),
  };
  const head = h("div");
  const log = h("div.console");
  const done = h("div");
  const startBox = h("div");

  async function renderStart() {
    let scenarios = [];
    try { scenarios = (await invoke("scenarios")).filter((s) => s.scenario); } catch (e) { showError(e); }
    if (S.bench.running) { clear(startBox); return; }
    if (!scenarios.length) {
      clear(startBox, panel("Start a benchmark", "play", h("div.empty", h("b", "No scenarios yet"), h("div", "A scenario says which runtime, profile and route to run, and for how long."),
        h("div.mt", button("New scenario", { kind: "primary", iconName: "plus", onclick: () => { ui.editing = "new"; setTab("scenarios"); } })))));
      return;
    }
    const pickSc = select(scenarios.map((s) => [s.name, s.name]), scenarios[0].name);
    const info = h("div.muted.small");
    const describe = () => {
      const s = scenarios.find((x) => x.name === pickSc.value).scenario;
      const rt = s.runtime || (activeRuntime() ? `${activeRuntime().name} (active)` : "the active runtime (none selected)");
      clear(info, `Runtime ${rt} · profile ${s.profile || "none"} · ${s.repeats} × (${s.warmup_s} s warm-up + ${s.measure_s} s measured) · route ${s.input_script ? "scripted" : "manual"} · ${s.presentmon ? "PresentMon frame times" : "VODKA frame lines only"}`);
    };
    pickSc.addEventListener("change", describe);
    describe();
    clear(startBox, panel("Start a benchmark", "play",
      h("div.row", h("div", { class: "grow" }, field("Scenario", pickSc)), h("div.spacer")),
      h("div.mt", info),
      h("div.notice.mt", "RAGEFLOW starts vodka.exe with a copy of the profile, turns frame generation off, warms up, measures, then closes it. Load into the route yourself unless the scenario has an input script. The dashboard's own sampling pauses during runs."),
      h("div.row.mt", h("div.spacer"), button("Start", { kind: "primary", iconName: "play", onclick: async () => {
        try { await invoke("start_benchmark", { scenario: pickSc.value, gameExe: null }); await syncBench(); render(); }
        catch (e) { showError(e); }
      } }))));
  }

  function render() {
    const b = S.bench;
    if (!b.running && !(b.completed && b.completed.length) && !b.log.length) {
      clear(head);
    } else {
      const st = b.status;
      const now = b.stop_requested ? "finishing" : st ? st.phase : "starting";
      const idx = PHASES.findIndex(([k]) => k === now);
      const pct = st && st.phase_total_s ? Math.min(100, (st.phase_elapsed_s / st.phase_total_s) * 100) : null;
      const bar = h("div.progress" + (b.running && pct === null ? ".indeterminate" : ""), h("div"));
      if (pct !== null) bar.firstChild.style.width = `${pct}%`;
      if (!b.running) bar.firstChild.style.width = "100%";
      clear(head, panel(b.running ? "Session running" : "Last session", "activity",
        h("div.row",
          h(`span.dot${b.running ? ".live" : ""}`),
          h("b", b.scenario || "—"),
          h("span.faint", `label ${b.label || "—"} · runtime ${b.runtime || "unregistered"} · profile ${b.profile || "none"}`),
          h("div.spacer"),
          b.running ? h("span.muted", `run ${b.repeat || 0} of ${b.repeats || "?"}`) : null,
          b.running ? button(b.stop_requested ? "Stopping" : "Stop", { kind: "danger", iconName: "stop", disabled: b.stop_requested, onclick: async () => {
            const ok = await modal("Stop the benchmark?", h("div.muted", "vodka.exe is closed now. The current run is saved but not scored, and no further repeats start."), { confirm: "Stop", kind: "danger" });
            if (ok) { await invoke("stop_benchmark"); S.bench.stop_requested = true; render(); }
          } }) : null),
        b.running ? h("div.phase-steps", PHASES.map(([k, label], i) => h("div" + (i < idx ? ".done" : i === idx ? ".now" : ""), label))) : null,
        bar,
        h("div.row.small.faint.mt", b.running
          ? (st ? `${num(st.elapsed_s, 0)} s since vodka.exe started${st.phase_total_s ? ` · ${num(st.phase_elapsed_s, 0)} of ${num(st.phase_total_s, 0)} s in this phase` : ""}` : "Preparing")
          : `Finished · ${(b.completed || []).length} run(s) saved${b.started_utc ? " · started " + when(b.started_utc) : ""}`),
        b.error ? h("div.notice.bad.mt", b.error) : null,
        b.notes && b.notes.length ? h("div.notice.mt", h("ul", b.notes.map((n) => h("li", n)))) : null));
    }
    renderCharts();
    renderLog();
    renderDone();
    if (!b.running) renderStart(); else clear(startBox);
  }

  function renderCharts() {
    const f = S.bench.frames;
    if (!f.length) {
      const why = S.bench.running ? ["Waiting for VODKA's first frame line", "On a cold shader cache this can take minutes."] : ["Unavailable", "Live frame data appears while a benchmark runs."];
      charts.fps.set([]); charts.ft.set([]); charts.fps.unavailable(...why); charts.ft.unavailable(...why);
      return;
    }
    charts.fps.unavailable(null); charts.ft.unavailable(null);
    const t0 = f[0].t_s ?? 0;
    charts.fps.set([{ name: "FPS", color: "accent", points: f.map((x, i) => [(x.t_s ?? i) - t0, x.fps]) }]);
    charts.ft.set([
      { name: "Frame", color: "orange", points: f.map((x, i) => [(x.t_s ?? i) - t0, x.ms_per_frame]) },
      { name: "GPU wait", color: "violet", fill: false, points: f.map((x, i) => [(x.t_s ?? i) - t0, x.gpu_wait_ms]) },
      { name: "CPU prep", color: "blue", fill: false, points: f.map((x, i) => [(x.t_s ?? i) - t0, x.prep_ms]) },
    ]);
  }

  function renderLog() {
    clear(log, S.bench.log.map((l) => h(l.startsWith("warning") ? "div.w" : "div", l)));
    log.scrollTop = log.scrollHeight;
  }

  function renderDone() {
    const c = S.bench.completed || [];
    clear(done, c.length ? h("div.table-wrap", h("table",
      h("thead", h("tr", h("th", "Run"), h("th", "Result"), h("th.num", "Avg FPS"), h("th.num", "p99 ms"), h("th.num", "1% low"), h("th", "Why not scored"))),
      h("tbody", c.map((r) => h("tr.clickable", { onclick: () => { ui.detail = r.dir; setTab("runs"); } },
        h("td.mono", r.id), h("td", scoredBadge(r)), h("td.num", fmt(r.avg_fps)), h("td.num", fmt(r.p99_ms)), h("td.num", fmt(r.low_1pct_fps)), h("td.muted.small", r.reasons.join("; "))))))) : h("div.faint.small", "Runs appear here as each repeat finishes."));
  }

  clear(box,
    head, h("div.mt", startBox),
    h("div.grid.g-2.mt",
      panel("Frame rate (VODKA, 1 s averages)", "bench", charts.fps.el),
      panel("Frame time, CPU prep and GPU wait", "activity", h("div.legend", legendItem("#ff8a3d", "frame"), legendItem("#a78bfa", "GPU wait"), legendItem("#60a5fa", "CPU prep")), h("div.mt", charts.ft.el))),
    h("div.grid.g-2.mt", panel("Session log", "layers", log), panel("Completed runs", "check", done)));
  render();
  const off = on("bench", (e) => {
    if (e.kind === "frame") renderCharts();
    else if (e.kind === "log") { renderLog(); }
    else if (e.kind !== "system") render();
  });
  return () => { off(); charts.fps.destroy(); charts.ft.destroy(); };
}

function legendItem(color, text) {
  const i = h("i"); i.style.background = color;
  return h("span", i, text);
}

// ---------------------------------------------------------------- scenarios

async function scenariosTab(box) {
  let list = [], profiles = [];
  try { [list, profiles] = await Promise.all([invoke("scenarios"), invoke("profiles")]); } catch (e) { showError(e); }
  const reg = S.registry || { runtimes: [] };

  async function editor(sc, isNew) {
    const f = {
      name: input({ value: sc.name }),
      label: input({ value: sc.label }),
      runtime: select([["", `Active runtime${activeRuntime() ? " (" + activeRuntime().name + ")" : ""}`], ...reg.runtimes.map((r) => [r.name, r.name])], sc.runtime || ""),
      profile: select([["", "None (VODKA defaults, no save)"], ...profiles.map((p) => [p, p])], sc.profile || ""),
      game: pathField(sc.game_exe, { title: "game_scarlett_master.exe", filters: [{ name: "Title executable", extensions: ["exe"] }] }),
      route: pathField(sc.input_script, { title: "Input script for a repeatable route" }),
      presentmon: pathField(sc.presentmon, { title: "PresentMon.exe", filters: [{ name: "PresentMon", extensions: ["exe"] }] }),
      warmup: input({ type: "number", min: 0, step: 5, value: sc.warmup_s }),
      measure: input({ type: "number", min: 10, max: 3600, step: 10, value: sc.measure_s }),
      repeats: input({ type: "number", min: 1, max: 20, step: 1, value: sc.repeats }),
      startup: input({ type: "number", min: 10, step: 30, value: sc.startup_timeout_s }),
      console: select([["series-s", "Series S"], ["series-x", "Series X"]], sc.console),
      skip: h("input", { type: "checkbox", checked: sc.skip_intro }),
      stream: input({ type: "number", min: 256, max: 65536, placeholder: "VODKA default", value: sc.stream_budget_mb ?? "" }),
      card: input({ type: "number", min: 256, max: 65536, placeholder: "VODKA default", value: sc.card_budget_mb ?? "" }),
      settings: h("textarea.input", { spellcheck: "false", placeholder: "One key = value per line" }),
      env: h("textarea.input", { spellcheck: "false", placeholder: "One NAME = value per line" }),
    };
    f.settings.value = kvText(sc.settings);
    f.env.value = kvText(sc.env);
    const err = h("div");
    const opt = (v) => (v && v.trim() ? v.trim() : null);
    const numOrNull = (v) => (v === "" ? null : Number(v));
    async function save(andRun) {
      clear(err);
      try {
        const out = {
          ...sc,
          name: f.name.value.trim(), label: f.label.value.trim(),
          runtime: f.runtime.value || null, vodka_exe: f.runtime.value ? null : sc.vodka_exe,
          profile: f.profile.value || null, source_data_dir: f.profile.value ? null : sc.source_data_dir,
          game_exe: opt(f.game.input.value), input_script: opt(f.route.input.value), presentmon: opt(f.presentmon.input.value),
          warmup_s: Number(f.warmup.value), measure_s: Number(f.measure.value), repeats: Number(f.repeats.value), startup_timeout_s: Number(f.startup.value),
          console: f.console.value, skip_intro: f.skip.checked,
          stream_budget_mb: numOrNull(f.stream.value), card_budget_mb: numOrNull(f.card.value),
          settings: parseKv(f.settings.value, "Settings overrides"), env: parseKv(f.env.value, "Environment"),
        };
        if (!out.game_exe) throw new Error("Choose the title executable (game_scarlett_master.exe). RAGEFLOW does not read other launchers' settings to find it.");
        await invoke("save_scenario", { scenario: out });
        if (!isNew && sc.name !== out.name) await invoke("delete_scenario", { name: sc.name });
        toast(`Scenario ${out.name} saved`, "ok");
        ui.editing = null;
        if (andRun) {
          await invoke("start_benchmark", { scenario: out.name, gameExe: null });
          await syncBench();
          setTab("session");
        } else scenariosTab(box);
      } catch (e) { clear(err, h("div.notice.bad", e.message)); }
    }
    clear(box, panel(isNew ? "New scenario" : `Edit ${sc.name}`, "bench",
      h("div.form.three",
        field("Name", f.name, "Used for run folders."),
        field("Label", f.label, "Group for comparisons, e.g. A (baseline) or B (a change)."),
        field("Runtime", f.runtime),
        field("Profile", f.profile, "Settings, bindings and saves each run starts from (a copy)."),
        field("Console", f.console),
        h("label.check.field", f.skip, "Skip the intro (-skipToIIS)"),
        h("div.full", field("Title executable", f.game, "game_scarlett_master.exe in your game folder. Only read.")),
        h("div.full", field("Route: input script (optional)", f.route, "LARP_INPUT_SCRIPT: timed pad input for a repeatable route. Without it, drive the route yourself after loading in.")),
        h("div.full", field("PresentMon (optional)", f.presentmon, "For exact per-frame times, 1% and 0.1% lows. Without it, frame times come from VODKA's 5-second summaries.")),
        field("Warm-up (s)", f.warmup), field("Measured (s)", f.measure), field("Repeats", f.repeats),
        field("Start timeout (s)", f.startup, "How long to wait for the first frame line."),
        field("Stream budget (MB)", f.stream), field("Card budget (MB)", f.card),
        h("div.full", h("div.grid.g-2",
          field("settings.ini overrides for this scenario", f.settings, "Applied to each run's own copy only. One key = value per line."),
          field("Environment for this scenario", f.env, "Added to vodka.exe for these runs, over the profile's. Variables RAGEFLOW sets itself are refused.")))),
      err,
      h("div.row.mt", !isNew ? button("Delete", { kind: "danger", iconName: "trash", onclick: async () => {
        if (await modal(`Delete scenario ${sc.name}?`, h("div.muted", "Its runs stay in the runs folder."), { confirm: "Delete", kind: "danger" })) {
          try { await invoke("delete_scenario", { name: sc.name }); ui.editing = null; scenariosTab(box); } catch (e) { showError(e); }
        }
      } }) : null, h("div.spacer"),
      button("Cancel", { kind: "ghost", onclick: () => { ui.editing = null; scenariosTab(box); } }),
      button("Save", { onclick: () => save(false) }),
      button("Save and run", { kind: "primary", iconName: "play", disabled: S.bench.running, onclick: () => save(true) }))));
  }

  if (ui.editing) {
    const e = ui.editing; ui.editing = null;
    if (e === "new") { try { return editor(await invoke("new_scenario"), true); } catch (err) { showError(err); } }
    else { const s = list.find((x) => x.name === e); if (s && s.scenario) return editor(s.scenario, false); }
  }

  const rows = list.map((s) => s.scenario
    ? h("tr.clickable", { onclick: () => editor(s.scenario, false) },
      h("td", h("b", s.name)), h("td", s.scenario.label), h("td", s.scenario.runtime || h("span.faint", "active")), h("td", s.scenario.profile || h("span.faint", "none")),
      h("td", s.scenario.input_script ? badge("scripted") : badge("manual")), h("td.num", `${s.scenario.repeats} × ${s.scenario.measure_s} s`),
      h("td", Object.keys(s.scenario.settings).length + Object.keys(s.scenario.env).length ? badge(`${Object.keys(s.scenario.settings).length + Object.keys(s.scenario.env).length} overrides`, "accent") : h("span.faint", "none")))
    : h("tr", h("td", h("b", s.name)), h("td", { colspan: 6 }, h("span.badge.bad", "unreadable"), " ", h("span.small.muted", s.error))));
  clear(box, panel("Scenarios", "bench",
    list.length ? h("div.table-wrap", h("table", h("thead", h("tr", h("th", "Name"), h("th", "Label"), h("th", "Runtime"), h("th", "Profile"), h("th", "Route"), h("th.num", "Runs"), h("th", "Overrides"))), h("tbody", rows)))
      : h("div.empty", h("b", "No scenarios yet"), h("div", "Create one to start benchmarking.")),
    h("div.row.mt", h("div.spacer"), button("New scenario", { kind: "primary", iconName: "plus", onclick: async () => { try { editor(await invoke("new_scenario"), true); } catch (e) { showError(e); } } }))));
}

// ---------------------------------------------------------------- runs

async function runsTab(box) {
  clear(box, h("div.row", h("span.spin"), h("span.faint", "Reading runs")));
  let data;
  try { data = await invoke("runs"); } catch (e) { clear(box, h("div.notice.bad", e.message)); return; }
  const runs = data.runs;
  for (const d of [...ui.selected]) if (!runs.some((r) => r.dir === d)) ui.selected.delete(d);
  const detail = h("div");
  const selInfo = h("span.muted.small");
  const cmpBtn = button("Compare selected", { kind: "primary", iconName: "bench", onclick: () => setTab("compare") });
  const updateSel = () => { selInfo.textContent = `${ui.selected.size} selected`; cmpBtn.disabled = ui.selected.size < 2; };

  async function showDetail(r) {
    ui.detail = r.dir;
    const rep = r.report;
    const n = rep.native;
    const ft = new LineChart({ unit: "ms", digits: 1, size: "short" });
    const fps = new LineChart({ unit: "fps", digits: 1, size: "short" });
    const sys = new LineChart({ unit: "%", yMin: 0, yMax: 100, digits: 0, size: "short" });
    clear(detail, panel(`Run ${rep.id}`, "activity",
      h("div.row.wrap", rep.validity.scored ? badge("scored", "ok") : badge("not scored", "warn"), badge(`frames from ${rep.frame_source}`), badge(`bound: ${rep.bound.bound}`), rep.config.runtime ? badge(`${rep.config.runtime.name} ${rep.config.runtime.version || ""}`, "accent") : badge("unregistered runtime")),
      rep.validity.reasons.length ? h("div.notice.warn.mt", h("ul", rep.validity.reasons.map((x) => h("li", x)))) : null,
      h("div.grid.g-6.mt",
        statBox("Avg FPS", fmt(r.avg_fps)),
        statBox("p50", fmt(n ? n.p50_ms : null, 1, "ms")), statBox("p99", fmt(n ? n.p99_ms : null, 1, "ms")),
        statBox("1% low", n && n.low_1pct_fps != null ? fmt(n.low_1pct_fps, 1, "fps") : "unavailable"),
        statBox("0.1% low", n && n.low_01pct_fps != null ? fmt(n.low_01pct_fps, 1, "fps") : "unavailable"),
        statBox("Hitches ≥50 ms", n ? `${num(n.hitches_per_min_50ms, 2)}/min` : "unavailable")),
      h("div.grid.g-3.mt", h("div", h("div.panel-note", "Frame time"), ft.el), h("div", h("div.panel-note", "VODKA FPS per second"), fps.el), h("div", h("div.panel-note", "CPU (process) and GPU 3D (process)"), sys.el)),
      !n ? h("div.notice.mt", "Per-frame times are unavailable for this run (it had no PresentMon capture), so percentiles and lows are not shown.",
        rep.vodka.windows ? ` VODKA's 5-second windows: median of window p99 ${num(rep.vodka.windows.median_window_p99_ms, 1)} ms, worst window p99 ${num(rep.vodka.windows.worst_window_p99_ms, 1)} ms, longest ${num(rep.vodka.windows.longest_ms, 1)} ms.` : "") : null,
      rep.vodka.activity.length ? h("div.notice.mt", h("b", "What VODKA reported"), h("ul", rep.vodka.activity.map((x) => h("li", x)))) : null,
      rep.warnings.length ? h("div.notice.mt", h("b", "Warnings"), h("ul", rep.warnings.map((x) => h("li", x)))) : null,
      h("div.kv.mt",
        h("div.k", "Started"), h("div.v", when(rep.started_utc)),
        h("div.k", "Window"), h("div.v", `${rep.config.warmup_s} s warm-up, ${rep.config.measure_s} s measured`),
        h("div.k", "Upscaler"), h("div.v", rep.config.upscaler || "not set"),
        h("div.k", "Overrides"), h("div.v.mono.small", [...Object.entries(rep.config.settings_overrides), ...Object.entries(rep.config.env)].map(([k, v]) => `${k}=${v}`).join("  ") || "none"),
        h("div.k", "Exit"), h("div.v.small", rep.exit || ""),
        h("div.k", "Folder"), h("div.v.mono.small.faint", r.dir))));
    try {
      const s = await invoke("run_series", { dir: r.dir });
      if (s.t_s.length) ft.set([{ name: s.source === "presentmon" ? "Frame (PresentMon)" : "Frame (VODKA, 1 s avg)", color: "orange", points: s.t_s.map((t, i) => [t, s.frame_ms[i]]) }]);
      else ft.unavailable("Unavailable", "This run has no frame data.");
      if (s.fps.length) fps.set([{ name: "FPS", color: "accent", points: s.fps_t_s.map((t, i) => [t, s.fps[i]]) }]);
      else fps.unavailable("Unavailable", "No VODKA frame lines in the window.");
      const pick2 = (name) => (s.system.find(([k]) => k === name) || [null, []])[1];
      const cpu = pick2("cpu_process_pct"), gpu = pick2("gpu_3d_process_pct");
      if (cpu.length || gpu.length) sys.set([{ name: "CPU vodka.exe", color: "blue", points: cpu }, { name: "GPU 3D vodka.exe", color: "violet", points: gpu }]);
      else sys.unavailable("Unavailable", "No system samples for this run (counters are Windows-only).");
    } catch (e) { ft.unavailable("Unavailable", e.message); }
    detail.scrollIntoView({ behavior: "smooth", block: "start" });
  }

  const table = runs.length ? h("div.table-wrap", h("table",
    h("thead", h("tr", h("th", ""), h("th", "Started"), h("th", "Scenario"), h("th", "Label"), h("th", "Runtime"), h("th", "Result"), h("th.num", "Avg FPS"), h("th.num", "p99 ms"), h("th.num", "1% low"), h("th", "Frames"))),
    h("tbody", runs.map((r) => {
      const rep = r.report;
      const cb = h("input", { type: "checkbox", checked: ui.selected.has(r.dir) });
      cb.addEventListener("click", (e) => e.stopPropagation());
      cb.addEventListener("change", () => { cb.checked ? ui.selected.add(r.dir) : ui.selected.delete(r.dir); tr.classList.toggle("selected", cb.checked); updateSel(); });
      const tr = h("tr.clickable" + (ui.selected.has(r.dir) ? ".selected" : ""), { onclick: () => showDetail(r) },
        h("td", cb), h("td.small", when(rep.started_utc)), h("td", rep.scenario), h("td", rep.label),
        h("td", rep.config.runtime ? rep.config.runtime.name : h("span.faint", "unregistered")),
        h("td", rep.validity.scored ? badge("scored", "ok") : badge("not scored", "warn")),
        h("td.num", fmt(r.avg_fps)), h("td.num", fmt(rep.native ? rep.native.p99_ms : null)),
        h("td.num", fmt(rep.native ? rep.native.low_1pct_fps : null)), h("td.small.muted", rep.frame_source));
      return tr;
    })))) : h("div.empty", h("b", "No runs yet"), h("div", "Runs RAGEFLOW records appear here, newest first."));
  clear(box,
    panel("Completed runs", "check",
      h("div.row", selInfo, h("div.spacer"), button("Refresh", { kind: "ghost", iconName: "refresh", onclick: () => runsTab(box) }), cmpBtn),
      h("div.mt", table),
      data.unreadable.length ? h("div.notice.warn.mt", `${data.unreadable.length} run folder(s) could not be read.`) : null),
    h("div.mt", detail));
  updateSel();
  const d = runs.find((r) => r.dir === ui.detail);
  if (d) showDetail(d);
}

function statBox(label, value) {
  return h("div.stat", h("div.label", label), h("div.value" + (value === "unavailable" ? ".na" : ""), value === "unavailable" ? "Unavailable" : value));
}

// ---------------------------------------------------------------- compare

async function compareTab(box) {
  let runs = [];
  try { runs = (await invoke("runs")).runs.filter((r) => ui.selected.has(r.dir)); } catch (e) { showError(e); }
  if (runs.length < 2) {
    clear(box, panel("Compare", "bench", h("div.empty", h("b", "Select runs to compare"), h("div", "Tick at least two runs on the Runs tab, for example three baseline runs and three with a change."),
      h("div.mt", button("Choose runs", { kind: "primary", onclick: () => setTab("runs") })))));
    return;
  }
  const groupBy = { runtime: false };
  const groups = () => [...new Set(runs.map((r) => (groupBy.runtime ? (r.report.config.runtime ? r.report.config.runtime.name : "unregistered") : r.report.label)))].sort();
  const base = select([], "");
  const fillBase = () => { clear(base, groups().map((g) => h("option", { value: g }, g))); };
  const seg = h("div.seg",
    h("button.on", { type: "button", onclick: (e) => { groupBy.runtime = false; segOn(e.target); fillBase(); } }, "By label"),
    h("button", { type: "button", onclick: (e) => { groupBy.runtime = true; segOn(e.target); fillBase(); } }, "By runtime"));
  const segOn = (b) => { for (const x of seg.children) x.classList.toggle("on", x === b); };
  fillBase();
  const out = h("div");
  const args = () => ({ dirs: runs.map((r) => r.dir), byRuntime: groupBy.runtime, baseline: base.value });

  function renderResult(c) {
    clear(out,
      c.notes.length ? h("div.notice.mt", h("ul", c.notes.map((n) => h("li", n)))) : null,
      ...c.candidates.map(([g, deltas]) => panel(`${g.label} vs ${c.baseline.label}`, "bench",
        h("div.faint.small", `${c.baseline.label}: ${c.baseline.runs.length} scored run(s) · ${g.label}: ${g.runs.length} scored run(s). Medians over each group's scored runs; "ranges separate" means no overlap between the groups' min–max, with at least three runs each.`),
        h("div.table-wrap.mt", h("table",
          h("thead", h("tr", h("th", "Metric"), h("th.num", c.baseline.label), h("th.num", g.label), h("th.num", "Change"), h("th", "Verdict"))),
          h("tbody", deltas.map((d) => h("tr",
            h("td.mono", d.metric), h("td.num", num(d.baseline, 2)), h("td.num", num(d.candidate, 2)),
            h("td.num" + (d.better === true ? ".better" : d.better === false ? ".worse" : ""), `${d.change_pct >= 0 ? "+" : ""}${num(d.change_pct, 2)}%`),
            h("td", d.better === null ? badge("same") : badge(`${d.better ? "better" : "worse"}, ${d.separated ? "ranges separate" : "ranges overlap"}`, d.separated ? (d.better ? "ok" : "bad") : ""))))))),
        [c.baseline, g].some((x) => x.skipped.length) ? h("div.notice.warn.mt", h("b", "Runs left out (not scored)"), h("ul", [...c.baseline.skipped, ...g.skipped].map((s) => h("li.small", s)))) : null)));
    out.querySelectorAll(".panel").forEach((p) => p.classList.add("mt"));
  }

  clear(box, panel("Compare runs", "bench",
    h("div.row.wrap", field("Group runs", seg), field("Baseline", base), h("div.spacer"),
      button("Compare", { kind: "primary", iconName: "bench", onclick: async () => {
        try { ui.compare = await invoke("compare_runs", args()); renderResult(ui.compare); } catch (e) { clear(out, h("div.notice.bad.mt", e.message)); }
      } }),
      button("Export report", { iconName: "download", onclick: async () => {
        try {
          const dir = await pick({ directory: true, title: "Folder for compare.json, compare.csv and report.md" });
          if (!dir) return;
          const files = await invoke("export_comparison", { ...args(), out: dir });
          toast(`Wrote ${files.length} files to ${dir}`, "ok");
        } catch (e) { showError(e); }
      } })),
    h("div.faint.small.mt", `${runs.length} runs selected: ${[...new Set(runs.map((r) => r.report.scenario))].join(", ")}`)),
  out);
}

// ---------------------------------------------------------------- page

let setTab = () => {};

export default {
  title: "Benchmark",
  subtitle: "Scenarios, live sessions, completed runs and A/B comparisons.",
  mount(root) {
    const tabs = h("div.tabs");
    const box = h("div.mt");
    let cleanup = null;
    const TABS = [["session", "Session"], ["scenarios", "Scenarios"], ["runs", "Runs"], ["compare", "Compare"]];
    setTab = (t) => {
      ui.tab = t;
      if (cleanup) { cleanup(); cleanup = null; }
      clear(tabs, TABS.map(([k, label]) => h("div.tab" + (k === t ? ".active" : ""), { onclick: () => setTab(k) }, label)));
      clear(box);
      if (t === "session") cleanup = sessionTab(box);
      else if (t === "scenarios") scenariosTab(box);
      else if (t === "runs") runsTab(box);
      else compareTab(box);
    };
    root.append(tabs, box);
    setTab(ui.tab);
    const off = on("bench", (e) => { if (e.kind === "run-done" && ui.tab === "runs") runsTab(box); });
    return () => { off(); if (cleanup) cleanup(); };
  },
};
