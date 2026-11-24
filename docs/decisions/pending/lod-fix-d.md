# lod-fix-d: LOD birth fade (P19-7 (2))

Branch `lod-fix-d`. A node group that becomes ready no longer appears at once: it fades in over 400 ms (hashed 8x8 Bayer dither over view-direction cells,
the V2 thin-dither pattern, so it is fixed to the world and costs no blending). Opaque layer only.

How
- `NodeSet` cells have a third word, the node's ready time (ms, renderer clock; `insert_at`, kept while the node stays in the set). 12 bytes a cell on the GPU.
- Group = the 4 children of a parent; its age is the youngest child's (they become visible together, when the last one arrives). Birth code 0..15 =
  `ceil(15 * (1 - age / 400 ms))`.
- Stand-in case: while the group is young the parent stays drawn (`ROLE_FADE`, as the V2 band's fade copy) and keeps the pixels with threshold < code/15; the
  children (`ROLE_CHILD`) keep the rest. Same threshold both sides: the pair covers every pixel, the old node stays until the new one has grown in.
- No stand-in (parent not ready / hidden as too coarse / top level / a sibling missing): the node fades in from the background by its OWN age (`ROLE_BIRTH`).
  A stand-in never fades in itself (it starts whole): found by the random no-hole test (chain of three levels).
- A node hidden as `too_coarse` (the near ring's "hidden until detailed" rule) never appears as a stand-in: found on the PC (a teleport showed ghost terrain
  that faded out); the codes of such a parent are 0.
- Role word is 11 bits (3 role bits + two 4-bit codes) in `firstVertex` (`SLOT_VERTICES` 16384) and in `binof` (key 10 | mask 11 | role 11 bits).
- Setting `lod_fade` (Graphics, Distant Terrain, "Terrain Fade-In", default on, Live, needs `lod`; LOD-FADE-ONE: the former second row `lod_fade_in` is dropped (a saved value is ignored) and this one row, which used to do nothing, is the working switch; off = renderer gate `set_birth_fade(false)`, pixel-identical to the old walk: test `the_fade_in_setting_off_is_a_no_op`). Also `MC_LOD_BIRTH=0` (or `=<ms>`) in the client environment for A/B; `MC_LOD_DITHER=0` (hard switch) also turns it off. The V2 distance
  band stays shelved (`MC_LOD_DITHER` unset): the birth fade runs without it.

Decisions
1. On by default (the user asked for blending), behind the setting above.
2. Known short double: a stand-in and descendants two levels below can both draw a few pixels for <= 0.4 s when the deeper group arrived first (no hole).
3. Water layer keeps the hard switch (alpha pass; same as the V2 band).
4. Coarsening (children evicted, parent drawn again) and distance-driven switches are not faded here (hysteresis is package C, the V2 band is shelved).
5. Not bumped: `mc_update::COMPAT` (no packet / id / world format change).

Tests: `lod::cull::tests` birth_* / a_group_that_* / a_node_with_* / nothing_that_was_drawn_* (random cameras and ages: coverage never drops below the
grown-in walk), `tests/lod.rs` GPU walk vs reference with birth codes, look.rs shader-text mirror checks.
