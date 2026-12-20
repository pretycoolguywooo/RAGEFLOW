# Optimization Roadmap

**Ordering rules:**
1. Measure before changing.
2. Change one variable at a time.
3. Settings and existing switches before runtime code.
4. No invasive VODKA change without the user's approval.

**Goal:** about 35 stable native fps on RTX 3060 12 GB + 7800X3D. This is an ambition, not a promise (see RESEARCH.md §2).

---

## Milestone 1: Measurement foundation (proposed next; non-invasive)

**Outcome:** a repeatable, honest baseline on the user's PC.

1. **`rageflow hwinfo`:** read the real CPU (topology, L3, model), GPU (DXGI adapter, dedicated VRAM, budget, driver), RAM, Windows build, HAGS and ReBAR state. Write a `hardware.json` saved with every run.
2. **`rageflow run`:** launch the user's `vodka.exe` as a child with:
   - an isolated data directory (a copied `settings.ini` and a copied save fixture via `LARP_DATA_DIR`);
   - `LARP_EVIDENCE_TELEMETRY=1`, `LARP_LOG_FILE`, `LARP_MEM_LOG=1`, `LARP_HITCH_MS=50`;
   - optionally `LARP_INPUT_SCRIPT` for a repeatable route.

   It never touches the real install, saves, settings or cache.
3. **Ingest:** parse `VODKA_EVIDENCE` JSON, the per-second frame line, the 5 s present-interval line and hitch lines into a typed time series.
4. **Per-frame presents:** optional PresentMon capture (user-installed) for exact frame times. Without it, report only what the 5 s summaries support, and say so in the report.
5. **System counters:**
   - CPU % per core, process RAM and commit, disk read bytes and latency (PDH);
   - GPU engine utilisation and VRAM (PDH GPU counters or DXGI).
6. **Statistics:** avg fps, frame-time p50/p95/p99/p99.9, max, 1% and 0.1% low (stating the formula: 1000 / mean of the slowest N% of intervals), hitches/min at ≥50 and ≥100 ms, CPU prep vs GPU wait split, and cache-state gate (cold runs rejected).
7. **Run protocol:** warm-up, at least 3 scored repeats, ABAB order for comparisons, median with spread, confounders recorded.
8. **Export:** `run.json` and `frames.csv` per run, plus `compare.json` and `compare.csv` across runs.
9. **Tests (Linux and Windows CI):** parsers against synthetic log fixtures, statistics against known distributions, invalid config, missing PresentMon, disk-full on export, interrupted run, child crash.

**Exit criteria:**
- Three repeat runs of one route on the user's PC agree within a stated spread (target ≤3% median fps).
- The report shows whether the PC is GPU-bound or CPU-bound in each scene.

## Milestone 2: Baseline study and settings experiments (still non-invasive)

- Baseline routes: prologue cutscene (deterministic), city walk, fast drive, and night/rain.
- Single-variable experiments, ranked by BOTTLENECKS.md:
  1. `taa` with DLSS on/off (B1)
  2. RT on/off (B1)
  3. `lod_scale` / `draw_scale` steps (B1)
  4. upscaler mode (to confirm the resolution insensitivity reported in #378)
  5. `LARP_KEPT_MIPS_MB`, `LARP_INFLATE_CACHE_MB`, `LARP_IN_WORLD_PIPELINE_WORKERS` (B2)
  6. opt-in switches from RESEARCH.md §5, one at a time
- Each result goes in a results table with raw runs, spread and visual-check frames.
- **Deliverable:** a measured "RTX 3060 12 GB" profile that is stability-first and fully reversible.

## Milestone 3: RAGEFLOW GUI v1

The Tauri app over Core. Pages:
- **Dashboard:** live fps, frame-time graph, CPU, GPU, RAM, VRAM.
- **Memory:** cache sizes, hit rates, pressure.
- **Streaming:** disk throughput, latency, stall counters.
- **Optimization:** profiles, toggles, backup, restore.
- **Benchmark:** start/stop, compare, export.

Live stats come from Core over a local named pipe. The GUI has a "headless during scored runs" option, so it does not affect results.

## Milestone 4: Memory engine (observe and tune existing caches)

- Report sizes and growth of VODKA's disk caches, with user-triggered cleanup and backup first.
- Live cache hit rates from VODKA logs, where emitted.
- A memory-pressure advisor that recommends values for VODKA's existing knobs based on free RAM and commit, backed by M2 data.
- **No new asset cache.** A new cache is only reconsidered if M2 data shows a gap that VODKA's caches do not cover.

## Milestone 5: Runtime changes in a VODKA fork (each needs approval)

Candidates, each as an isolated off-by-default flag with A/B evidence and visual checks:
- **Per-frame frame-time export** (e.g. a binary ring written to a file or pipe). This would make RAGEFLOW independent of PresentMon. Small and diagnostic-only.
- Hot-shader investigation from M2 card-time rankings (B1). Any replacement shader needs visual-equivalence proof.
- Make the 10 GiB card-size latch re-evaluate after startup (B4), if M2 shows misclassification.
- `QueryMemoryResourceNotification`-driven cache shedding instead of polling (B3), if M2 shows pressure-related hitches.
- DLSS spare-model unload fix (#4575), if it reproduces on the 3060.

Upstream contributions go back to VODKA where they help everyone, with VODKA's PR template and AI disclosure.

## Milestone 6: Streaming engine experiments (fork, approval needed)

These only start if M2 shows streaming tails on this PC:
- unbuffered or overlapped reads;
- priority tuning;
- GPU BCPack decode (likely a loss on a GPU-bound 3060, so measure).

---

## Will not do

- Claim FPS without runs.
- Count frame-generation output as native.
- Change several variables in one experiment.
- Modify the user's install silently.
- Bundle game files, VODKA binaries or vendor runtimes.
- Touch keys, decryption or DRM.
