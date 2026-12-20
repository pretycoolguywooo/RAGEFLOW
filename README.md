# RAGEFLOW

RAGEFLOW is a Windows performance diagnostics, benchmarking and tuning tool for the VODKA Xbox Series compatibility layer, aimed first at an RTX 3060 12 GB + Ryzen 7 7800X3D + 32 GB PC.

**Status:** Phase 1 (research and audit). No runtime code yet.

## Planned components

- **RAGEFLOW Core** (Rust): hardware verification, launching VODKA with an isolated profile, telemetry ingest and benchmark statistics.
- **RAGEFLOW GUI** (Tauri 2): dashboard, memory, streaming, optimization profiles and benchmark comparison.

## Documents

- [ARCHITECTURE.md](ARCHITECTURE.md): VODKA as audited, and how RAGEFLOW sits beside it
- [RESEARCH.md](RESEARCH.md): findings, with confirmed facts separated from hypotheses
- [BOTTLENECKS.md](BOTTLENECKS.md): ranked suspected limits on the target hardware
- [OPTIMIZATION_ROADMAP.md](OPTIMIZATION_ROADMAP.md): milestones
- [PROGRESS.md](PROGRESS.md): current state
- [CONTRIBUTING.md](CONTRIBUTING.md): Git workflow and rules

## Ground rules

- No FPS claim without benchmark evidence.
- Native frames are never mixed with generated frames.
- RAGEFLOW never modifies the user's VODKA install, game files, saves or caches.
- The repository holds no game files, game code, keys, VODKA binaries or vendor runtimes.
