# Using RAGEFLOW Core from the command line (R1)

The desktop app does the same in a window: see [APP.md](APP.md).

RAGEFLOW Core is one program, `rageflow.exe`, run from a terminal (PowerShell or Command Prompt). It does four things:
- checks your hardware;
- finds your VODKA installation;
- runs VODKA benchmarks with a separate copy of your settings;
- compares the runs.

RAGEFLOW never changes your VODKA installation, game files, saves or settings.

## 1. Get rageflow.exe

1. On GitHub, open the RAGEFLOW repository, then **Actions → CI**.
2. Open the newest successful run on `development`, and download **rageflow-windows-x64** under *Artifacts*.
3. Unzip it to a folder of your own, for example `C:\RAGEFLOW`. Check the file against `SHA256SUMS.txt`:

```powershell
Get-FileHash -Algorithm SHA256 .\rageflow.exe
```

You can also build it yourself with Rust installed: `cargo build --release -p rageflow-cli`.

## 2. Check the hardware

```powershell
.\rageflow.exe hwinfo
```

This shows the CPU, GPU, dedicated VRAM, the GPU memory budget Windows gives a program right now, the driver, RAM and the Windows version. It also lists anything that differs from the RAGEFLOW target (RTX 3060 12 GB, Ryzen 7 7800X3D, 32 GB). Anything it could not read is shown as *unavailable*, with the reason.

If the budget line says it is under 10 GiB, close programs that use the GPU (browsers, overlays) before benchmarking. VODKA switches to its small-card rules below 10 GiB.

## 3. Choose a runtime

RAGEFLOW starts `vodka.exe` itself. It does not use or read America's Launcher or VODKA's own launcher, and it never changes their folders.

Register a VODKA folder you extracted yourself (it must hold `vodka.exe`, `D3D12\D3D12Core.dll` and `shader-replace\`). RAGEFLOW only reads it:

```powershell
.\rageflow.exe runtime inspect "D:\VODKA-0.8.1"     # what is there, changes nothing
.\rageflow.exe runtime add upstream "D:\VODKA-0.8.1"
.\rageflow.exe runtime list
.\rageflow.exe runtime verify upstream             # files still the same as when added?
.\rageflow.exe runtime use upstream                # the default for the RAGEFLOW app
```

To keep a copy in RAGEFLOW's own folder instead, use `runtime install <name> <folder>`. Only such copies can be updated (`runtime update`, `runtime rollback`) or deleted (`runtime remove <name> --delete-files`). Removing a registered runtime only forgets it.

RAGEFLOW's own folder is `%LOCALAPPDATA%\RAGEFLOW` (or `RAGEFLOW_HOME`).

## 3b. Import your settings and saves

```powershell
.\rageflow.exe profile candidates                  # VODKA data folders on this PC, read-only
.\rageflow.exe profile import main --from "<one of those folders>" --bindings "<game folder>\bindings.ini"
```

The profile is a copy. Runs copy it again into their own folder, so neither your data nor the profile changes during a run.

## 4. Before the first benchmark

- **Warm the shader cache.** Each runtime gets RAGEFLOW's own shader cache, so the first runs of a new runtime compile shaders. RAGEFLOW refuses to score a run while VODKA is still compiling pipelines, so do one or two unscored runs first.
- **Frame generation is turned off for benchmark runs.** Only native frames are measured. A run with frame generation on is never scored.
- **PresentMon (recommended).** Exact per-frame times, and the 1% and 0.1% lows, need Intel's free PresentMon 2.x. Download it from Intel's GitHub releases and set `presentmon` in the scenario.
  - PresentMon needs either an administrator terminal, or your account in the *Performance Log Users* group.
  - Without PresentMon, RAGEFLOW still reports average FPS and VODKA's own 5-second frame-time summaries. The lows and exact percentiles then show as unavailable.

## 5. Write a scenario

```powershell
.\rageflow.exe init-scenario > city.toml
notepad city.toml
```

A scenario has:
- a name;
- a label: `A` for the baseline, `B` for one change;
- `runtime = "upstream"` (a name from `runtime list`) and `game_exe` (the path to `game_scarlett_master.exe`);
- `profile = "main"`;
- the warm-up and measurement times;
- the number of repeats;
- optional `[env]` and `[settings]` changes.

`docs/examples/city-idle.toml` is a starting point.

The clock starts at VODKA's first frame line, which is printed in the menus too. To measure in the world:
- **By hand:** set `warmup_s` long enough to load your save by hand during the warm-up, then don't touch the controls.
- **With a script:** use an input script (`input_script`, VODKA's `LARP_INPUT_SCRIPT` format; see `docs/examples/walk-forward.input.txt`).

## 6. Run it

```powershell
.\rageflow.exe run city.toml
```

Each repeat does this:
1. Checks the runtime: its files unchanged since you added it, `D3D12\D3D12Core.dll` and `shader-replace\` present, your CPU supported, the game present, space for the shader cache.
2. Makes a new folder under `runs\<scenario>\`.
3. Copies the profile's `settings.ini`, `bindings.ini` and `saves` into it.
4. Starts `vodka.exe` from the runtime's folder against that copy, the way VODKA's launcher does for Play, with the intro skipped.
5. Waits for the warm-up, then measures.
6. Asks VODKA to close, and ends it if it doesn't close by itself.

VODKA uses RAGEFLOW's shader cache for that runtime, `%LOCALAPPDATA%\RAGEFLOW\cache\<runtime>`, never your own.

To compare two runtimes, run the same scenario twice with `--runtime upstream --label A` and `--runtime vodka-rageflow --label B`, then `compare`. The comparison names the runtime of each group.

**Testing one change:** run the baseline, then the change with another label:

```powershell
.\rageflow.exe run city.toml --label A
.\rageflow.exe run city-taa-off.toml --label B   # same scenario, [settings] taa = "0"
.\rageflow.exe compare runs\city-idle --baseline A --out runs\city-idle\compare
```

## 7. Reading the results

Each run folder holds these files:

| File | What it holds |
| --- | --- |
| `run.json` | The full report: FPS, percentiles, lows, hitches, CPU/GPU split, system counters, and whether the run was scored and why |
| `frames.csv` | Every present in the window (with PresentMon) |
| `timeline.csv` | VODKA's per-second lines: FPS, CPU preparation ms, GPU wait ms, draws, pipelines being made |
| `intervals.csv`, `hitches.csv` | VODKA's 5-second summaries and hitch reports |
| `system.csv` | CPU, RAM, GPU 3D use, VRAM and disk reads, once a second |
| `vodka.log`, `stdout.log`, `stderr.log`, `presentmon.csv`, `launch.json` | Raw inputs, and exactly how VODKA was started |

A run is **not scored**, and stays out of comparisons, when any of these is true:
- frame generation was on;
- pipelines were still being compiled;
- VODKA ended early;
- the window was not fully covered;
- there was no frame data.

`compare` calls a change only when each side has at least 3 scored runs. It says whether the ranges separate or overlap.

## 8. What each number comes from

| Metric | Source | When it is unavailable |
| --- | --- | --- |
| Average FPS | PresentMon, or VODKA's interval totals | No frame data |
| p50/p95/p99/p99.9, 1% and 0.1% lows, hitches/min | PresentMon | Without PresentMon. A 0.1% low also needs 2,000+ frames |
| CPU preparation vs GPU wait | VODKA's per-second frame line | Old or unrecognised VODKA log |
| CPU %, RAM, process memory | Windows (PDH, process APIs) | Not on Windows |
| GPU 3D %, VRAM per process | Windows GPU counters (as Task Manager) | Counters missing or blocked |
| Disk reads | Windows physical-disk counters, and the process's own reads | Counters missing |
| Shader compilation, memory pressure | VODKA log lines | Not printed by that VODKA version |
