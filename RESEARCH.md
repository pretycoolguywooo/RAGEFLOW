# RAGEFLOW Research

Phase 1 findings from `skuza-oss/vodka` at `da4549a` (v0.8.1), the `awesome-gta6-reverse-engineering` index, and public VODKA issues.

**Labels used throughout:**
- **[CONFIRMED]**: read in source or on a page.
- **[REPORTED]**: self-reported by a third party and not verified.
- **[HYPOTHESIS]**: our inference.

No benchmark has been run for this document. The work environment has no Windows PC, no GPU and no game copy, so **every FPS figure below is someone else's report.**

---

## 1. Target hardware and what is already known about it

| Item | Assignment value | Status |
| --- | --- | --- |
| CPU | Ryzen 7 7800X3D (8C/16T, single CCD, 96 MB L3) | Unverified. Milestone 1's `hwinfo` checks it on the PC |
| GPU | RTX 3060 12 GB (GA106, Ampere) | User has mentioned an RTX 3060 before. Model and VRAM unverified |
| RAM | 32 GB DDR5-6000 | Unverified |
| OS | Windows | Unverified build |

### 1.1 How VODKA's defaults resolve on this machine

This section is **[HYPOTHESIS]**: arithmetic from **[CONFIRMED]** code, assuming 16 logical processors, 32 GiB RAM, about 12 GiB dedicated VRAM and a DXGI budget of about 11 GiB.

| Subsystem | Rule in code | Result here |
| --- | --- | --- |
| Thread placement (`larp-hle/.../placement.rs`) | Highest efficiency class, then largest L3. Single L3 domain, so bind to all | All 16 LPs, no CCD split needed |
| List translators (`list/thin.rs threads_for`) | `min(logical/2, 8)` | 8 |
| Subrender workers (`apps/larp/src/subrender.rs`) | `(threads/2).clamp(6,8)` | 8 |
| DirectStorage workers (`dstorage.rs memory_cap`) | RAM ≤32 GiB gives 12, capped by parallelism; the >12-thread rule gives no extra cap | 12 primaries, 0 burst |
| DirectStorage staging | floor of 96 MiB at ≥20 GiB RAM | 96 MiB or more |
| Inflate RAM cache | 24–47 GiB RAM gives 512 MiB | 512 MiB |
| Pipeline workers, steady (`pipeline/make.rs`) | `(16·3/4)=12`, capped at 8 for 32 GB RAM | 8 (16 at the menu burst) |
| Pipeline workers, in world | `(16/6).clamp(1,3)` | 2 |
| Title priority cap | Bound pool over 12 LPs | unclamped |
| Card "tight budget" (`cardmem.rs`) | Budget < 10 GiB, **latched from the first sample** | not tight if the first sample is ≥10 GiB |
| Texture heap block (`texheap.rs`) | 64 MiB when 10 ≤ budget ≤ 12 GiB | 64 MiB |
| Buffer heaps (`heaps.rs`) | 128 MiB when dedicated memory is ≥10 GiB | 128 MiB, no `directslab` |
| Stream budgets (`pager.rs`) | Native card ≥10 GiB leaves the title's console budgets alone | console budgets kept |
| DLSS SR kept beside RR | Budget ≥10 GiB and ≥1 GiB free | kept while headroom lasts |
| Kept-mip store | `target/24` clamped to 128–512 MiB | about 440–460 MiB |

There is **no Ampere-specific GPU family** and no GA106 or 12 GB rule. Only Blackwell is detected by name (`vendor.rs`). **[CONFIRMED]**

---

## 2. Reported performance of comparable systems

| Source | Hardware | Settings | Result | Notes |
| --- | --- | --- | --- | --- |
| VODKA README (v0.4.0) [REPORTED] | RTX 3070 8 GB, Ryzen 5 7600 | Series S, 1080p, DLSS Quality, RT on, FG off, warm | City median 30.4 fps, 1% low 23.4, CPU prep 3.9 ms. Prologue median 47.0 | Maintainer's own rig |
| awesome index [REPORTED] | various NVIDIA | various | "PortWatch Lab measured v0.5.5 at 29.1–33.8 fps on NVIDIA" | No per-GPU breakdown |
| VODKA #378 [REPORTED] | RTX 3060 12 GB, i5-12400F | v0.5.5, Series S, 1080p, DLSS Q, **FG 2× on** | 22–25 fps in dense scenes (3k–8k draws), GPU 99%, CPU 45–55% | **Quality → Ultra Performance changed FPS by less than 3**. The FG-on fps convention is unclear |
| VODKA #378 comment [REPORTED] | RTX 3060 12 GB, i5-10400F | DLSS Balanced, FG 2×, heavy settings cuts | 17.7–20 fps base, CPU prep 13–17 ms at 7.5–8.4k draws | Lowering `lod_scale` and `draw_scale` helped more than resolution |
| VODKA #860 [REPORTED] | RTX 3060 12 GB, Ryzen 7 5700G | 1080p DLSS Q, FG 2× | Graphics queue 35–45 ms per frame at 10–11k draws | Hot shaders listed below. `taa = 0` with DLSS gave about +6% |

### What this suggests for the 35 fps target

This is **[HYPOTHESIS]**; it needs Phase 2 measurements.
- **An RTX 3060 has about 60% of an RTX 3070's shader cores** (3,584 against 5,888 at similar clocks), and typically lands at about 70–75% of its frame rate in games. Scaling the README's city median of 30.4 fps gives about **21–23 fps native in the dense city** at the same settings. That is close to the #378 reports.
- **The 3060 appears GPU-bound in dense scenes, and not by pixel count.**
  - Internal resolution barely moves FPS (#378).
  - The heavy items are per-draw and lighting/GI passes: `CS_TAA2_Resolve` 1.05 ms, FinalGather about 1.36 ms, IrradianceCache 0.9 ms, PBR material PS 0.98 ms, composite 0.90 ms, RT builds 0.87 ms (#860).
  - That points to **geometry, draw count, ray tracing and GI cost** as the main levers. A faster CPU does not move these.
- **The 7800X3D removes most CPU-side limits** that the 6-core reports show (CPU prep 13–17 ms on an i5-10400F). The README's 7600 rig shows 3.9 ms prep. On a 7800X3D this should fall further, so CPU prep should not be the limit.
  - **Consequence:** CPU-side runtime work (scheduling, submission, descriptor paths) will likely give little FPS on this machine. **GPU-side cost and stutter** are where measurable gains are likely.
- **35 fps native in the dense city is unlikely from layer changes alone at the README's settings.**
  - It is plausible in the prologue, interiors and lighter scenes. The README reports 47 fps prologue on a 3070.
  - It is plausible in the city with reduced RT, GI or LOD settings. Those are setting trade-offs, and RAGEFLOW must report them as such, not as "optimizations".
  - This is a projection to test, not a promise.

---

## 3. Streaming and DirectStorage

All **[CONFIRMED]**:
- The title's DirectStorage is **emulated in user mode**. Windows DirectStorage and GDeflate are not used.
- Each worker does synchronous positioned `ReadFile` on its own reopened handle, through the OS file cache (buffered).
- Decompression is **CPU only**: libdeflate for zlib, and `fast-bcpack` (AVX2 rANS) for BCPack.
- A shared worker pool uses weighted round-robin across four priority classes, with adaptive priority boosts by age.
- "Direct plain-file reads" go straight into held mip buffers. Reads into title memory go through a scratch buffer, because write-watch guards would fault.
- An append-only decode store caches BCPack and zlib output on disk. It has caps and **no eviction**.
- Texture mips are detiled on the CPU into upload memory. GPU detiling exists for some block-compressed mips and is on by default.

### Ideas from the ecosystem, all [HYPOTHESIS] for VODKA

- **GPU BCPack decode**, from `bcpack-gpu-hlsl` (MIT/Apache, self-reported on an RTX 5080), would move decode work onto the card.
  - **On a GPU-bound 3060 this probably costs FPS.** It could still cut streaming latency (pop-in) on a CPU that is already fast. Measure before considering it.
- **Windows DirectStorage with GDeflate** would require re-encoding assets, so it is not applicable: title data is BCPack and zlib.
  - **Unbuffered or overlapped I/O** could cut copy overhead on NVMe.
  - VODKA already reads through 12 parallel handles. **[HYPOTHESIS]** The gain is small next to decode cost.
- **The dstorage store's lack of eviction** means it grows until a cap, then stops caching new data. On a 1–2 TB NVMe that is fine for a long time. RAGEFLOW should *report* its size and hit rate rather than replace it.

---

## 4. Shader and pipeline compilation

All **[CONFIRMED]**:
- PSOs are created on first draw. The title asks for about 60k pipelines in its first 20 s.
- There are three cache layers: translation, driver blob, and warm manifest. `prepare-shaders --prepare-mode full` prewarms offline.
- In the world, two pipeline workers run at below-normal compiler priority. Draws without a ready pipeline are **dropped** and counted (`dropped_count`), not stalled.

Consequence: on a warm cache the first-visit stutter is mostly gone. The remaining risk is a **cache invalidation after a VODKA update or driver change.** RAGEFLOW should detect a cold cache (`making`, `pending`, `shader_misses` in evidence samples) and refuse to score that run.

---

## 5. Opt-in switches with no measured verdict yet

All **[CONFIRMED]** to exist and default off. Candidates for controlled A/B tests on this hardware:
- `LARP_SUBMIT_AHEAD`
- `LARP_ASYNC_CLOSE` (ENG-0004: worse p99 on an 8 GB 6-core rig)
- `LARP_CBV_SCRATCH_REUSE`
- `LARP_COPY_SLAB_BINS`
- `LARP_POOL_PACK`
- `LARP_GEOMETRY_FULLEST_FIRST`
- `LARP_TEXTURE_ASYNC_UPLOAD`
- `LARP_OPT_RELEASE_HELD`, `LARP_OPT_FEED_UNLOCKED`, `LARP_OPT_VIEW_MIRROR`
- `LARP_ADAPTIVE_MIP_LIMITS`
- `LARP_LAZY_PIPELINES`
- `LARP_KEEP_GRAPHICS_PIPELINES`
- `LARP_TEXTURE_AT_CACHE`

Sizing knobs where 32 GB of RAM may allow more:
- `LARP_KEPT_MIPS_MB`
- `LARP_INFLATE_CACHE_MB`
- `LARP_DSTORAGE_WORKERS`
- `LARP_IN_WORLD_PIPELINE_WORKERS`

ENG-0004 in VODKA's own lessons log shows these switches **can win on light scenes and lose on streaming tails**. Each one needs its own fast-drive and city runs.

---

## 6. Research library (`awesome-gta6-reverse-engineering`)

**[CONFIRMED]**: what the index says.
- It is a CC0 link list. Relevant to performance:
  - VIctory forks and their reported FPS
  - `fast-bcpack`, already used by VODKA
  - `bcpack-gpu-hlsl` and `bcpack-gpu-sdk`, for GPU BCPack and Gfx10 detiling
  - VIrage, the frame-capture tool VODKA's scripts use
  - PortWatch Lab comparisons
- Many listed tools decrypt archives using key material read from the user's executable. **RAGEFLOW uses none of these.** Decryption and keys are out of scope.

**Legal context worth knowing:** the index records Take-Two DMCA takedowns of many projects in this space, including VIctory (2026-12-01) and `larpcity/larp` (2026-12-16). VODKA survives on GitHub with a mirror.
- RAGEFLOW is a monitoring and benchmarking tool. It ships no game code, assets, keys or VODKA binaries, and its repository is private.
- Any VODKA fork it keeps should stay private and carry VODKA's GPL-3.0-or-later terms.

---

## 7. Licensing notes

- **VODKA:** GPL-3.0-or-later. Any RAGEFLOW fork or copied VODKA code must stay GPL-3.0-or-later with source.
- **RAGEFLOW Core and GUI:** launching `vodka.exe` as a separate process does not by itself make RAGEFLOW a derivative work. Reusing VODKA source (for example its log parsers) would.
  - **Recommendation:** license RAGEFLOW GPL-3.0-or-later from the start, so code can move both ways. This is the user's decision.
- **Runtime binaries** that VODKA downloads (DLSS, Streamline, Agility SDK, XeSS, MFG-Unlocker and others) are under vendor or unclear terms. **RAGEFLOW must never bundle them.**
- **PresentMon** (Intel, MIT) is a candidate for per-frame present capture. Use it as an external, user-installed tool, or vendor it with its license.

---

## 8. Open questions for the PC

1. Exact GPU, VRAM, driver, Windows build, and Resizable BAR and HAGS state.
2. VODKA version and console profile the user plays: Series S or X.
3. Whether the DXGI budget's first sample is at or above 10 GiB with the user's normal background apps. The card-size rules latch on it.
4. Which upscaler and RT settings the user is willing to treat as fixed for the 35 fps target.
5. Whether a game save at a known spot can be copied for repeatable runs.
