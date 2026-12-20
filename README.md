# RAGEFLOW

RAGEFLOW is a Windows performance diagnostics, benchmarking and tuning tool for the VODKA Xbox Series compatibility layer, aimed first at an RTX 3060 12 GB + Ryzen 7 7800X3D + 32 GB PC.

**Status:** Phase 1 (research and audit). No runtime code yet.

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
- [CONTRIBUTING.md](CONTRIBUTING.md): Git workflow and rules

## Ground rules

- No FPS claim without benchmark evidence.
- Native frames are never mixed with generated frames.
- RAGEFLOW never modifies the user's VODKA install, game files, saves or caches.
- The repository holds no game files, game code, keys, VODKA binaries or vendor runtimes.
