## D-pending: the superflat world type (F1-FLAT)

**What.** `level-type=FLAT` with `generator-settings` is ported: `mc-core/src/flat.rs` (`FlatWorldGeneratorSettings.of`: the
`version;layers;biome;structures` grammar with Java's `String.split` quirks, `parseLayer` clamping at y 256 / unknown block -> air /
metadata outside 0..15 -> 0, the `FlatChunkGenerator` layer arrays), `Chunk::from_flat_layers` (all 16 sections made, every block set),
`ChunkSource::new_flat` (a `FixedBiomeSource(biome, 0.5, 0.5)` in the generator slot, the structure features of the settings built with
their option maps: village `size` (1 unless given) / `distance`, `biome_1` temple `distance`, mineshaft `chance`, stronghold
`distance` / `count` / `spread`), `populate::populate_flat` (structures, then the water lake without the desert rule, the lava lake,
8 dungeon tries if `dungeon`, the biome's decoration if `decoration`; no animals, no snow and ice, no `fallInstantly`),
`server::start_flat` (spawn point y = `Dimension.getMinSpawnY()` = 4), `World.generator_flat` (shared by the three dimensions as the level
data is: the slime's `nextInt(4) != 1` rule, `min_spawn_y()` in villages and temples), the host (new and loaded worlds) and the client's
Create World (a default-settings superflat world; the live client's fog/horizon follow the login packet's generator type).

**Vanilla facts the oracle showed (kept).** The default flat world's spawn search runs its 1000 steps: `getSurfaceBlock` starts at
y 63 and the grass is at y 3, so `isValidSpawnPoint` is false everywhere (about 1300 chunks get generated and saved; level.dat's spawn is
a random walk away from the origin, y 4). A `generator-settings` with no features at all (`2;...;2;`) makes no village; the version-0 form
`7,2x3,2x12` (layers only) gets the default village. A world with no structure feature leaves `World.random` unseeded (the golden is not
deterministic with `generate-structures=true`): those two suites run with `generate-structures=false`.

**Alternatives.** A `WorldGeneratorType::Flat` variant of the layered enum: rejected, the layers are not used at all.

**Evidence.** Goldens `worldflat*` (13 whole-world suites: default, Classic Flat, Tunnelers' Dream, Water World, Overworld, Snowy Kingdom,
Bottomless Pit, Desert, Redstone Ready and four custom strings with options / metadata / clamped layers; FlatProbe: the chunks within 3 of
the spawn chunk whole, the others by FNV-1a hash, all 1166-1361 chunks of each compared; level.dat, `World.random`, the villagers) in
`mc-core/tests/oracle_flat.rs`; `worldflatwalk` (creative flier, 300 ticks, villages and lakes streaming in) and `worldflatslime`
(400 ticks of free spawning, slimes appear) in `mc-server/tests/oracle_flat{walk,slime}.rs`: all identical.

**Not ported.** CustomizeFlatWorldScreen / FlatWorldPresetsScreen (the Create World "Customize" button still opens the not-ported
message; the options string cannot be edited in the client yet); the bonus chest; `Integer.parseInt` of non-ASCII digits and hexadecimal
`Double.parseDouble` in the settings string (panics).
