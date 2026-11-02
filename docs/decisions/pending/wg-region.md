# WG-REGION decisions (regions, shore variants, region / ocean-distance masks, per-biome river handling)

Plan: `docs/extensions/worldgen/PRESETS-2.md` 3.1, 3.3, slice 5, section 9 (rarity configurable, plan rates as defaults). Defaults used unless the user says otherwise.

1. **Config keys** (all on `layers`, all skipped in the file and the hash while empty): `regions` (<= 12), `shore_variants` (<= 8), `biome_rivers` (<= 32).
   The regions' `keep_rivers` bool of the plan is replaced by the user's `rivers` option (`normal` default = vanilla, `avoid`, `valley`, `canyon`)
   with optional `river_width` / `river_depth`; the same option per biome in `biome_rivers` (any vanilla id or surface biome).
2. **Placement**: the footprint (radius x (1 + wobble), the long axis of an ellipse / ridge) must fit its lattice cell (spacing >= 2 x extent, a validator
   error otherwise), so a position belongs to at most one candidate per definition. Earlier definitions win where footprints overlap.
   `not_within` is centre distance minus both extents. The land / climate tests sample a private regionless copy of the biome stack (cold = ids
   5, 10-13, 19). Default rate: spacing 4096, chance 0.25 (one per about 65 km2); presets in `REGION_RARITY_PRESETS` (20 / 30 / 65 / 150 / 400 km2).
3. **Layer**: `Kind::Region` sits after Smooth, right before the ocean / river mixer. Ocean (0, 10, 24), river and mushroom cells are never replaced
   (a region has no ocean of its own). The validator refuses ocean, river and mushroom ids inside a region or as a shore variant.
4. **`avoid`**: for a biome its id joins the mixer's keep list (like the ocean-parent variants); for a region the layer flags its cells (bit 16) and
   the mixer strips the flag, so the region's vanilla ids elsewhere keep their rivers. Frozen ocean cells (10, which the vanilla mixer lets rivers
   cut) are flagged too. Rivers end at the edge; they are not re-routed.
5. **`valley` / `canyon`**: a column pass after the shaping terms. The river distance is the WG-SURF2 `river` field (7 + 11) on the cell grid; the
   ground height `h0` of a column is lerped towards a floor (`sea_level + depth`; valley default +2, canyon -8) by `smoothstep(d / width)` (valley
   width 192, canyon 16), weighted by the share of the 5 x 5 blend kernel that belongs to the biome / region (so a biome edge has no step), and the
   roughness falls to 30 % at the river (a lower centre alone would leave the crests as tall). Beyond `width` nothing changes, bit for bit.
   Region beats biome. Only land cells of the styled biome change; the river layer is not touched. At most 12 distinct styles per world.
6. **Interiors**: Voronoi (jittered points in the footprint), rings (radial, optional wobble), ridge (signed distance bands, pointed ends by
   `taper`), stack (a private layer stack seeded by the region, region-relative cell coordinates). `beta` is slice 11 and is not in the enum yet.
   `edge_biome` is a ring along the edge, drawn before the interior.
7. **Layer masks / curve inputs**: `ocean_distance` (min / max / fade) and `region` (`radial|edge|axis|along|inside`, `"2:edge"` = definition 2
   only) are live; they compile to new graph nodes `ocean_distance` and `region_field`. They are not position-only, so a slope mask over them is
   refused. Outside every region: radial 1, the rest 0. The `biome` mask stays reserved.
8. **Shore variants**: after the last zoom, before Smooth. Cells of `replaces` (default beach 16) or `parents` within a per-stretch width (drawn from
   `width` by a second noise) of the ocean, where the stretch noise exceeds `threshold`; the strip narrows by `smoothstep((n - threshold) / taper)`
   so a cliff ends in a beach. Distances come from the exact Felzenszwalb field of the SURF2 slice over a window with a margin (chunk independent).
   The cliff height itself is the variant biome's own terrain layers (masked by `ocean_distance`); no new terrain knob.
9. **Studio**: the Placement section of the surface page gets Regions (with the rarity simulator: promised vs simulated per 100 km2 for seed 0, mean
   distance to the nearest, the nearest to the origin), Shore variants and River handling per biome. `model::set` now creates a missing last key of
   an object (the new lists are not in the vanilla document).
10. No `mc_update::COMPAT` bump: no block, item, packet or world format change (chunks are ordinary chunks; the new keys are in worldgen configs
    that no shipped preset uses yet; an older build refuses a document with the new keys).
