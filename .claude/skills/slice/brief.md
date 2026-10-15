# Porter brief template (fill every section; delete the hints)

First read `.claude/agents/porter.md` and follow it: it is your role definition.
[worktree only] You work in a fresh git worktree: first `python -I tools/scripts/worktree.py link`, then
`git merge --ff-only main`; never edit files under `U:\Minecraft Rewrite\` itself; commit in your worktree.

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

## Where to run (D218: the PC stays free)
Heavy headless jobs run on the GCP VM through `tools/scripts/remote.py` (docs/CLOUD.md), not on the PC; commit first or not,
it snapshots uncommitted work too. Do NOT run these locally unless the VM is unreachable:
- captures: `python -I tools/scripts/remote.py capture world<name>` (goldens stay on the VM; the PC's copy is not needed)
- your test: `python -I tools/scripts/remote.py test -- --profile release -k oracle_<name>`
- the full regression before you report: `python -I tools/scripts/remote.py test -- --profile release -p mc-server -p mc-core --no-doc`
- mutants: `python -I tools/scripts/remote.py mutate tests/mutants/D<n>_<name>.py --test mc-server/oracle_<name> -n 8`
Local only: `cargo build`/quick unit tests while editing, screens.py, live client checks (check_multiplayer*, sandbox).
Each call prints the job id and keeps the output streaming; ctrl-C detaches, `remote.py attach JOB` re-attaches.

## Files you own
<list>; do not touch docs/.

Scope: <"stay within the brief" | "extend freely" (Aggressive)>. Report as porter.md says.
