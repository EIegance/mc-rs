## D-pending: NP9 - the last open not-ported sites (32 -> 14; 6 of the 14 are whole features)

**What.** Reachability audit of the 32 open sites of `docs/NOT_PORTED.md`, then 5 oracle probes for the reachable ones (every probe was checked
the hard way: with the old panic back in the code the test fails on exactly that panic, with the port it is identical).

**Cleared by a port (probe, test).**
- `golems.rs:315` the ender dragon's body: `EnderDragonEntity.takeDamage(source, amount)` is `return false` (`np9end`: a golem that targets the dragon -
  it implements `Monster`; the golem needs a floor under the dragon's column, the dragon's `minY` over the floor, or `canNavigate` fails - walks
  to it; the dragon is then put over it). Note the dragon's wings (`collideWithEntities`) fling a golem in reach in the same tick.
- `dimension.rs:283/373/374` what is left of a bobber's tick in the destination of an end portal: the rest cells' hazards (cactus -> damaged, nether
  portal block -> in portal), the fire step (`move_tail_fire`) and the fizz with the bobber's own Random (`np9bobber`: cactus and nether portal
  block in the End; `np9bobber2`: End -> overworld in the rain: a burning bobber is put out, a second meets a fire source). The platform's forcer
  clears the cells over the End's platform at every arrival, so fire there cannot be had. The effects are invisible to the compared state (no player
  near): the test proves the cases are reached and nothing else moves.
- `explosion.rs:944` ray tracing through block 36: `MovingBlock.updateShape` (the moved block's `updateShape` at the cell, minus facing x progress,
  `1 - progress` when extending; the shared fields kept in `block_bounds[36]`). `ray_bounds_for` is the old match, now callable for the moved block
  (`np9ray`: four blasts at progress 0 / 0.5 / 1 of a piston's head and stone, rays to a pig behind them).
- `projectiles.rs:1049` thorns damage to the shooter of an arrow that has left the world (despawned skeleton): the object in `ghosts` takes it
  (`np9thorns`; players in a ghost stay a panic: their handler may serve a respawned player).

**Kept D (np_kept.txt, `np9-open-sites`):** a horse's jumpStrength modifier, the horse menu quick move (the chest flag clears only in `die`,
`HorseMenu.isValid` is false then), a non-living / bat / unknown rider and vehicle (6 sites: only a crafted `Riding` tag), a spawner of another
mob and a spawner entry that rides (`MobSpawner.setType` has 5 callers), drops of ids 0 / 160-169, skull hits on entities without a box, a wither
hurt by an attacker of no known class, `ray_bounds_for`'s fallthrough, thorns on a shooter of no class.

**Left (open, reason).** `pistons.rs:510/521/525`, `entities.rs:988`: a piston-moved entity of another kind / burning TNT / TNT in a portal
(NP8: the entity stops 0.02 short of fire and portal cells in both; the only kind that stands still in a piston's box, the ender crystal, has its own
`takeDamage`). `lib.rs:1108` a respawn on a kicked player's handler: vanilla leaves a phantom player in the world; not modelled.
`tracker.rs:846/851` a pearl whose dead thrower's handler serves a respawned player in another dimension: the pearl lands only while another player
keeps its dimension loaded (`np9pearl` tried: a dimension without players freezes its entities the tick after the respawn) - needs a two-player probe.
`projectiles.rs:1058` thorns on a ghost player. Whole features (not touched): commands/mod.rs:499, host.rs:98 + :311, integrated.rs:403, netio.rs:394,
settings.rs:252.

**Findings worth keeping.** Packets are handled at the END of a server tick (`networkTick` after the worlds): a use packet of tick T throws at T's end.
The log of a failing `testpar` test is only its tail. A capture can be non-deterministic when the player returns to chunks that are still unloading.
