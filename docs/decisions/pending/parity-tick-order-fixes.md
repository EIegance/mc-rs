## D-pending: Parity fixes from the tick-order read (idle reset, portal-copy statics, one block-entity list)

Source: `parity-read-tick-order.md` rows 1-3. Parity lane, every extension off; vanilla is the oracle.

**1. Idle counters (`Entity.changeDimension` tail).** Vanilla ends `changeDimension` with `fromWorld.resetIdleTimeout();
toWorld.resetIdleTimeout()`. `Net::transfer_entity` (`mc-server/src/dimension.rs`) now zeroes `idle_timeout` of the source and
the destination world after every carried-over mob, item, arrow, orb, cart, rocket (all end-portal and nether-portal paths).
Before, items and mobs sent into a Nether or End nobody had been in for 1200 ticks hung frozen with everything else there.
Probe: `portalidle` (ScenarioPortalidle, 1500 ticks): the player stays in the Nether, the overworld idles out, an item enters a
Nether portal at +1260 ticks and the copy must tick in the overworld.

**2. Statics taken at the touch.** `Entities.createSilently` runs inside `changeDimension`, i.e. at the portal touch in the middle of
the entity loop; the port carries the entity over after the loop. `World::push_transfer` (every queue site) now reads a scratch copy
of the entity at the touch (events muted) and keeps the entity-Random seed, network id and `Math.random()` state that copy was
constructed with (`World::portal_copies`); the later real read (`World::read_portal_copy`) is built from those and leaves the
statics as they are. An entity created later in the same loop (the same probe: sand that lands on a torch drops an item in the
tick of the touch) takes the id after the copy, as in vanilla. Only for items, orbs, mobs and bats: `changeDimension` ticks the old
object once in the destination BEFORE it makes the copy, so a kind whose tick there makes entities (falling sand that lands on the
End platform and drops an item: `oracle_pistend`, which failed with the reservation for every kind) takes the copy's ids at the
transfer, as before. Left: an item/mob whose destination tick makes an entity (a chicken's egg) and a later entity of the loop.

**3. One block-entity list.** On a server world a moving piston block now has an entry in `be_list` (marker position
`(i32::MIN, addr_hi, addr_lo)`, `World::moving_mark`) and ticks at its place in `World::tick_be_list`, not in a separate pass after
every other block entity (`tick_block_entities(moving_inline = true)` then only does the pending-list join). Chunk loads list the
chunk's block entities, moving ones included, in one pass of the chunk map's order. Client worlds (`is_multiplayer`) keep the
separate pass (`tick_block_entities(false)`): nothing observable there. Probe: `pistorder` (ScenarioPistorder).

Alternatives: a per-entry sequence number beside the two lists (rejected: `be_list` is manipulated by index in several places);
the whole transfer at the touch (rejected: the entity is ticked as a clone and the world swap needs the entity loop to finish).

Evidence: see the report (portalidle / pistorder differential tests identical, PRELAND).
