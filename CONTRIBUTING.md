# Working on RAGEFLOW

## Branches

- `main` holds reviewed milestones only. Nobody commits to it directly.
- `development` is the integration branch. Work lands here first.
- Feature work goes on `feature/<short-name>` branches off `development`, merged back when tests pass.
- A VODKA fork, if one is ever approved, lives in a separate repository on branches named `rageflow/<change>`.

## Commits

- One coherent change per commit, with a descriptive message.
- Run the applicable tests before committing, and note them in PROGRESS.md.
- No build output, captures, logs, dumps, game files, keys, VODKA binaries or vendor runtimes.
- Update the relevant document in the same commit.
- Never force-push, and never rewrite commits already pushed.

## Performance changes

- State the hypothesis, the metric and the route before running.
- Change one variable per experiment. Use at least 3 scored repeats per side, in ABAB order, warm caches, and the same settings.
- Report median and spread, p99 and p99.9 frame times, 1% and 0.1% lows with the formula, and hitches per minute at 50 and 100 ms.
- Runs with frame generation on are labelled and never compared with native runs.
- Pair every speed claim with visual-check frames from the same route.
