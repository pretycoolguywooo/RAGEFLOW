# Bottlenecks: RTX 3060 12 GB + Ryzen 7 7800X3D + 32 GB

**Labels used throughout:**
- **[CONFIRMED]**: in source or in a public report.
- **[REPORTED]**: a third party's own measurement.
- **[HYPOTHESIS]**: to be tested in Phase 2.

**Nothing here was measured on the target PC yet.** Each item names the evidence it rests on and the test that would settle it.

Ranking is by expected effect on **native** frame rate and frame-time consistency on this hardware.

---

## B1. GPU shading cost in dense scenes (likely the primary limit)

- **Evidence:**
  - [REPORTED] #378: RTX 3060 at 99% GPU, 22–25 fps at 3k–8k draws, and under 3 fps change from DLSS Quality to Ultra Performance.
  - [REPORTED] #860: the graphics queue takes 35–45 ms per frame at 10–11k draws. GI (FinalGather, IrradianceCache), TAA resolve, PBR material, composite and RT builds are each 0.4–1.1 ms.
- **Why resolution barely helps (hypothesis):**
  - The cost scales with draws, geometry, RT structure work and fixed-cost compute passes (GI, TAA2 resolve at full output size).
  - With DLSS on, `CS_TAA2_Resolve` may run as well as DLSS. That would be redundant. #860 reports `taa = 0` gives about +6%, with some shimmer.
- **Tests:**
  1. Run `LARP_CARD_TIMES=1` on the city route and rank zones by ms.
  2. Make three single-variable A/B runs: `taa` on/off with DLSS, RT on/off, and `lod_scale` 1.0 vs 0.75. Use a matched route with three repeats each, and capture visual frames.
- **Who can act on it:**
  - Settings profiles (RAGEFLOW, no runtime change).
  - Per-shader replacements, a VODKA fork change. This needs visual-equivalence evidence and is **invasive**.

## B2. Frame-time tails from streaming during fast traversal

- **Evidence:**
  - [CONFIRMED] Dozens of open VODKA issues describe streaming stutter while driving (#4309, #4419, #4562, #3982) and degradation over time (#4520, #2898).
  - [CONFIRMED] ENG-0004 measured switches that improve light scenes but worsen fast-drive p99 by 15–28%.
  - [CONFIRMED] All decompression is CPU-side, on 12 synchronous worker threads.
- **On this machine (hypothesis):** the 7800X3D has spare cores, so decode throughput is unlikely to be the limit. The more likely tail causes are:
  - hitches from pipeline or title-memory copies (`copies_ms` and `copyback_ms` in hitch lines);
  - VRAM budget pressure triggering evictions (`card_refused`, `pressure` in evidence samples);
  - kept-mip churn.
- **Test:** run a fast-drive route of at least 120 s, three repeats, with `LARP_HITCH_MS=50`. Correlate hitch breakdowns with evidence samples and Windows disk counters. Report hitches/min at ≥50 and ≥100 ms, and p99/p99.9.

## B3. Degradation over long sessions (VRAM and RAM creep)

- **Evidence:**
  - [CONFIRMED] Issues report worse performance after 15–30 minutes (#2898, #4520) and a spare DLSS model that never unloads after RR fallback (#4575).
  - [CONFIRMED] VODKA has no eviction for its disk store, but that does not affect frame time.
  - [CONFIRMED] RAM caches react only by polling `GlobalMemoryStatusEx`, with no OS memory-resource notification.
- **Test:** run a 45-minute soak on a looping route. Sample process working set, commit, VRAM usage and budget every second. Report the fps trend line slope and VRAM slope.

## B4. Card-size rules near the 10 GiB line (12 GB specific)

- **Evidence:** [CONFIRMED] Several defaults switch at a DXGI budget of 10 GiB:
  - `tight_budget` and `share_pool`, **latched once from the first sample**;
  - DLSS SR retention;
  - texture block size.
- **Hypothesis:**
  - A 12 GB card normally reports about 11 GiB of budget. Browsers, Discord or an overlay holding VRAM at launch could push the first sample below 10 GiB and lock small-card behaviour for the whole session.
  - A RAGEFLOW GUI also uses VRAM, which makes this more relevant.
- **Test:** log the first `card memory` line (`LARP_MEM_LOG=1`) on normal launches. Then run A/B with a deliberately loaded desktop.

## B5. Shader/PSO compilation after cache invalidation

- **Evidence:** [CONFIRMED] Translation, blob and manifest caches change with VODKA version, settings, driver and adapter. Draws without pipelines are dropped while `making` > 0.
- **Effect:** large on first runs after an update; near zero when warm.
- **Action:** RAGEFLOW detects a cold state (`making`, `pending`, `shader_misses` > 0) and refuses to score the run. It offers `prepare-shaders --prepare-mode full` as a step the user starts.

## B6. CPU frame preparation (likely not a limit here)

- **Evidence:**
  - [REPORTED] CPU prep was 3.9 ms on a Ryzen 5 7600 (README) and 13–17 ms on an i5-10400F (#378 comment).
  - [CONFIRMED] Translators, subrender workers and placement already scale to 16 threads and the largest L3.
- **Hypothesis:** on a 7800X3D, prep stays well under the GPU frame time, so CPU-side work changes FPS very little. Worth verifying because it is cheap: the frame line already reports `ms preparing` and `ms waiting on the GPU`.
- **Decision rule:** if `gpu_wait` is high and `prep` is low, the run is GPU-bound and CPU work is deprioritised.

## B7. Measurement gaps (blocks everything else)

- [CONFIRMED] VODKA emits **window summaries** of present intervals every 5 s, not per-frame samples. 0.1% lows over a run cannot be computed exactly from them.
- [CONFIRMED] There is no built-in benchmark mode or IPC. VIrage is external and pinned.
- **Fix without touching VODKA:** capture per-frame present times with PresentMon (ETW, external), and use VODKA's own lines for breakdowns. Mark frame-generation runs so they are never scored as native.

---

## Not bottlenecks, or out of scope

- **Disk read bandwidth:** **[HYPOTHESIS]** NVMe throughput is far above what 12 workers request. Verify with Windows disk counters during fast-drive.
- **DRM, decryption, game binaries:** out of scope by the assignment.
- **Frame generation FPS:** not a native-performance metric. It is reported separately.
