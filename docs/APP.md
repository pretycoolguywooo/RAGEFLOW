# The RAGEFLOW app (R3)

`RAGEFLOW-App.exe` is the desktop app over RAGEFLOW Core. It does what the `rageflow` command does, in a window: it shows your hardware, manages runtimes, runs benchmarks, compares them and manages runtime options per profile. The command line stays as it is; both use the same Core and the same folder, `%LOCALAPPDATA%\RAGEFLOW` (or `RAGEFLOW_HOME`).

RAGEFLOW never changes your VODKA installation, game files, saves or settings, and it does not use, read or change America's Launcher or VODKA's launcher.

## Get it

1. On GitHub, open the RAGEFLOW repository, then **Actions → CI**, and the newest successful run on `development`.
2. Download **rageflow-windows-x64** under *Artifacts* and unzip it.
3. Either run `RAGEFLOW-App.exe` from that folder (portable), or install with `RAGEFLOW_0.1.0_x64-setup.exe` (installs for your user only, no administrator rights).
4. Check the files against `SHA256SUMS.txt` with `Get-FileHash -Algorithm SHA256 <file>`.

The app needs Microsoft Edge WebView2, which Windows 11 already has. The builds are not code-signed, so Windows SmartScreen may warn the first time; choose *More info → Run anyway* if you trust the build you downloaded from your own repository.

## First steps

1. **Runtimes → Add runtime.** Pick the folder that holds `vodka.exe`, `D3D12\D3D12Core.dll` and `shader-replace\`. RAGEFLOW shows what it found before anything is added. Choose *Register* (RAGEFLOW only reads the folder) or *Copy into RAGEFLOW* (allows update and roll back). The first runtime you add becomes the active one.
2. **Optimization → Import a profile.** Pick one of the VODKA data folders RAGEFLOW found (or browse), and optionally your `bindings.ini` from the game folder. This makes RAGEFLOW's own copy of your settings, bindings and saves.
3. **Benchmark → Scenarios → New scenario.** Choose the profile and the title executable (`game_scarlett_master.exe`), and optionally an input script for a repeatable route and `PresentMon.exe` for exact per-frame times. Save.
4. **Benchmark → Session → Start.** RAGEFLOW starts `vodka.exe` with a copy of the profile, turns frame generation off, waits for the first frame, warms up, measures and closes it, once per repeat. Load into your route yourself unless the scenario has an input script.

## Pages

**Dashboard**
- Hardware: Windows, CPU, cores, L3, GPU, VRAM and budget, driver, RAM, GPU scheduling, and how the PC differs from the RTX 3060 / 7800X3D / 32 GB target.
- Selected runtime: name, VODKA or VODKA-RAGEFLOW, version, build ID, CPU target, and a file check against the hashes recorded when it was added.
- Runtime status: idle, or the running session's phase and progress.
- Live performance: FPS and frame time while a benchmark runs (VODKA's once-a-second frame line), and CPU, GPU 3D, RAM and VRAM all the time.
  - With no session running, FPS and frame time are *unavailable*: RAGEFLOW does not invent them.
  - During a benchmark, the dashboard's own sampling pauses and it shows the run's samples instead, so the app adds no load of its own to a measured run.

**Runtimes**
- Add (register or copy), set active, verify, update and roll back (copies only), remove.
- A registered folder is never written or deleted. Removing a copy deletes its files only if you tick the box.

**Benchmark**
- *Session*: start a saved scenario, watch the phases (starting, warm-up, measuring, finishing), live frame rate, frame time, CPU prep and GPU wait, the log, and each run's result as it finishes. *Stop* closes `vodka.exe`; that run is saved but never scored, and no further repeats start.
- *Scenarios*: create, edit and delete scenarios. They are the same TOML files `rageflow run` takes, saved in `%LOCALAPPDATA%\RAGEFLOW\scenarios`.
- *Runs*: every run, newest first, with scored or not (and why), average FPS, p99, 1% low and where frame times came from. Open one for its frame-time, FPS and system graphs.
- *Compare*: tick runs on the Runs tab, then compare them grouped by label (A vs B) or by runtime (upstream VODKA vs VODKA-RAGEFLOW). Only scored runs count. *Export report* writes `compare.json`, `compare.csv` and `report.md` to a folder you pick.

**Optimization**
- For a profile, every option RAGEFLOW knows: what it does, whether it is supported, experimental, has a reported problem or is not settable, what it does to the shader cache, and its current value and where that comes from.
- Changes are collected, then shown for review. Experimental options need a separate tick each time. Nothing is ever applied on its own.
- Every change backs up the profile first; *Backups → Restore* puts an earlier state back.
- Every option applies the next time `vodka.exe` starts.

**Memory** and **Streaming** (need a VODKA-RAGEFLOW runtime)
- Both read the runtime's telemetry channel (VODKA-RAGEFLOW `rageflow/TELEMETRY.md`), which RAGEFLOW turns on for VODKA-RAGEFLOW runtimes only. Upstream VODKA has no channel, so there both pages say so and show nothing.
- *Source*: **Live** follows the running `vodka.exe`, a benchmark's or one you started yourself; or pick a finished run to see the telemetry saved with it.
- *Memory*: system RAM and the runtime's own memory, VRAM use against the DXGI budget, memory pressure, allocations by pool, cache hit rates (resource store, inflate cache, mip cache, pipelines and shader blobs), and evictions and refusals.
- *Streaming*: requests by kind, disk throughput, read and queue latency, stalls (reads over 50 ms and frames waiting on mips), texture streaming, shaders and pipelines being made, and the latest one-second interval.
- A figure the runtime cannot measure is shown as *unavailable*, never as zero. If the channel stops updating, the page says it is stale.
- Each benchmark run saves `telemetry-frames.csv`, `telemetry-status.csv` and `telemetry.json` next to its other files.
- The channel's cost: measured on GitHub's Windows runner without a game (TELEMETRY.md). Its cost in a real game on your PC is not measured yet; `docs/examples/telemetry-overhead-a.toml` and `-b.toml` are the A/B pair for that.

## Where the numbers come from

All statistics are computed by RAGEFLOW Core (`stats.rs`, `report.rs`, `compare.rs`) and stored in each run's `run.json`. The app only draws them. Exact per-frame percentiles and 1%/0.1% lows need PresentMon; without it, runs use VODKA's 5-second summaries and those figures are shown as unavailable.

## Not checked yet

The app was built and tested on GitHub's Windows runners and in a Linux test window with a stand-in for `vodka.exe`. It has not yet run against a real VODKA runtime, a real game session or the RTX 3060 PC. See PROGRESS.md.
