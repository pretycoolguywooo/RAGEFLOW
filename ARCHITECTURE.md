# RAGEFLOW Architecture

Part A describes VODKA as it is today, including what `vodka.exe` needs to start with no launcher (A.8) and how it is built (A.9). Part B describes RAGEFLOW, which starts VODKA or VODKA-RAGEFLOW directly, and the runtime manager (B.7, B.8).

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
  - **This is a release-verification channel, not a general one.** It also needs `LARP_EVIDENCE_INVENTORY` to point at a package inventory that matches the installed release, and a failed check stops `vodka.exe` from starting (`apps/larp/src/evidence.rs:119-149`, `evidence/inventory.rs:253-268`; `run.rs:275` uses `?`). RAGEFLOW must not turn it on by default against stock VODKA.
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

### A.8 What `vodka.exe` needs to start, with no launcher

RAGEFLOW starts `vodka.exe` itself, so it has to give it everything a launcher would. All of this is **[CONFIRMED]** in the source at `da4549a`.

**Launchers in the picture.**
- VODKA ships its own launcher, `vodka-launcher.exe` (the Tauri app in `launcher/`). Everything below is what it does for Play.
- The user's current VODKA is managed by **America's Launcher**, a separate third-party C# launcher (`isaac-btw/AmericasLauncher`, listed in `awesome-gta6-reverse-engineering`). It downloads or builds several runtimes, VODKA among them.
- RAGEFLOW uses neither. It never reads their settings, never writes into their folders, and needs neither to be installed. Earlier RAGEFLOW docs never integrated America's Launcher; R1 did read VODKA's own `launcher-config.json` to find folders, and that is now only an optional, read-only hint for `rageflow detect`.

**Command line.** `vodka.exe run <game>\game_scarlett_master.exe --execute --console series-s|series-x [--stream-budget MB] [--card-budget MB] -- [-skipToIIS]`
- Arguments after `--` go to the title. The launcher passes `-skipToIIS` by default (`skip_intro = true`), which skips the intro.
- The working folder is the runtime folder (the one holding `vodka.exe`); stdin is null; stdout and stderr are piped (`process/environment.rs`, `platform/windows/launch.rs`).
- Other subcommands that matter: `vodka.exe config` prints and checks the folders the environment gives; `vodka.exe prepare-shaders <game> --console <c> --pipelines` warms the shader cache offline with the same cache key as `run`; `vodka.exe --version` prints `vodka <version>`.

**Files beside `vodka.exe`.**

| Path | Needed | Why |
| --- | --- | --- |
| `D3D12\D3D12Core.dll` | yes | `vodka.exe` exports `D3D12SDKVersion = 620` and `D3D12SDKPath = .\D3D12\`; with those exports and no such file Windows makes no D3D12 device (`apps/larp/src/agility.rs`). It is the Agility SDK 1.620.2 from nuget.org, redistributable. |
| `shader-replace\` | yes | Replacement shaders compiled by `apps/larp/build.rs` for that exact build. The launcher refuses to start without it. |
| `SDL3.dll` | no | Controllers through SDL3. |
| `dlss\`, `fsr\`, `xess\`, `streamline\`, `mfg\` | no | Upscalers and frame generation. Also looked for in `<game>\bin\<name>`. |
| `.vodka-install.lock` | no | VODKA's launcher opens it with no sharing while it plays or updates (`instance/lease.rs`). |

None of the optional runtimes ship in VODKA's release zip. VODKA's launcher, or `scripts/get-runtimes.ps1`, downloads them from their publishers with pinned SHA-256 hashes.

**CPU.** Release builds are compiled with `-C target-cpu=x86-64-v3` and carry the marker `VODKA-CPU:x86-64-v3;`. The launcher refuses to start one on a CPU without AVX2, BMI1/2, FMA, F16C, LZCNT, MOVBE and the rest (`launcher/src-tauri/src/cpu.rs`). The 7800X3D has all of them.

**Environment the launcher sets for Play with default settings** (`process/environment.rs`):
- Always: `LARP_LOG=info`, `NO_COLOR=1`, `LARP_GAME_DIR`, `LARP_CACHE_DIR`, `LARP_SHADER_REPLACE`, `LARP_DATA_DIR`, `LARP_MNK_BINDINGS`, `LARP_DLSS_PATH`, `LARP_FSR_PATH`, `LARP_XESS_PATH`, `LARP_STREAMLINE_DIR` (when present), `LARP_RT=hardware`, `LARP_ULTRAWIDE=0`, `LARP_LAZY_PIPELINES=0`, `LARP_PERF_OVERLAY=0`, `LARP_OVERLAY_THEME`.
- Only when a launcher setting is changed from its default: `LARP_NO_TEARING`, `LARP_VSYNC`, `LARP_ASYNC_COMPUTE=0`, `LARP_SUBRENDER_WORKERS`, `LARP_KEPT_MIPS_MB`, `LARP_DSTORAGE_CACHE_GB`, `LARP_MIP_BIAS`, `LARP_RESOLUTION`, `LARP_DLSS_PRESET`, `LARP_OWNED`, DualSense switches and the frame-generation plugins.
- Before each launch it removes every inherited variable it manages, so nothing from an earlier run leaks in.
- Game settings such as `upscaler`, `taa` or `frame_generation` are read from `settings.ini`; their `LARP_*` variables override the file.

**Where the runtime writes.**
- Settings and saves: `LARP_DATA_DIR` (`<data>\7952987A\`). Shader and pipeline caches: `LARP_CACHE_DIR` (`<cache>\shaders\`, which the launcher creates first). Without the variables: `data` or `cache` beside `vodka.exe` if those folders exist, else `%LOCALAPPDATA%\larp\` (`crates/larp-core/src/config.rs`). Neither may sit inside a VODKA source checkout.
- Bindings: the file `LARP_MNK_BINDINGS` names. The launcher keeps `bindings.ini` in the game folder, or in the data folder when the game folder has none (`launcher/src-tauri/src/bindings.rs`). **Without the variable the runtime looks beside `vodka.exe` and in `%LOCALAPPDATA%\larp` and can write a default file there** (`larp-hle/src/modules/gameinput/mnk.rs`). So a direct launch must always set it.
- The log: only where `LARP_LOG_FILE` points.

**Things the launcher does that RAGEFLOW deliberately does not do.** Each changes the PC outside VODKA's folders, so it stays the user's choice:
- `vodka.exe nvprofile` raises the NVIDIA driver's shader heap for `vodka.exe` in the driver profile. It needs administrator rights and changes a driver setting.
- The "high performance GPU" fix writes `HKCU\Software\Microsoft\DirectX\UserGpuPreferences`.
- Page file and HAGS fixes change Windows settings.
- RAGEFLOW reports these where it can read them (HAGS today) and leaves the change to the user.

### A.9 How VODKA is built from source

**[CONFIRMED]** from `README.md` "Build from source", `rust-toolchain.toml`, `apps/larp/build.rs` and `scripts/build-release.ps1`:
- **Toolchain:** Rust 1.98.1 for `x86_64-pc-windows-msvc` (pinned), Visual Studio Build Tools with the C++ x64 workload and the Windows SDK, and the x64 DirectX Shader Compiler (`dxc.exe`, from the newest Windows Kit unless `DXC` names one). The launcher also needs Node.js 24, pnpm 11 and WebView2; NSIS only for the installer. **The runtime alone needs neither Node nor the launcher.**
- **Runtime build:** `cargo build --release --locked -p larp --target x86_64-pc-windows-msvc`, with `RUSTFLAGS=-C target-cpu=x86-64-v3`, fat LTO, one codegen unit, and `VODKA_BUILD_ID=<commit12>-<yyyyMMddHHmmss>` (otherwise `dev`). The ID is embedded as `VODKA-BUILD-ID:<id>;` and logged as `vodka build`.
- **Shaders:** `apps/larp/build.rs` compiles the replacement shaders with DXC (up to four workers) and stages them below the checkout. They must travel with that `vodka.exe` as `shader-replace\`.
- **Packaging:** `scripts/build-release.ps1` refuses a dirty checkout, checks that all version numbers agree, runs `vodka.exe shader-key` to check the embedded translation manifest, and writes a portable folder, zip, installer and checksums under `dist\`. It also builds `vodka-launcher.exe`, which RAGEFLOW does not need.
- **CI:** VODKA's own checks run on GitHub's `windows-2025` runners (`.github/workflows/check.yml`), so a VODKA-RAGEFLOW build can run on GitHub Actions too.
- **Licence:** GPL-3.0-or-later. Every binary must come with the complete corresponding source for that exact build, including build scripts and shader sources.

---

## Part B: RAGEFLOW and VODKA-RAGEFLOW (proposed)

The project is two separate repositories with one contract between them.

| | **RAGEFLOW** | **VODKA-RAGEFLOW** |
| --- | --- | --- |
| What | Rust Core and Tauri 2 GUI | A fork of VODKA's runtime source |
| Job | Launch, monitor, benchmark, configure, manage optimization profiles | Implement measurable runtime optimizations, and the telemetry interface RAGEFLOW reads |
| Repository | `pretycoolguywooo/RAGEFLOW` (private) | `pretycoolguywooo/VODKA-RAGEFLOW` (private; to be created on approval) |
| Licence | the user's choice (GPL-3.0-or-later suggested) | GPL-3.0-or-later, as VODKA |
| Contains | RAGEFLOW's own code only. No VODKA source, no vendor runtimes, no game files | VODKA's source plus RAGEFLOW patches. No vendor runtimes, no game files |
| Builds | `rageflow.exe`, the GUI | `vodka.exe` plus `shader-replace\`, compiled and packaged by us (B.8) |
| Distributed | by us, from the RAGEFLOW repo's CI | by us, from the VODKA-RAGEFLOW repo's CI, installed by RAGEFLOW's runtime manager (B.7) |

**The chain:** RAGEFLOW GUI → RAGEFLOW Core → VODKA-RAGEFLOW (`vodka.exe`) → the game. No other launcher sits in it. RAGEFLOW starts the runtime directly, as A.8 describes, and can also start an upstream VODKA build for comparisons.

### B.1 Design principles

1. **Measured changes only.** Each runtime change lives in VODKA-RAGEFLOW as one isolated patch, behind a switch, off by default until RAGEFLOW benchmarks and visual checks justify turning it on.
2. **Talk through interfaces, not shared code.**
   - RAGEFLOW talks to the runtime through configuration it already supports (`settings.ini`, `LARP_*` variables) and a versioned telemetry channel.
   - RAGEFLOW never links VODKA code, and the fork never depends on RAGEFLOW.
3. **Works with stock VODKA too.**
   - Against an unmodified `vodka.exe`, RAGEFLOW falls back to log parsing and PresentMon.
   - Against VODKA-RAGEFLOW, it uses the fork's telemetry.
4. **No second asset cache.** VODKA already caches translations, PSOs, decoded DirectStorage data, mips and inflate output. Memory work tunes those, in the fork if needed.
5. **Native frames only.** Frame-generation runs are tagged and never compared with native ones.
6. **Keep caches warm.** Each runtime has its own RAGEFLOW-owned shader cache, never the player's. Fork changes stay out of `larp-shader` and `shader_cache.rs` unless the gain justifies a translation rebuild, and the cache impact is stated up front. New switches that don't change pipeline descriptions are registered as runtime-only so they don't re-key the warm manifest.
7. **No outside launcher.** RAGEFLOW starts the runtime itself (A.8). It does not read, call or depend on VODKA's launcher or America's Launcher.

### B.2 Components

```
┌──────────────────────── RAGEFLOW GUI (Tauri 2) ────────────────────────┐
│ Dashboard · Memory · Streaming · Optimization · Benchmark compare/export│
└───────────────▲─────────────────────────────────────────────────────────┘
                │ local IPC (JSON over a named pipe)
┌───────────────┴──────────────── RAGEFLOW CORE (Rust) ─────────────────────┐
│ hwinfo    verify CPU / GPU / VRAM / RAM / driver / OS                      │
│ runtime   registered + managed vodka.exe builds, manifests, update/rollback│
│ profiles  named profiles, per-run copy of settings, bindings and saves     │
│ runner    checks, then spawn vodka.exe directly (no launcher) with its env  │
│ ingest    A) fork telemetry ring   B) VODKA log lines   C) PresentMon CSV  │
│ sysmon    CPU, RAM, commit, disk, GPU engine, VRAM (Windows counters)      │
│ bench     warm-up, repeats, ABAB order, gates, statistics                  │
│ store     run.json / frames.csv / compare.json, captures kept out of Git   │
└───────────────┬───────────────────────────────────────────────────────────┘
                │ spawns directly (never modifies an install it does not own)
┌───────────────┴───────────────────────────────────────────────────────────┐
│ vodka.exe – stock VODKA   or   VODKA-RAGEFLOW build                        │
│   VODKA-RAGEFLOW adds:  rageflow telemetry writer (Meter::frame hook)      │
│                         `vodka.exe rageflow-info` capability report        │
│                         LARP_RF_* switches for each measured optimization  │
└───────────────────────────────────────────────────────────────────────────┘
```

### B.3 The interface contract (RAGEFLOW ↔ VODKA-RAGEFLOW)

Written as a proposal before F1. What F1 actually built is in B.6.2; where the two differ, B.6.2 holds.

**1. Capability report.** `vodka.exe rageflow-info` prints one JSON object and exits:
- `fork_version`, `upstream_base` (VODKA tag and commit)
- `telemetry_version`
- the `LARP_RF_*` switches the build understands, with defaults and cache impact

RAGEFLOW refuses fork-only features when the command is missing, so it treats the binary as stock VODKA.

**2. Configuration**, both set only on the child process or in RAGEFLOW's copied profile:
- Existing VODKA `settings.ini` keys and `LARP_*` variables.
- New fork switches named `LARP_RF_<NAME>`:
  - Each one that does not change pipeline descriptions is added to `RUNTIME_ONLY` in `crates/larp-gpu/src/pipeline/manifest.rs`, so it does not re-key the warm manifest.
  - Each one that does change descriptions says so in `rageflow-info`.

**3. Telemetry.** With `LARP_RF_TELEMETRY=1`, the fork writes to a named shared-memory ring, `Local\VODKA-RAGEFLOW-<pid>`:
- Header: magic, version, record size, ring length, write index.
- **Per-frame record**, written once per present in `Meter::frame` (`crates/larp-gpu/src/host.rs`, after `self.intervals.push(dt_us)`), where VODKA already has every value:
  - QPC timestamp and interval (µs)
  - CPU prep, GPU wait, present, PSO wait and residency wait (µs), from the per-present `HITCH_US` slots
  - copies (µs, bytes)
  - draws, pipelines being made
  - flags: frame generation active, generated frame
- **Once-a-second block:** VRAM used and budget (DXGI, sampled off the frame path), the card-memory classes, pipeline backlog, and cache hit counters VODKA already keeps.
- Writer cost: one fixed-size store into the ring per frame. No locks, no syscalls, no allocation. If no reader is attached, the frame path is unchanged.
- The channel is read-only from RAGEFLOW's side. No live control of the runtime in the first version.

**4. Logs stay as they are.** RAGEFLOW keeps parsing VODKA's frame, interval and hitch lines as a cross-check against the ring.

### B.4 Fork workflow (VODKA-RAGEFLOW)

- **Created as a private copy, not a GitHub fork.** A GitHub fork of a public repository cannot be made private.
- **Branches:**
  - `upstream` mirrors VODKA release tags.
  - `development` is the patch stack, rebased onto each new upstream release.
  - `rageflow/<change>` holds one change each.
- **Every patch has:**
  - one switch;
  - stated cache impact;
  - unit tests in VODKA's own test layout;
  - a RAGEFLOW benchmark plan (route, metric, repeats);
  - separate visual checks (VODKA's `docs/development/performance.md` protocol).
- **Gates:** VODKA's `scripts/check.ps1` passes, regression lookups for changed files pass (`scripts/regressions.mjs`), and nothing touches `larp-shader` or `shader_cache.rs` without an explicit cache-impact note.
- **Upstream:** changes that help everyone go back to `skuza-oss/vodka` through its PR template, with evidence and AI disclosure, when the user agrees.

### B.5 Safety boundaries

These hold for both repositories:
- RAGEFLOW never writes inside the game folder, the user's existing VODKA install (including America's Launcher's folders), saves or settings.
  - Benchmark runs use copied `settings.ini`, `bindings.ini` and saves through `LARP_DATA_DIR` and `LARP_MNK_BINDINGS`.
  - Each runtime gets RAGEFLOW's own shader cache (`<home>\cache\<runtime>`), so the player's cache is never written. The cost: the first runs of a new runtime are cold, which the cold-cache gate catches; `rageflow` can warm it with `prepare-shaders` later (B.7).
- VODKA-RAGEFLOW is installed side by side, in RAGEFLOW's own folder, never over the user's VODKA.
- RAGEFLOW deletes only what it created: managed runtimes inside `<home>\runtimes\`, checked by canonical path. A registered folder is never deleted, whatever the registry says.
- No process injection, no reading another process's memory, no game keys, decryption or DRM work.
- No network calls, except an optional, user-started update check.
- **Legal context:** Take-Two has filed DMCA notices against many projects in this space (see RESEARCH.md §6). Both repositories stay private, ship no game code or assets, and the fork keeps VODKA's GPL-3.0-or-later terms with source available to anyone who receives a binary.

### B.6 Implementation status (R1 and runtime manager, 2026-12-20)

RAGEFLOW Core works against **upstream VODKA** builds, and since F1 also reads VODKA-RAGEFLOW's telemetry channel (B.6.2).

| Module (`crates/rageflow-core/src`) | What it does | Data source |
| --- | --- | --- |
| `hwinfo` | CPU model, cores, L3; GPUs folded to one entry per physical card (same LUID, or same PCI IDs, subsystem, revision and VRAM), software, remote and Microsoft Basic adapters kept apart, DXGI's high-performance choice as the primary GPU; dedicated VRAM, DXGI budget and use, driver; RAM; Windows version and build; HAGS; check against the target PC | CPUID, DXGI (`EnumAdapters1`, `EnumAdapterByGpuPreference`), `GetLogicalProcessorInformationEx`, `GlobalMemoryStatusEx`, registry |
| `runtime` | Runtime manager (B.7): registry, inspection, manifests, add, install, update, rollback, verify, remove; checks before a run; VODKA's install lock | runtime folders (read), `<home>` (write) |
| `install` | Optional, read-only discovery of an existing `vodka.exe` and of VODKA data folders (also those other launchers made), to register or import from | `RAGEFLOW_VODKA`, `HKCU\Software\VODKA`, `%LOCALAPPDATA%`, `launcher-config.json` (hint only) |
| `profile` | Named profiles in `<home>\profiles`; per-run copy of `settings.ini`, `bindings.ini` and `saves`; overrides applied to the copy only | a VODKA data folder or a profile (read) |
| `runner` | Checks, then spawns `vodka.exe run <title> --execute --console <c> [--stream-budget] [--card-budget] -- [-skipToIIS]` from the runtime folder with A.8's environment, the isolated `LARP_DATA_DIR` and `LARP_MNK_BINDINGS`, and RAGEFLOW's cache. Clears inherited `LARP_*`, forces frame generation off, reads output live, warms up, measures, closes VODKA | child process |
| `ingest::vodka_log` | Frame, interval, hitch and memory lines; build version, frame-generation, `pipelines:`, memory-pressure and warning markers | VODKA log (stdout, stderr, `LARP_LOG_FILE`) |
| `ingest::presentmon` | PresentMon 1.x and 2.x CSV: per-present times, generated-frame and dropped flags, dominant swap chain | PresentMon (user-installed) |
| `sysmon` | CPU (total and process), RAM, process memory, GPU 3D % (process and total), VRAM (process and adapter), disk read rate and latency, process reads | PDH counters, process APIs |
| `stats`, `report`, `compare` | Avg fps, p50/p95/p99/p99.9, 1% and 0.1% lows, hitches per minute at 50 and 100 ms; CPU-prep vs GPU-wait call; scoring gates; A/B comparison with spread and separation; the runtime each group used, and a note when a group mixes builds | the above |
| `export` | `run.json` (with the runtime), `frames.csv`, `timeline.csv`, `intervals.csv`, `hitches.csv`, `system.csv`, `compare.json`, `compare.csv` | — |

**Not done yet:**
- downloading runtimes or optional libraries (B.7, step 2);
- `rageflow prepare-shaders` (B.7);
- the fork itself and its telemetry ring (F0, F1).

### B.6.2 Fork telemetry (F1, 2026-12-21)

Format and fields: VODKA-RAGEFLOW `rageflow/TELEMETRY.md` (format v1). RAGEFLOW's reader is `crates/rageflow-core/src/telemetry.rs`, written against that document and a shared byte fixture (`tests/fixtures/telemetry-v1.txt`), not against the fork's code.

- **Shared memory, not a named pipe.** The fork writes a named section `Local\VODKA-RAGEFLOW-<pid>` (2,097,664 bytes): a 512-byte header, a ring of 16,384 frame records (64 B) and a ring of 1,024 status records (1 KiB, one per sampling period, default 1 s). A pipe would need a reader to be attached and would block or drop on the frame path; a section costs the writer a few stores and no system call, and works with no reader at all.
- **Torn reads** are handled with a sequence word per record (odd while written). Lost records are counted from the header's write counters when the reader falls behind a ring.
- **Health:** the reader checks magic, version, sizes and offsets before trusting a section; a stale heartbeat (over three periods, at least 3 s) marks the channel stale; state 2 means the runtime closed it; a new pid is a new section, so a restart is a new channel.
- **Unavailable** values are stored as `u64::MAX` and stay unavailable all the way to the UI.
- **Switches** (set on the child only): `LARP_RF_TELEMETRY` (RAGEFLOW sets 1 for VODKA-RAGEFLOW runtimes, 0 otherwise; a scenario's `telemetry` overrides it), `LARP_RF_TELEMETRY_FRAME_EVERY` (1 to 1000), `LARP_RF_TELEMETRY_PERIOD_MS` (100 to 10,000). They are runtime-only, so they do not re-key the warm pipeline manifest.
- **Collector:** `telemetry::Collector` opens the section after `vodka.exe` starts, polls every 250 ms, writes the run's telemetry CSVs and `telemetry.json`, and sends updates to the app's Memory and Streaming pages. Outside benchmarks the app follows the first `vodka.exe` that has a section.
- **Capability check:** `vodka.exe rageflow-info` (JSON) tells RAGEFLOW the fork version, the telemetry format version and the switches; The app shows it per runtime. Runs turn telemetry on from the runtime's VODKA-RAGEFLOW marker, and the reader refuses any section whose header is not format 1, so a mismatched build gives a warning, not wrong numbers.

### B.6.1 RAGEFLOW GUI (R3, 2026-12-20)

The desktop app is `crates/rageflow-gui` (Tauri 2.13, binary `rageflow-app.exe`, shipped as `RAGEFLOW-App.exe` and an NSIS installer). How it sits over the Core:

- **No IPC process boundary.** B.2 sketched JSON over a named pipe. The app links RAGEFLOW Core directly and exposes it through Tauri commands (`src/commands.rs`), because the Core is a library and there is no separate RAGEFLOW service to talk to. The fork's telemetry channel (B.6.2) is a different thing: shared memory, read-only.
- **The Core stays the source of truth.** Commands return the Core's own types. The web UI (`ui/`, plain ES modules with no npm packages) computes no statistics: run figures come from `run.json`, comparisons from `compare::compare` / `compare_by_runtime`, graph points from the run's CSVs through `store::read_series`.
- **Benchmarks** run on a background thread through `session::prepare` (the same resolution the CLI uses) and `runner::run_once_observed`. Its `Observer` forwards the phase, VODKA's frame lines and system samples as they arrive, as `bench` events; a stop request closes `vodka.exe` and the run is saved but never scored.
- **Dashboard counters** come from `sysmon::monitor`, the same Windows counters runs use. It pauses while a benchmark runs, so the app adds no sampling of its own to a measured run.
- **Optimization** uses `optimize.rs`: a catalog of the settings and `LARP_*` switches found in Phase 1 (RESEARCH.md §5, RUNTIME_OPPORTUNITIES.md §3), each with what it does, its status (supported, experimental, reported problem, blocked) and its shader-cache impact. Changes are applied to RAGEFLOW's profile copy only, after a backup, and only when the window sends them; experimental options need an explicit confirmation flag that the Core checks. `settings.ini` keys go to the profile's `settings.ini`; variables go to `<home>\profiles\<name>\rageflow.json` and are given to runs that use the profile, under the scenario's own `[env]`.
- **Where things live:** scenarios in `<home>\scenarios\*.toml` (the same files `rageflow run` takes), runs in `<home>\runs\<scenario>\<run>\`.
- **Security:** a strict content security policy, no shell or HTTP plugin, only the dialog plugin for folder and file pickers, and no network use. `vodka.exe` and PresentMon are started without a console window from the app (`Plan::hide_console`).

### B.7 Runtime manager

RAGEFLOW keeps its own folder, `<home>` = `RAGEFLOW_HOME` or `%LOCALAPPDATA%\RAGEFLOW`:

```
<home>\runtimes.json            registry: one entry per runtime
<home>\runtimes\<name>\          managed runtimes (copies RAGEFLOW made)
<home>\runtimes\<name>.previous\ the build an update replaced, for rollback
<home>\profiles\<name>\data\     named profiles: 7952987A\settings.ini, saves\, bindings.ini
<home>\cache\<runtime>\          the shader cache RAGEFLOW gives each runtime
<home>\profiles\<name>\rageflow.json  variables saved on a profile (optimize.rs)
<home>\profiles\<name>\backups\  the profile's settings before each change
<home>\scenarios\<name>.toml      scenarios saved by the app
<home>\runs\<scenario>\<run>\     runs started from the app
```

| Requirement | How it works | Status |
| --- | --- | --- |
| Select a VODKA executable | `rageflow runtime add <name> <folder or vodka.exe>` registers a folder RAGEFLOW only reads. Launchers and the game exe are refused by name. A scenario names it with `runtime = "<name>"`, or `--runtime` | done |
| Active runtime | `rageflow runtime use <name>` (or *Set active* in the app) stores the default in `runtimes.json`; the app's scenarios with no `runtime` use it. Removing that runtime clears it | done |
| Detect its version | `vodka.exe --version` (run once, with no `LARP_*` variables and no window), plus the `VODKA-BUILD-ID` and `VODKA-CPU` markers read from the file's bytes without running it. VODKA-RAGEFLOW builds will add `VODKA-RAGEFLOW:<version>;`, which sets the flavor | done; the fork marker is planned |
| Verify runtime files | SHA-256 manifest of `vodka.exe`, `D3D12\`, `shader-replace\`, the optional runtime folders and licences, recorded at add time. `rageflow runtime verify` lists missing, changed and added files. `run` refuses a runtime that changed | done |
| Select a runtime profile | `rageflow profile import <name> --from <data folder>` copies settings, bindings and saves once; `profile = "<name>"` in a scenario. `rageflow profile candidates` lists data folders on the PC, including America's Launcher's, read-only | done |
| Isolated configuration | every run copies the profile into its own folder; `LARP_DATA_DIR`, `LARP_MNK_BINDINGS` and `LARP_CACHE_DIR` point at RAGEFLOW's folders | done |
| Runtime updates | `rageflow runtime update <name> <new build>` stages a copy, checks every hash, swaps it in and keeps the old one; `rollback` puts it back | done for local builds. Step 2: download a VODKA-RAGEFLOW release from its repo, check its published SHA-256 sums, then the same staged update |
| Safe installation and removal | `install` copies only runtime files (never `data\`, `cache\`, logs or launchers) into a staging folder and renames it into place; a failed copy leaves nothing. `remove` forgets a registered runtime without touching it; it deletes a managed one only with `--delete-files` and only after checking the path is `<home>\runtimes\<name>` | done |
| Original vs VODKA-RAGEFLOW comparisons | register both, run the same scenario with `label = "A"` / `runtime = "upstream"` and `label = "B"` / `runtime = "rageflow"`. `run.json` records the runtime; `compare` names the runtime of each group and notes a group that mixes builds | done |
| Optional libraries (DLSS, FSR, XeSS, Streamline, SDL3, MFG) | step 2: fetch them with VODKA's own pinned list (`scripts/get-runtimes.ps1`) into a managed runtime, after the user's yes, since it downloads to their PC | not started |
| Warm the cache | step 2: `rageflow prepare-shaders <scenario>` runs `vodka.exe prepare-shaders <game> --console <c> --pipelines` into the runtime's RAGEFLOW cache | not started |

### B.8 Producing our own runtime (VODKA-RAGEFLOW)

The user's own VODKA comes from America's Launcher, and RAGEFLOW will not depend on it. VODKA-RAGEFLOW is built from source by us:

1. **Repository.** A private copy of `skuza-oss/vodka` at release `v0.8.1` (`da4549a`), not a GitHub fork (B.4). This needs the user's approval (F0).
2. **First build changes nothing in the runtime.** Only the build: a `VODKA-RAGEFLOW:<version>;` marker next to the existing build-ID marker, and the `--version` text, so RAGEFLOW can tell the builds apart.
3. **CI build on `windows-2025`.** Rust 1.98.1 from `rust-toolchain.toml`, MSVC and the Windows SDK's DXC from the runner, then `cargo build --release --locked -p larp --target x86_64-pc-windows-msvc` with VODKA's release flags and a `VODKA_BUILD_ID`. VODKA's own `scripts/check.ps1 -Scope Runtime` runs first.
4. **Package.** `vodka.exe`, `shader-replace\`, `LICENSE`, `README.md`, `CHANGELOG.md`, `licenses\`, and `SHA256SUMS`. No `vodka-launcher.exe`. Upstream's `build-release.ps1` also builds the launcher, so either it gets a runtime-only switch in the fork, or the workflow stages these files itself after the same `shader-key` check.
5. **`D3D12\D3D12Core.dll`.** Required. It is Microsoft's redistributable Agility SDK; the package either includes it with its licence, as fetched by `get-runtimes.ps1` with its pinned hash, or RAGEFLOW fetches it at install time. The other runtimes stay downloads from their publishers (B.7).
6. **Release.** Uploaded as an artifact or a release of the private repo, with the exact source commit, as GPL-3.0-or-later requires.
7. **Install on the PC.** `rageflow runtime install vodka-rageflow <extracted folder>` today; a download step later. Upstream VODKA stays registered beside it for A/B runs.

No placeholder executable is made at any step: RAGEFLOW's tests use folders of plain bytes that are never started, and refuse folders without the required files.
