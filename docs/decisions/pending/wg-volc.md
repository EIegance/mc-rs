# WG-VOLC decisions (slice 10 of PRESETS-2, section 3.6)

- **Cone = a graph node.** `LayerKind::Cone(ConeSpec)` compiles to the new `NodeKind::Cone` (params = the spec), run by `Op::Cone` in
  `graph_terrain.rs`. It reads, per column, the offset from the centre of the region the column lies in and the region's two draws
  (`RegionCol.rel / u / key`), so it needs no new field type. Height is in real blocks over the ground, passed through the stretched world the
  way the interior rise does. `region: 0` = whichever region the column lies in.
- **Radius and height come from the region.** `u[0]` is the region's own size fraction (the draw that picks its radius between its
  `radius[0..1]`), `u[1]` is a second hash of the region; the cone's foot radius and rim height are `lerp(range, u)`. A big region grows a big
  volcano, so the preset's `radius [190,280]` and region `[480,700]` x ring 0.42 line up (the cone ends where the volcano ring ends).
- **Profile**: outside the crater `h = H * ((1 - r/R) / (1 - rc/R))^p` (the rim is the highest ring and its height is exactly `H`; p > 1 eases
  into the plain, no spike); inside, a parabolic bowl from `H - depth` at the centre up to `H` at `rc`. Gullies are `cos(n * angle)^2` grooves
  fading in from the rim and out to the foot; `roughness` bends the footprint with a periodic ring noise. All pure hashes, no `Random`.
- **Cavity = an extra carver kind** (`ExtraKind::Cavity`, `ExtraCarver.cavity`). It has no starts: a function of the position and of the
  regions near the chunk. The carve functions get `&[RegionAnchor]` (`carve_chunk_anchored`; the old entry points pass none), computed by
  `OverworldGenerator::cavity_anchors` from the region set (pure: any chunk order or window gives the same anchors). The Studio's cave-only
  rerun (gen3d) passes them too. `min_y` = the bottom of the hollow, `max_y` = the highest row it may open.
- **The cavity repeats the cone's numbers** (`cavity.cone`) because a carver only sees the carver config; it needs the crater floor and the
  outer slope. The Studio shows them on the hollow; keep them equal to the Cone layer. `ground_y` (default 64) is the ground the cone rises
  from: the hollow's top is `ground_y + rim - crater depth`, and the shaft is opened 14 blocks past the bowl floor, so a ground a few
  blocks higher than `ground_y` still opens. The validator checks the pieces it can (rim under the world, ledge room above the lava, the
  opening narrower than the crater, `max_y` over the highest rim, region exists, not in the deep band) but not that the two cones are equal.
- **Shape**: bell (flat-floored chamber at 60 % of the widest radius, widest at 30 % of the height, narrowing to the opening radius at the
  crater floor, a straight shaft up through the bowl), wall noise from a ring noise and a 3D value noise, never nearer than
  `wall_min + slack` (gullies + lopsided foot) to the outside. Ledges: 3-5 shelves between `lava + 11` and `crater floor - 9`, annular, gaps by ring
  noise, stone with a grass top over dirt (`ledges.soil`). Lava: the bottom `lava.level` rows (default 6), 1 in 3 of the cells touching wall or
  floor obsidian. Everything lies at least `LEDGE_LAVA_GAP` = 10 under any grass, so nothing flammable is near the lava; the decoration rules
  still carry `lava_gap` (10) for tall grass and trees on `place: cave_floor`.
- **Ledge life** is decoration of the band biome the carver gives its cells (`band_biome`): grass, flowers, small trees with `place: cave_floor`
  (WG-TREES) in that biome. `region_core` of the spec is not needed (the band biome is the hollow). Preset wiring is slice 12.
- **Fertile ring** = the region's outer `Rings` band biome (`volcanic_lowlands`) with denser grass / flowers / trees in its decorator; no new
  decoration code (the density masks of WG-TREES are noise masks, and the ring is already a biome). Slice 12 writes the biome.
- **"Stone above height X"** = an ordinary WG-SURF2 surface rule (`min_y`, optional `y_jitter` / `y_blend`) on the volcano biome; tested.
- **No `mc_update::COMPAT` bump**: no block, item, packet or world format change (config keys only; a hollow places ids 1, 2, 3, 10, 49).
- Studio: the Layers panel add menu has "Volcano cone" with its rows; the Caves page has "Volcano hollow" (not offered for the deep band).
  `exactness_fuzz` and the "add every kind" Studio tests skip the hollow (it needs a tall world and a region; tests/wg_volc.rs covers it).
