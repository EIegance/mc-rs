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
3. **Valleys = river valleys in the meadow belt + glacial troughs.** First try: `rivers: valley` on the whole region. The Studio showed the
   massif flattened to the valley floor: the vanilla river web is dense (a river every 100-200 blocks) and a 220-block valley round each one
   covers everything. Now the peaks and the belt round them are `avoid` (as the Grand Range's peaks are) and only the meadow belt has rivers,
   in 160-block valleys; the troughs (a U-curve on a warped noise, flat floor, steep sides, fading out towards the rim) are the valleys of the
   upper belts. No new carver. Seen on the way (pre-existing, not fixed here): the Studio map shows scattered "River" cells inside `avoid`
   region biomes (the Grand Range's peaks have them too); worth a look by whoever owns the region layer.
4. **Blocks.** Stony faces: stone, gravel and light-grey stained clay (`159:8`) bands; canyon bands: sandstone with `159:1`, `159:4`,
   `159:12` seams; ice caps use ice `79` (as the Grand Range does). Nothing new.
5. **Atoll = a rare variant of the ocean** (`parents: [0]`, odds 7, the mushroom-island mechanism), shaped by a curve on the interior distance
   of its cell; its rivers are `avoid` so no river strip crosses the lagoon. Sandstone Canyons are a desert variant with `canyon` rivers.
6. **Cave presets keep the vanilla caves** (rarer in the two simple ones) and place only gravel (simple) or sand / clay / gravel (rivers).
   Cathedral Halls is a recipe carver (a y-stretched ridge noise, Min with a region noise) plus rare shafts as light wells.
7. **The frozen test** now reports every missing row in one message (three per line, so the 40-line test excerpt holds them all).
   `mc-world-studio --survey <preset> <seed>` prints a preset's places for a seed (headless): region centres are exact; a biome's "nearest
   cell" is the noise-biome grid's and lies up to ~100 blocks from the biome's block-level edge (the Studio map is the reference).
8. **Pictures.** `presets3_shots.py` runs `mc_serve` on a throw-away world with the preset and teleports the joined player from the server
   console (`tp`) to the eye of the shot (the pictures keep the HUD; a mountain needs about 2 minutes of chunk loading before the shot).
