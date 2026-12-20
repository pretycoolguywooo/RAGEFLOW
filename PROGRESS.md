# RAGEFLOW Progress

**Last updated:** 2026-12-20 18:45 UTC

## Current phase

Phase 1: research. This round adds the two-repository design, as the user asked on 2026-12-20.

## Completed

- **Audit:** cloned and read VODKA v0.8.1 (`skuza-oss/vodka` at `da4549a`) and the `awesome-gta6-reverse-engineering` index.
- **Documents:** wrote ARCHITECTURE.md, RESEARCH.md, BOTTLENECKS.md and OPTIMIZATION_ROADMAP.md.
- **Repository:** created the private `pretycoolguywooo/RAGEFLOW` with `main` and `development`.
- **New this round:**
  - Researched which VODKA subsystems a runtime fork can improve on an RTX 3060: GPU zones, layer overhead, shader translation, RT, queues, cache identity, replay tools, telemetry hook points and open upstream PRs. Wrote RUNTIME_OPPORTUNITIES.md.
  - Rewrote ARCHITECTURE.md Part B for two repositories (RAGEFLOW and VODKA-RAGEFLOW) and the interface contract between them.
  - Rewrote OPTIMIZATION_ROADMAP.md with track R (RAGEFLOW) and track F (fork).
  - Corrected ARCHITECTURE.md A.6: `LARP_EVIDENCE_TELEMETRY` needs a release package inventory and stops `vodka.exe` from starting if the check fails, so it is not a general telemetry channel.

## Current task

Waiting for the user's decision on the next step.

## Milestone R1 (benchmark harness)

Approved and started on 2026-12-20, then paused for this research round. Draft code is kept outside the repository and not committed, because it is not yet compiled or tested:
- VODKA log parser
- PresentMon CSV reader
- frame statistics
- isolated profile copier
- run report and comparison

## Files changed this round

README.md, ARCHITECTURE.md, OPTIMIZATION_ROADMAP.md, RUNTIME_OPPORTUNITIES.md (new), PROGRESS.md.

## Tests executed

None. This round is documents only. No VODKA code was built or run, and no benchmark was run: the work environment has no Windows PC, GPU or game copy.

## Build status

No committed code yet.

## Latest commit

See `git log origin/development`. The commit hash is reported in the task thread after each push.

## Remaining problems

- Target hardware is unverified.
- Every 3060 GPU-cost figure is a third-party report (VODKA #378, #860).
- The 35 native fps target in the dense city likely needs setting trade-offs as well as runtime work (RUNTIME_OPPORTUNITIES.md §1).
- VODKA-RAGEFLOW is not created yet. It needs the user's approval, and it must be a private copy, not a GitHub fork.

## Next planned task

On approval, finish R1 (hardware check, runner, tests, CI). Then run R2's zero-code experiments on the user's PC, starting with `taa = 0` under DLSS.
