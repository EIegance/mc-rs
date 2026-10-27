# WG-D8: the below-bedrock generator (decisions the spec left open)

- **Pure function, own module.** `mc-core/src/deep_gen.rs`: `DeepGenerator::new(seed, &DeepConfig, bottom)`, `.column(cx, cz)` (128 rows, y -128..-1, the raw-chunk layout) and
  `.sections(cx, cz, sky)`. No `World`, no neighbour, no earlier call; every feature is order-independent: vanilla's carvers (a start chunk's tunnels depend on the start only,
  clipped to the asked chunk), lava lakes and ore veins drawn per chunk from a seed of (world seed, chunk) and applied to the nine chunks around (a feature across a border agrees
  on both sides). A change of output must bump `ENGINE_VERSION`; frozen rows `deep`, `deep-bottom-64`, `deep-custom` (3 seeds) are in `tests/data/worldgen_frozen.txt`.
- **Bottom as an input.** The floor lies at the world's `min_y` (not always -128): a world with bounds -64..256 gets its floor at -64. Widening later (`WorldBounds::upgrade`)
  makes untouched sections regenerate with the floor lower; stored (changed) sections keep the old floor block. Accepted.
- **Underside of the bedrock layer** (user rule: the y 0..4 layer is never touched): bedrock hangs 0..`ceiling_depth` (default 2, max 3) blocks below y -1, irregular (smooth value
  noise + per-column hash). It is placed BEFORE the carvers, so caves never breach it and never get sealed (it only turns stone into bedrock).
- **Floor**: vanilla's rule upside down, `row - bottom <= nextInt(floor_thickness)` (default 5), a per-column hash instead of the shared Random.
- **Config**: `GenConfig.deep` (`DeepConfig`: enabled, ceiling_depth, ceiling_scale, floor_thickness, `carvers` (reuses `CarverConfig`, heights counted from y -128 in rows),
  `ores` (reuses `OreSpec`, world y -128..0), lava_lake_chance / max_y / radius). `serde(default)`, and the WHOLE section is left out of the config hash while it is the default, so
  every existing version file and chunk stamp keeps its name. Base block is always stone (the carvers only cut stone).
- **Defaults are a placeholder** (Q13): stone, caves (rarity 4, range 6), ravines, richer ores than the surface (coal, iron, gold, redstone, diamond, lapis, gravel), lava below row 20
  (y -108) and lava lakes (1 chunk in 6). Air about 2 %, ore about 4 % of the band.
- **Not on by default for a `World`**: `DeepFill::Generated` is switched on by `World::enable_deep_generation()` (called by `start_with_bounds` and `host.rs` for bounds with
  `min_y < 0`); a bare `World` keeps the D2/D4 behaviour (air / the stone stub), so their tests are unchanged. A world without a chunk source (a client) keeps air.
- **Which config regenerates a stored column**: the one its stamp names when the world's blend context can run it again (`old_config`), else the source's current one.
- **Dirty bits** were D2's (`ExtBands`): generated sections are not stored, a touched one is; test: a save/load cycle leaves no `MCRS.Deep` for a read-only band, and a changed
  section (only it) comes back. Light writes do not mark a section changed.
- **Perf** (release, this PC): generator alone 0.75-0.88 ms per column; generate + band light through the world 1.21 ms per column (plan target <= 1.5 ms).
- **World Studio**: page "Below bedrock" (all `deep.*` fields, an ore list like the main one); 3D view checkbox "Deep layer" (also on when the page opens): every preview chunk gets the
  128 deep rows under its rows (`ChunkBlocks::with_deep`; rows = world y + 128, the "Cut above y" slider shows world y). The preview uses the generator's column directly, tested equal to a
  server world's blocks. A deep edit remakes the deep layer only (`Change3d::Deep`, every cache kept). Env hook: `MC_STUDIO_3D="deep=1;ycut=<world y>;ty=<target world y>"`.
- **Not done**: mobs in the deep band (D3's spawning rules, not merged here), client / protocol for the deep rows beyond what D5/D6 do, structures below 0, deep biomes (E1).
