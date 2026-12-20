# RAGEFLOW Progress

**Last updated:** 2026-12-20 16:20 UTC

## Current phase

Phase 1: research and audit. Complete, waiting for approval of Milestone 1.

## Completed

- Cloned and read VODKA v0.8.1 (`skuza-oss/vodka` at `da4549a`): AGENTS.md, CLAUDE.md, the Cargo workspace, launcher, caches, DirectStorage HLE, texture streaming, VRAM budget, descriptors, submission, pipeline compilation, CPU placement, telemetry, network behaviour and build/test setup.
- Read the `awesome-gta6-reverse-engineering` index for performance-relevant projects.
- Read public VODKA issues from RTX 3060 12 GB users (#378, #860) and the CPU optimization RFC (#4692).
- Wrote ARCHITECTURE.md, RESEARCH.md, BOTTLENECKS.md and OPTIMIZATION_ROADMAP.md.
- Created the private repository `pretycoolguywooo/RAGEFLOW` with `main` and `development` branches, and pushed both.

## Current task

None. Waiting for the user's decision on Milestone 1 (the non-invasive measurement foundation).

## Files changed

README.md, .gitignore, CONTRIBUTING.md, ARCHITECTURE.md, RESEARCH.md, BOTTLENECKS.md, OPTIMIZATION_ROADMAP.md, PROGRESS.md.

## Tests executed

None. This phase is documents only. No VODKA code was built or run, and no benchmark was run: the work environment has no Windows PC, GPU or game copy.

## Build status

No code to build yet.

## Latest commit

`4627ddd` on `development` (Phase 1 documents), pushed to `pretycoolguywooo/RAGEFLOW` (private). `main` is at `3b54f6e`.

## Remaining problems

- Target hardware is unverified. Milestone 1's `hwinfo` reads it on the PC.
- VODKA's own logs give 5-second frame-time summaries, not per-frame samples. Exact 0.1% lows need PresentMon or a small VODKA change.
- The 35 native fps target in the dense city looks unlikely from layer changes alone at the README's settings (RESEARCH.md §2). Prologue and interiors look more reachable.

## Next planned task

Milestone 1, on approval: `rageflow hwinfo`, `rageflow run` with an isolated profile, telemetry ingest, statistics and CSV/JSON export, tested against synthetic log fixtures.
