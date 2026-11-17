# biome-presets-2: eight single-biome presets (WG-PRESETS-D)

Written code-only (no cargo run by the agent); the coordinator compiles, tests and blesses.

- New file `crates/mc-worldgen-config/src/presets/wilds.rs`: Alpine Tarns (user request: rocky alpine lakes), Maple Ridges, Terraced Hills,
  Red Arches, Basalt Shore, Fungal Hollow, Dune Sea, Ice Needles. Each is its own preset (one biome, id 40), listed in `PRESETS`,
  `PLACE_PRESET_IDS` and the registry's `WORLDGEN_PRESETS`; `docs/ref/SETTINGS.md` regenerated.
- Decision: one preset per biome and no combined "all eight" preset (the brief asked for single-biome presets; a bundle is one
  `wilds::add` loop if wanted, 8 biomes fit the 32 limit beside `more-biomes`).
- Decision: no new blocks. Basalt = black / grey stained clay (159:15 / 159:7), red rock = hardened clay (172) with stained clay seams,
  autumn = foliage colour on oak leaves (birch leaves have a fixed colour, so the amber birch wears oak leaves), palm = a jungle tree
  without vines. No COMPAT bump (no ids, packets or formats).
- Alpine Tarns water: the lakes are basins that drop from the high ground to below the sea level (the Highland Lochs method), plus the
  small vanilla lakes (`place_lakes` + a WaterLake rule) on the high ground. Lakes above the sea level need the pending per-biome lakes.
- Needs a bless by the coordinator: 8 new presets add rows to `mc-core/tests/data/worldgen_frozen.txt` (WORLDGEN_BLESS=1) and
  `worldgen_digest.txt` (WORLDGEN_DIGEST_BLESS=1); those two tests fail with "missing rows" until then.
- Not verified in game: the heights are estimates (base_height 0.8 for the tarns, 0.3 for the dunes / arches so that only the hollows
  reach the water line). If the tarn basins do not reach the water, deepen "Tarn basins" or lower `base_height`.
