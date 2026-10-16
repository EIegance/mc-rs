## D-pending: creative breaks of mob heads and piston heads drop nothing in the client sandbox

**What.** In the single-player sandbox (`crates/client/src/mining.rs`, `Mining::finish`), a creative break skipped
`beforeMinedByPlayer` and only removed the block. A mob head (144) therefore dropped its skull (its metadata never got
bit 8), and a piston head (34) broke its base through the head's `onRemoved`, dropping the piston item. The creative
hooks now live in one function, `World::creative_before_mined` (mc-core, `world/mining.rs`), which both the server's
`player_mine_block_p` (the `tryMineBlock` path, unchanged in effect) and the sandbox's creative branch call before the
removal. The piston change is only the call, not `pistons.rs`.

**Vanilla (reference).** `SkullBlock.beforeMinedByPlayer`: creative sets `metadata | 8` with flags 4; `onRemoved` drops
the skull only when bit 8 is clear. `PistonHeadBlock.beforeMinedByPlayer`: creative removes the piston (33 or 29) behind
the head with `removeBlock`, no drop. `ServerPlayerInteractionManager.mineBlock` runs `beforeMinedByPlayer`, then
`removeBlock`, then `onBroken`. The client's `finishMiningBlock` removes the block on its own world only (isMultiplayer
is true there, so no drop); the drops are the server's.

**Side effect (same call).** The sandbox's creative branch now also runs the bed-foot and door-half hooks, as the server
does. Before, a bed's foot or a door's lower half stayed behind in a sandbox creative break. This is the same vanilla
hook, not a new behaviour.

**Not changed.** The sandbox creative branch still skips `onBroken` (TNT ignition on a creative break, the infested
block's silverfish, diode updates) and the tripwire shears check. The server does both. Left for a later slice.

**Evidence.** `oracle_creativedrops` (ScenarioCreativedrops, suite `worldcreativedrops`, 480 ticks, two players): packets and
per-tick entity state match the original for creative skull and piston/sticky-piston head breaks (no drop, base removed)
and survival breaks (skull, piston and sticky piston dropped). The first capture left unpowered extended pistons, which
the original retracts at tick 2 (a block action), so the scenario powers each base with a redstone block. Client unit test
`creative_breaks_of_heads_drop_nothing` covers the sandbox path: creative drops nothing, survival drops 397 / 33.
A piston placed extended without power retracts at once (the original's block event at tick 2), so the scenario puts
each redstone block before its base. A west-facing head covers the x offset of `creative_before_mined` (facing 1 has none).
Mutants (`mutgen.py HEAD --max 20`, MC-core lines, `remote.py mutate -n 2 --vm gcp`): 9 of 9 killed. The one client-only
mutant (the sandbox's call deleted) is covered by the unit test, not by the mutation run (`--test` names a package test binary).

**Alternatives.** Making the sandbox call `player_mine_block_p` (adds `onBroken`, TNT would ignite in creative): rejected
here as a behaviour change beyond the brief.
