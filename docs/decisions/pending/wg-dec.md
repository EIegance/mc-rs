# WG-DEC: decimal values for world gen settings (decisions)

Code: `mc-worldgen-config/src/decimal.rs` (types, serde, PickTable), `mc-core/src/gen_draw.rs` (the draws), studio `Kind::Dec`.

1. **Storage:** the fields are plain `f64` with `#[serde(with = "decimal::num")]`: a whole value is written as an integer, any
   int or float is read. Canonical JSON, the vanilla hash `15e51225ee32624c`, existing packs / world versions / stamps are unchanged
   (tests: `decimal_fields_print_whole_values_as_integers`, `vanilla_hash_is_pinned`).
2. **Biome weights (`layers.biome_table`)**: `(id, f64)`. All weights whole: the old expanded table, `table[nextInt(sum)]` (identical
   to before, also for weights like 2). Otherwise weights of 0 are dropped; all remaining equal (e.g. all 0.5): `table[nextInt(n)]`,
   the vanilla draw; unequal: cumulative weight in units of 0.0001, `nextInt(total units)`. A nonzero weight must be >= 0.0001.
   Max weight/sum unchanged (sum <= 100000). One draw per pick in every case.
3. **Counts per chunk** (tree/flower/grass/... attempts, ore veins, dungeons, springs, silverfish, jungle vines, emerald base, sugar
   cane extra): `n + f` = `n`, plus one with probability `f`, drawn as `nextInt(2^20) < f * 2^20` once before the loop, only when `f > 0`.
   Whole counts draw nothing extra. Negative counts stay "none" (-999 + 0.5 is still none). Tree count: the fractional roll comes
   before the existing extra-tree chance draw.
4. **Chances "1 in N"** (island/snowy/mushroom/hills layers, cave rarity + room, ravine rarity, lake chances, extra tree, second
   flower, pumpkin, mushrooms, desert well, deep lava lake): whole N = `nextInt(N) == 0` as before; fractional N =
   `nextInt(2^20) < 2^20 / N` (layers: the layer's own `nextInt`). Range unchanged (>= 1; caves/ravines <= 100000, others <= 1000000).
   `deep.lava_lake_chance` keeps 0 = none.
5. **Stay integers:** zoom counts, y levels and ranges, block ids, vein sizes (the vein algorithm needs an int), patch sizes,
   `count_max`, `extra_tunnels`, `emerald_extra`, y spans/offsets, spawn weights/min/max of band biomes, structure distances/gaps,
   stronghold count, `bedrock_thickness`, the spring/lake height spans. Already floats (unchanged): `mineshaft_chance`, terrain numbers.
6. **Band biomes (WG-E1):** the band decorator counts are decimal (same type) but only gate a feature in the band (`> 0`); the number
   of attempts is the surrounding biome's.
7. **World Studio:** `Kind::Dec { lo, hi, step }` controls (drag step 0.05 for weights/counts, 0.1 for chances, 4 decimals), whole
   values are stored as integers so "changed" and Reset compare right; the rarity % and total use the decimal weights; tooltips say
   what a decimal means. Exactness fuzz draws a third of the decimal fields with a fraction (300 cases: 0 mismatches).
8. Fixed-point resolution: 1/2^20 (~1e-6) for counts and chances; a count's fraction is therefore exact to about six digits.
