# RAGEFLOW Architecture

Phase 1 document. Part A describes VODKA as it is today. Part B describes how RAGEFLOW is meant to sit beside it.

**Audited source:** `skuza-oss/vodka` at commit `da4549a` (release v0.8.1, 2026-12-19). File references are relative to that checkout.

**Labels used throughout:**
- **[CONFIRMED]** means read in the source at that commit.
- **[HYPOTHESIS]** means inferred and not yet measured.

---

## Part A: VODKA today

### A.1 What VODKA is

**[CONFIRMED]** VODKA is a GPL-3.0-or-later Windows x64 fork of `larp`, which is a fork of `VIctory`, an Xbox Series compatibility layer.
- It loads the console title's x86-64 code and runs it natively on the host.
- It replaces the console system libraries (kernel, memory, DirectStorage, audio, input, saves) with high-level emulation (HLE).
- It translates the title's D3D12.X GPU work and RDNA2 shaders into PC Direct3D 12 and DXIL.
- The repository ships no game files. The user supplies the title.

### A.2 Workspace layout

Cargo workspace, Rust 1.98.1, target `x86_64-pc-windows-msvc`, edition 2024. Approximate size is about 530k lines of Rust and TypeScript.

| Component | Path | Lines (approx.) | Role |
| --- | --- | ---: | --- |
| `larp` (the `vodka.exe` binary) | `apps/larp` | 28.7k | CLI (`run`, `prepare-shaders`, `replay`, `translate`, ...), hooks into title code, subrender workers, evidence telemetry |
| `larp-gpu` | `crates/larp-gpu` | 242k | D3D12 host: command recording, descriptors, heaps and VRAM budget, texture streaming, pipelines, RT, DLSS/FSR/XeSS, overlay, frame pacing |
| `larp-shader` | `crates/larp-shader` | 88k | RDNA2 to DXIL shader translator |
| `larp-hle` | `crates/larp-hle` | 61k | System-library HLE: DirectStorage, files, xmem, threads and placement, input, audio, saves, settings and F10 menu |
| `larp-formats` | `crates/larp-formats` | 11k | Container and texture formats, BCPack (through `fast-bcpack`) |
| `larp-game` | `crates/larp-game` | 10k | Title-specific settings and prompts |
| `larp-loader`, `larp-pe` | `crates/` | 8.9k | PE image loading and checks |
| `larp-overlay` | `crates/larp-overlay` | 4.7k | F9 performance overlay model |
| `larp-core` | `crates/larp-core` | 1.6k | Config, paths and logging |
| `larp-pipeline` | `crates/larp-pipeline` | 0.4k | Content-addressed disk cache used for shader translations |
| `larp-deflate`, `larp-opus`, `larp-tracy`, `larp-ultrawide` | `crates/` | small | libdeflate binding, Opus, Tracy profiling, ultrawide support |
| Launcher | `launcher/` | 73k | Tauri 2 app: TypeScript UI plus Rust backend. Spawns `vodka.exe`, manages settings, runtimes and updates |

### A.3 Process model

**[CONFIRMED]** The launcher and runtime are separate processes.
- `vodka-launcher.exe` builds a `Command` for `vodka.exe` with settings turned into `LARP_*` environment variables (`launcher/src-tauri/src/process/environment.rs`).
- It pipes stdout and stderr and forwards each line to the UI and to `logs/launcher.log` (`process/runner.rs`, `process/output.rs`).
- **There is no IPC** between game and launcher. There is no named pipe, socket or shared stats memory. The launcher's live FPS comes from parsing the runtime's text log line `times between presents ...` (`launcher/src/frameMetrics.ts`).

**[CONFIRMED]** Game settings live in `<data_dir>/7952987A/settings.ini`. The launcher rewrites this file on each Play, and F10 writes it too. Launcher settings are in `launcher-config.json`. The launcher keeps no backup of `settings.ini`.

### A.4 Runtime data flow, per frame

```
title threads (native x64, bound to fast cores by larp-hle placement)
   │  D3D12.X calls
   ▼
"thin" deferred lists: title calls written to a word stream (list/thin.rs)
   │  translated by N layer threads in 384-word chunks
   ▼
host D3D12 recording (draw.rs, descriptor/, pipeline/) ──► PSO made on first draw
   │                                                     (worker pool + disk caches)
   ▼
submission prep ("sendprep" split, up to 3 ExecuteCommandLists per frame)
   │                                    SUBMISSION_US[0] = CPU prep time
   ▼
GPU queues (graphics + async compute) ──► fence wait  SUBMISSION_US[1] = GPU wait
   ▼
present (frame limiter frame.rs: sleep to deadline − 1.5 ms, then spin)
```

Alongside this, streaming runs continuously:

```
title DirectStorage requests ──► HLE queue (dstorage.rs) ──► worker threads
   positioned ReadFile ──► CPU inflate (libdeflate / zlib-rs) ──► CPU BCPack decode
   ──► title memory or held mip buffer ──► CPU detile (GPU detile for some mips)
   ──► upload arena ──► copy on the card
```

### A.5 Caches that already exist

These matter because RAGEFLOW must not duplicate them. All of them are **[CONFIRMED]**. Disk caches live under `LARP_CACHE_DIR`, which defaults to `%LOCALAPPDATA%\larp\cache` or a `cache` folder beside the exe.

| Cache | Kind | Location | Limits and eviction |
| --- | --- | --- | --- |
| Shader translations | disk, content-addressed (BLAKE3) | `cache/shaders/` | No size limit or eviction found |
| Driver pipeline blobs | disk, one file per PSO | `cache/pipelines/blobs/` | Replaced only when the driver refuses one. No size eviction |
| Warm startup manifest | disk | `cache/pipelines/warm-manifest-v2-*.bin` | Keeps the 8 newest |
| DirectStorage decode store | disk, append-only (BCPack and zlib ≥16 KiB) | `cache/dstorage/data.bin` and `index.bin` | Caps: 256 GB BCPack, 8 GB zlib, and keeps 4 GiB free on the volume. **No eviction**: once over a cap, new entries are skipped |
| Inflate RAM cache | RAM, CLOCK eviction | in process | 512 MiB on a 24–47 GiB machine. Released entirely on Win32 error 1450 |
| Kept-mip store | RAM/VRAM, LRU | in process | `target/24`, clamped to 128–512 MiB. Trimmed against the card budget each frame |
| Pager warm pool | RAM | in process | 512 MiB. Shrinks below 6 GiB and 3 GiB commit headroom |
| Upload arenas | RAM (upload heap) | in process | 16 MiB arenas, at most 4 idle, released after 5 s |
| Texture layout cache | RAM | in process | 1024 shards × 4 ways |
| NVIDIA DXCache | driver | driver folder | VODKA trims its working set (`drivercache.rs`) |

### A.6 Measurement and diagnostics that already exist

**[CONFIRMED]**
- **Once-a-second frame line** (tracing `info`, `host.rs`): fps, ms/frame, CPU ms preparing, copies ms/MB, ms waiting on the GPU, copy-back ms/MB, draws per frame, draws dropped for want of a pipeline, indirect executions.
- **Every 5 s, present-interval percentiles:** shortest, median, p95, p99, longest, frame-to-frame change and total interval. **These are window summaries, not per-frame samples.**
- **Hitch line** for any frame interval at or above `LARP_HITCH_MS`. The code default is **65 ms**; the README says 100. It breaks the frame down into present, dlssfg, prep, pre_prep, gpu_wait, thin_wait, reflex, frame_wait, heapfeed, pso_wait, residency, copies and copyback.
- **`LARP_EVIDENCE_TELEMETRY=1`:** JSON lines `VODKA_EVIDENCE {...}` on stdout. Events are `effective`, `startup`, `render phases`, a `sample` about once a second, and `end`. Samples carry pipeline-backlog counters, present and frame counts, draws, RayTracing/Bind pool use, `card_refused`, `pressure` and `disk_loaded`. **No per-frame times.**
- **`LARP_CARD_TIMES=1`:** GPU timestamp zones per kind of work, printed with the frame line.
- **`LARP_MEM_LOG=1`:** a card-memory line every 10 s with budget, target, use and usage by class.
- **F9 overlay:** fps, frame time, 1%/0.1% lows (mean of the slowest 1%/0.1% over the last 60 s), GPU busy %, CPU %, RAM/VRAM and pipeline backlog.
- **`LARP_INPUT_SCRIPT=<file>`:** timed pad input on slot 0 (`gameinput/script.rs`). This is a building block for repeatable routes.
- **`LARP_LOG_FILE=<path>`:** mirrors the log to a file.
- **External VIrage tool**, pinned in `scripts/virage/tracks.lock.json`, is not in the repo. It is injected as a mod, hooks DXGI Present, flies a camera path, and writes `presents.csv` and `frames.csv`. `scripts/virage/compare-virage-runs.py` compares runs: p50/p95/p99/p99.9 and hitches per minute at 50 and 100 ms.
- **There is no built-in benchmark subcommand.**

### A.7 Network behaviour

**[CONFIRMED]**
- **The runtime makes no outbound connections.** The guest's Winsock and WinHTTP are limited to loopback (`larp-hle/src/modules/net.rs`). Crashes go to a local `crashes.log`.
- **The launcher uses the network:**
  - It checks for updates 1.2 s after start (GitHub API, then the `git.gtahub.st` mirror).
  - It downloads runtimes (Agility SDK, DLSS, Streamline, FidelityFX, XeSS, SDL3, MFG-Unlocker and others), pinned by SHA-256, automatically by default.
  - Crash reports are local text that the user pastes into an issue by hand.

---

## Part B: RAGEFLOW (proposed)

### B.1 Design principles

1. **Beside VODKA, not inside it.**
   - RAGEFLOW launches and observes a VODKA build. It does not patch the user's installation.
   - It changes runtime behaviour only through switches VODKA already exposes (`LARP_*` environment variables on the child process, and a copied `settings.ini` for benchmark runs).
2. **No second asset cache.** VODKA already caches translations, PSOs, decoded DirectStorage data, mips and inflate output. RAGEFLOW's "memory engine" *observes, budgets and tunes* those caches through their existing knobs. It does not build a competing store.
3. **A fork only where measured.** A RAGEFLOW fork of VODKA (branch `rageflow/*`) is opened only for a change that has a benchmark plan and cannot be done through existing switches. Each such change is one isolated flag, off by default.
4. **Native frames only.** Any run with frame generation on is tagged and never compared against native runs.

### B.2 Components

```
┌───────────────────────────── RAGEFLOW GUI (Tauri 2) ─────────────────────────────┐
│ Dashboard · Memory · Streaming · Optimization profiles · Benchmark compare/export │
└───────────────▲──────────────────────────────────────────────────────────────────┘
                │ local IPC (named pipe, JSON) – read-only stats + run control
┌───────────────┴──────────────── RAGEFLOW CORE (Rust) ────────────────────────────┐
│ hwinfo     – verify CPU/GPU/VRAM/RAM/driver via Windows (DXGI, WMI, CPUID)       │
│ launcher   – spawn vodka.exe with an isolated profile + env overrides            │
│ ingest     – parse stdout: VODKA_EVIDENCE JSON, frame line, interval line, hitch │
│ presents   – per-frame present times (PresentMon ETW, external, optional)        │
│ sysmon     – CPU %, RAM, commit, disk read bytes/latency, GPU % and VRAM (PDH)   │
│ bench      – scenario runner, warm-up, repeats, A/B ordering, statistics         │
│ store      – run database: JSON + CSV export, raw captures kept out of Git       │
│ profiles   – named sets of LARP_* switches, backup/restore of settings.ini       │
└────────────────────────────────────────────────────────────────────────────────────┘
                │ spawns, never modifies
┌───────────────┴───────────────┐
│ vodka.exe (user's own build)  │
└───────────────────────────────┘
```

### B.3 Language and stack

**Rust for Core**, to match VODKA's toolchain and allow sharing parsers. **Tauri 2 for the GUI**, which is VODKA's launcher stack, so the user already has WebView2.

**[HYPOTHESIS]** A separate GUI process costs about 50–150 MB RAM and a little CPU. RAGEFLOW measures its own overhead, and the GUI can stay closed during scored runs, with Core running headless.

### B.4 Safety boundaries

- RAGEFLOW never writes inside the game folder, the VODKA install folder, saves, or VODKA's live cache.
- Benchmark runs use a copied `settings.ini` in a RAGEFLOW work folder, passed through `LARP_DATA_DIR`. Every changed file gets a timestamped backup and a one-click restore.
- RAGEFLOW never injects into processes, reads another process's memory, or handles game keys or decryption.
- It makes no network calls, except an optional, user-triggered update check for RAGEFLOW itself.
