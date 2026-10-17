## D-pending: P13 non-player entities through portals - already ported (D158/D163/D228); gaps found and closed

**What.** The brief's port (`Entity.baseTick` portal step, `NetherPortalBlock` / `EndPortalBlock.onEntityCollision`,
`Entity.changeDimension` for non-players with the `PortalForcer`, the NBT copy) existed since D158 (items, mobs), D163 (End) and
D228 (throwables, arrows, orbs, boats, carts, rockets): `oracle_nethertransfer`, `_nethertransfer2`, `_nethertransfer3`, `_endtransfer`
pass unchanged. Falling blocks and primed TNT have no base tick: a nether portal only sets `inPortal`, they never travel (vanilla,
`nethertransfer3`); through an end portal they do (`endtransfer`). A pig in a portal vanishes at once when `spawn-animals=false`
(`ServerWorld.tickEntity` removes every animal; a likely cause of "mobs do not travel" in a play-test world).

**New oracle `portalents`** (`ScenarioPortalents`, suite `worldportalents`, test `oracle_portalents`, 330 ticks, identical): the
kinds the older scenarios left out through the overworld portal into the Nether - cow, sheep, villager, wolf, horse, bat, mooshroom,
ocelot, snow golem, iron golem, chest minecart with two stacks, TNT, furnace and hopper minecart. It found two port bugs:
1. `StayIndoorsGoal.canStart` is `(!isSunny() || isRaining()) && !dimension.noSky`: the port drew `nextInt(50)` in the Nether and the
   End (a villager's Random ran 2 draws ahead of the original's from its first tick there). Fixed (`villagers.rs`).
2. A bat that touched a nether or end portal block panicked ("a bat changing dimension is not ported"). `bat_tick` now queues the
   transfer like a mob's (`pending_transfers`, tail run by `resume_after_portal`), and the End snapshot like `animal_tick`'s.
The horse's jump-strength identity hash is recorded when the Nether adds it (`horsehash`), as the old object is gone by the next tick.

**Not captured: a Nether with nobody in it.** The brief's setting (player in the overworld, entities arrive in an empty Nether) was
captured four times (items, a pig, an arrow, and with no entity at all but the probe loading 17 x 17 Nether chunks): every run is
non-deterministic from the tick after the Nether chunks load (the overworld's `tickorder` identity hashes shift, then the random
block updates). Cause not found (not GC: 8 GB heap; not an entity). It is not the port's: the original itself differs between two runs.
Replacement: `entity_portals_live` (no golden) - item, pig, arrow, snowball and orb reach the Nether, the unloaded Nether chunks save
their copies, a falling block stays.

**Open (not done).** (a) An iron golem and a zombie pigman in the same world: the original's golem draws one more Random value per
tick than the port once the pigman is in range (`ActiveMonster` target goal for a `PigZombie`; `targets.rs` could not be read in
this session, so it was left out of `portalents`). (b) A fishing bobber touching a portal still panics (`fishing.rs`: not registered
in `Entities`, so no copy is made). (c) A dying mob in a portal (`dimension.rs` asserts health > 0). (d) Mobs pushed into a portal by a
piston (`move_entity`'s `portal_ok` assert).

**Evidence.** `oracle_portalents` identical on GCP; nethertransfer 1-3, endtransfer unchanged.
