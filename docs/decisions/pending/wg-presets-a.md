# WG-PRESETS-A decisions (slice 12 of PRESETS-2: the place presets and the plateau layer)

Presets: `chalk-coasts`, `grand-range`, `grand-range-tall`, `volcanoes`, `volcanoes-tall`, `frontier`, `beta-lands`, `wonders`, `wonders-tall`. Code:
`mc-worldgen-config/src/presets.rs` + `presets/{kit,chalk,range,volcano,frontier}.rs`, `plateau.rs`; tests `mc-core/tests/wg_presets_a.rs`, `mc-worldgen-config/tests/presets_a.rs`.

1. **Builders, not JSON.** The presets are Rust builders (typed, validated by the compiler and the tests) instead of `presets/*.json` files; `preset(id)` is still the one door.
2. **Tall = separate presets.** Decision 6 needs two sets of numbers, and a preset is one fixed config, so Grand Range, Volcanoes and Wonders each have a `-tall` twin
   (`terrain.max_height` 512: crest 290 / cone rim 200-320, snow 250, ice 330, tree line 190; needs a tall world). The normal ones set `max_height` 256 (peaks to ~245,
   rim to ~216); Chalk keeps 128, Frontier 256 (its mesa tops reach ~125, which the vanilla 128 grid would squash).
3. **Rates (regions per 100 km2 that really appear, 3 seeds x 64 km):** the plan's chances count candidates before the land test, which removes 75-90 % of them, so the
   literal numbers gave one Grand Range per ~250 km2 and one Frontier per ~800. Chance raised (Grand Range 0.7, Volcano 0.9, Frontier 0.9 with spacing 2560 and radius 700-1100)
   and the land share relaxed (0.5 / 0.7 / 0.45): Grand Range ~1.1, Volcano ~0.95, Frontier ~2.4, Beta Lands ~1.35 per 100 km2 (the plan's 50-80 / ~30 km2 order). Still
   configurable in the Studio. In Wonders the later regions keep 256 blocks clear of earlier ones, so Volcano / Frontier / Beta are ~half as common there.
4. **Grand Range geometry.** Ridge radius 800-900 with bands out to 1200 so a footprint is always covered; the foothills curve meets the peak profile at its edge (a real
   gradual rise over ~660 blocks); peaks get a "coast fade" (ocean-distance curve, 200 / 300 blocks) so a range that reaches the sea comes down to it, never a wall; the tall
   range is 1.5x wider along the axis (same face steepness). Cirques are a negative billow noise (no stamp library entry), "no trees within 16 blocks of the edge" (chalk) is
   dropped: tree rules have no ocean-distance test.
5. **Frontier.** 9 Voronoi cells (weights 4 / 2 / 3 / 2) instead of 7 (3 / 2 / 4 / 2): with 7 about 1 region in 10 had no mesa highlands. Canyon rivers on highlands and buttes.
6. **Chalk.** New optional `ShoreVariant.only_behind`: a beach cell becomes chalk only with a `parents` biome within 5 cells (20 blocks), so desert / jungle / swamp / snowy
   beaches stay beaches (plan: "never next to ..."). Segment threshold 0.42 (about a quarter of all beaches, a third of temperate ones).
7. **Volcano hollow needed three engine fixes** (all inert without a `place: cave_floor` rule or a melon rule): (a) `block_logic::can_be_placed(103)` panicked ("not ported
   yet"): the WG-TREES melon feature crashed any population that tried it; melons use the plain `Block.canBePlaced`. (b) Plants need light (`canSurvive`) and a cave has none
   while it is populated: `World::plants_ignore_light` is set only for the duration of a cave-floor rule's attempt. (c) A cave-floor tree was judged by the band cell at the
   *surface* height; it is now judged at its drawn height like the other features. Ledges now carry grass, tall grass, ferns, flowers, mushrooms and small oaks.
8. **Plateau layer** (`LayerKind::Plateau`, 3.7): compiles into ordinary nodes (interior-distance curves for the steps and the tall wall, a noise picks the top level
   between `level[0..1]`, a ridged noise cuts canyons). `level` is blocks above the biome's base ground.
9. **Frozen rows.** The origin area holds none of a rare place for most seeds, so the 27 plain rows of the new presets mostly equal vanilla's. Added 9 place rows
   `<preset>+region` (`+coast`): the populated 6 x 6 chunks round the nearest region (first chalk cell) of one pinned seed; tall ones in tall bounds. Old rows untouched.
10. A vanilla ravine can cross a cone and show the lava pool (a few columns); left as it is (no region rule suppresses ravines).
11. No `mc_update::COMPAT` bump: config keys and worldgen only (no block / item id, packet or world format).
