## D-pending: Blocks placed inside a player, a pig, an ender crystal, an item, an arrow

**What.** A right-click places a block into the cell the player stands in (feet and head) and into cells holding
other things. Vanilla 1.6.4 (`BlockItem.onPlace` -> `World.canPlace(block, x, y, z, false, face, player, stack)`)
checks `World.isUnobstructed(box, ignore = player)`: a living entity, falling block, primed TNT, minecart or boat in
the box refuses the block; the placing player itself is excluded (`var5 != ignore`). Items, XP orbs, arrows, bobbers,
fireballs and thrown items do not block (`Entity.blocksBuilding` is false for them).

**Port change.** `mc-core` `World::is_unobstructed` (`world/mining.rs`) now also counts `Entity::Crystal` (the
ender crystal). Its vanilla constructor sets `blocksBuilding = true`; `CrystalEntity::new` now sets the flag too.
Before, a stone block could be placed into an ender crystal's box on the server (and in the sandbox body path,
which calls the same function).

**Why.** The oracle (`worldplaceinside`, `ScenarioPlaceinside`) refuses the stone into a crystal at tick 12 (the
golden sends the block back as air, no sound, no stat, no slot update); the port placed it. Every other case matched
on the first try: the player's own feet and head cells take the stone (ticks 16, 18), a pig refuses it (tick 10),
an item entity and an arrow do not refuse it (ticks 8, 14), empty air takes it (tick 6).

**The playtest claim.** A placement into your own body is vanilla behaviour, not a port bug: the golden accepts
it. Only a mob, a crystal (and the other blocking entities above) refuses it.

**Clients.** The client has no placement prediction of its own in a server game (`remote_use_item` sends the use
and the server's block changes decide). The walking-body path (`game.rs` `item_use_on_body`) calls the same
`block_item_use_on`, so it gets the same rule. No separate client unit test was written for this slice.

**Alternatives.** Using the `blocks_building` flag for every entity (the port sets it only for the minecart and boat
constructors, and mobs have no flag), rejected for this slice: the explicit kind list stays and is extended.

**Evidence.** `worldplaceinside` deterministic (66 MB golden, GCP). `oracle_placeinside`: passes on GCP
(`placeinside_matches_oracle`, 30 ticks, every tick's packets and estates identical). Before the crystal change it
failed at tick 12 with the packets differing (block change of the stone against air).

**Mutants** (`tests/mutants/p6_place_inside.py`, `remote.py mutate -n 2 --vm gcp`, 3 mutants): the crystal dropped from
the list KILLED; `blocks_building = false` in `CrystalEntity::new` SURVIVED (the flag is not read by the port: it is dead
state, the explicit kind list decides); removing `id != ignore` SURVIVED (equivalent on the current call paths: the placing
player is taken out of the entity map during packet handling and the sandbox body is never in it).

**Open.** No client unit test (no client placement prediction exists in a server game). Mobs whose `blocksBuilding` vanilla sets through `LivingEntity` are all `PathMob`/`Bat`/`Player` in the port
(checked against the vanilla `blocksBuilding` assignments: LivingEntity, EnderCrystal, FallingBlock, PrimedTnt,
Boat, Minecart). Not exercised: a dragon, a squid, a villager inside a placement.

## P6b: the refusal the player sees is the client's (ignore = null), the server accepts

**Correction of "The playtest claim".** The server accepts a block into the placing player's own cells (golden
`worldplaceinside` stays right; server and probe untouched). What the user saw is `ClientPlayerInteractionManager.useBlock`
(lines 228-262): when no block `use` happened and the held item is a `BlockItem`, it asks `BlockItem.onPlace` ->
`world.canPlace(block, x, y, z, false, dir, null, item)` with ignore = NULL, so the own `LocalClientPlayerEntity`, other
players, mobs, crystals, carts, boats, falling blocks and primed TNT (every `blocksBuilding`, not removed) refuse, and on false
`useBlock` returns without the block `PlayerUsePacket`. `handleMouseClick` then still runs `useItem` (the stack is unchanged):
one use packet `(-1, -1, -1, 255)` goes out after the slot packet, and no swing / hand bump (`useBlock` returned false).

**Port.** `World::client_block_item_on_place` (`mc-core` `world/mining.rs`): snow layer -> face 1 and the cell kept; vine,
tall grass, dead bush keep the cell; else offset by the face; `SlabItem.onPlace` accepts a mergeable slab first; then the
shared `can_place` body (`can_place_among`: the block's collision shape, replaceable / liquid / fire, `canBePlaced`) with extra
boxes for the entities a client world keeps elsewhere. `Entity::blocks_building` is the one kind list (the server's
`is_unobstructed` uses it now). `remote.rs` `click_block` / `blocking_boxes`: the table's entities plus the own body, asked only
when the block did not use the click (`block_has_use`, not sneaking with an item) and the item is a placeable block id < 256.

**Not ported.** Block ids < 256 outside `is_placeable_item` are not asked (their click is sent as before). Dragon parts are not
counted as separate blockers. `block_has_use` stays the existing heuristic for "the block's `use` returned true".

**Evidence.** `game::remote::tests::place_precheck` (11 tests, GCP): own feet and head cell, another player, a pig, a boat: no
block click; item, arrow, removed pig, empty air: sent; snow layer / tall grass / vine / dead bush keep the cell; the slot packet
is still sent on a refusal. `oracle_placeinside` still passes.

**P6b mutants** (`tests/mutants/p6b_client_place.py`, 18 curated production-line mutants, `remote.py mutate -n 4 --vm gcp --
--testpar "-p client -k place_precheck"`): 17 KILLED, 1 SURVIVED: `(1..256).contains(&s.id)` widened to `1..300` is equivalent
(`is_placeable_item` already limits the ids). Not unit-testable: the `placed` / `bump` bookkeeping in `remote_use_item` (swing and
hand bump after a refusal) needs a `Game`; it follows `Minecraft.handleMouseClick` (`useBlock` false -> no swing, `useItem` false
-> no bump).
