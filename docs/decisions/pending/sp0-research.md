## D-pending: SP0 server performance research (Lithium, Phosphor, KryptonReno) - notes behind docs/SERVER_PERF.md

**Decision.** Only optimisations that keep observable behaviour identical go into the core (or into `perf-layer`,
which ships in the players' builds, when they use threads). Behaviour changes go to the SL light mod or a mod. The
slices are ordered by the measured shares in SERVER_PERF.md section 1, not by how prominent each idea is in the mod.
No code is copied from any of the three. They are LGPL-3.0, and KryptonReno also names a "404Setup Public License",
so only the ideas are used, as in D191 (PERF 10).

### Sources read (2026-10-19)
- **Lithium** (CaffeineMC/lithium, LGPL-3.0): `lithium-fabric-mixin-config.md` on `develop`, about 230 options. Those
  that matter for 1.6.4:
  - `ai.pathing`: a faster path-node type per block, and a faster chunk cache while the search reads blocks.
  - `chunk.entity_class_groups`: entity classes grouped per section (boats, shulkers) for collisions.
  - `entity.collisions.intersection` / `.movement`: block collisions through direct section reads, entity
    collisions delayed and limited to the grouped classes, and the supporting block checked first for entities that
    only fall.
  - `entity.collisions.unpushable_cramming`: a separate list of pushable entities.
  - `entity.fast_retrieval`: section access when few sections are touched.
  - `collections.entity_filtering`: the class check made once per list.
  - `collections.mob_spawning`: a hash set and list for spawn checks.
  - `block.hopper`: caches, notifications and sleeping.
  - `world.block_entity_ticking.sleeping.*`: furnace, hopper, brewing stand, chest animation.
  - `block.redstone_wire`: no duplicate block reads.
  - `block.fluid.flow`, `world.raycast`, `world.temperature_cache` (the biome temperature cache removed).
  - `experimental.entity.item_entity_merging`: candidates by item type and stack size.
  - `alloc.entity_tracker`: a fastutil set instead of an IdentityHashSet.
  - `minimal_nonvanilla.*`: documented deviations. `minimal_nonvanilla.spawning` reorders the entity iteration.
- **Phosphor** (CaffeineMC/phosphor-fabric, LGPL-3.0, archived 2025-05-12). Fabric mixins read:
  - `MixinChunkLightProvider`: a two-entry cache of the chunk section arrays (`cachedChunkPos[2]`); empty sections
    return air without a read; light data per block state precomputed (`BlockStateLightInfo`: subtracted light,
    extruded faces); pending updates bucketed into a 4096-bit set per section, so a section is cancelled without
    scanning the queue.
  - `MixinChunkSkyLightProvider`: when a cell is in 1..14 on every axis, all six neighbours are read from the same
    section; missing sections are skipped; light falls straight down without decay.
  - Behaviour changes: MC-196542 (the adjacent source state), `setColumnEnabled` also removes light data, and
    `resetLevel` resets only the given position.
  - The 1.8.9 / 1.12 forks (Phosphor-Legacy, Lumi for 1.7.10) are closest to 1.6.4's `World.updateLightByType`. They
    defer updates until the region is read, fix vertical skylight from neighbouring chunks, and light a chunk only
    once its neighbours are loaded. Lumi reports the light share of a 1.7.10 flight falling from 34 % to 13 %.
- **KryptonReno** (404Setup/KryptonReno, LGPL-3.0-only plus the 404Setup Public License). It ports Krypton Fabric to
  1.20.1, 1.21.1 and later, with these additions:
  - RecastLib (Rust natives for Windows) and the Velocity natives (libdeflate, OpenSSL CFB8).
  - `bestVarLong`, `clientEncrypt`.
  - `packetProcessorOpt`: half the concurrent-queue operations while draining packets.
  - `serverEntityMoveOpt`: no motion update when both velocities encode to zero. It is off by default and not
    vanilla.
  - `particlePacketOpt` and `trackedEntityOpt` (entity broadcast).
  - Server-side culling of particles and of display / hanging entities.
  - `compressionLevel` 4.
  - Happy Eyeballs (RFC 8305) and virtual threads.

### Mapping notes (1.6.4 and the port)
- **Entity collisions.** `get_collisions_as` already skips the entity query when there are no vehicles
  (`has_vehicles`), which is Lithium's main win. In busy the world has carts (mineshafts), so the query runs on every
  move: 2.9 %. A vehicle group per section makes it exact and cheap. The order of the boxes does not matter for the
  result: `calculate*Offset` folds a min/max over values computed independently. It does matter for the list itself,
  so keep it.
- **Target selectors.** `EntityAINearestAttackableTarget` calls `selectEntitiesWithinAABB(class, box.expand(r, 4, r))`
  and then a stable sort by distance. A class group must be the same subsequence, in the same order, as the
  section's full list, so ties in the sort come out the same.
- **The entity clone** (`entities.rs:679`) is load-bearing: during an entity's tick, others read its old state from
  the map (PERF 3 #13). SP4 keeps that and only stops the allocations.
- **Random ticks** (`tick.rs:163`). Vanilla rereads `aextendedblockstorage[k]` and `getNeedsRandomTick()` for every
  section during the loop, and a `tick_block` can create a section (a growing tree), so no mask can be precomputed.
  The LCG steps are per ticking section.
- **The ticking-chunk and spawn-chunk sets** are `JavaHashMap<ChunkPos>` with emulated identity hashes. They show up
  as `TreeBin::find_from` at 1.8 % because `ChunkCoordIntPair.hashCode` collides. Their order is observable (D161), so
  they are not touched.
- **CFB8.** Each byte needs one AES on the previous ciphertext, so encryption is serial per connection. The only
  speed-up is another thread per connection (SP7). The probe still uses its own textbook `Cfb8` (one AES block per
  byte plus a 16-byte shift); `netio` uses `mc_net::cfb8`. So the probe's 7.1 % overstates crowd a little; SPB
  switches the probe over.
- **Lighting.** `update_light` returns early when `wanted == current`, as vanilla does. Phosphor's "skip when the
  opacity is unchanged" is **not** identical: the stored light can be stale (vanilla bugs), and vanilla would then
  correct it. Only the read paths (SP6) and SP2's area check are safe.
- **Path finding.** Vanilla's `ChunkCache.getBlockId` returns 0 outside its chunk array or for a null chunk. The port
  reads through `World` instead, so SP3 must keep the port's present values. The window does not change them, and
  out-of-window cells take the present path.
- **Hoppers** (1.6.4 `TileEntityHopper.updateEntity`). At cooldown 0, every tick, the hopper reads the inventory
  above and runs an `EntityItem` box query. Sleeping needs a proof that this is a no-op for each state, so it waits
  for a hopper probe phase.

### Measurement
- `perf_probe --profile crowd busy tnt`, release + `perf-layer`, main 92ba73cd, on the PC (2026-10-19). It is
  Windows-only (`QueryThreadCycleTime`, `RtlVirtualUnwind`), so it could not run on GCP.
- The scratch output (`profile.txt`, `stacks-*.txt`) was not kept. Rerun the command in SERVER_PERF.md section 4
  with `--profile` to get it again.
- The machine load was not recorded. The run is one profile, used for the shares. Each slice's A/B is interleaved.
