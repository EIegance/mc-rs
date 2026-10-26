# SOD-9: entities and block entities in sections the section graph did not reach (entity_graph_cull)

- **Setting.** New registry row `entity_graph_cull` (Performance, default on, Live, env `MC_GFX_ENTITY_GRAPH_CULL`). It is independent of
  `occlusion_culling` (C1): the query exists when either is on; the graph rule is asked first, then C1's line of sight. It does nothing while
  the section graph (`section_graph` / `section_graph_gl`) is off or has no walk that holds for the frame.
- **Rule.** A judged object (`occlusion::entity_bounds` kinds: non-dragon path mobs and bats; chests, ender chests, signs, skulls) is drawn dry when
  every section its (already inflated) bounds touch has `Done::touched == false` in the frame's walk. A section outside the render window, a box that
  leaves y 0..255, a non-finite or huge box, and a frame without a walk (`walk.used` false: first frames, anaglyph, the graph worker not done) keep
  drawing. `set_graph_view` clears `walk.used` each frame so a stale walk is never used by the entity passes (they run after terrain pass 0).
- **Exemptions = C1's.** Only the kinds C1 already judges are tested; the dragon, items, falling blocks, item frames, paintings, leashes, fishing
  lines, beacon beams and the player's own body are not judged (they were never dried). Items / villagers / other model kinds could be added to the
  eligible list later; that is a C1 change, not SOD-9's.
- **Spill is not used.** `graph_drawn` (terrain) also counts the sections a neighbour's geometry spills into; an entity is not terrain geometry, so
  the plain `touched` flag is used.
- **Gate.** `MC_GFX_DIFF=entity_graph_cull:N:seed[:r[:v]]` (`tools/scripts/entity_graph_diff.py`, C1 off so only the graph hides things):
  0 differences over 2000 random cameras on occl_zoo, occl_zoo2, occl_caves, occl_chests, occl_corner, occl_window, occl_open, occl_zoo_open (both
  radii tried), and 500 on OpenGL. `sod9_village` (Rust-only scene on sg_village's saved world, 80 passive mobs): 1 to 2 of 2000 cameras differ by ONE pixel, at
  other cameras each run; the same noise (5 of 2000, same pixel at camera 884) appears when `occlusion_culling` is toggled with nothing hidden, so it is not
  the rule (a mesh/animation change between the two frames of a pair). Not a gate scene.
- **Perf (1280x720, 5 interleaved rounds, medians, `entity_graph_bench.py`).** C1 on: occl_caves entities span 0.504 -> 0.395 ms, cpu 0.729 -> 0.598;
  occl_zoo2 0.217 -> 0.181 ms. C1 off: occl_caves 0.371 -> 0.333. Village (everything visible): no change. GPU ms unchanged within noise (0.046 / 0.083).
