# Porter brief template - PARITY fixes only (docs/ref/PARITY.md); features use feature-brief.md

[Only when not started as the `porter` agent type: read `.claude/agents/porter.md` and follow it.]
[worktree only] You work in a fresh git worktree: first `python -I tools/scripts/worktree.py link`, then
`git reset --hard origin/main` [then `git merge <branch>` when the brief names an unlanded base]; never edit files under `U:\Minecraft Rewrite\` itself; commit in your worktree.

# Slice D<n>: <title>

## What exists
<the Rust functions / files already involved, where the new code hooks in, what currently panics as not ported>

## Vanilla to port (reference/src/client/net/minecraft/...)
1. `<file>` `<method>`: <what it does, in order; every Random draw and which Random; every packet / sound / status /
   synced-data change; float vs double>
2. ...
Pitfalls: <ordering inside the tick, deferred events / pins, HashMap order, casts, oracle pinning>

## Probe scenario (`Scenario<Name>.java` + `oracle/suites/world<name>.json`, <ticks> ticks)
<setup at i == 2 (Scenario.placeMobs, inventory), the client packets per tick (Scenario.interact / selectSlot / ...),
second player yes/no, what the golden must show>. Capture: `python -I tools/scripts/oracle.py -j 4 world<name>`.

## Test
`crates/mc-server/tests/oracle_<name>.rs` from `oracle_breed.rs`: <records it reads, setup mirrored at the same
ticks>, `compare_estates` every tick.

## May panic as not ported
<explicit list>

## Live / scripted play checks (if any)
These are defaults, not limits. Pick the setup the scenario needs: natural terrain, lava, mobs, death and respawn, or long walks are all fine when they are what you are testing. Then make sure the rest of the world can't interfere.
- **Control the world.** Every server under test gets the same fresh, deterministic world each run. The default is a flat world built with `tools/screens/build_world.py`, covering everything the client can load ((2 x view distance + 1)^2 chunks, or a small `view-distance` plus a FLAT level.dat). Use a fixed seed for natural terrain. Keep hazards out unless the test is about them.
- **Script the actions.** Use fixed coordinates, facings and walking paths, not positions found by searching. Walking is wanted coverage.
- **Frame rate.** Rust client runs in tests set MC_BG_FPS=30 (screens/scenes are exempt).
- **Make it robust.** Give each check a hard timeout that fits it (about 60-90 s for a short interaction, longer for a long run). Kill what the check started in a `finally`. Do not retry in a loop. Detect unexpected death, stuck screens or unreachable targets and fail fast with the reason. Those are harness or setup failures, not divergences. A death you are testing is a result, not an abort.

## Where to run
Heavy jobs (captures, tests, mutation runs) run on a VM through `tools/scripts/remote.py ...` with `--vm auto` (never name a VM; only
mutation runs use `--vm oracle`); never cargo or load generators on the PC. The PC is for editing and GPU screenshot tests (`screens.py`).

## Files you own
<list>; do not touch docs/ (the decision entry goes to docs/decisions/pending/<slug>.md, see porter.md).

Scope: <"stay within the brief" | "extend freely">.

## Done (all required; a report missing one is sent back)
1. The test command (`remote.py test --summary ...`) and its pass line (`identical` / `N passed, 0 failed`).
2. `python -I tools/scripts/preland.py --vm auto` ends with `PRELAND OK ...` (it contains clippy; never `remote.py verify` from a worktree).
3. One conventional commit in the worktree.
4. `docs/decisions/pending/<slug>.md` if anything was non-obvious.
5. No helper processes left running.
6. [only when the brief asks] Mutants on your own commit: `mutgen.py HEAD -o tests/mutants/<slug>.py --max 30` and
   `remote.py mutate tests/mutants/<slug>.py --test <crate>/<test> -n 1 --vm oracle`; survivors killed or explained.
7. Report <= 200 words: branch + commit, result, evidence, open items.
