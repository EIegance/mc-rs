# WG-G1: ore curves across y + air-exposure multipliers (decisions, 2026-10-28)

Spec: `docs/extensions/worldgen/PLAN.md` section 13. Absent fields = today's behaviour exactly (vanilla hash `15e51225ee32624c`, frozen rows, oracle unchanged).

1. **Fields**: `OreSpec.curve: [{y, weight}]` (1..16 points, increasing y, flat beyond the ends, only meaningful inside the heights `dist` draws: linear
   `min..max-1`, triangular `min-max..min+max-2`) and `OreSpec.exposure {exposed, hidden, liquids_count=false}` (0..16 each, not both 0). Both skipped when
   absent, so existing documents hash as before. `OreSpec` is no longer `Copy`; `OreSpec::plain(..)` builds the old six-field ore.
2. **Height draw with a curve**: one `nextDouble` replaces the `nextInt` draws (inverse CDF over the integer layers).
3. **Exposure**: attempts = `count * max(exposed, hidden)`; a block is kept with `multiplier / max`. The chance of a block is a hash of the cell and ONE
   `nextLong` per vein (not a draw per visit): the overlapping ellipsoids of a vein visit a block several times, and per-visit draws made the
   effective keep chance too high (measured 0.59 instead of 0.5). Both multipliers equal draws nothing, so `1 / 1` generates exactly the plain world (tested).
4. **Exposed = air (id 0) on any of 6 sides, judged when the vein is placed.** Surface: after carving, in population (a few blocks are exposed later by
   springs and lakes: the measured exposed ratio of a x3 setting is ~2.3, tolerance in the test). Deep band: a pure function of the chunk, so a neighbour in
   another chunk is not looked at and counts as solid (the border faces of a chunk under-count exposure slightly; both sides agree on every cell).
   Liquids expose only with `liquids_count`. Rows under y 0 are never read by a surface vein.
5. **New deep defaults** live in `DeepConfig::balanced_ores()` (diamonds: size 7, 4 veins over -124..-60 = the density of the y 0..16 diamonds, exposed 1.5x,
   hidden 0.25x). `DeepConfig::default()` is NOT changed (its hash-strip and the frozen `deep` rows depend on it); the `tall-mountains` preset (the one
   deep-world preset) uses `balanced_ores()`, and the Deep ores page has a "Use the balanced ores" button. Existing worlds keep their stored config.
6. **Ore stats** definition: per layer, "per 1000 mined" = ore blocks per 1000 solid (non-air, non-liquid) blocks; "per 1000 cave-wall" = exposed ore blocks
   per 1000 solid blocks that touch air. Numbers for diamonds, seed 2026, 12 x 12 chunks, balanced deep config: surface y 5..16 0.841 mined / 0.885 wall;
   deep 0.178 mined (21 % of y 11) / 1.388 wall (1.57x). Cost: a few seconds on a worker thread.
7. Not done: no screenshot (local builds were banned mid-task); the UI is: per ore two check boxes "Rate across y" / "Air exposure", the rate chart (bars =
   share of veins per layer, draggable points, double-click adds/removes), point rows with reset, exposure rows with reset, and a collapsed "Ore stats"
   section under the ore list (ore, area, Run, summary table, per-layer chart, per-16-layers table).
