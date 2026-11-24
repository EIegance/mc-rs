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
2. Band end E = 1.1 (start 0.909 ds): the widest band near the ~0.1 ms budget. 1.25 / 1.4 hide more pops but cost +0.30 ms+.
4. Verdict: NOT clearly visibly better at the budget (pops -16 %, a still frame looks the same). User call: keep 1.1, take 1.25 (+0.3 ms, -27 %), or shelve.
3. Water keeps the hard switch (as before).

Shelved GPU-test crash (lavapipe SEGV)
- The two crashing tests (`the_gpu_walk_draws_the_references_fade_copies_and_child_roles`, `..._gives_a_young_group_its_birth_codes`) exercised the shelved
  branch's own birth fade (3-word node cells read by `group_code` 4x per walk step, the clock as raw u32 bits in a float lane `u.occ.z`, SLOT_VERTICES 8192).
  None of that is ported: main's lod-fix-d machinery (its own clock lane, SLOT_VERTICES 16384) runs the dither-on GPU walk test on lavapipe without a crash,
  and this branch runs the same tests with the band on by default (Evidence).

Evidence (exe = this branch, one build, arms by MC_LOD_BAND; RTX 4060 Ti, low-power gate both arms)
- Slow flight (0.25 b/tick, y 200, pitch 12, RD 12, lod_distance 80, 1280x720, a picture every 2 ticks, 120 pictures, top 60 % of the picture), pop clusters
  (4-connected groups of >= 4 8x8 blocks whose mean steps >= 8 and stays): off 90 / 88 (two runs), e1.06 84, e1.1 75 (-16 %), e1.25 64 / 67 (-27 %), e1.4 75.
  Level-colour view (MC_LOD_DEBUG=1): the band is a dithered strip instead of a line (`shots/lod-v2-6b/d1-border-off-vs-on.png`), but band on adds skyline
  pops (level-2 fade copies stippling the silhouettes, rows 300-320): clusters off 22 / 23, e1.25 34, e1.4 49.
- GPU LOD pass, RD 32, 1920x1080, lod_distance 80, settled rounds r1 r2: forest off 1.219, e1.06 1.294 (+0.075), e1.1 1.346 (+0.127), e1.25 1.520 (+0.30, r1);
  plains off 1.137, e1.06 1.172 (+0.035), e1.1 1.208 (+0.071). Drawn quads forest 1.51M -> 1.59 / 1.65 / 1.79M: the cost is the fade copies (whole parent nodes).
- Cheaper band would need per-quad selection of the fade copy (the cull draws whole nodes); not built.
- Tests: render-vk `-k lod` on lavapipe (ovh) incl. the dither-on GPU walk tests: no SEGV.
