# Optimization Roadmap

**Two tracks:**
- **R:** RAGEFLOW, the Core and GUI.
- **F:** VODKA-RAGEFLOW, the runtime fork, which we compile and distribute ourselves.

**The chain:** RAGEFLOW GUI → RAGEFLOW Core → VODKA-RAGEFLOW → the game. RAGEFLOW starts the runtime directly. No other launcher is part of the plan: America's Launcher, which manages the user's current VODKA, is neither used nor read, and VODKA's own launcher is not needed (ARCHITECTURE.md A.8).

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
- [x] User approval of R1 (2026-12-20)

## R1: Measurement foundation (non-invasive)

**Status:** implemented 2026-12-20 (see ARCHITECTURE.md B.6 and docs/USAGE.md). Tested on synthetic logs on Linux and on GitHub's Windows runners. `rageflow hwinfo` ran on the user's PC on 2026-12-20 (Windows 11 26H2, 7800X3D, 32 GB, RTX 3060 12 GB, 11,342 MiB budget, HAGS on); its repeated GPU entries are fixed. A game run on the RTX 3060 is still the exit check.

- `rageflow hwinfo`: real CPU, GPU, VRAM, budget, driver, RAM, Windows build, HAGS, ReBAR.
- `rageflow run`:
  - starts `vodka.exe` directly, as VODKA's launcher does for Play, with checks first (ARCHITECTURE.md A.8);
  - uses an isolated profile: copied `settings.ini`, `bindings.ini` and saves via `LARP_DATA_DIR` and `LARP_MNK_BINDINGS`, and RAGEFLOW's own shader cache;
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

## R1.1: Runtime manager and direct launch (non-invasive)

**Status:** implemented 2026-12-20 (ARCHITECTURE.md B.7).
- [x] Register a runtime folder read-only, or install a copy into RAGEFLOW's own folder.
- [x] Version from `vodka.exe --version`; build ID and CPU baseline from the file's markers.
- [x] SHA-256 manifests, `verify`, staged `update` with `rollback`, safe `remove`.
- [x] Named profiles, and read-only discovery of existing VODKA data folders (including America's Launcher's) to import from.
- [x] Checks before a run: required files, CPU, title exe, cache drive space, VODKA's install lock.
- [x] Runs record their runtime; comparisons name runtime A vs B.
- [ ] Step 2: download a VODKA-RAGEFLOW release and the optional runtimes (pinned hashes), after the user's yes per download.
- [ ] Step 2: `rageflow prepare-shaders` to warm a runtime's cache before its first scored run.

**Exit:** upstream VODKA, registered from a folder the user extracted, runs the R1 scenario through `runtime = "upstream"` on the user's PC.

## R2: Baseline and zero-code experiments (non-invasive)

**Routes:** prologue cutscene, city walk, fast drive, night/rain. Each runs 3+ repeats, ABAB order, warm cache, with visual frames. Experiments, one variable each, in this order:

1. **`taa = 0` with DLSS** (G1 in RUNTIME_OPPORTUNITIES.md). This is the single most promising lever and needs no fork code.
2. **Existing scheduling and RT switches:** `LARP_INDIRECT_ADAPTIVE_SPLIT`, `LARP_SUBMIT_AHEAD`, `LARP_RT_SCOPED_BARRIERS` (G6, G7).
3. **Settings trade-offs:** RT shadows, GI quality, `draw_scale`, upscaler mode. These are reported as *settings*, not optimizations.
4. **Memory sizing for 32 GB / 12 GB:** `LARP_KEPT_MIPS_MB`, `LARP_INFLATE_CACHE_MB`, `LARP_IN_WORLD_PIPELINE_WORKERS`.
5. **Remaining opt-in switches** from RUNTIME_OPPORTUNITIES.md §3, one at a time.

- **Output:** a measured "RTX 3060 12 GB" profile, plus a ranked list of which fork changes the data supports.
- **Exit:** one baseline per route with spread, and a card-times ranking from the user's own 3060.

## F0: Create VODKA-RAGEFLOW and build our own runtime (needs approval)

- Create the private repository as a copy of upstream at the current release tag (`v0.8.1`, `da4549a`), with `upstream` and `development` branches. GPL-3.0-or-later notices are kept.
- Add only build identity: a `VODKA-RAGEFLOW:<version>;` marker and `--version` text. No runtime change.
- Build on GitHub Actions (`windows-2025`): VODKA's `scripts/check.ps1 -Scope Runtime`, then the release build of `vodka.exe` with VODKA's flags (ARCHITECTURE.md A.9).
- Package `vodka.exe`, `shader-replace\`, licences and `SHA256SUMS`, without any launcher; decide whether `D3D12\D3D12Core.dll` ships in the package or is fetched at install (ARCHITECTURE.md B.8).
- Install it with `rageflow runtime install`, beside upstream VODKA, and run the same scenario on both. With no runtime change, the two should match within the measured spread; that is F0's exit check.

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

**Status (2026-12-20): v1 built** (`crates/rageflow-gui`, ARCHITECTURE.md B.6.1). Not yet run on the RTX 3060 PC.

Built on the Tauri app over Core. Its pages:
- **Dashboard:** hardware, the active runtime and its file check, session status, live fps and frame time from VODKA's frame lines during a run, CPU, GPU, RAM, VRAM. Done.
- **Runtime manager:** add (register or copy), verify, update, roll back, select the active runtime, version and build ID. Done.
- **Benchmark:** scenarios (routes as input scripts, profiles), start/stop, progress, completed runs with graphs, comparison by label or by runtime, report export. Done.
- **Optimization:** per-profile settings and switches with what they do, status, cache impact and restart note, review before applying, explicit confirmation for experimental ones, backup and restore. Done.
- **Memory** and **Streaming** pages: not built. Their data (cache sizes, hit rates, stall counters) needs the F1 telemetry ring; today they would only repeat what the run detail already shows from logs.

Live data comes from VODKA's logs today and will come from the F1 ring when the fork has it. The dashboard's own sampling pauses during runs.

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
- Install over or silently modify the user's VODKA, or America's Launcher's folders.
- Depend on any outside launcher.
- Change driver profiles, Windows settings or the registry for the user (NVIDIA shader heap, GPU preference, page file, HAGS).
- Copy VODKA or vendor runtime code into RAGEFLOW.
- Bundle game files, VODKA binaries or vendor runtimes.
- Touch keys, decryption or DRM.
