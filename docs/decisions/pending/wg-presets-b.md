# WG-PRESETS-B decisions (slice 15 of PRESETS-2: our own biomes, Fjordland, three cave presets, Wonders+)

Presets: `more-biomes`, `fjordland`, `lush-grottos`, `lava-tubes`, `echoing-chasms`, `wonders-plus`, `wonders-plus-tall`. Code: `mc-worldgen-config/src/presets/{extra,fjord}.rs`,
`caves.rs` (3 `CAVE_PRESETS` rows), tests `mc-worldgen-config/tests/presets_b.rs`, `mc-core/tests/wg_presets_b.rs`; frozen rows added for every new preset and the 3 cave presets.

1. **Wonders stays frozen.** Adding biomes, sub-biome / variant rules or a region to `wonders` would change its frozen rows (the origin area), so the bigger world is a new
   preset `wonders-plus` (+ `-tall`): Wonders + the 8 biomes + Fjordland + Lava Tubes. It has exactly 32 band biomes, the validator's maximum; the next addition needs the cap raised.
2. **Placement mechanisms.** Six rare variants on the 256-block `BiomeInit` grid (parent, odds): Meadow (plains, 6), Birch Highlands (forest, 6), Bayou (swamp, 4), Karst (plains +
   forest, 8), Old-Growth (taiga, 3), Salt Flats (desert, 4), so each is a patch of a few hundred blocks and takes 1 to 3.5 % of the land (measured, 3 seeds x 16 km2). The plan said
   "sub-biome of plains (1 in 6)" for the Meadow: a sub-biome lives on the 64-block hills grid and needs four equal neighbours, which gave 0.12 % of the land in tiny dots, so it is a
   variant too. "Rare variant of forest hills" for Birch Highlands is a variant of forest (4) instead (forest hills only exist after the hills layer; the variant has its own hills).
3. **Old-Growth Taiga has no separate snowy twin.** The id budget (32) cannot hold one; the biome has the taiga's temperature 0.05 and `snowy`, so it snows exactly where a taiga does.
4. **Tidal Shoals / Glacier Coast** are land strips (shore variants replace the beach cell and the land within the width); the offshore part (40 blocks of shallow sea) is not a biome
   cell, so the shallows come from the strip's own Curve on ocean distance and the icebergs from a Pillar formation of ice (`HeightFrom::Sea`). Warm = desert / jungle (+ hills) behind
   the beach; cold = ice plains / ice mountains / taiga (+ hills). Both use `only_behind`, so they never take a temperate chalk coast.
5. **Karst sinkholes** are a Shafts carver limited to the karst biome (`biomes`), with water below y 50: 1 in 4 chunks, radius 3.5. Spires are plain stone (no `48` band): mossy
   blocks lie at their feet as boulders.
6. **Fjordland** has one biome and a one-ring region (cold, land share >= 0.5, rivers avoided, spacing 2048, radius 600-800: about one per 100 km2, 0.99 measured); the inlets are a
   ridged noise with amplitude -52 masked by ocean distance < 360, so inland the cuts are dry valleys (or lakes where they dip below sea level). In Wonders+ it is the last region and
   may overlap the others (`not_within` 0, the earlier region wins where they do), because 256 blocks of clearance left only 0.08 per 100 km2.
7. **Cave presets** (surface and deep pages): Lush Grottos = cheese caverns (rare) + water fluid zones, floor rules clay / grass / mushrooms, mossy walls; Lava Tubes = a tube
   network + a lava fluid zone (the plan's "1-wide trickle in 1 in 4 tubes" is not expressible, the zone floods the low floors of 1 in 4 regions); Echoing Chasms = narrow rifts
   (1 in 40 chunks) + a rarer branching rift for side passages, ravines off, hidden water in the walls (rule `9` on walls). Not done: obsidian where lava meets water, tall grass /
   ferns on the grotto floor (a cave rule places a block id without metadata), "ledges by noise" in the chasm (the branching rift stands in).
8. **World presets for the cave presets** (`lush-grottos`, `lava-tubes`, `echoing-chasms`) are vanilla terrain with `apply_cave_preset`; Wonders+ adds only the Lava Tubes (the plan
   suggests them with the volcano), appended to the extra carvers so the volcano hollow stays first.
9. **Engine limit raised:** `MAX_SHAPED_BIOMES` 16 -> 24 (the generator's slot table; the validator reads the same constant). Wonders already shapes 10 biomes, the new ones add 9; no config
   with 16 or fewer shaped biomes changes (the table is only longer), vanilla has none.
10. **Bayou ground:** a negative base height is squeezed up towards the sea by the terrain blend (base -0.1 gave y 63.5), so the channels and islands are a Curve on a noise
    (mostly -8..-3, islands up to +3) on base -0.08. No `mc_update::COMPAT` bump: config keys and worldgen only.
