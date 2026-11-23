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
- **F3 (found by the rig, fixed): the mask lagged the renderer by one frame.** The tick that makes the cover mask runs before `render_pass` places the window round the camera, so the
  mask hid the distant terrain over columns whose meshes the frame then freed: on a 160-block teleport 134 000 px (14 %) of sky + garbage for one frame, a thin strip on every
  window step. `lod_ring::shared_window` predicts the window the frame will have (`sortChunks`: origins in `[c0 - 8n, c0 + 8n)`, c0 = camera block - 8; +-1 block tolerance) and
  the mask / plan cover use the columns both windows share. Rig `tools/scripts/lodhold_rig.py`, scene `tp` (bench key `jump_at/jump_dx`): clear-colour pixels in the jump frame
  134 148 (`MC_LOD_HOLD=0`) -> 0. Shots `U:/mcwt/reports/lod-seam-hold-shots/teleport-jump-frame-{BEFORE,AFTER}*.png`.
- F9 (`light_changed` without the ring) left alone: a perf choice (re-notes chunks on every light change).
- COMPAT not bumped (no packet / format change).
