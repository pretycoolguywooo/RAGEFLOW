// Memory: system RAM, the runtime's memory, VRAM and its budget, the layer's caches,
// evictions and memory pressure. Runtime internals need a VODKA-RAGEFLOW runtime with
// telemetry; system counters work with any runtime.

import { h, clear, num, mib, panel } from "../api.js";
import { tile, pts, sysPts, draw, source, LineChart } from "./telemetry-source.js";

const pct = (v) => (v === null || v === undefined ? null : v * 100);

export default {
  title: "Memory",
  subtitle: "RAM, VRAM, caches and memory pressure. Runtime internals come from VODKA-RAGEFLOW telemetry; anything not reported is shown as unavailable.",
  mount(root, { actions }) {
    const tiles = {
      ram: tile("System RAM used", "green"), proc: tile("vodka.exe memory", "blue"), vram: tile("VRAM used", "cyan"),
      budget: tile("VRAM budget used", "accent"), cache: tile("Kept-mip cache", "violet"), evict: tile("Evictions", "orange"),
    };
    const ramChart = new LineChart({ unit: "MiB", digits: 0, fill: false });
    const vramChart = new LineChart({ unit: "MiB", digits: 0, fill: false });
    const hitChart = new LineChart({ unit: "%", yMin: 0, yMax: 100, digits: 0, fill: false });
    const evictChart = new LineChart({ unit: "/s", digits: 1, fill: false });
    const note = h("div");
    const pressure = h("div");
    const pools = h("div");
    root.append(
      note,
      h("div.grid.g-6", Object.values(tiles).map((t) => t.el)),
      h("div.grid.g-2.mt",
        panel("RAM", "layers", h("div.panel-note", "System RAM in use and vodka.exe's working set and private bytes."), h("div.mt", ramChart.el)),
        panel("VRAM and budget", "gpu", h("div.panel-note", "Card memory in use against the budget and the layer's target below it, as the runtime's own budget last saw them."), h("div.mt", vramChart.el)),
        panel("Cache hit rates", "activity", h("div.panel-note", "Kept mips (streamed textures held on the card), the decoded-result disk store and the inflate RAM cache, per interval."), h("div.mt", hitChart.el)),
        panel("Evictions and refusals", "activity", h("div.panel-note", "Kept textures dropped to stay under the budget, and streamed-memory allocations the pager refused, per second."), h("div.mt", evictChart.el))),
      h("div.grid.g-2.mt", panel("Memory pressure", "shield", pressure), panel("Allocations by pool", "layers", pools)));

    const render = ({ updates, samples, note: why }) => {
      const mem = updates.map((u) => u.memory);
      const m = mem[mem.length - 1] || {};
      const s = samples[samples.length - 1] || {};
      const noTele = "Needs a VODKA-RAGEFLOW runtime with telemetry (on by default for VODKA-RAGEFLOW runtimes).";
      clear(note, why ? h("div.notice.top", why) : null);
      const ramUsed = Number.isFinite(m.system_ram_used_mib) ? m.system_ram_used_mib : s.ram_used_mib;
      const ramTotal = m.system_ram_total_mib;
      tiles.ram.set(Number.isFinite(ramUsed) ? ramUsed / 1024 : null, "GiB", ramTotal ? `of ${mib(ramTotal)}` : (Number.isFinite(s.ram_available_mib) ? `${mib(s.ram_available_mib)} free` : ""), mem.length ? mem.map((x) => x.system_ram_used_mib) : samples.map((x) => x.ram_used_mib), "no sample yet");
      const ws = Number.isFinite(m.process_working_set_mib) ? m.process_working_set_mib : s.process_working_set_mib;
      tiles.proc.set(Number.isFinite(ws) ? ws / 1024 : null, "GiB", Number.isFinite(m.process_private_mib) ? `private ${mib(m.process_private_mib)}` : "working set", mem.map((x) => x.process_working_set_mib), "no vodka.exe sample");
      const vu = Number.isFinite(m.vram_used_mib) ? m.vram_used_mib : (Number.isFinite(s.vram_process_mib) ? s.vram_process_mib : s.vram_adapter_mib);
      tiles.vram.set(Number.isFinite(vu) ? vu / 1024 : null, "GiB", Number.isFinite(m.vram_budget_mib) ? `budget ${mib(m.vram_budget_mib)}` : (Number.isFinite(s.vram_adapter_mib) ? "Windows counter" : ""), mem.map((x) => x.vram_used_mib), "no sample yet");
      tiles.budget.set(m.vram_budget_used_pct, "%", m.over_target === true ? "over the layer's target" : m.over_target === false ? "under target" : "", mem.map((x) => x.vram_budget_used_pct), noTele, 0);
      tiles.cache.set(Number.isFinite(m.kept_mips_mib) ? m.kept_mips_mib : null, "MiB", Number.isFinite(m.kept_mips_hit_rate) ? `hit rate ${num(m.kept_mips_hit_rate * 100, 0)}%` : "", mem.map((x) => x.kept_mips_mib), noTele, 0);
      tiles.evict.set(m.evictions_per_s, "/s", Number.isFinite(m.evictions_total) ? `${num(m.evictions_total, 0)} since start` : "", mem.map((x) => x.evictions_per_s), noTele);

      if (mem.length) {
        draw(ramChart, [
          { name: "System RAM used", color: "green", points: pts(updates, (u) => u.memory.system_ram_used_mib) },
          { name: "vodka.exe working set", color: "blue", points: pts(updates, (u) => u.memory.process_working_set_mib) },
          { name: "vodka.exe private", color: "violet", points: pts(updates, (u) => u.memory.process_private_mib) },
        ], "The runtime reported no RAM figures.");
      } else {
        draw(ramChart, [
          { name: "RAM used", color: "green", points: sysPts(samples, "ram_used_mib") },
          { name: "vodka.exe working set", color: "blue", points: sysPts(samples, "process_working_set_mib") },
        ], "No system samples yet.");
      }
      draw(vramChart, mem.length ? [
        { name: "VRAM used", color: "cyan", points: pts(updates, (u) => u.memory.vram_used_mib) },
        { name: "Budget", color: "accent", points: pts(updates, (u) => u.memory.vram_budget_mib) },
        { name: "Target", color: "orange", points: pts(updates, (u) => u.memory.vram_target_mib) },
      ] : [{ name: "VRAM used (Windows counter)", color: "cyan", points: sysPts(samples, "vram_adapter_mib") }], mem.length ? "The runtime reported no card figures." : "No VRAM counter yet. The budget needs VODKA-RAGEFLOW telemetry.");
      draw(hitChart, [
        { name: "Kept mips", color: "violet", points: pts(updates, (u) => pct(u.memory.kept_mips_hit_rate)) },
        { name: "Disk store", color: "green", points: pts(updates, (u) => pct(u.memory.store_hit_rate)) },
        { name: "Inflate cache", color: "blue", points: pts(updates, (u) => pct(u.memory.inflate_cache_hit_rate)) },
      ], noTele + " A rate needs lookups in the interval.");
      draw(evictChart, [
        { name: "Evictions/s", color: "orange", points: pts(updates, (u) => u.memory.evictions_per_s) },
        { name: "Pager refusals/s", color: "accent", points: pts(updates, (u) => u.memory.pager_refusals_per_s) },
      ], noTele);

      const kv = (rows) => h("div.kv", rows.flatMap(([k, v]) => [h("div.k", k), h("div.v", v === null || v === undefined || v === "" ? h("span.faint", "unavailable") : v)]));
      clear(pressure, mem.length ? kv([
        ["Pressure level", Number.isFinite(m.pressure_level) ? `${m.pressure_level}${m.pressure_level === 0 ? " (none)" : " (pools asked to give memory back)"}` : null],
        ["VRAM used / budget", Number.isFinite(m.vram_used_mib) && Number.isFinite(m.vram_budget_mib) ? `${mib(m.vram_used_mib)} of ${mib(m.vram_budget_mib)}` : null],
        ["Layer's target", Number.isFinite(m.vram_target_mib) ? mib(m.vram_target_mib) : null],
        ["Reserve", Number.isFinite(m.vram_reserve_mib) ? mib(m.vram_reserve_mib) : null],
        ["System budget (DXGI)", Number.isFinite(m.vram_system_budget_mib) ? mib(m.vram_system_budget_mib) : null],
        ["Budget figures age", Number.isFinite(m.vram_figures_age_ms) ? `${num(m.vram_figures_age_ms, 0)} ms` : null],
        ["Commit used / limit", Number.isFinite(m.system_commit_used_mib) ? `${mib(m.system_commit_used_mib)} of ${mib(m.system_commit_limit_mib)}` : null],
        ["Disk store size", Number.isFinite(m.store_data_mib) ? mib(m.store_data_mib) : null],
      ]) : h("div.empty", h("b", "Unavailable"), h("div", noTele)));
      const p = (m.pools || []).filter((x) => x.card_mib > 0 || x.pc_mib > 0).sort((a, b) => b.card_mib - a.card_mib);
      clear(pools, p.length ? h("div.table-wrap", h("table", h("thead", h("tr", h("th", "Pool"), h("th", "On the card"), h("th", "In system memory"))),
        h("tbody", p.map((x) => h("tr", h("td", x.pool.replace(/_/g, " ")), h("td", mib(x.card_mib)), h("td", mib(x.pc_mib)))))))
        : h("div.empty", h("b", "Unavailable"), h("div", noTele)));
    };
    const stop = source(actions, render);
    return () => { stop(); [ramChart, vramChart, hitChart, evictChart].forEach((c) => c.destroy()); };
  },
};
