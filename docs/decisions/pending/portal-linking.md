## D-pending: Nether portal linking soak (overworld PortalForcer seed)

**What.** User playtest: "portal linking doesn't act like vanilla: portals connect from too far away, and breaking and
re-linking portals teleports you to where a portal used to be". A soak against the original 1.6.4 server
(`ScenarioPortalsoak`, suite `worldportalsoak`, test `oracle_portalsoak`, 1800 ticks, 50858 packets) exercises
`PortalForcer.findNetherPortal` / `generateNetherPortal`, the destination cache, the portal step and cooldowns:
two worlds, creative and survival crossings by `/tp` into lit portals, portals built / broken / rebuilt / moved,
search edges at exactly 128 and 129 blocks (x and z, both signs), a platform in solid rock (no spot), an item and a pig
through, hits renewing a cache entry, the 600-tick purge (world time % 100), chunks unloaded and reloaded in between.
Compared every tick: all packets, entity states, `World.random`, Math.random's stream and the count of Randoms made,
both forcers' caches entry by entry (key, position, last use), and the blocks round each arrival cell by cell.

**Result.**
- Vanilla (reproduced bug for bug, identical to the original): the search is a 257 x 257 column box in the
  DESTINATION's coordinates (overworld -> Nether: +-128 Nether blocks = +-1024 overworld blocks; Nether -> overworld: only
  +-128 overworld blocks = 16 Nether blocks), nearest by 3-D distance, ties go to the first in x, z, y-down order; the
  cache is keyed by the entity's block column in the destination and a hit is NOT re-checked: a portal that was
  broken or moved still takes you to its old spot (no portal there, motion zeroed) until the entry is unused for 600
  ticks (purged at world time % 100 == 0 when `lastUse < time - 600`; every hit renews it). Both symptoms are vanilla.
- Rust bug (fixed): the overworld's `PortalForcer.random` was `Random(0)` instead of `Random(world seed)` (only the
  Nether's and the End's were seeded; vanilla seeds each forcer in its constructor). `generateNetherPortal` draws
  `nextInt(4)` first thing (the orientation it tries first), so from the second portal the overworld built, its
  orientation and spot differed from vanilla (seed 3: vanilla 2, 2, 0, 3 ..., Rust 2, 3, 0, 2 ...). Fixed with
  `PortalForcer::with_world_seed` (seeded from the chunk source's seed at first use; Nether / End already were).
- Test-harness only: the oracle's `ItemPinner` serial (the k-th item's pinned yaw / velocity) was taken when the
  server's tracker event was handled, which reorders pins when an item is added while the tracker is busy (chunk
  population in a far, fresh area); it is now taken in the order of the adds, as `notifyEntityAdded` runs it.

**Alternatives.** Seeding the overworld forcer in every `start_*` / world-load path: many paths, easy to miss one;
a lazy seed from `source.seed` covers all. Not run: server restart between crossings (the cache is not saved in
vanilla; the Rust cache is in memory only, nothing writes it).

**Evidence.** `oracle_portalsoak`: 50858 packets in 1800 ticks identical, 49 cache changes, 36 region hashes.
Before the fix the same test failed at tick 235 (the first overworld portal built after the first): vanilla built it
along z at (515,67,49), Rust along x at (515,67,48).
