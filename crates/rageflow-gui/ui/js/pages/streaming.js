// Streaming: asset loading, disk reads and their latency, texture streaming, stalls and
// cache performance. Request-level figures come from VODKA-RAGEFLOW telemetry; disk
// throughput and latency from Windows counters work with any runtime.

import { h, clear, num, mib, panel } from "../api.js";
import { tile, pts, sysPts, draw, source, LineChart } from "./telemetry-source.js";

const pct = (v) => (v === null || v === undefined ? null : v * 100);

export default {
  title: "Streaming",
  subtitle: "Asset loading, disk reads, texture streaming and stalls. Values the runtime does not report are shown as unavailable.",
  mount(root, { actions }) {
    const tiles = {
      disk: tile("Disk read", "blue"), lat: tile("Read latency", "orange"), req: tile("Requests", "accent"),
      slow: tile("Slow requests", "violet"), stall: tile("Stalled frames", "cyan"), store: tile("Store hit rate", "green"),
    };
    const tput = new LineChart({ unit: "MiB/s", digits: 1, fill: false });
    const latency = new LineChart({ unit: "ms", digits: 2, fill: false });
    const kinds = new LineChart({ unit: "/s", digits: 0, fill: false });
    const stalls = new LineChart({ unit: "ms", digits: 1, fill: false });
    const mips = new LineChart({ unit: "MiB/s", digits: 1, fill: false });
    const pipes = new LineChart({ unit: "", digits: 0, fill: false });
    const note = h("div");
    const details = h("div");
    root.append(
      note,
      h("div.grid.g-6", Object.values(tiles).map((t) => t.el)),
      h("div.grid.g-2.mt",
        panel("Disk throughput", "download", h("div.panel-note", "Bytes the runtime read from files and bytes it delivered to the title (decoded), plus Windows' disk counter for the whole PC."), h("div.mt", tput.el)),
        panel("Latency", "activity", h("div.panel-note", "Average file read, average and longest request from the title's submit to its completion status, per interval."), h("div.mt", latency.el)),
        panel("Requests by kind", "layers", h("div.panel-note", "DirectStorage requests per second: read as is, decoded (inflate or BCPack), served from the decoded-result store, and those slower than 50 ms."), h("div.mt", kinds.el)),
        panel("Stalls", "shield", h("div.panel-note", "Milliseconds per interval that frames waited for residency (paging textures in), for pipelines, and for the title's deferred lists."), h("div.mt", stalls.el)),
        panel("Texture streaming", "gpu", h("div.panel-note", "Streamed mip level bytes read per second, and time spent waiting for mip landings. The kept-mip hit rate is on the Memory page."), h("div.mt", mips.el)),
        panel("Shaders and pipelines", "cpu", h("div.panel-note", "Pipelines being made and waiting, pipelines made and shaders translated per second."), h("div.mt", pipes.el))),
      h("div.mt", panel("Latest interval", "activity", details)));

    const render = ({ updates, samples, note: why }) => {
      const st = updates.map((u) => u.streaming);
      const s = st[st.length - 1] || {};
      const fr = updates.map((u) => u.frames);
      const f = fr[fr.length - 1] || {};
      const sys = samples[samples.length - 1] || {};
      const noTele = "Needs a VODKA-RAGEFLOW runtime with telemetry.";
      clear(note, why ? h("div.notice.top", why) : null);
      const disk = Number.isFinite(s.disk_read_mib_per_s) ? s.disk_read_mib_per_s : sys.disk_read_mib_s;
      tiles.disk.set(disk, "MiB/s", Number.isFinite(s.disk_read_mib_per_s) ? "runtime's file reads" : (Number.isFinite(sys.disk_read_mib_s) ? "whole PC (Windows counter)" : ""), st.length ? st.map((x) => x.disk_read_mib_per_s) : samples.map((x) => x.disk_read_mib_s), "no sample yet");
      const lat = Number.isFinite(s.read_latency_avg_ms) ? s.read_latency_avg_ms : sys.disk_read_latency_ms;
      tiles.lat.set(lat, "ms", Number.isFinite(s.read_latency_max_ms) ? `longest ${num(s.read_latency_max_ms, 1)} ms` : (Number.isFinite(sys.disk_read_latency_ms) ? "Windows disk counter" : ""), st.map((x) => x.read_latency_avg_ms), "no sample yet", 2);
      tiles.req.set(s.requests_per_s, "/s", Number.isFinite(s.queue_depth_max) ? `queue up to ${s.queue_depth_max}` : "", st.map((x) => x.requests_per_s), noTele, 0);
      tiles.slow.set(s.slow_requests_per_s, "/s", "≥ 50 ms submit to status", st.map((x) => x.slow_requests_per_s), noTele);
      tiles.stall.set(fr.length && f.frames ? f.residency_wait_frames + f.pso_wait_frames : null, "", f.frames ? `of ${f.frames} frames (residency ${f.residency_wait_frames}, pipelines ${f.pso_wait_frames})` : "", fr.map((x) => (x.frames ? x.residency_wait_frames + x.pso_wait_frames : null)), noTele, 0);
      tiles.store.set(pct(s.store_hit_rate), "%", Number.isFinite(s.inflate_cache_hit_rate) ? `inflate cache ${num(s.inflate_cache_hit_rate * 100, 0)}%` : "", st.map((x) => pct(x.store_hit_rate)), noTele + " A rate needs lookups in the interval.", 0);

      draw(tput, [
        { name: "File reads", color: "blue", points: pts(updates, (u) => u.streaming.disk_read_mib_per_s) },
        { name: "Delivered", color: "green", points: pts(updates, (u) => u.streaming.delivered_mib_per_s) },
        ...(updates.length ? [] : [{ name: "Disk (Windows)", color: "gray", points: sysPts(samples, "disk_read_mib_s") }]),
      ], "No throughput figures yet.");
      draw(latency, updates.length ? [
        { name: "File read", color: "orange", points: pts(updates, (u) => u.streaming.read_latency_avg_ms) },
        { name: "Request (avg)", color: "accent", points: pts(updates, (u) => u.streaming.request_latency_avg_ms) },
        { name: "Request (longest)", color: "violet", points: pts(updates, (u) => u.streaming.request_latency_max_ms) },
      ] : [{ name: "Disk read latency (Windows)", color: "orange", points: sysPts(samples, "disk_read_latency_ms") }], "No latency figures yet.");
      draw(kinds, [
        { name: "Read as is", color: "blue", points: pts(updates, (u) => u.streaming.plain_per_s) },
        { name: "Decoded", color: "accent", points: pts(updates, (u) => u.streaming.decoded_per_s) },
        { name: "From store", color: "green", points: pts(updates, (u) => u.streaming.from_store_per_s) },
        { name: "Slow (≥ 50 ms)", color: "violet", points: pts(updates, (u) => u.streaming.slow_requests_per_s) },
      ], noTele);
      draw(stalls, [
        { name: "Residency wait", color: "cyan", points: pts(updates, (u) => (u.frames.frames ? u.frames.residency_wait_ms : null)) },
        { name: "Pipeline wait", color: "violet", points: pts(updates, (u) => (u.frames.frames ? u.frames.pso_wait_ms : null)) },
        { name: "Deferred-list wait", color: "orange", points: pts(updates, (u) => (u.frames.frames ? u.frames.thin_wait_ms : null)) },
      ], noTele);
      draw(mips, [
        { name: "Mip reads MiB/s", color: "violet", points: pts(updates, (u) => u.streaming.mip_read_mib_per_s) },
        { name: "Mip wait ms/s", color: "orange", points: pts(updates, (u) => u.streaming.mip_wait_ms_per_s) },
      ], noTele);
      draw(pipes, [
        { name: "Making", color: "accent", points: pts(updates, (u) => u.streaming.pipelines_making) },
        { name: "Waiting", color: "orange", points: pts(updates, (u) => u.streaming.pipelines_pending) },
        { name: "Made/s", color: "green", points: pts(updates, (u) => u.streaming.pipelines_made_per_s) },
        { name: "Translations/s", color: "blue", points: pts(updates, (u) => u.streaming.shader_translations_per_s) },
      ], noTele);

      const v = (x, d, unit) => (Number.isFinite(x) ? `${num(x, d)}${unit ? " " + unit : ""}` : null);
      const rows = [
        ["Interval", v(s.interval_s, 2, "s")],
        ["Requests", v(s.requests_per_s, 1, "/s")], ["Failed", v(s.failed_per_s, 2, "/s")],
        ["Delivered", v(s.delivered_mib_per_s, 1, "MiB/s")], ["Read from files", v(s.disk_read_mib_per_s, 1, "MiB/s")],
        ["File reads", v(s.reads_per_s, 0, "/s")], ["Read latency avg / longest", Number.isFinite(s.read_latency_avg_ms) ? `${num(s.read_latency_avg_ms, 2)} / ${num(s.read_latency_max_ms, 1)} ms` : null],
        ["Queue wait avg / longest", Number.isFinite(s.queue_wait_avg_ms) ? `${num(s.queue_wait_avg_ms, 2)} / ${num(s.queue_wait_max_ms, 1)} ms` : null],
        ["Request latency avg / longest", Number.isFinite(s.request_latency_avg_ms) ? `${num(s.request_latency_avg_ms, 2)} / ${num(s.request_latency_max_ms, 1)} ms` : null],
        ["Queue depth (most)", Number.isFinite(s.queue_depth_max) ? String(s.queue_depth_max) : null],
        ["Staging refusals", v(s.staging_refusals_per_s, 2, "/s")],
        ["Decode CPU", Number.isFinite(s.inflate_ms_per_s) ? `inflate ${num(s.inflate_ms_per_s, 1)}, BCPack ${num(s.unpack_ms_per_s, 1)} ms/s` : null],
        ["Mip wait", v(s.mip_wait_ms_per_s, 1, "ms/s")],
        ["Frames", f.frames ? `${f.frames}; avg ${num(f.interval_avg_ms, 1)} ms, p99 ${num(f.interval_p99_ms, 1)} ms, longest ${num(f.interval_max_ms, 1)} ms` : null],
        ["CPU prep / GPU wait", f.frames ? `${num(f.prep_avg_ms, 1)} / ${num(f.gpu_wait_avg_ms, 1)} ms per frame` : null],
        ["Disk (Windows, whole PC)", Number.isFinite(sys.disk_read_mib_s) ? `${num(sys.disk_read_mib_s, 1)} MiB/s, ${num(sys.disk_read_latency_ms, 2)} ms` : null],
      ];
      clear(details, h("div.kv", rows.flatMap(([k, val]) => [h("div.k", k), h("div.v", val === null || val === undefined ? h("span.faint", "unavailable") : val)])));
    };
    const stop = source(actions, render);
    return () => { stop(); [tput, latency, kinds, stalls, mips, pipes].forEach((c) => c.destroy()); };
  },
};
