# biome-presets-3 (WG-PRESETS-E): hollow lands, three formation kinds, `carves`

Written without compiling (brief: code only). The coordinator compiles, tests and blesses.

## What was added
- Formation kinds (`mc-worldgen-config/src/formations.rs`, generator `mc-core/src/overworld/formations.rs`):
  `yardang` (wind-cut whaleback, `span` = length, one wind per definition), `crater` (cone with a bowl, `neck` = bowl share),
  `sinkhole` (the one kind that removes ground; `height` = depth, or the floor's y when absolute; `top` dresses the floor).
- Formation keys `pool` (0..=32) and `fluid` (`water` / `lava`): left out of the file and the hash at their defaults.
- `ExtraCarver::carves`: extra block ids a carver cuts besides stone / dirt / grass (at most 8; bedrock and fluids refused).
  Left out of the file while empty. No Studio control yet (file-only key).
- Six single-biome presets (`presets/hollows.rs`): cenote-jungle, hollow-hills, geyser-basin, windcut-steppe,
  crevasse-glacier, sunken-groves. Registry rows and `docs/ref/SETTINGS.md` regenerated.

## Decisions taken
1. The sinkhole is a formation, not a carver: a formation knows the ground at its centre (the density grid), a carver does not.
   It runs before the strata and the carvers, so caves join it afterwards.
2. Sinkhole rules: never under water (centre below the sea level is refused), a column with water at the sea level is left
   whole, bedrock and fluids are never changed, nothing below y 6. A river next to a hole can leave a standing wall of
   water (still water in the raw chunk), as vanilla ravines do.
3. A crater with a pool has a bowl exactly `pool + 1` deep, so the fluid fills it from the bottom to one block under the
   rim; the rim is 1.5 blocks thick at an exact radius (no wobble at the top), which is what seals it.
4. Lava vents (Geyser Basin) hold still lava in the open: it can light the few trees nearby, as a vanilla lava lake does.
5. `COMPAT` 38 -> 39: an older client cannot read a config with the new kinds / keys. Drop the bump if another branch
   in the same land already bumps.
6. `ENGINE_VERSION` is not bumped: no existing output changes (the new code is reached only by the new kinds / keys).

## For the coordinator
- `worldgen_frozen.txt` / `worldgen_digest.txt` need rows for the six presets (WORLDGEN_BLESS=1).
- `mc-core/tests/wg_form.rs`: the "every kind only fills air and water" walk now skips kinds that carve.
- Needs tuning in game: upland height of Sunken Groves (hollow floors are absolute y 66-69, grove line y 71), cheese
  frequency of Hollow Hills, crevasse frequency, yardang proportions.

## Compile / bless pass (coordinator agent, branch biome-presets-23 = biome-presets-2 + this)
- Compiled clean after the merge (only list counts changed: PRESETS 48, PLACE_PRESET_IDS 41). COMPAT stays 39 (the coordinator re-numbers at the integration).
- Probe (`mc-core/tests/wild_presets_probe.rs`, a forced-biome world): Cenote Jungle pools stand with their top block at y 45 (surface at y 46) in 0.7-1.8 % of the area; Sunken Groves hollows exist (6-10 % of columns at the floor level y 64-70, ponds at 64-65); Crevasse Glacier cuts down to y 10; nothing floats in any of the 14 presets.
- Frozen / digest rows and place rows added for the six presets (seed 0, Crevasse Glacier seed 1); existing rows unchanged.
