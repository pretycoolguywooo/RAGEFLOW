# Using RAGEFLOW Core (R1)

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

## 3. Find VODKA

```powershell
.\rageflow.exe detect
```

RAGEFLOW looks in these places, in order:
1. `RAGEFLOW_VODKA`;
2. the installer's registry entry;
3. `%LOCALAPPDATA%\VODKA`.

If it can't find VODKA, pass the path: `.\rageflow.exe detect --vodka "D:\VODKA\vodka.exe"`.

The output shows the game folder, the title executable, your data folder and your shader cache, all read from VODKA's launcher settings.

## 4. Before the first benchmark

- **Warm the shader cache.** Play once normally, or run VODKA's own shader preparation. RAGEFLOW refuses to score a run while VODKA is still compiling pipelines.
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
1. Makes a new folder under `runs\<scenario>\`.
2. Copies your `settings.ini`, `bindings.ini` and `saves` into it.
3. Starts VODKA against that copy.
4. Waits for the warm-up, then measures.
5. Asks VODKA to close, and ends it if it doesn't close by itself.

VODKA uses your normal shader cache, as when you play.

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
