## D-pending: chaos soak of the server tick (playtest hardening, PT3)

**What.** A panic outside a packet handler ends `mc_serve`, and the static audit of `panic!` / "not ported" sites (NP0-NP9) classified
them by reading. This slice adds `crates/mc-server/tests/chaos_play.rs`, a finder that runs the real `Host` (overworld + Nether + End,
region files, the 900-tick save, a `stop` / start of the same folder twice per run) with 4 survival players doing, at random, what a
crowd does: walk, teleport 200 blocks (new terrain, structures), hold any item (random enchantments, potions, spawn eggs), right-click
blocks and air, dig, hit / use entities, spawn mobs of every kind and vehicles / TNT, build random blocks of every id near them, open
workstations (enchanting table, anvil, brewing stand, furnace, chests, hoppers, dispensers, beacon ...) and click in the windows, build end
and nether portals, die (void, low health), respawn, quit and come back, change time and weather. Env: `CHAOS_SEED0 / RUNS / TICKS /
THREADS`; the default size is one 1200-tick run (a smoke test). A run ends at the first panic and prints its message, location, the
backtrace's mc frames and the last 12 actions. About 650 runs of 6000-48000 ticks were made on the AWS VM.

**Found and fixed** (each a panic that ends the server; regression tests in `tests/chaos_regress.rs` unless said):
1. `rider_take_fall_damage` (boat / minecart landing) took the rider out of the entity map; a fall that kills it spills the inventory, and
   the tracker offers the new items to every viewer, reading this one's position from the map. The hurt copy replaces the player now (as
   `thrown_damage_entity` and the other hurt-player sites do). Same change for the thrower of a snowball hitting a cart / boat and for
   `rider_remount`. Test: a rider dying of a 30-block landing.
2. `save_player` / `lost_connection` expected the rider's vehicle in the map; a vehicle that was removed leaves the field set until the rider's
   next tick. `vehicle.writeNbt` is false for a removed vehicle (no `Riding`), and `removeEntity(vehicle)` finds nothing. Test: a rider that
   points at a vehicle that is gone, quitting.
3. A mob that crosses a portal holds Java objects of the old world; the port keeps ids and arena indices. Now carried over with it:
   the old world's remembered positions / names / eye heights of departed entities (`foreign_removed_of`), and the villages and doors it
   references (`village_refs_of`, copied into the destination's arenas outside its list of live villages, never ticked or saved).
   `blaze_target_in_sight` and `new_aimed_arrow` look the target up with `entity_or_ghost`; `thrown_damage_entity` takes a ghost thrower
   (a player in the other dimension, a bat). Chaos seeds only (no unit test: the states need a portal with a villager / blaze in it).

**Left (seen, not fixed; rare in play).**
- `a throwable whose thrower is gone` (snowball of a snow golem; the golem is in no map, no ghost, no removed position) - seed 1101 of the
  harness as of this commit; cause not found (the golem is not a player).
- `a ranged attack's target that was never in the world` after a portal (a snow golem's / skeleton's target that crossed in the same tick).
- `releasing an item that left its slot` (packet handler, kicks the player): the port keeps the slot of the item in use, vanilla the stack
  object; dropping or swapping the bow between the draw and the release shoots in vanilla.
- Death by `world_edit` states (random metadata of piston / hopper blocks) are not play: the harness keeps those metadata valid.

**Alternatives.** Catching panics per entity tick: rejected (as PT1: a half-run tick is not trustworthy). Fuzzing packets only: the
packet handlers already contain their panics.

**Evidence.** `chaos_play`: 96 / 96 runs of 8000 ticks clean after the fixes except the three left items; `chaos_regress`: 2 tests;
the regression run of mc-core and mc-server and clippy: see the slice report.
