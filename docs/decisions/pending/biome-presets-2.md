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

## Compile / bless pass (coordinator agent)
- Compiled clean. One test fix: the preset test expected `max_height` 256; the vanilla height is 128 (the presets keep it).
- Tuned: Dune Sea oasis hollows are smaller (the curve's low end moved from -0.6 / -0.45 / -0.35 to -0.75 / -0.58 / -0.48; one seed made a lake over 40 % of a 192 x 192 area).
- New test `mc-core/tests/wild_presets_probe.rs`: a world made only of one biome (`layers.test_bed`), per preset: ground range, water share and surface levels, floating columns (none), bare stone share. `WILD_PROBE=1` prints the numbers, `WILD_SCAN=1` finds seeds that hold a biome cell.
  Numbers: Alpine Tarns water 3.6-54 % of the area (basins reach y 31-39, the lakes exist); Dune Sea oasis water 2-34 %; Terraced Hills 79-83 % of neighbouring columns share a height (steps; plateau modes y 72-80).
- `worldgen_frozen.txt` / `worldgen_digest.txt`: 8 presets x 3 seeds, plus place rows `<preset>+<biome>` (seed 0, Ice Needles seed 1) so the populated formations are pinned. Existing rows unchanged (diff shows additions only).
- Note: `level-seed=0` in server.properties means a random seed (vanilla); use seed 1 for pictures.
