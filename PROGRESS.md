# RAGEFLOW Progress

**Last updated:** 2026-12-20 19:05 UTC

## Current phase

R1: Measurement Foundation. Implemented, waiting for the first run on the RTX 3060 PC.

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
  - finds the install through the environment, registry and default folder, or takes a chosen `vodka.exe`;
  - reads the launcher's game, data and cache folders;
  - launches `vodka.exe` as a separate process with an isolated data folder;
  - clears inherited `LARP_*` variables;
  - sets the launcher's runtime paths;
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

## Current task

Waiting for the first real run on the RTX 3060 PC.

## Files changed in R1

- `Cargo.toml`, `Cargo.lock`, `rustfmt.toml`, `.gitattributes`
- `crates/rageflow-core/**`, `crates/rageflow-cli/**`
- `scripts/make_fixtures.py`, `.github/workflows/ci.yml`
- `docs/USAGE.md`, `docs/examples/*`
- README.md, ARCHITECTURE.md (B.6), OPTIMIZATION_ROADMAP.md, PROGRESS.md

## Tests executed

- **Linux** (cloud container and GitHub Actions): `cargo test` (66 passed), `cargo clippy --all-targets -D warnings` (clean), `cargo fmt --check`, fixtures regenerate byte for byte.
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
- **Launcher settings:** settings the launcher passes only as environment variables (not in `settings.ini`) are not reproduced, except the runtime paths, game, data and cache folders. Add them under `[env]` if needed.

## Next planned task

Collect real RTX 3060 baselines: `rageflow hwinfo`, `detect`, then three-repeat runs on two routes (docs/USAGE.md). Then R2's `taa = 0` experiment.
