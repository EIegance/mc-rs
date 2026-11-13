## D-pending: Parity fixes from the decoration reading audit (structure re-entry, superflat End biome), big-oak state deferred

What (follow-up of `parity-read-decoration.md`, items 1 to 3):

1. `StructureFeature::place_in_chunk` no longer panics when a nested population re-enters a start that is still being post-processed.
   The pieces stay in the start while they place (as Java's `StructureStart.postProcess` iterates `components`); each piece is cloned for
   its own placing and put back (the world is borrowed mutably meanwhile). A nested population that reaches the start therefore finds the
   pieces and places them in its own chunk box, as the original does. Java's `ConcurrentModificationException` is kept where the iterator
   would throw it (a piece removed under the running iteration; a new start made under the feature's iteration, as before).
   Known difference: a nested placing of the very piece that is placing right now acts on the original object in Java; here on the stored
   copy, and the outer placing then overwrites it with its own copy. Needs a piece with state (chest flags) at a chunk seam under a nested
   population: not seen, not worth a shared-object rewrite. Test: `structure::nested_tests::nested_population_reenters_a_placing_start`.
2. Superflat with biome 9 and `decoration`: `biome_decorate` routes `BiomeKind::TheEnd` to the End island decorator (veins, 1 in 5 pillar
   with crystal on end stone, the dragon at chunk 0,0), sharing `end_island_decorate` with `populate_end`. No plants, no biome extras.
   Probe: `FlatProbe` writes a `worldendent` record per ender dragon / crystal in `world.entities` order; suites `worldflatend` (end stone
   top) and `worldflatend2` (grass top, lake, dungeon); tests `flat_end_biome_decoration_matches_oracle`, `flat_end_biome_grass_top_matches_oracle`
   (`crates/mc-core/tests/oracle_flat.rs`, which now compares the end entities for every flat golden).
3. DEFERRED (regular-play-first, no code): big oak state (`Biome.largeTree` height rolled once, then only lowered; `foliageClusterHeight`) is
   per chunk source in Rust and per JVM in Java: the second world opened in one single-player session inherits the first world's big-oak
   heights in the original, Rust starts at 0. Dedicated servers (fresh JVM) are unaffected. If ever wanted: a process-wide map keyed by biome id,
   plus a ServerProbe run of two worlds in one JVM as the oracle.

Alternatives: item 1 by skipping the nested placing (would drop blocks the original places) or by a shared-object piece list (large rewrite
for a case never seen). Item 2 as a patch of the plant decorator's lists (no: the original runs a different decorator).
