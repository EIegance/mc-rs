# PAINTING-DARK: paintings under an overhang rendered black

Parity finding: PORT BUG, not a vanilla look. 1.6.4 `PaintingRenderer.renderPainting` calls `applyBrightness(painting, u, v)` for every 16 x 16
tile before it draws it: the cell is `floor(x)`, `floor(y + v / 16)`, `floor(z)` of the painting entity, moved along the wall by `u / 16`
(dir 2: +x, 1: -z, 0: -x, 3: +z), with `(u, v)` the tile centre in pixels from the painting's centre; the light is
`world.getLightColor(cell, 0)` set as the lightmap coordinate, vertex colour white. The painting entity sits 0.5625 in front of its wall block, so the
cell is the air in front of the wall (not the wall, not the block above).

Our `render_painting` / `render_custom_painting` did not call it: they drew with the light `render_entity_with` sets for any entity, the cell of
`Entity.getLightLevel` = `floor(y - yOffset + (maxY - minY) * 0.66)`. For a painting (yOffset 0, box 15/16 tall) that is about 0.62 above its centre: for a
1 tall painting the cell one above it, i.e. the overhang block itself (light 0). Taller paintings sampled one cell too high for the upper tiles and one
cell for the whole width.

Fix (no setting, it is the vanilla behaviour): `entity_render::painting_light_cell` + `apply_painting_brightness`, called per tile for vanilla paintings
and for the frame and the picture tiles of Custom Paintings (same tile grid). `View` got `light_at` (`World.getLightColor(x, y, z, 0)` of the cell; the dynamic
lights raise it as they raise an entity's). The horse screen's and the spawner display's View constructors give it a constant 0 (no paintings there).

Effect on the screen gate: scenes with paintings (`ents_paintings`, a world with a wall of paintings) are now lit per tile as the original: those scenes
compared with the original and should be closer, not further. Not re-run here (the coordinator's gate).

Evidence: before/after pictures of `painting_dark` (Rust-only scene, `tools/screens/scenes/painting_dark.txt`), see the report.
