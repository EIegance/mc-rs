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
Never on random generated terrain. Use a pre-built flat world (`tools/screens/build_world.py`) with fixed coordinates and facings (walk scripted paths on the built floor: walking is wanted coverage), and give every server under test the same fresh copy each run. Every chunk the client can load must be built: at least (2 x view distance + 1)^2 chunks, or a small `view-distance` plus a FLAT level.dat. No liquids or caves nearby. Each check needs a hard timeout (60-90 s), must abort when the player dies, must kill what it started in a `finally`, and must not loop on retries. A failure caused by the setup (an unreachable block, a wrong standing spot, a death) is a harness bug, not a divergence.

## Files you own
<list>; do not touch docs/.

Scope: <"stay within the brief" | "extend freely" (Aggressive)>. Report as porter.md says.
