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

## P13b: the "not ported" panics around portals (a fishing bobber, a mob dying, a piston) and the bat's End portal

**Oracles.** `portalents2` (`ScenarioPortalents2`, suite `worldportalents2`, test `oracle_portalents2`, 250 ticks) and `endtransfer2`
(`ScenarioEndtransfer2`, `worldendtransfer2`, `oracle_endtransfer2`, 150 ticks): both captured deterministic on GCP and Oracle (same
sha256), both identical. Records: `oent` kind 190 = a fishing bobber of the player's, `oent` extra 1 on a mob = `setHealth(0)`, `nent` =
a bobber made in the Nether.

1. **A mob in its death throes** (`health` 0, `deathTime` running): `Entity.changeDimension` works (`removed` is false), but
   `PlayerManager.changeDimension` ticks, adds and places only `entity.isAlive()` ones, so the old object is neither added to the
   destination nor placed by the `PortalForcer` (no "found"/"cached" entry); only the copy made from its NBT arrives, at the scaled position
   (Nether) or at (100, 50, 0) (End, no platform for it). Done in `transfer_entity` / `transfer_to_end` (`entity_alive`: mobs and bats).
2. **A fishing bobber** has no registry key (`Entities.getKey` is null): no copy; `World.removeEntity` runs `FishingBobberEntity.remove()`
   (`thrower.fishingBobber = null`), the old object is added to the destination, placed by the forcer, ticks there once (its thrower is read
   there) and is flagged removed. `bobber_tick` queues the transfer like a throwable's; `resume_after_portal` runs the tail. A nether portal
   touched by `move` flags it (`on_portal_block_collision`). A bobber's thrower in another dimension is read from a `ForeignThrower`
   snapshot the server refreshes whenever a world takes the slot (`refresh_foreign_throwers`): position, alive, holds a rod; the
   `fishingBobber = null` of such a thrower is passed back (`foreign_hook_clears`, applied in `swap_to`). What the foreign
   read decides (the bobber's tail in the destination goes on or ends) is flagged-removed state of the old object that nothing sees, so
   this part has no differential check of its own: it is a port of the three fields vanilla reads.
3. **Pushed by a piston**: a mob (`living_move_by`) already sets the portal flag; the pig in `portalents2` (a redstone block, a
   piston whose head extends into the portal's neighbour cell) changes dimension like any other. The `portal_ok` assert of `move_entity`
   is only for the kinds that fall to `other =>` in `moving_move_entities` (throwables, arrows, falling blocks, TNT, rockets): not
   reproduced for mobs.
4. **A bat through an end portal**: `oracle_endtransfer2` (a live bat, a bat with health 0): identical, no change needed.

**Alternatives.** A thrower in another dimension as a panic (rejected: a player fishing at a portal would crash the server; the
snapshot reads the same three fields vanilla reads). A bobber test with the thrower in the overworld and nobody in the Nether
(rejected: the empty-Nether capture is non-deterministic, see above).

**Evidence.** `oracle_portalents2` and `oracle_endtransfer2` identical on GCP; `tests/mutants/p13b_portal.py`.

**Open.** (a) An iron golem and a zombie pigman: `crates/mc-core/src/world/targets.rs` is denied to this agent (Read, Grep, `sed` and `cp`
all answer "Permission ... has been denied"), so the missing Random draw was not found; vanilla's `ActiveTargetGoal.canStart` calls
`TrackTargetGoal.canTarget` (which does `--checkCanNavigateCooldown`, and `nextInt(5)` when it reaches 0) once per candidate the
`Monster.FILTER` lets through, every time the goal is asked. (b) A bobber touching an END portal block still panics: the thrower must be
within 32 blocks of the patch and the End player's platform is at (100, 50, 0), so no scenario can carry it without moving the player.
(c) Entities of the `other =>` kinds pushed into a portal by a piston still panic (`move_entity`'s assert).

**Mutants** (`tests/mutants/p13b_portal.py`, 19; the oracle tests plus 4 unit tests in `fishing.rs`): 17 killed, 2 survive: the End's second
`place_at` (equivalent for a mob, whose yOffset is 0; `oracle_endtransfer` kills it with its item) and `refresh_foreign_throwers`'s
`p.dim != world.dimension` (with the filter flipped the snapshot is empty and the bobber is "gone", which is also what the 32-block rule
says for every thrower the scenarios can have: the world's spawn is far from the End platform and from the Nether's arrival).
