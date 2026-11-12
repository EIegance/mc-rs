# WG-PRESETS-C (PRESETS-3): decisions taken without the user (2026-11-12)

1. **Domain warp as an engine feature.** The brief allowed a missing generic operator: `warp` (blocks, 0..=128) on `LayerKind::Noise` and on
   `CurveSource::Noise`, compiled to an optional `warp` parameter of the Noise node. Absent / 0 = the node, the hash and the chunks as before
   (the vanilla hash and every frozen row are unchanged; `wg_layers` and `presets_c` test it). The warp noises are two 2-octave noises at the
   warped noise's own wavelength, seeded from its salt (no vanilla draws). Only the Studio's layer rows gained a "Warp (blocks)" field.
2. **Massifs are ring regions, not biome patchworks.** The 1.18 look (peaks, slopes, groves, meadows) is made by three altitude belts (rings
   with wobble) whose terrain all reads the same dome curve and the same trough noise (same salts), so the ground is continuous across belts;
   the variety inside a belt comes from height / slope surface rules and density-noise groves, not more biomes. Rarity: spacing 3072,
   chance 0.6, about one massif per 15-20 km^2 (both massifs in Peaks and Valleys keep 512 blocks apart). Jagged Peaks takes any climate (its
   own biomes are cold), Stony Peaks temperate land.
3. **Valleys = river valleys + glacial troughs.** The region's `rivers: valley` (width 220 / 300, floor 6 above the sea) lets the vanilla
   river branch cut gradual valleys through all three belts; the troughs are a U-curve on a warped noise (flat floor, steep sides) that fades
   out towards the rim so it never trenches the flat land round the massif. No new carver.
4. **Blocks.** Stony faces: stone, gravel and light-grey stained clay (`159:8`) bands; canyon bands: sandstone with `159:1`, `159:4`,
   `159:12` seams; ice caps use ice `79` (as the Grand Range does). Nothing new.
5. **Atoll = a rare variant of the ocean** (`parents: [0]`, odds 7, the mushroom-island mechanism), shaped by a curve on the interior distance
   of its cell; its rivers are `avoid` so no river strip crosses the lagoon. Sandstone Canyons are a desert variant with `canyon` rivers.
6. **Cave presets keep the vanilla caves** (rarer in the two simple ones) and place only gravel (simple) or sand / clay / gravel (rivers).
   Cathedral Halls is a recipe carver (a y-stretched ridge noise, Min with a region noise) plus rare shafts as light wells.
7. **The frozen test** now reports every missing row in one message (new presets' rows can be added from one run instead of one per run).
   `mc-world-studio --survey <preset> <seed>` prints a preset's places for a seed (headless) for the picture script and for players.
