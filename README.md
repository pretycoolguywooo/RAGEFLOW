# RAGEFLOW

RAGEFLOW is a Windows performance diagnostics, benchmarking and tuning tool for the VODKA Xbox Series compatibility layer, aimed first at an RTX 3060 12 GB + Ryzen 7 7800X3D + 32 GB PC.

**Status:** R1 (Measurement Foundation), R1.1 (runtime manager, direct launch of `vodka.exe` with no outside launcher) and R3 (the RAGEFLOW desktop app) implemented. Hardware detection has run on the RTX 3060 PC; no game benchmark and no run of the app on that PC yet. VODKA-RAGEFLOW is planned, not created (ARCHITECTURE.md B.8).

## The app

`RAGEFLOW-App.exe` (Tauri 2) shows hardware, the active runtime and live performance, manages runtimes, runs and compares benchmarks, and manages runtime options per profile. Download it, or its installer, from the latest successful CI run's **rageflow-windows-x64** artifact. See [docs/APP.md](docs/APP.md).

## Quick start (Windows, command line)

```powershell
.\rageflow.exe hwinfo                 # CPU, GPU, VRAM, budget, driver, RAM, Windows
.\rageflow.exe runtime add upstream "D:\VODKA-0.8.1"   # register a vodka.exe folder (read-only)
.\rageflow.exe runtime use upstream  # the runtime the app starts by default
.\rageflow.exe profile candidates     # VODKA data folders on this PC (read-only)
.\rageflow.exe profile import main --from <data folder>
.\rageflow.exe init-scenario > s.toml # a commented scenario to edit: runtime, game_exe, profile
.\rageflow.exe run s.toml             # isolated VODKA runs -> runs\<scenario>\<run>\run.json + CSVs
.\rageflow.exe compare runs\<scenario> --baseline A --out runs\<scenario>\compare
.\rageflow.exe analyze --log vodka.log [--presentmon pm.csv] --out dir   # offline, no game needed
```

See [docs/USAGE.md](docs/USAGE.md) for the full guide.

## Layout

- `crates/rageflow-core`: the library (hardware detection, VODKA install detection, isolated profiles, runner, log and PresentMon parsers, system counters, statistics, reports, comparison, export).
- `crates/rageflow-cli`: the `rageflow` command.
- `crates/rageflow-gui`: the desktop app (Tauri 2): Rust commands in `src/`, the window's HTML, CSS and JavaScript in `ui/`.
- `scripts/make_fixtures.py`: writes the synthetic test logs and captures in `crates/rageflow-core/tests/fixtures`.

## Two projects

- **RAGEFLOW** (this repository): the Rust Core and Tauri 2 GUI that launch, monitor, benchmark and configure VODKA, and manage optimization profiles.
- **VODKA-RAGEFLOW** (separate private repository, not created yet): a fork of the VODKA runtime where measured optimizations and the telemetry interface live.

RAGEFLOW talks to either stock VODKA or VODKA-RAGEFLOW through configuration, logs and a versioned telemetry channel. It contains no VODKA or vendor runtime code.

## Documents

- [ARCHITECTURE.md](ARCHITECTURE.md): VODKA as audited, and how RAGEFLOW sits beside it
- [RESEARCH.md](RESEARCH.md): findings, with confirmed facts separated from hypotheses
- [BOTTLENECKS.md](BOTTLENECKS.md): ranked suspected limits on the target hardware
- [RUNTIME_OPPORTUNITIES.md](RUNTIME_OPPORTUNITIES.md): which VODKA subsystems a fork can improve on an RTX 3060, what to reuse, and where the gains are
- [OPTIMIZATION_ROADMAP.md](OPTIMIZATION_ROADMAP.md): milestones for both projects
- [PROGRESS.md](PROGRESS.md): current state
- [docs/APP.md](docs/APP.md): the desktop app
- [docs/USAGE.md](docs/USAGE.md): how to run benchmarks on your PC from the command line
- [CONTRIBUTING.md](CONTRIBUTING.md): Git workflow and rules

## Ground rules

- No FPS claim without benchmark evidence.
- Native frames are never mixed with generated frames.
- RAGEFLOW never modifies the user's VODKA install, game files, saves or caches.
- The repository holds no game files, game code, keys, VODKA binaries or vendor runtimes.
