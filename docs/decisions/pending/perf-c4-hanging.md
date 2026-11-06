# C4: item frames and paintings skipped when hidden

- **No registry row.** Shares PERF-ENT-FARM's switch (env `MC_ENTITY_SKIP`, default on with the perf layer, off in the faithful build;
  `set_skip_suspended` for the differential gate, which draws the hanging entities whole instead of skipping them: they have no dry draw).
- **Skip-safe:** painting, custom painting, item frame with no item or an item without glint, not a filled map, not translucent
  (stained glass / panes), the entity not burning. Not skipped: the lead knot (leaves face culling off), maps, enchanted items,
  glass (their renderers leave blend / texture-matrix state). `MC_LEAK_AUDIT=1` on occl_hang / frames_partial: no leak line for any of them.
- **Hidden = the existing proof** (`Query::proof`) on `hanging_bounds`: the entity box (and the previous position once it has ticked)
  inflated by 0.6 on every side (the item reaches 0.3 off the wall, the sprite / map sheet 0.55 wide). A hanging entity has no model
  parts, so the verdict proves its own bounds directly (the model-part rule that mobs go through first does not exist for it). The wall
  side needs no plane test of its own: from behind, the wall block's camera-side face is the occluder and the proof is exact; a back-facing
  plane test would be wrong for slabs, glass and fences (solid material, see-through).
- **Render distance rules unchanged** (`entity_cull`: item frame `16 * 64`, painting by size); the skip runs after them.
- **Not done: static draw cache (c).** The draw is cheap against the proof now (about 3 us per frame / painting); a cache keyed by item,
  rotation, light and dynamic light would add invalidation risk for under 0.1 ms in a 53-frame base. Left for a record that names it.
- Flight recorder: columns `hang_drawn` / `hang_skipped` (stage counts) and frame-log counts `#hang_drawn` / `#hang_skipped`.
- Gate: `entity_skip_diff.py` on the new Rust-only scene `occl_hang` (104 frames / paintings on both faces and both ends of occl's wall A,
  item kinds: empty, block, sprite, rotated, map).
