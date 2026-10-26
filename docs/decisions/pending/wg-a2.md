# WG-A2: GenConfig (decisions)

- `GenConfig` lives in `mc-core/src/gen_config.rs`; shared as `Arc<GenConfig>` by `ChunkSource.config`, the generator and the
  perf-layer terrain workers (`TerrainPrefetch::new` takes the Arc). `GenConfig::for_world(type)` is the one place A4 replaces
  (host.rs and `server::start_with_bonus` call it); `ChunkSource::new` = vanilla config of the type.
- The generator type is no longer read inside the layers: `LayerConfig::vanilla(type)` carries its numbers (zoom 4/6, 6 or 7
  biome table), `Layer::init(seed, type)` stays as a wrapper over `Layer::init_config`.
- BiomeInit weights: the table is expanded to one entry per weight unit, so the draw is `nextInt(sum)`; weights of 1 are the
  original `nextInt(len)`. A zero total panics (A3 validation will refuse it).
- Parametrised: terrain/noise numbers, surface rules, layer stack numbers, caves/ravines, per-biome decorator counts +
  shared decoration rules (y ranges, chances, patch sizes), ores (linear/triangular, list = vanilla order), hills/desert/jungle
  extras, lakes, dungeons, springs, structure on/off + spacing (structures off = no NEW starts; saved starts keep placing).
- NOT parametrised yet (listed for later slices): per-biome base height/variation/colours/surface blocks (`biome.rs` statics),
  tree mixes (`pick_tree`), structure piece contents, Nether, End, superflat (flat keeps its own constants; it only reads the
  config for biome decoration). Carver geometry constants (tunnel shape, 0.92/0.7 pitch) stay in code.
- Vanilla bug kept visible: the gravel-patch loop places the sand patch; `DecorationRules.gravel_block` = 12 documents it
  (set it to 13 to get real gravel patches).
- Ore "biomes" filter (plan section 5) is not in OreSpec yet: ores apply to every biome as in vanilla.
- Proof: `tests/gen_config.rs` pins the radius-3 chunk hashes taken from `worldgen_bench` before the change; wgbench full
  run: identical hashes for the four baseline seeds, full pipeline +0.4 % (A/B interleaved, 3 rounds).
