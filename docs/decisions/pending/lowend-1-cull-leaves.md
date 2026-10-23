## D-pending: LOWEND-1 cull_leaves, fancy leaf faces hidden inside the canopy (Off, or depth 1-4)

What: a Rust-only client extension (`ext_options` key `cull_leaves`, `leaf_cull.rs`), off by default. With fancy graphics a leaf face is not
meshed when the `depth` blocks in front of it, in its direction, are all leaves. Depth 1 is the CullLeaves mod (TeamMidnightDust: a leaf face is
skipped when the neighbour is a leaf); depth N is Cull Less Leaves (isXander, `CullLessLeaves.shouldCullSide`: `cull &= isLeaves(pos + normal * i)`
for `i = 1..=depth`, default depth 2, range 1-4), so the outer N-1 layers of a canopy keep the fancy look. Fast leaves are untouched (already
opaque-culled, and the mod itself uses depth 1 there).

Setting: one row "Cull Leaves: Off | 1 | 2 | 3 | 4" (Options > Extensions > Graphics, applies at once), file key `cull_leaves=off|1..4` in
`rust-extensions.txt`, flag `--cull-leaves`, variable `MC_CULL_LEAVES`, launcher Extensions page (Graphics group) combo box, `Settings.cull_leaves`
(serde default 0). Live: `Live::CullLeaves` -> `leaf_cull::set_depth` bumps a generation; `Game::reload_renderers` (each tick) sees it and calls
`rebuild_chunks` (all sections dirty, mesh_ahead cleared), the same path as `slab_shading_fix`. The mesher reads the depth once per
`BlockRenderer::new` (`cull_leaves` field), in `should_render_face` case 18; GL and Vulkan share it.

Left out on purpose: the mods' extras. Cull Less Leaves' `randomRejection` (default 0.2, a position-seeded random cull of inner leaves) and the
`forceHideInnerLeaves` resource-pack mode of CullLeaves are not ported: depth N would stop meaning "N leaf blocks in a row". Neither is needed
for the saving.

Known limitation (shared with the mods): a block change reflags only the neighbouring sections, so a canopy edit more than one block inside a
section border does not remesh the section next door, whose culling at depth 2-4 reads up to 4 blocks across the border. The stale faces
fix themselves at the next remesh of that section.

Alternatives: a boolean plus a separate depth slider (rejected: one row "Off, 1-4" is what was asked and what the Mipmaps row does); a Rust
Graphics (gfx_options) key (rejected: the Extensions screens/file are where the recent client extensions live and the launcher already writes
that file).

Evidence:
- Off is byte-identical to main: hash of every mesh (all layers' words + counts) of the forest, jungle and plains bench worlds (17x17 columns,
  3600 sections each, fancy and fast), main 71377115 vs this branch with the option off: six equal hashes (forest fancy 92f1b4b14a4e777e, jungle
  fancy e320bbd5a5128033, plains fancy 97d998170a5e0c33, fast cbc6262eb9766742 / 9d53225b21bcef3a / 93b815d798d94163).
- `leaf_cull` unit tests: a 5-cube of leaves meshes to 750 / 150 / 300 / 450 / 600 faces at off / 1 / 2 / 3 / 4; a canopy with a log stem, a
  cavity and a one-block branch equals a brute-force count at every depth; a cube over a section and chunk corner equals it too; fast graphics
  meshes are identical at every depth.
- Forest bench world (fancy, AO max, 3600 sections, best of 5): quads 692089 / 555726 / 603350 / 634468 / 657075 (100 / 80.3 / 87.2 / 91.7 /
  94.9 %), vertex bytes the same ratios; jungle 843748 / 597754 / 693830 / 753450 / 790295 (100 / 70.8 / 82.2 / 89.3 / 93.7 %). Compile time
  614 -> 586 ms (95.5 %) at depth 1 in the forest, 628 -> 577 ms (91.9 %) in the jungle: the win is mostly the GPU's, not the mesher's.
