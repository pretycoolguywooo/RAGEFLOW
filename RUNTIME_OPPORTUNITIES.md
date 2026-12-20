# Runtime Opportunities for VODKA-RAGEFLOW on an RTX 3060 12 GB

This is a Phase 1 research document. Nothing in it has been implemented or measured on the target PC.

It answers three questions for the planned VODKA-RAGEFLOW fork:
- which VODKA subsystems the fork can improve;
- which existing optimizations it can reuse;
- where runtime changes have the most potential on an RTX 3060 12 GB with a Ryzen 7 7800X3D.

**Audited source:** `skuza-oss/vodka` at `da4549a` (v0.8.1). Paths are relative to that tree.

**Labels used throughout:**
- **[CONFIRMED]**: read in source.
- **[REPORTED]**: a third party's measurement.
- **[HYPOTHESIS]**: to be measured.

---

## 1. Where the frame time goes on a 3060

**[REPORTED]** Issue #860 measured an RTX 3060 12 GB with `LARP_CARD_TIMES` at 10–11k draws in the city. The graphics queue took 35–45 ms per frame. The named zones:

| Zone | ms | Owner |
| --- | ---: | --- |
| `CS_TAA2_Resolve` | 1.05 | title shader |
| `CS_FinalGather_0` / `_1` | 0.97 / 0.39 | title shader (already replaced by VODKA HLSL) |
| `CS_IrradianceCache_Shade` / `_Verify` | 0.45 / 0.45 | title shader, translated as barrier-emulated wave64 |
| `TL_PS_NoDir_PBR_MATERIAL_STANDARD` | 0.98 | title shader |
| `PS_CompositeNMB` | 0.90 | title shader |
| RT structure builds | 0.87 | layer (host DXR builds) |
| shadow masks | 0.68 | title shaders |
| foliage | 0.67 | title shaders (partly replaced) |
| `layer: depth textures and their twins` | 0.60 | **layer overhead** |
| `layer: title's barriers` | 0.52 | **layer translation of title barriers** |
| between lists (idle) | 1.4 | **layer scheduling and queue ordering** |

How to read these numbers:
- **[CONFIRMED]** A zone runs until the next mark, so it includes trailing clears, copies and barriers (`crates/larp-gpu/src/cardzones.rs:61-66`).
- **[CONFIRMED]** Async compute overlaps the graphics queue, so zones can include the other queue's time (`cardzones.rs:20-22`).
- Every claim must therefore be checked by frame time, never by one zone.

**[HYPOTHESIS]** The named zones add up to about 9.9 ms of a roughly 40 ms frame. The rest is spread over many smaller title passes.
- At 40 ms per frame, 35 fps (28.6 ms) needs a cut of about 29%.
- Layer and translation improvements alone will not cover that. Realistically they might save 2–4 ms in the city, which is about 5–10% fps.
- Scenes that already run at 25–30 ms are within reach of 35 fps. The dense city most likely also needs lower title settings (RT shadows, GI, LOD). §5 lists those knobs.

## 2. Subsystems the fork can improve

Ranked by expected native-FPS gain on this hardware.

**Cache impact** says what a user loses when the change ships:
- **none**: keeps translations, pipeline blobs and the manifest, except the warm manifest's normal re-key on any new `vodka.exe`;
- **some PSOs**: recompiles only pipelines that use the changed shaders;
- **full**: invalidates the whole translation cache (hours of rebuild for some users).

| # | Subsystem / change | Evidence | Potential (ms, 3060 city) | Risk | Cache impact |
| --- | --- | --- | ---: | --- | --- |
| G1 | **Skip the title's TAA2 when DLSS/FSR/XeSS is active.** Force title field `taa` (0x4CC) to 0 at reset, or skip `CS_TAA2_Resolve` | [CONFIRMED] nothing in the layer links `taa` to the upscaler (`crates/larp-game/src/settings.rs:866-875`, `dlss.rs:1-42`). [REPORTED] `taa = 0` with DLSS gave +6% (#860) | ~1.0 | low–medium: history/exposure side effects, Series S path | none (setting) |
| G2 | **Native wave32 replacements for `CS_IrradianceCache_Shade` / `ShadeSecondary` / `Verify`** | [CONFIRMED] translated as `Rule::WaveWide`, two host waves exchanging values at 35 voting branches (`crates/larp-shader/src/emit/by_hash/whole.rs:173-205`). [CONFIRMED] a known NVIDIA wave32 slowdown is noted for this shader (`emit/lower.rs:7194-7200`). FinalGather's replacement is the template | ~0.3–0.6 | medium: exact wave-OR semantics, visual checks | some PSOs |
| G3 | **Replacements for `TL_PS_NoDir_PBR_MATERIAL_STANDARD` and `PS_CompositeNMB`** | [CONFIRMED] neither has a replacement among VODKA's 118 (`shaders/replace/`). [REPORTED] 0.98 and 0.90 ms | ~0.3–0.8 | medium: per-hash upkeep, visual equivalence | some PSOs |
| G4 | **Depth-twin traffic.** Read the colour twin directly where the next use is a shader read; skip twin→depth draws that nothing reads | [CONFIRMED] depth↔twin copies on every UAV transition (`resource.rs:419-433`, `barriers.rs:54-63`, `host.rs:15604-15690`). [REPORTED] 0.60 ms | ~0.2–0.4 | medium–high: tiled-lighting correctness | none |
| G5 | **Barrier precision.** Scoped buffer barriers where one host buffer is known; drop COPY sync/access on SRV reads when no layer copy follows (NVIDIA) | [CONFIRMED] every title buffer barrier becomes a global barrier (`barriers.rs:7-17`). SHADER_RESOURCE gains COPY_SOURCE access (`barriers.rs:45-50`). [REPORTED] 0.52 ms plus list-start time | ~0.2–0.5 | medium: hazard bugs show as flicker or corruption | none |
| G6 | **RT build cost.** Scoped barriers between builds; fewer forced full rebuilds (slab placement, `C_UPDATE_WITHOUT`); build flags per BLAS churn | [CONFIRMED] `LARP_RT_SCOPED_BARRIERS` exists, default off (`rt.rs:6816`). Full rebuild on slab placement (`rt.rs:5843`). [REPORTED] 0.87 ms | ~0.2–0.4 | medium: NVIDIA hangs were seen around compaction and refit (`rt.rs:4859-4877`) | none |
| G7 | **Idle gaps between lists.** Finer cross-queue aliasing waits; fewer empty `ExecuteIndirect` parts | [CONFIRMED] graphics waits behind every compute flight on aliasing sends (`queues.rs:26-64`). FinalGather is split in 6 parts even when empty (`indirect.rs:560-572`; `LARP_INDIRECT_ADAPTIVE_SPLIT` off). [REPORTED] 1.4 ms idle | ~0.3–0.8 | low (A/B of existing switches); high (reordering queues) | none |
| G8 | **Native 16-bit math for packed `v_pk_*` ops** | [CONFIRMED] packed f16 is widened per half to f32 and back (`emit/lower.rs:15286-15300`). [HYPOTHESIS] Ampere has no 2× packed rate, so the saving is only conversion ALU | small, uncertain | low–medium | **full** (translator change) |
| G9 | **Foliage: live-quad policy and pixel wave skip** | [CONFIRMED] on NVIDIA, killed pixels keep running with their quad (`emit/mod.rs:832-841`). `LARP_PIXEL_WAVE_SKIP` is opt-in. [REPORTED] foliage 0.67 ms | ~0.1–0.3 | medium: LOD after discard (larp #3027) | some/full |

Frame-time consistency (tails and stutter) on this hardware:

| # | Change | Evidence | Reuse |
| --- | --- | --- | --- |
| S1 | **Re-evaluate the 10 GiB card-size latch** after startup (12 GB cards sit near it) | [CONFIRMED] `tight_budget` latched from the first sample (`cardmem.rs:830-853`) | new |
| S2 | **Read-only textures in heaps that stay** (driving present stalls) | open upstream PR #4800 | port and measure |
| S3 | **Late-session stutter and tiled alias artifacts** | open upstream PR #4638 | port and measure |
| S4 | **Spare DLSS model never unloads after RR fallback** (VRAM creep) | upstream issue #4575, PR #4745 (SR backoff expiry) | port and measure |
| S5 | **Kept-mip protection from one-pass scans** | open upstream PR #4391 | port and measure |
| S6 | **Memory-pressure notification** instead of polling | [CONFIRMED] no `QueryMemoryResourceNotification` anywhere | new |
| S7 | **Budget fitted to headroom** | open upstream PR #4269 (`LARP_BUDGET_FIT`) | port and measure |

CPU side. Low priority on a 7800X3D, because prep is expected to be well under the GPU frame time:
- #4683 AVX2 shadow-memory scan
- #4696 PRIVATE lock fast path
- #4694 translator speed
- #4692 RFC for an X3D/CCD archetype. Placement already binds to the largest L3, so a single-CCD 7800X3D gets all 16 threads.

Use these only if Phase 2 shows CPU prep in the critical path.

## 3. Existing optimizations to reuse before writing code

**Off-by-default switches** to A/B on the 3060 first. All are [CONFIRMED]; each needs fast-drive and city runs, because ENG-0004 shows light-scene wins can be streaming-tail losses.

| Area | Switches |
| --- | --- |
| Queues/submission | `LARP_SUBMIT_AHEAD`, `LARP_ASYNC_CLOSE`, `LARP_INDIRECT_ADAPTIVE_SPLIT`, `LARP_TEXTURE_ASYNC_UPLOAD` |
| RT | `LARP_RT_SCOPED_BARRIERS`, `LARP_RT_FAST_TRACE=all` (caused RT shadow holes; test visually) |
| Memory | `LARP_CBV_SCRATCH_REUSE`, `LARP_COPY_SLAB_BINS`, `LARP_POOL_PACK`, `LARP_GEOMETRY_FULLEST_FIRST`, `LARP_OPT_RELEASE_HELD`, `LARP_OPT_FEED_UNLOCKED`, `LARP_OPT_VIEW_MIRROR`, `LARP_TEXTURE_AT_CACHE` |
| Streaming | `LARP_ADAPTIVE_MIP_LIMITS`, `LARP_KEPT_MIPS_MB`, `LARP_INFLATE_CACHE_MB`, `LARP_DSTORAGE_WORKERS` |
| Translator | `LARP_HOST_FLOAT`, `LARP_PIXEL_WAVE_SKIP`, `LARP_LOOP_EXIT`, `LARP_UNIFORM_FIRST_LANE` (these change translations, so they cost a full cache rebuild per A/B) |

**Title settings** that VODKA already exposes, which the RAGEFLOW profile manager can set without fork code:
- `taa`
- `draw_scale` (scales `lod_scale`, `grass_lod`, `small_cull_threshold`)
- `upscaler`, `upscaler_mode`, `ray_reconstruction`
- `crowd_density`, `traffic_density`, `texture_detail`
- post-FX strips (these re-key some shaders)

**Raw title fields** marked "untested" in `settings.rs:1010-1080`:
- `global_illumination_quality`, `directional_shadow_quality`, `local_shadow_quality`
- `rt_directional_shadows`, `rt_local_shadows`
- `volumetrics_quality`, `bvh_quality`
- `reflection_quality`: a crash was reported, so leave it alone

**Code to reuse as templates:**
- the FinalGather HLSL replacements (`shaders/replace/2dc364df5d3278b8.compute.hlsl`, `940c2635dc1312f4.compute.hlsl`) for G2 and G3;
- the overlay's CPU sampling (`overlay/perf.rs:264-331`) for fork telemetry.

**Open upstream PRs** to port where they help this card: #4800, #4638, #4745, #4391, #4269, #4332. #4332 classifies the NVIDIA architecture from the PCI device ID, which would let the fork make Ampere-specific decisions.

## 4. Fork constraints that shape every change

All of these are [CONFIRMED]:
- **Switch naming and cache.** Any new `LARP_*` environment variable changes the warm-manifest identity unless it is listed in `RUNTIME_ONLY` or uses a runtime-only prefix (`crates/larp-gpu/src/pipeline/manifest.rs:62-318`, `911-918`).
  - Fork switches that do not change pipeline descriptions go in that list, guarded by its tests.
  - A switch that *does* change descriptions must re-key.
- **Translation cache survives** changes outside `larp-shader` and `shader_cache.rs` (`larp-shader/src/lib.rs:60-69`, `shader_cache.rs:279-285`).
  - Root-signature changes rename pipeline blobs and force PSO recompiles.
  - Any new `vodka.exe` re-keys the warm manifest (`exe_hash`). Startup then re-describes pipelines, but translations and blobs still hit on disk.
- **Offline benchmarks are narrow.**
  - `replay` (RCAS sharpen pass only) and `replay-tables` (descriptor-table decoder only) are the only offline A/B tools (`docs/gpu-replay.md:81`, `docs/cpu-replay.md`).
  - `translate --digests` shows whether translator output changed, but needs the user's shader containers.
  - Every GPU claim therefore needs live runs on the 3060.
- **Upstream moves fast.** Issue and PR numbers went from about #50 on 2026-12-09 to #4,800 on 2026-12-20, and users reported v0.5.5 on Dec 11 while v0.8.1 shipped on Dec 19. The fork must be a small patch stack on top of upstream release tags, rebased per release.

## 5. Where to start

**[HYPOTHESIS]** Ranked by gain per unit of risk:
1. **G1 (TAA2 with DLSS):** test now with the existing `taa` setting through RAGEFLOW (no fork code). If confirmed, make it the fork's default when an upscaler is active.
2. **G7 and G6 via existing switches:** A/B `LARP_INDIRECT_ADAPTIVE_SPLIT`, `LARP_SUBMIT_AHEAD` and `LARP_RT_SCOPED_BARRIERS`. No code.
3. **Telemetry hook in the fork:** per-frame records for RAGEFLOW. Diagnostics only, cache-neutral. This is the first fork code, so every later change is measured the same way.
4. **G2:** an IrradianceCache native wave32 replacement, the largest clearly layer-caused shader cost.
5. **G4 and G5:** layer overhead, once telemetry and visual checks are routine.
