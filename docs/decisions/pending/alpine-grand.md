# Alpine Tarns, the grand rework (alpine-grand)

User 2026-11-17: "1 or two large lakes (not stamps), a grand biome".

- Placement changed from a rare variant of extreme-hills cells (1 in 4, 256-block cells) to a **region** ("Alpine Tarns"): spacing 3072,
  chance 0.7, radius 380-520 (wobble 0.2), land share >= 0.8, any climate, rivers avoided. One bowl is 760-1040 blocks across.
  Climate Any (not Cold) keeps it findable; Cold is a one-word change if the user wants it only in cold places.
- The lake is the terrain: a curve on the region's radial distance (floor -36, water line at about radial 0.485, cliffs, shelf, rim +22 and
  ridged crags above it). A "Lake divide" curve (a ridge along the zero line of a 700-block warped noise, only inside radial 0.46) crosses
  the lake in some bowls: 1 lake, or 2 where it crosses. No stamped lakes (`place_lakes` off, WaterLake feature removed).
- Tiny shore pools (under 400 blocks, a few per bowl) are left; the probe allows pools up to 5 % of the lake area.
- Boulders: all three kinds on dry ground only (`ground_y` min sea+1 / +3 / +4).
- Test bed (`layers.test_bed`) has no region, so there the biome reads radial = 1 (a plain high rim land without a lake); the lake check is
  `the_alpine_tarns_region_holds_one_or_two_large_lakes` (real region, 4 seeds).
- Frozen: the origin rows of alpine-tarns are unchanged (no tarns at the origin); the place row is now `alpine-tarns+region` (7673bbd64efe2acd).
  Digest rows unchanged. No block/packet/format change: no COMPAT bump.
- The water colour (0x2FA7B5) shows as plain blue in the shots; not touched here.
