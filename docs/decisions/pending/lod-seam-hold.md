# LOD-SEAM-HOLD (branch lod-seam-hold)

- **F1 hold rule (`lod_ring::hold_cover`).** Ring off: the plan cover is no longer the whole window cut to the served radius but the square round the player that stops one
  chunk short of the first column whose real mesh is not complete (chunk loaded + `MeshQueue::column_compiled_to`). The plan drops only nodes wholly inside the cover, so the
  distant terrain stays resident under every column until its real mesh is there; the per-column mask still hides it where the real mesh is drawn. A whole window = the old cover
  (identical plan, no cost); a teleport = no cover until the player's own column is complete. `MC_LOD_HOLD=0` = the old cover and key (A/B switch, dev only).
  **Finding:** `served_radius` is 0 in single player (it is only measured for a server), so `cover_rect` was already `None` there: in SP the LOD is never dropped from the plan, and
  F1 of the audit exists only on a server (multiplayer / dedicated). The rule is tested (unit + property + plan-level test); no picture shows it: this PC meshes faster than
  chunks arrive and SP has no cover. Not verified on a real server.
- **F2 mask follows compiles.** `MeshQueue::compile_generation` (bumped by compiled / emptied / recycled / dropped sections) is in the cover key and the mask key: the mask is made
  again when a section compiles after the column's first mesh. A window of more than 4500 columns (RD 36+): at most every 4th tick for compile-only changes.
- **Found, not fixed (needs the renderer):** on a window shift / teleport the cover mask is built from the previous frame's window (the tick runs before `render_pass`
  re-centres the window), so for one frame the LOD is hidden over columns whose real meshes were just recycled: sky + garbage over up to 14 % of the picture on a 160-block
  teleport (shots `tp-teleport-jump-frame-hold*.png`, identical with the hold on and off). Fix idea: clip the mask to the window the renderer WILL have (it follows the camera in
  blocks, `sort_chunks_torus`: camera - 8), or build the mask from the renderer after `sort_chunks`.
- F9 (`light_changed` without the ring) left alone: a perf choice (re-notes chunks on every light change).
- COMPAT not bumped (no packet / format change).
