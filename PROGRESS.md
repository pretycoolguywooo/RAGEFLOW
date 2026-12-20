# RAGEFLOW Progress

**Last updated:** 2026-12-20 19:45 UTC

## Current phase

R1: Measurement Foundation, plus R1.1: runtime manager and direct launch. Both implemented. Hardware detection has run on the user's RTX 3060 PC; a game run has not.

**Direction change (2026-12-20):** RAGEFLOW starts the runtime itself: RAGEFLOW GUI → RAGEFLOW Core → VODKA-RAGEFLOW → the game. America's Launcher, which manages the user's current VODKA, is not used, read or changed, and neither is VODKA's own launcher. VODKA-RAGEFLOW will be compiled and distributed by us (ARCHITECTURE.md B.8).

## Completed

**Phase 1 (research):**
- ARCHITECTURE.md, RESEARCH.md, BOTTLENECKS.md, RUNTIME_OPPORTUNITIES.md and OPTIMIZATION_ROADMAP.md.
- Two-repository design.

**R1 (RAGEFLOW Core and the `rageflow` command):**
- **Hardware detection:**
  - CPU model, cores, threads and L3;
  - GPU name, IDs, dedicated VRAM, DXGI budget and current use;
  - driver version, in Windows and NVIDIA numbering;
  - RAM total and available;
  - Windows name, version and build;
  - hardware GPU scheduling;
  - check against the RTX 3060 / 7800X3D / 32 GB target.
- **VODKA integration:**
  - runs a registered runtime, or a chosen `vodka.exe`;
  - launches `vodka.exe` directly as a separate process, from its own folder, with the environment VODKA's launcher gives Play (ARCHITECTURE.md A.8);
  - isolated data folder and bindings file, and RAGEFLOW's own shader cache per runtime;
  - clears inherited `LARP_*` variables;
  - forces frame generation off;
  - closes VODKA after measuring.
  - The player's installation, settings and saves are never written.
- **Monitoring:**
  - native frame times from PresentMon;
  - VODKA's FPS, CPU preparation and GPU wait lines;
  - CPU (total and process), RAM, process memory, GPU 3D (process and total), VRAM (process and adapter), disk read rate and latency, process reads.
  - Anything unreadable is "unavailable", with the reason.
- **Benchmarking:**
  - run folders with JSON and CSV;
  - avg FPS, p50/p95/p99/p99.9, 1% and 0.1% lows (formula in `stats.rs`), hitches per minute at 50 and 100 ms;
  - repeat runs;
  - comparison of labelled groups, with spread and separation;
  - scoring gates for frame generation, cold cache, early exit, short coverage and missing data.
- **VODKA log parser:**
  - frame, interval, hitch and memory lines;
  - build version, frame generation, pipeline (shader compilation) and memory-pressure markers;
  - CPU preparation vs GPU wait, with a GPU/CPU/mixed call.
- **Tests (66):**
  - unit tests per module;
  - synthetic VODKA logs and PresentMon captures (`scripts/make_fixtures.py`);
  - malformed, empty and non-UTF-8 logs, and wrong CSVs;
  - missing VODKA installation and missing PresentMon;
  - a fake `vodka.exe` that runs, crashes or is missing;
  - statistics against hand-computed values;
  - the CLI end to end.
- **CI:** GitHub Actions on Windows (fmt, clippy, tests, release build, artifact) and Linux (fixtures, fmt, clippy, tests).

**First run on the user's PC (2026-12-20, reported by the user):** `rageflow hwinfo` read Windows 11 Home 26H2, Ryzen 7 7800X3D (8 cores, 16 threads), 32 GB RAM, RTX 3060 12 GB with 12,110 MiB dedicated VRAM and an 11,342 MiB budget, and HAGS on. It listed the RTX 3060 three times and the Microsoft Basic Render Driver as well.

**GPU list fix (`e0e977f`):**
- DXGI entries with the same LUID are one adapter; hardware entries with the same PCI vendor, device, subsystem, revision and VRAM are folded into one device, and the extra LUIDs are kept and printed.
- Software, remote and Microsoft Basic adapters get their own kind, are printed on a separate "Not GPUs" line and are never used for checks.
- The primary GPU is DXGI's own high-performance choice, else the hardware adapter with the most VRAM.
- Why Windows listed the card three times is not known yet. The new output prints each entry's LUID, so the next `hwinfo` on the PC will show whether they were the same adapter repeated or several LUIDs for one card.

**R1.1 (runtime manager and direct launch, `7c668cf`):**
- Investigated what `vodka.exe` needs to start with no launcher, and how VODKA is built (ARCHITECTURE.md A.8, A.9).
- `rageflow runtime list | inspect | add | install | update | rollback | verify | remove` (ARCHITECTURE.md B.7).
- `rageflow profile import | list | candidates`.
- Checks before each run, and VODKA's own install lock held when present.
- Bindings now come from the game folder or the data folder, as VODKA's launcher keeps them, and are passed as `LARP_MNK_BINDINGS`. R1 copied them from the wrong place and did not set the variable, so the runtime could have written a default `bindings.ini` beside `vodka.exe`.
- Runs record their runtime; comparisons name runtime A vs B and flag groups that mix builds.

## Current task

Waiting on the user for two things:
- a new `rageflow hwinfo` from the next CI build, to confirm one RTX 3060 entry;
- approval of F0 (creating VODKA-RAGEFLOW), which no direct launch of our own runtime can happen without.

## Files changed in R1 and R1.1

- `Cargo.toml`, `Cargo.lock`, `rustfmt.toml`, `.gitattributes`
- `crates/rageflow-core/**`, `crates/rageflow-cli/**`
- `scripts/make_fixtures.py`, `.github/workflows/ci.yml`
- `docs/USAGE.md`, `docs/examples/*`
- R1.1: `crates/rageflow-core/src/runtime.rs` (new), `hwinfo.rs`, `runner.rs`, `profile.rs`, `scenario.rs`, `install.rs`, `compare.rs`, `report.rs`, `crates/rageflow-cli/src/main.rs`, `crates/rageflow-cli/tests/cli.rs`
- README.md, ARCHITECTURE.md (B.6), OPTIMIZATION_ROADMAP.md, PROGRESS.md

## Tests executed

- **R1.1, Linux** (cloud container): `cargo test` (81 passed: 69 core, 6 CLI, 6 fixtures), clippy `-D warnings` clean for Linux and for `x86_64-pc-windows-gnu`, `cargo fmt --check` clean. New tests cover GPU folding (the user's three-entries case), runtime markers, layout checks, manifests that leave out personal data and launchers, registered runtimes never deleted, managed install/update/rollback/remove, a tampered registry that cannot point a delete elsewhere, checks before a run, named profiles, bindings from the game folder, data-folder discovery including other launchers' folders, and runtime A/B notes. Windows CI results for R1.1 are in the task thread.
- **Linux** (R1, cloud container and GitHub Actions): `cargo test` (66 passed), `cargo clippy --all-targets -D warnings` (clean), `cargo fmt --check`, fixtures regenerate byte for byte.
- **Windows** (GitHub Actions, `windows-latest`, MSVC): fmt, clippy `-D warnings`, `cargo test` (66 passed), release build, packaged artifact `rageflow-windows-x64`.
  - On that runner, `rageflow hwinfo` read the real OS, CPU, cores, L3, RAM, the DXGI adapters with their budget and driver, and reported HAGS as unavailable (not set).
  - The fake-VODKA run test sampled real PDH counters (CPU, RAM, GPU engines, disk) and process counters.
  - The first two CI runs failed on Windows-only issues, both now fixed: a path-prefix check in the profile copier, and float round-trip and negative zero in the report.
- **Not tested:**
  - a real VODKA run;
  - real PresentMon output;
  - DXGI and PDH values on the RTX 3060 itself.

  The build environment has no GPU or game, and the runner's GPU is Microsoft's software adapter.

## Build status

Linux and Windows builds pass on GitHub Actions for `development`.

## Latest commit

See `git log origin/development`. Hashes are reported in the task thread after each push.

## Remaining problems

- **PresentMon alignment:** the window is anchored at the first present, and VODKA's log at the first frame line. The two anchors can differ by about a second, which is fine for A/B runs of the same scenario. Exact alignment needs the F1 telemetry ring.
- **PresentMon flags:** RAGEFLOW passes PresentMon 2.x command-line flags. Older versions need `presentmon_args`.
- **Closing VODKA:** RAGEFLOW asks VODKA's windows to close, and ends the process after `stop_grace_s` if they don't. A forced end during shader-cache writes could lose those writes.
- **Repeatability:** loading into the world is manual or needs an input script. Repeatability depends on the route.
- **Launcher-only settings:** RAGEFLOW gives the defaults of VODKA's launcher (A.8). A non-default launcher choice the user made in America's Launcher or VODKA's launcher (for example VSync, a DLSS preset or a resolution) is not carried over; put it under `[env]` or `[settings]`.
- **Cold first runs:** each runtime has its own RAGEFLOW cache, so the first runs of a new runtime compile shaders and are marked cold. Warm it with a few unscored runs until `rageflow prepare-shaders` exists.
- **Optional runtimes:** DLSS, FSR, XeSS, Streamline, SDL3 and MFG are not fetched yet. A runtime folder without them still runs, without those features.
- **GPU listed three times:** folded now, cause not confirmed (see above).

## Next planned task

1. On the PC: the new `rageflow hwinfo`, then register an upstream VODKA folder you extracted yourself (`rageflow runtime add upstream <folder>`), import a profile, and run three repeats of one route (docs/USAGE.md).
2. With approval: F0, the VODKA-RAGEFLOW repository and its first CI build, with no runtime change.
3. Then R2's `taa = 0` experiment, upstream vs VODKA-RAGEFLOW.
