// Dashboard: hardware, the selected runtime, the session, and live counters.

import { h, clear, invoke, measured, fmt, mib, num, panel, badge, button, showError, toast, flavorLabel } from "../api.js";
import { LineChart, sparkline } from "../chart.js";
import { S, on, activeRuntime, refreshRegistry } from "../app.js";

const PHASES = { starting: "Starting", "warming-up": "Warming up", measuring: "Measuring", finishing: "Finishing" };

function hwPanel(hw) {
  const i = hw.info;
  const os = measured(i.os);
  const ram = measured(i.ram);
  const gpus = measured(i.gpus);
  const gpu = gpus.ok ? gpus.value.find((g) => g.kind === "hardware" && g.high_performance) || gpus.value.filter((g) => g.kind === "hardware").sort((a, b) => b.dedicated_vram_mib - a.dedicated_vram_mib)[0] : null;
  const v = (m, f = (x) => x) => { const r = measured(m); return r.ok ? f(r.value) : h("span.faint", { title: r.reason }, "unavailable"); };
  const rows = [
    ["Windows", os.ok ? `${os.value.name}${os.value.version ? " " + os.value.version : ""}${os.value.build ? " (build " + os.value.build + ")" : ""}` : h("span.faint", { title: os.reason }, "unavailable")],
    ["CPU", v(i.cpu.model)],
    ["Cores", h("span", [["physical_cores", (x) => `${x} cores`, "cores"], ["logical_processors", (x) => `${x} threads`, "threads"], ["l3_largest_mib", (x) => `L3 ${x} MiB`, "L3"]]
      .map(([k, f, name]) => { const r = measured(i.cpu[k]); return r.ok ? h("span", f(r.value)) : h("span.faint", { title: r.reason }, `${name} unavailable`); })
      .flatMap((el, n) => (n ? [", ", el] : [el])))],
    ["GPU", gpu ? gpu.name : h("span.faint", { title: gpus.ok ? "no hardware GPU found" : gpus.reason }, "unavailable")],
    ["VRAM", gpu ? h("span", mib(gpu.dedicated_vram_mib), " dedicated, budget ", v(gpu.budget_mib, mib)) : h("span.faint", "unavailable")],
    ["Driver", gpu ? h("span", v(gpu.driver_version), gpu.nvidia_driver ? ` (NVIDIA ${gpu.nvidia_driver})` : "") : h("span.faint", "unavailable")],
    ["RAM", ram.ok ? `${mib(ram.value.total_mib)} total, ${mib(ram.value.available_mib)} free` : h("span.faint", { title: ram.reason }, "unavailable")],
    ["GPU scheduling", v(i.hardware_gpu_scheduling, (x) => (x ? "on" : "off"))],
  ];
  const match = hw.target_notes.length === 0;
  return h("div",
    h("div.kv", rows.flatMap(([k, val]) => [h("div.k", k), h("div.v", val)])),
    h("div.mt", match
      ? h("div.notice.ok", "Matches the RAGEFLOW target: RTX 3060 12 GB, Ryzen 7 7800X3D, 32 GB.")
      : h("div.notice", h("b", "Differences from the target PC (RTX 3060 12 GB, Ryzen 7 7800X3D, 32 GB)"), h("ul", hw.target_notes.map((n) => h("li", n))))));
}

function runtimePanel(state) {
  const rt = activeRuntime();
  const box = h("div");
  if (!rt) {
    return h("div.empty", h("b", "No runtime selected"), h("div", "Register a VODKA or VODKA-RAGEFLOW build and select it."),
      h("div.mt", button("Open Runtimes", { kind: "primary", iconName: "runtime", onclick: () => { location.hash = "runtimes"; } })));
  }
  const ver = state.verify;
  const integrity = !ver ? badge("not checked this session")
    : ver.error ? badge("check failed", "bad")
    : ver.ok ? badge("files unchanged", "ok") : badge("files changed", "bad");
  clear(box,
    h("div.row", h("div", h("div.row", h("span", { class: "rt-name" }, h("b", rt.name)), badge(flavorLabel(rt.flavor), "accent"), badge(rt.ownership === "managed" ? "RAGEFLOW copy" : "registered, read-only")))),
    h("div.kv.mt",
      h("div.k", "Version"), h("div.v", rt.version || h("span.faint", "unknown")),
      h("div.k", "Build"), h("div.v.mono", rt.build_id || h("span.faint", "no build ID")),
      h("div.k", "CPU target"), h("div.v", rt.cpu_x86_64_v3 ? "x86-64-v3 (AVX2)" : "no x86-64-v3 marker"),
      h("div.k", "Files"), h("div.v", `${rt.files.length} recorded`),
      h("div.k", "Integrity"), h("div.v", h("span.row", integrity, ver && !ver.ok && !ver.error ? h("span.faint.small", [...ver.missing_required, ...ver.missing, ...ver.changed, ...ver.added].slice(0, 3).join(", ")) : null)),
      h("div.k", "Folder"), h("div.v.mono.faint", rt.root)),
    h("div.row.mt",
      button("Verify files", { iconName: "shield", onclick: async () => {
        try { const [r] = await invoke("verify_runtime", { name: rt.name }); state.verify = r; toast(r.ok ? `${rt.name}: files unchanged` : `${rt.name}: files changed since it was added`, r.ok ? "ok" : "bad"); }
        catch (e) { state.verify = { error: e.message }; showError(e); }
        state.renderRuntime();
      } }),
      button("Runtimes", { kind: "ghost", onclick: () => { location.hash = "runtimes"; } })));
  return box;
}

function sessionPanel() {
  const b = S.bench;
  if (!b.running) {
    const last = b.completed && b.completed.length ? b.completed[b.completed.length - 1] : null;
    return h("div",
      h("div.row", h("span.dot"), h("b", "Idle"), h("span.faint", "No benchmark running")),
      last ? h("div.kv.mt", h("div.k", "Last run"), h("div.v.mono.small", last.id), h("div.k", "Result"), h("div.v", last.scored ? badge("scored", "ok") : badge("not scored", "warn"), " ", fmt(last.avg_fps, 1, "fps avg"))) : null,
      h("div.row.mt", button("Start a benchmark", { kind: "primary", iconName: "play", onclick: () => { location.hash = "benchmark"; } })));
  }
  const st = b.status;
  const pct = st && st.phase_total_s ? Math.min(100, (st.phase_elapsed_s / st.phase_total_s) * 100) : null;
  const bar = h("div.progress" + (pct === null ? ".indeterminate" : ""), h("div"));
  if (pct !== null) bar.firstChild.style.width = `${pct}%`;
  return h("div",
    h("div.row", h("span.dot.live"), h("b", b.stop_requested ? "Stopping" : st ? PHASES[st.phase] : "Preparing"), h("span.faint", `${b.scenario || ""} · run ${b.repeat || 0} of ${b.repeats || "?"}`)),
    h("div.mt", bar),
    h("div.kv.mt",
      h("div.k", "Runtime"), h("div.v", b.runtime || "unregistered"),
      h("div.k", "Profile"), h("div.v", b.profile || h("span.faint", "none")),
      h("div.k", "Elapsed"), h("div.v", st ? `${num(st.elapsed_s, 0)} s` : "—")),
    h("div.row.mt", button("Open session", { iconName: "bench", onclick: () => { location.hash = "benchmark"; } })));
}

function tile(label, color) {
  const value = h("div.value");
  const sub = h("div.sub");
  const canvas = h("canvas");
  const el = h("div.stat" + (color === "accent" ? ".accent" : ""), h("div.label", label), value, sub, canvas);
  return {
    el,
    set(v, unit, subText, series, reason) {
      if (v === null || v === undefined || !Number.isFinite(v)) {
        clear(value, "Unavailable"); value.className = "value na"; value.title = reason || "";
      } else {
        clear(value, num(v, unit === "%" || unit === "fps" ? 0 : 1), unit ? h("small", unit) : null); value.className = "value"; value.title = "";
      }
      sub.textContent = subText || "";
      sparkline(canvas, series || [], color);
    },
  };
}

export default {
  title: "Dashboard",
  subtitle: "Hardware, runtime and live performance. Values RAGEFLOW cannot read are shown as unavailable.",
  mount(root, { actions }) {
    const state = {};
    const hwBox = h("div", h("div.row", h("span.spin"), h("span.faint", "Reading hardware")));
    const rtBox = h("div");
    const sessBox = h("div");
    state.renderRuntime = () => clear(rtBox, runtimePanel(state));
    const renderSession = () => clear(sessBox, sessionPanel());

    const tiles = {
      fps: tile("FPS", "accent"), ft: tile("Frame time", "orange"), cpu: tile("CPU", "blue"),
      gpu: tile("GPU 3D", "violet"), ram: tile("RAM used", "green"), vram: tile("VRAM used", "cyan"),
    };
    const fpsChart = new LineChart({ unit: "fps", digits: 1 });
    const ftChart = new LineChart({ unit: "ms", digits: 1 });
    const loadChart = new LineChart({ unit: "%", yMin: 0, yMax: 100, digits: 0 });
    const memChart = new LineChart({ unit: "MiB", digits: 0, fill: false });

    actions.append(button("Refresh hardware", { iconName: "refresh", onclick: () => loadHw(true) }));

    root.append(
      h("div.grid.g-3",
        panel("Hardware", "chip", hwBox),
        panel("Selected runtime", "runtime", rtBox),
        panel("Runtime status", "activity", sessBox)),
      h("div.grid.g-6.mt", Object.values(tiles).map((t) => t.el)),
      h("div.grid.g-2.mt",
        panel("Frame rate", "bench", h("div.panel-note", "VODKA's once-a-second frame line during a benchmark. Exact per-frame times come from PresentMon, after the run."), h("div.mt", fpsChart.el)),
        panel("Frame time", "activity", h("div.panel-note", "Average milliseconds per frame over each second, as VODKA reports it."), h("div.mt", ftChart.el)),
        panel("CPU and GPU load", "cpu", h("div.legend", h("span", h("i", { class: "lg-blue" }), "CPU total"), h("span", h("i", { class: "lg-violet" }), "GPU 3D total")), h("div.mt", loadChart.el)),
        panel("Memory", "layers", h("div.legend", h("span", h("i", { class: "lg-green" }), "RAM used"), h("span", h("i", { class: "lg-cyan" }), "VRAM used (busiest adapter)")), h("div.mt", memChart.el))));
    for (const [cls, color] of [["lg-blue", "#60a5fa"], ["lg-violet", "#a78bfa"], ["lg-green", "#34d399"], ["lg-cyan", "#22d3ee"]]) {
      for (const el of root.querySelectorAll("." + cls)) el.style.background = color;
    }

    async function loadHw(refresh) {
      try { const hw = await invoke("hardware", { refresh }); clear(hwBox, hwPanel(hw)); }
      catch (e) { clear(hwBox, h("div.notice.bad", e.message)); }
    }

    const unavailable = (S.info && S.info.monitor_unavailable) || {};
    const why = (field) => unavailable[field] || Object.entries(unavailable).find(([k]) => field.startsWith(k))?.[1] || "no sample yet";

    function renderLive() {
      const b = S.bench;
      const samples = b.running ? b.samples : S.monitor;
      const last = samples[samples.length - 1] || {};
      const col = (f) => samples.map((s) => s[f]);
      const frames = b.running ? b.frames : [];
      const lf = frames[frames.length - 1];
      const fpsReason = "No VODKA session is running. Frame data comes from a running benchmark.";
      tiles.fps.set(lf ? lf.fps : null, "fps", lf ? `prep ${num(lf.prep_ms, 1)} ms · GPU wait ${num(lf.gpu_wait_ms, 1)} ms` : "no runtime running", frames.map((f) => f.fps), fpsReason);
      tiles.ft.set(lf ? lf.ms_per_frame : null, "ms", lf ? `${num(lf.draws, 0)} draws/frame` : "no runtime running", frames.map((f) => f.ms_per_frame), fpsReason);
      tiles.cpu.set(last.cpu_total_pct, "%", b.running && Number.isFinite(last.cpu_process_pct) ? `vodka.exe ${num(last.cpu_process_pct, 0)}%` : "whole PC", col("cpu_total_pct"), why("cpu_total_pct"));
      tiles.gpu.set(last.gpu_3d_total_pct, "%", b.running && Number.isFinite(last.gpu_3d_process_pct) ? `vodka.exe ${num(last.gpu_3d_process_pct, 0)}%` : "all processes", col("gpu_3d_total_pct"), why("gpu_3d_total_pct"));
      tiles.ram.set(Number.isFinite(last.ram_used_mib) ? last.ram_used_mib / 1024 : null, "GiB", Number.isFinite(last.ram_available_mib) ? `${mib(last.ram_available_mib)} free` : "", col("ram_used_mib"), why("ram_used_mib"));
      tiles.vram.set(Number.isFinite(last.vram_adapter_mib) ? last.vram_adapter_mib / 1024 : null, "GiB", b.running && Number.isFinite(last.vram_process_mib) ? `vodka.exe ${mib(last.vram_process_mib)}` : "busiest adapter", col("vram_adapter_mib"), why("vram_adapter_mib"));

      if (frames.length) {
        fpsChart.unavailable(null); ftChart.unavailable(null);
        const t0 = frames[0].t_s ?? 0;
        fpsChart.set([{ name: "FPS", color: "accent", points: frames.map((f, i) => [(f.t_s ?? i) - t0, f.fps]) }]);
        ftChart.set([{ name: "Frame time", color: "orange", points: frames.map((f, i) => [(f.t_s ?? i) - t0, f.ms_per_frame]) }]);
      } else {
        const msg = b.running ? ["Waiting for VODKA's first frame line", "This can take minutes while shaders compile on a cold cache."] : ["Unavailable", "No VODKA session is running. Start a benchmark to see live frame data."];
        fpsChart.set([]); ftChart.set([]);
        fpsChart.unavailable(...msg); ftChart.unavailable(...msg);
      }
      const t = (s, i) => (Number.isFinite(s.t_s) ? s.t_s : i);
      const t0s = samples.length ? t(samples[0], 0) : 0;
      const pts = (f) => samples.map((s, i) => [t(s, i) - t0s, s[f]]).filter((p) => Number.isFinite(p[1]));
      const load = [{ name: "CPU", color: "blue", points: pts("cpu_total_pct") }, { name: "GPU 3D", color: "violet", points: pts("gpu_3d_total_pct") }];
      const mem = [{ name: "RAM used", color: "green", points: pts("ram_used_mib") }, { name: "VRAM used", color: "cyan", points: pts("vram_adapter_mib") }];
      if (load.every((s) => s.points.length < 2)) { loadChart.set([]); loadChart.unavailable("Unavailable", samples.length ? "These counters returned no values." : why("cpu_total_pct")); } else { loadChart.unavailable(null); loadChart.set(load); }
      if (mem.every((s) => s.points.length < 2)) { memChart.set([]); memChart.unavailable("Unavailable", samples.length ? "These counters returned no values." : why("ram_used_mib")); } else { memChart.unavailable(null); memChart.set(mem); }
    }

    let pending = false;
    const schedule = () => { if (!pending) { pending = true; requestAnimationFrame(() => { pending = false; renderLive(); }); } };
    const offs = [
      on("monitor", schedule),
      on("bench", (e) => { schedule(); if (e.kind !== "frame" && e.kind !== "system" && e.kind !== "log") renderSession(); }),
      on("registry", () => state.renderRuntime()),
    ];
    loadHw(false);
    state.renderRuntime();
    renderSession();
    renderLive();
    refreshRegistry();
    return () => { offs.forEach((f) => f()); [fpsChart, ftChart, loadChart, memChart].forEach((c) => c.destroy()); };
  },
};

