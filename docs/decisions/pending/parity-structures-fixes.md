## D-pending: structure parity fixes - nether fortress with Generate Structures off, re-entrant scans, SHRT (2026-11-12)

From the read-only audit `parity-read-structures.md` (items 1-4).

**1. Nether fortress ignores `mapFeaturesEnabled` (fixed, probed).** `NetherChunkGenerator.getChunk` / `populateChunk` /
`placeStructures` call `fortress` unconditionally, so a `generate-structures=false` server still has fortresses (blaze rods, the End
stay reachable). `World::new_nether_of` copied the overworld's `place_structures`; now the Nether's flag is on unless the overworld is a
Beta-region world (the extension has no nether fortress; that case is unchanged). Probe: suite `worldnetherpop49nostruct` (ServerProbe
mode `netherworld`, seed 49, `generate-structures=false`), test `mc-core/tests/oracle_nether49_nostruct.rs`: every saved nether chunk
-10..10 byte-identical to the original, and the fortress start exists.

**2. Chunk generated while a structure feature places its starts (fixed, no oracle: needs a rare lava layout).** The feature used to be
taken out of the chunk source for `place_in_chunk`, so a nested `getChunk` scan hit `expect(...)`. Now `StructureFeature::place_in_chunk`
leaves the feature in place and only hollows out the one start being post-processed (a `placing` list). The nested scan runs as in Java.
Java's behaviour was derived from `StructureFeature.place`: it iterates `structures.values()`; a nested scan that PUTs a new start makes the
next `iterator.next()` throw `ConcurrentModificationException` (a server crash in the original too), otherwise it carries on. Kept exactly:
the Rust panics with that name only when a start was added and a start is left in the iteration order (the last start: no crash, like
`hasNext()`). Still unported (panic "is not ported"): a nested POPULATION of a neighbour chunk that post-processes the SAME start that is
being post-processed (Java recurses into `postProcess` and trips another CME on the piece list). Tests: `structure/nested_tests.rs`
(a test-only hook in `place_in_chunk` generates a chunk in the middle of a placing).

**3. SHRT (fixed).** A saved `SHRT` piece now reads back as RightTurn: `addChildren`, `postProcess` (mirror of the left turn) and `toNbt`
id follow `StrongholdPieces.RightTurn`. The original never writes one (`RightTurn.of` builds a LeftTurn).

**4. Stronghold positions, cos/sin Windows vs Linux (not covered, open).** The determinism branch
(`worktree-agent-a304356b706b6a32f`, `mc_jvm::det_math`, libm) covers only the NON-vanilla generators ("vanilla worldgen does not use this
module"). `StrongholdStructure.isFeatureChunk` still uses `java_math::cos/sin` (x87 model only with `LINUX_X87`). Nothing changed here; a
1-ulp difference matters only when `cos(angle) * d` lands on a rounding edge (a sweep of seeds would find a hit).

Alternatives: a snapshot-and-replay of the nested scan (rejected: the shared `random` and map are the state Java mutates live); making the
CME case a silent continue (rejected: not what the original does).
