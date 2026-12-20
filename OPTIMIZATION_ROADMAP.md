# Optimization Roadmap

**Two tracks:**
- **R:** RAGEFLOW, the Core and GUI.
- **F:** VODKA-RAGEFLOW, the runtime fork.

Track F measures every change with track R, so R comes first.

**Ordering rules:**
1. Measure before changing.
2. One variable per experiment.
3. Existing settings and switches before new code.
4. Cache-neutral changes before cache-breaking ones.
5. No fork change without the user's approval.

**Goal:** about 35 stable native fps on RTX 3060 12 GB + 7800X3D. This is an ambition, not a promise.
- Today's reports put the dense city at about 22–25 fps on this GPU (RESEARCH.md §2).
- Layer changes alone are estimated at 2–4 ms in the city (RUNTIME_OPPORTUNITIES.md §1).
- So reaching 35 fps in the city most likely also needs setting trade-offs. RAGEFLOW reports those separately from runtime gains.

---

## Phase 1: research (current)

- [x] VODKA audit and research documents
- [x] Ranked runtime opportunities for the 3060 (RUNTIME_OPPORTUNITIES.md)
- [x] Two-repository architecture and interface contract (ARCHITECTURE.md Part B)
- [ ] User approval of the next step

## R1: Measurement foundation (non-invasive)

**Status:** implemented 2026-12-20 (see ARCHITECTURE.md B.6 and docs/USAGE.md). Tested on synthetic logs on Linux and on GitHub's Windows runners. Not yet run against VODKA on the RTX 3060; that is the exit check.

- `rageflow hwinfo`: real CPU, GPU, VRAM, budget, driver, RAM, Windows build, HAGS, ReBAR.
- `rageflow run`:
  - launches stock VODKA with an isolated profile: a copied `settings.ini` and save via `LARP_DATA_DIR`;
  - forces `LARP_FRAME_GENERATION=off` for native runs;
  - captures the log with `LARP_LOG_FILE`, plus `LARP_MEM_LOG=1` and `LARP_HITCH_MS=50`.
- Ingest:
  - VODKA frame, interval, hitch and memory lines;
  - PresentMon CSV for exact per-frame times;
  - Windows counters for CPU, RAM, disk, GPU engine and VRAM.
- Statistics:
  - avg fps, p50/p95/p99/p99.9, 1% and 0.1% lows (formula stated), hitches per minute at 50 and 100 ms;
  - CPU-prep vs GPU-wait call;
  - gates that refuse cold-cache and frame-generation runs.
- Export as `run.json`, `frames.csv` and `compare.json`, with ABAB repeat comparisons.
- Tests on Linux and Windows CI against synthetic logs.
- **Exit:** three repeats of one route on the user's PC agree within a stated spread.

## R2: Baseline and zero-code experiments (non-invasive)

**Routes:** prologue cutscene, city walk, fast drive, night/rain. Each runs 3+ repeats, ABAB order, warm cache, with visual frames. Experiments, one variable each, in this order:

1. **`taa = 0` with DLSS** (G1 in RUNTIME_OPPORTUNITIES.md). This is the single most promising lever and needs no fork code.
2. **Existing scheduling and RT switches:** `LARP_INDIRECT_ADAPTIVE_SPLIT`, `LARP_SUBMIT_AHEAD`, `LARP_RT_SCOPED_BARRIERS` (G6, G7).
3. **Settings trade-offs:** RT shadows, GI quality, `draw_scale`, upscaler mode. These are reported as *settings*, not optimizations.
4. **Memory sizing for 32 GB / 12 GB:** `LARP_KEPT_MIPS_MB`, `LARP_INFLATE_CACHE_MB`, `LARP_IN_WORLD_PIPELINE_WORKERS`.
5. **Remaining opt-in switches** from RUNTIME_OPPORTUNITIES.md §3, one at a time.

- **Output:** a measured "RTX 3060 12 GB" profile, plus a ranked list of which fork changes the data supports.
- **Exit:** one baseline per route with spread, and a card-times ranking from the user's own 3060.

## F0: Create VODKA-RAGEFLOW (needs approval)

- Create the private repository as a copy of upstream at the current release tag, with `upstream` and `development` branches. GPL-3.0-or-later notices are kept.
- Get the fork building on GitHub Actions with VODKA's own `scripts/check.ps1` (Windows runner).
- No runtime change in this step.

## F1: Telemetry interface (first fork code; needs approval)

- `LARP_RF_TELEMETRY=1` per-frame ring in `Meter::frame`, plus the `vodka.exe rageflow-info` capability report (ARCHITECTURE.md B.3).
- **Cache impact:** none. The switch is registered runtime-only, and no `larp-shader` or `shader_cache.rs` changes are made.
- Tests: ring layout, wraparound, no-reader path, version mismatch.
- RAGEFLOW side: a ring reader and a stock-VODKA fallback.
- **Exit:**
  - Telemetry overhead below the run-to-run spread, measured A/B with the switch on and off.
  - Per-frame times agree with PresentMon within 0.1 ms median.

## F2: Low-risk runtime changes (each needs approval)

Each change is behind its own `LARP_RF_*` switch, measured with R1/R2, and turned on by default only with speed *and* visual evidence:

- **G1:** auto-disable the title's TAA2 when DLSS/FSR/XeSS is active, if R2 confirms the gain.
- **G7:** finer cross-queue aliasing waits, or adaptive indirect splits as a default for NVIDIA.
- **S1:** re-evaluate the 10 GiB card-size latch for 12 GB cards.
- **S2–S5, S7:** port upstream PRs (#4800, #4638, #4745, #4391, #4269) where they reproduce on the 3060.

## F3: Shader replacements (each needs approval)

- **G2:** a native wave32 `CS_IrradianceCache_Shade` / `ShadeSecondary` / `Verify`, following VODKA's FinalGather replacements.
- **G3:** `TL_PS_NoDir_PBR_MATERIAL_STANDARD`, `PS_CompositeNMB`.
- **Cache impact:** only pipelines that use these shaders recompile.
- Needs bit-level or matched-frame visual equivalence on the prologue and city routes.

## F4: Layer overhead (each needs approval; highest risk)

- **G4:** depth-twin traffic.
- **G5:** barrier precision.
- **G6:** RT rebuild policy.

These are only started once F1 telemetry and visual checks are routine, because mistakes here show as flicker or corruption.

## R3: RAGEFLOW GUI v1

Built on the Tauri app over Core. Its pages:
- **Dashboard:** live native fps, frame-time graph, CPU, GPU, RAM, VRAM.
- **Memory:** VODKA cache sizes, hit rates, pressure.
- **Streaming:** disk throughput, read latency, stall counters.
- **Optimization:** profiles, per-switch toggles with stated cache impact, backup and restore.
- **Benchmark:** start/stop, compare, export.

Live data comes from the F1 ring when the fork is running, otherwise from logs. The GUI can stay closed during scored runs.

## Later, only if data supports it

- **G8:** native f16 for packed ops. This rebuilds the full translation cache, so it needs a large measured gain.
- **G9:** foliage live-quad policy.
- **Streaming engine work:** unbuffered or overlapped reads, GPU BCPack. Only if R2 shows streaming tails on this PC. A GPU-bound 3060 may lose FPS from GPU decode.
- **CPU-side work:** only if R2 shows CPU prep in the critical path.

---

## Will not do

- Claim FPS without runs.
- Count frame-generation output as native.
- Change several variables in one experiment.
- Install over or silently modify the user's VODKA.
- Copy VODKA or vendor runtime code into RAGEFLOW.
- Bundle game files, VODKA binaries or vendor runtimes.
- Touch keys, decryption or DRM.
