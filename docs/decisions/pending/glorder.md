## D-pending: GLORDER (2026-11-11): particle / block-entity order and the underwater block outline

Parity fixes, no setting (`render_world`, `crates/client/src/game.rs`), both renderers (the Vulkan path records into the same frame in call order:
the native particle pass is an in-stream record at `flush`, so the one move fixes it too; no render-vk change).

1. `render_particles` now runs after the block entity loop (`GameRenderer.renderWorld`: `renderEntities` holds the tile entity loop, then
   `renderLit`, `Lighting.turnOff`, `setupFog`, `render`). The lights are off after `entity_render::end()` as they were before, so the lit
   layer still draws unlit (vanilla keeps them on there; not changed, no visible difference found).
2. The block outline under water (`submerged_in_water`, the viewpoint body) draws after the particles and before the translucent pass
   (`GameRenderer.java:873-882`); the other branch stays after the water. Not ported from the submerged branch: `hasNausea` gate (the port has none).

Scenes (new, compared with the original, goldens captured in the worktree overlay): `glorder_chest` (red wool crumbs in front of two chests),
`glorder_table` (enchanting glyphs in front of the book), `glorder_outline_water` (outline of a block above the surface from under water; new
world `water_shore` in `build_world.py`), `glorder_outline_dry` (control). GL after = 0 differing px against the original in all four; before:
4530 / 230 / 1330 / 0 px. Vulkan before/after differ by the same amounts, the remainder (<= 1.3 %, 88 px above 8 levels) is the Vulkan
renderer's own difference from GL.
