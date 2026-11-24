# lod-v2-6b: level crossfade on by default (V2-6 band, ported onto lod-fix-d)

Branch `lod-v2-6b` (from origin/main aa4311ef8). Replaces the shelved `lod-v2-6` (do not land that one).

Built
- The distance band that main already carried (opt-in, linear in d over [0.87, 1] ds) is now on by default: parent share `1 - smoothstep(1, E, e)`, `e = ds / d`
  (`look::dither_band`, `lod.wgsl dither_weight`), `E = cull::DITHER_E_MAX`. The cull's fade copies start at `1 / E` of ds (`cull::dither_start()`).
- TAAU interleave: `Frame.dither.w` = `fract(frame_index * 0.618..)` under TAAU (`LodRenderer::set_dither_frame`, `taau::frame_index`), 0 otherwise. Both
  partners read the same moved threshold: still complementary (CPU test with offsets and birth codes).
- One switch: the band belongs to the existing `lod_fade_in` option ("Fade-In", Graphics > Distant Terrain, default on, Live); off = hard switch and no birth
  fade (GPU test `the_fade_in_setting_off_is_a_no_op` extended). Tooltip names both. Dev A/B: `MC_LOD_BAND=0` (band off, birth fade kept), `MC_LOD_BAND=<e>`
  (band end in parent error, one build), `MC_LOD_DITHER=0` (both off).
- Birth fade, role word, SLOT_VERTICES, binof layout: main's (lod-fix-d), unchanged. The shelved branch's own birth fade is dropped.

Decisions
1. Folded into `lod_fade_in` instead of a sibling row (user rule "one switch"; both are the same dither machinery).
2. Band end E: see Evidence (chosen by the GPU budget of ~0.1 ms at RD 32).
3. Water keeps the hard switch (as before).

Shelved GPU-test crash (lavapipe SEGV)
- The two crashing tests (`the_gpu_walk_draws_the_references_fade_copies_and_child_roles`, `..._gives_a_young_group_its_birth_codes`) exercised the shelved
  branch's own birth fade (3-word node cells read by `group_code` 4x per walk step, the clock as raw u32 bits in a float lane `u.occ.z`, SLOT_VERTICES 8192).
  None of that is ported: main's lod-fix-d machinery (its own clock lane, SLOT_VERTICES 16384) runs the dither-on GPU walk test on lavapipe without a crash,
  and this branch runs the same tests with the band on by default (Evidence).
