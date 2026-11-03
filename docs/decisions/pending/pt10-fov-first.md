# pt10-fov-first (in-view sections first during a fill)
- Cause found: `MeshQueue::cull` retests a section whose flag says visible only every 16th frame, and a new section starts "visible",
  so a column that just arrived counted as in view for up to 16 frames; with the fill budget it was usually compiled in that window.
  A turn mid-fill had the same lag (formerly seen sections stayed "visible").
- Fix: `MeshQueue::set_pending_cull(true)` (game: `start_fill_gate`, perf layer on): sections never compiled are culled every frame
  (`cull` and `cull_classified`). Only the sort flag changes, never which sections are compiled; off = vanilla's cull. No setting.
- `fill_budget::invisible_spent_out`: the out-of-view share (35 % of the budget) now counts the time of groups with nothing in view,
  not time since the loop started, so it is really the leftover.
- Not changed (checked): decode thread is FIFO by packet (order must stay for block changes; decode is off-frame), column insertion is
  1 ms/frame in packet order (server sends nearest-first, not view-first; a view-aware server order would need yaw in the send sort),
  uploads follow pick order (Vulkan staging 64 MB/frame), mesh-ahead guesses are `likely_next` (visible first). Sections within 16 blocks
  are still all compiled in a call (vanilla `compileChunks`), also out-of-view ones: at most ~27, left as is.
- "Graph-visible" (section_graph) needs meshes, so unmeshed sections use the frustum only.
