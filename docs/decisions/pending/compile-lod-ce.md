# compile-lod-ce: lod-fix-c + lod-fix-e merged, compiled and tested on the VM
- Merge of lod-fix-c (edcfb82fd) and lod-fix-e (4aeeed3d1); both compiled as written (render-vk `lod` tests: 114 passed on civo).
- lod-fix-c risk fixed: evicting a section's side (AO) data no longer reuses the range at once. `evict_side` frees it with `free_after` (the same hold-back as every other
  LOD free, `FRAMES_IN_FLIGHT`), the evicting upload goes without side data for the moment and its occupancy waits in `side_wait` (a boxed copy, one per eviction);
  `fill_side_waiting` (after `release_upto` each frame) gives it a range when one has retired and patches the entry's side word (also a queued upload's); gives up after
  `SIDE_WAIT_SERIALS` (10 frames: counted in `side_dropped`). A removed / replaced section drops its waiter. Net: a victim or a newcomer shows no AO for a few frames on a
  far coarse / just-arrived section, never the AO of another section.
- Checked: the WGSL cull uniform's pad words are `cam_floor.w` (word 27) and `cam_frac.w` (word 31); Rust writes the offset bits there (test `the_walk_offset_travels_in_the_pad_words_and_nothing_else_moves`).
- No format / packet change: `mc_update::COMPAT` untouched.
