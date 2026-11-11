# frames-illum (ITEM-FRAME-CULL, ILLUM-EDGES; user 2026-11-10)

## ITEM-FRAME-CULL
- Cause: `Culler::is_drawn` tested the entity's collision box with the frustum. An item frame's box is 9 sixteenths
  (`HangingEntity.width_px`), what it draws (12-sixteenth boards, map sheet, 3D block item) is bigger, so near the screen edge
  the frame vanished while part of it showed. Vanilla 1.6.4 does the same.
- Fix: `entity_cull::view_box` tests an item frame by the block cell it is drawn in (0.6 round the cell's middle across the wall,
  wall plane out 0.4), united with its own box. Paintings (and custom paintings) are drawn inside their box: unchanged. Leash knots
  unchanged (the model is inside the box).
- Decision: no setting. It only keeps a frame drawn longer while pixels of it are in view (the picture never differs from "never
  culled"); a switch would only bring the bug back. Cost: one box per frame instead of the collision box.

## ILLUM-EDGES
- Cause: `terrain.wgsl` raised the block light per VERTEX (`dyn_block_light`: max of the own light and `(level - distance) * 16`,
  the cone's smoothstep edge) and interpolated it over the two triangles of each face. The cone edge, the distance falloff and the
  max with the vertices' own (smooth-lit) light are not linear over a 1x1 face, so the split triangle showed.
- Fix: the vertex shader hands over the camera-relative position (`rel`) and the section's light mask word (flat); the fragment
  shader (`dyn_light`) works the level out per pixel. Sections no light touches have mask 0 and pay one flat branch. The vertex
  loop is gone (4 vertices per face instead of the pixels: cheaper there, dearer per lit pixel).
- `MC_GFX_DYN_PROBE=cone:<1..3>` is a new test hook (a helmet cone at the camera) for the `illum_edges_*` scenes.
- Open: look differs slightly from before (rounder falloff, as intended). No setting (a bug fix of a non-vanilla extension).
