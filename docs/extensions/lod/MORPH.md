# LOD v2: level morph, "gradual tiers" (branch `lod-next`, on `lod-forest`)

> **V2-4 note (2026-11-20):** superseded for sections that carry a fill plane: the coarse tops now lie at the mean ground and the morph is off unless `MC_LOD_MORPH=1` (`docs/decisions/pending/lod-v2-4.md`).

Playtest notes L6 ("gradual tiers between near and far LODs") and the geometry half of L11 ("sudden steps"). User answer, V2-PLAN round 2:
"Level transitions: morphing columns (T1) + thin dither for walls/trees only". Written 2026-11-17 as code only: **nothing here was compiled or run.**

## Why this one
Open LOD look items after the seam fixes (done) and forests / grain (`lod-forest`): L5 zoom detail, L6 tiers, L7 GPU mesher, L11 shading steps.
- L6 is seen in every frame of normal play: the line where level L hands over to L + 1 crosses the whole view, and the land jumps up there (the mip
  rounds the ground up, V2-PLAN diagnosis L6 (a)); walking moves the line, so the jump is also a pop. L5 needs a zoom, L7 is load time, not look.
- T1 was planned behind FORMAT 4 (fill plane). This slice gets the continuity **without a format change**: the target of the morph is the parent's top as
  the mip makes it today, and that is computable from the child section alone. The fill plane (surface-true tops) later only changes where the target is.
- L11's shading half (light per quad, AO beyond level 2) needs T3 bricks: too big for one slice; the AO maths is already mean-preserving across levels.

## What changes on screen
Before: at the hand-over distance the ground steps up by up to one voxel of the finer level (more under overhangs) along a line; terraces and shores
change shape there, and the line moves with the player. After: inside a band in front of the line every column top of the finer level slides up to
where the coarser level will draw it, so at the line both levels draw the same tops: no step, no pop when the line moves. Steady state at 1080p / 70
degrees / 2 px: level 0 moves between 430 and 540 blocks (Chebyshev), level 1 between 860 and 1080, and so on; a top moves at most ~0.01 px per block
walked. Only tops move: walls, tree trunks and canopies (leaves are not opaque) keep the hard switch; the thin dither (below, branch `lod-dither`)
cross-fades them.

## Design
- **Rise** (`crates/mc-lod/src/morph.rs`): for every column top (opaque voxel, non-opaque above) the voxels between its top and the parent level's top
  over that column, 0..=3. The 2 x 2 x 2 groups above the top are reduced with the mip's own `reduce_group_level` (so water groups, leaf groups stay
  open exactly as in the mip); two groups at most. Groups never cross a section: the section + its up neighbour are enough, no parent is read
  (V2-2's "leaves before ancestors" holds).
- **Quad** (no new bits): the biome byte of word 1 (0 on every face since LK-4, `0xFE` = skirt). `0xF0 | rise`: up face and side faces of a top.
  `0xE0 | bottom << 2 | top`: a **morph wall**: between two tops of equal height whose rises differ there is no face; the higher riser gets a side face
  of no height above its voxel (`morph_walls` in `mesh.rs`), stretched by the shader from `1 + m * bottom` to `1 + m * top`. Walls follow the quads of
  their direction, so the solid list stays sorted by face (the renderer's `face_starts` / `face_runs` need that).
- **Mesher entry**: `mesh_section_morph` (= `mesh_section_cut` + the above). `mesh_section` / `mesh_section_cut` are unchanged. A section whose
  tops do not rise meshes bit for bit as before.
- **Weight** (`lod.wgsl` `morph_weight`, mirror `lod/look.rs` `morph_weight`): `ds = 2 * voxel / sel`, `sel` = the cull's quality / focal.
  `m = min(band, guard)`, both linear clamps: band = Chebyshev distance from `start * ds` to `0.70 * ds`, `start = min(0.5 + 16 sqrt(2) sel, 0.66)`
  (0.559 at 2 px); guard = 16..32 blocks outside the square of the real chunks. Why these numbers: a parent is drawn only beyond `ds` (Euclidean)
  = beyond `0.707 ds` Chebyshev, so `m = 1` there; a node beside finer land has its border within `ds / 2` + one node diagonal, so `m = 0` there.
  Linear in the Chebyshev distance = affine along every (axis-aligned) quad edge: no T-junction cracks (LOD-TECH-HARDENED T1 fix 1). The top level
  never moves. `m = 0` puts every vertex where it was and makes the walls degenerate.
- **Uniform**: `Frame.morph` (sel, top voxel, start, on) and `Frame.cover` (the real square relative to the camera) appended after the fog curve:
  `UNIFORM_SIZE` + 32 (9648 <= the 9728 stride). `uniform_bytes_look` keeps its signature (lanes off); the pass calls `uniform_bytes_morph`.
- **Switch**: none (V2-PLAN "no new switch for the look work"); it is part of `lod`. `MC_LOD_MORPH=0` = plain meshes + lanes off (A/B on one build).

## Format
**No FORMAT, SAMPLER_VERSION, COMPAT or packet change.** Meshes are built in memory; caches stay valid. Only the pass' uniform block grows.

## Complete vs skeleton
Complete as written (uncompiled): the rise + bytes + walls in `mc-lod` with unit tests, the shader's vertex morph and the fragment guards (biome
byte, no AO on walls), the uniform lanes + CPU mirror with tests, the client's mesh job. Not written:
1. Compile, clippy, `-k morph` (mc-lod, render-vk), `-k uniform` (render-vk `lod/mod.rs`), fix what the first build shows. `testutil::LEAVES` must be
   flagged leaves in the test table for `the_rise_follows_the_mips_rule_not_any_opaque`.
2. A lavapipe picture test in `render-vk/tests/lod.rs` (outline): a level-0 section, ground to y = 10 beside ground to y = 11, selection with a small
   `focal_px` so the band lies inside the section; a ray on the low half at `m = 0` hits y = 11 (top of voxel 10), at `m = 1` hits y = 12, and a ray
   at the step sees no sky at `m = 0.5`; then the block-on-flat-ground case from the mesher test, camera low on the rise-0 side looking at the lifted
   tops: no sky pixel under them (the morph wall), with `MC_LOD_MORPH`-less lanes vs `MorphLanes::OFF` giving the old picture.
3. Measure quads per section before / after on FS / DS (tops merge only with equal rise; accept <= +30 %) and `lod_mesh` ns (one extra pass over the
   section for the rise map, four cheap wall passes).
4. Known gaps: borders made by the cover-gap rule (`SEAM_L0`, near the real ring, and any `lod_quality` / render distance where the switch circle
   lies inside the guard) do not morph; a neighbour top one voxel lower with a rise >= 2 greater leaves a slit of <= 1 voxel inside the band; rises
   above 3 are capped; across a section's top edge a neighbour's rise is computed without the diagonal section (may differ by the cap); a parent that
   is not the pure reduction (`downsample_over` keeping base voxels, `seal_caves` from level 2) differs by one voxel: the skirts cover it. The
   section's cull bounds are not grown by the rise (<= 3 voxels at >= 0.5 ds: under a pixel at the frustum edge). FOV changes (sprint) move the band
   with the cull's `sel` (T1 fix 6, belongs to V2-3). Side textures of a risen top voxel stretch by the rise.
5. Next on top: the fill plane (FORMAT step) turns the target into the mean ground (tops then move down toward the mean instead of up to the max);
   the thin dither for walls / canopies (written on `lod-dither`, section below); T3 bricks for L11's shading; the localized AA on the band's pixels.

## Thin dither (branch `lod-dither`, on `lod-next`; code only, not compiled or run)
The second half of the user's round-2 answer ("morphing columns + thin dither for walls/trees only"): what the morph cannot move (walls, trunks, canopies,
builds, and the morph's own gaps listed above) no longer pops at the level line but cross-fades over a thin band in front of it.
- **Two levels in the band.** The cull (`lod_cull.wgsl` / `cull.rs` `draw_role`) also draws a node that refines but lies in its children's band (its far
  corner beyond `DITHER_START = 0.87` of the children's switch distance `ds = 2^(L+1) / sel`), in the *fade* role, and marks its drawn children *child*.
  Ready, refining, every ancestor refining: exactly the nodes that will be drawn next when the camera backs away. The role rides in `firstVertex`
  (`slot * 32 + role * 8`, corner in bits 0..2); the CPU path pushes it in `Pc.info.w`. Opaque layer only (water: one level, as D3 said).
- **Weight.** `w = clamp((d / ds - 0.87) / 0.13, 0, 1)`, `d` the fragment's horizontal Euclidean distance (the cull's metric), times the morph's guard.
  A child keeps a pixel when its threshold `t >= w`, the fade copy when `t < w`. `w = 1` at `ds`, where every point of the parent lies when the cull
  accepts it, and a fade copy appears only once its far corner passes `0.87 ds`, where `w = 0` on all of it: neither the switch nor the copy's arrival
  changes a pixel. About 100 blocks deep at level 0 (2 px, focal 771: 670..771 blocks), a few pixels high on screen. In the band the morph has (on the
  axes) already put the tops on the parent's, so the two levels differ there only on walls, trunks and canopies: the dither shows there and nowhere
  else; on the diagonals (Chebyshev 0.615..0.70 ds) tops are 40..100 % risen and get dithered too (<= 1 child voxel, about a pixel).
- **Pattern (the stability choice).** 8 x 8 Bayer over cells of the pixel's *view direction* in world axes (azimuth `atan2(x, z)`, elevation), one cell =
  `DITHER_CELL_PX = 1` pixel at the view centre; the ray of each framebuffer position comes from a basis the CPU unprojects from the pass' matrices
  (`Frame.ray0 / rayx / rayy`). Why: (1) the threshold depends on the pixel only, so the two levels split every pixel exactly: no hole, no double
  surface, whatever geometry each level has there; (2) it is fixed to world directions, so turning the camera (pans, the view bob's roll) carries the
  pattern with the land; a screen-fixed Bayer would keep the pattern still while the land slides through it (the screen-door crawl). Walking moves land
  700 blocks away by <= ~5 px/s against it. Rejected: a pattern on world *positions* (stable while walking too) because a parent's wall stands up to a
  child voxel in front of the child's, so the two fragments of one pixel would draw independent thresholds and drop both about `w (1 - w)` of the time
  (see-through walls mid-band); a temporal pattern because the user wants the crossfade without TAAU / SMAA (answer 6). With TAAU the jittered projection
  moves the rays inside a cell, so TAAU resolves the pattern into a blend for free. A 1-pixel pattern still aliases like any 1-pixel detail under
  sub-pixel motion; `MC_LOD_DITHER=2` (2-pixel cells) is the A/B for that.
- **Seam.** No change within 16 blocks of the real chunks: the fragment weight takes the morph's guard (0 within 16 blocks, full from 32), and a node is a
  fade copy only where the seam rule (`SEAM_L0`) lets it be accepted, so a node within 32 blocks of the real chunks has its old role (`cull.rs` test).
- **Switch.** No setting row (V2-PLAN: no new switch for the look work). `MC_LOD_DITHER=0` = the hard switch (cull roles and lanes off together),
  `MC_LOD_DITHER=<px>` = cell size; `MC_LOD_MORPH=0` and the dither are independent (the morph's lanes keep the cover for the guard).
- **Format.** None. Uniform block + 64 bytes (`DITHER_BYTES`, 9712 <= the 9728 stride); `Selection.dither` (the client sets it, the renderer clears it
  for `MC_LOD_DITHER=0`); the cull's `sel.z` = the band's start.
- **Cost (estimate).** Fade copies: the nodes whose far corner is in `[0.87 ds, ds)` plus nearest `< ds`, about one ring of nodes a level: +3..8 % solid
  sections, all of them far and small on screen; fragments: the band's pixels twice (one copy discards early, before any texture fetch). Measure.
- **Known gaps.** A level's band and the next level's never overlap for the qualities in use (a node three levels deep would need `sel > 0.008`); a node
  whose children are not ready is drawn alone, without a role (hard switch, as before); the cover-gap rule's own switch near the real chunks stays hard;
  sprint FOV changes rescale the cell (shimmer only during the FOV ramp).
- **Tests written (uncompiled).** `look.rs dither_tests`: the shader's constants and formulas, Bayer levels, the ray basis inverts the pass' projection,
  the pattern is fixed to world directions under a turn while the pixels move, two (and three) levels split every pixel, `w` 0 before the band and 1
  where the parent is drawn, the guard, lanes off = hard switch, the variable. `cull.rs`: every ground point's level shares sum to 1 and change by
  <= 0.06 per 2-block camera step (1 without the dither), fade copies and children pair up and the old walk is unchanged with the dither off, no role
  changes within 32 blocks of the real chunks. `tests/lod.rs`: the GPU's commands (roles in `firstVertex`) are the reference's, and the CPU path draws
  the same picture.
- **Lavapipe picture test (outline, not written).** In `render-vk/tests/lod.rs`: a level-1 slab node (ground to y = 4) whose four level-0 children
  carry a 1-voxel wall (a column of stone 6 high at the children's level only; the parent's mip makes it 2 voxels wide); `Selection` with a focal that
  puts the node's far corner at `0.935 ds` (mid-band); camera low, looking across the wall at sky. Render (a) `dither: false`: the children only;
  (b) `dither: true`; (c) the camera moved so the parent is accepted. Pass: in the wall's silhouette rows (b) has sky pixels where (a) has wall only
  inside the parent's extra voxel (the fringe), and their share of the fringe is `1 - w` within 3/64 (Bayer granularity); no sky pixel inside the
  child wall's own silhouette in (b) (exact complementarity); every pixel of (b) is (a)'s or (c)'s colour (no third surface); the CPU path and the
  GPU path give (b) within 0.5 % pixels; `MC_LOD_DITHER`-less lanes (`DitherLanes::OFF` with roles on) give (a).

## Verify with seam-framed screenshots
Same build, same warm cache, A = `MC_LOD_MORPH=0`, B = default; rig of `U:/mcwt/reports/lodint-shots.md` (`lod_look_shots.py shots --v2 --settle 4`).
- **Frame the level line**: `MC_LOD_DEBUG=1` (level colours) once per scene to find the row where level 0 meets level 1, then the normal view at the
  same pose. Scenes DS (sand terraces, 10 up) and FS (slope, 30 up); render distance 8-12 so the line (771 blocks at 2 px) is far outside the guard;
  ZF (zoom 4) to make a 1-voxel step several pixels. Native-pixel crops centred on the line.
- **Pass**: A shows the step (terrace edges shift / the silhouette jumps where the debug view changes colour), B does not; the level-border step
  metric of the rig (mean dL across the debug-view-1 level edges) falls; no sky pixels inside the terrain silhouette in the band (walls) with skirts
  as they are; B minus A is zero outside the bands (nearer than `0.559 ds` of each level and beyond the last level's line).
- **Real / LOD seam unchanged**: the seam poses of that report (OC, CO, HO; ring edge 65.5 blocks ahead, seam through the frame centre): A and B
  must be pixel-equal in the seam rows (the guard: no morph within 16 blocks of the real chunks). Also one frame at render distance 32 on a diagonal
  (the switch circle passes 33 blocks from the square's corner there).
- **Motion**: a 10 s straight walk across a level line: no frame whose changed-pixel count along the line exceeds the median x 3 (A has the pops).

### Thin dither: verification plan (`lod-dither`)
Same rig and warm cache; A = `MC_LOD_DITHER=0`, B = default, both with the morph on; C = `MC_LOD_DITHER=2` for the cell A/B. Then the PC shots (GPU only).
1. **Build gate on the VM**: compile, clippy, `-k dither` (render-vk lib: `look.rs`, `cull.rs`), `-k uniform`, the device tests in `tests/lod.rs`
   (lavapipe: `the_gpu_walk_draws_the_references_fade_copies_and_child_roles`, the old `the_gpu_selection_keeps...` with the dither off), then write
   the outlined picture test.
2. **Frame the level line**: `MC_LOD_DEBUG=1` (level colours) once per scene to find where level 0 meets level 1: in B the line becomes a dithered
   two-colour strip about 100 blocks deep (0.87..1.0 of 771 at 2 px), in A a hard edge. Scenes: FS (forest slope, 30 up: trunks, canopies), DS (sand
   terraces, 10 up: walls), a village or a build with straight walls (MC_LOD on a played world), render distance 8-12 so the line is far from the
   real chunks; ZF (zoom 4) crops of the strip.
3. **Pass, still frames**: in B no wall / trunk / canopy edge changes shape at the line (it fades: the extra parent voxel appears as a dither getting
   denser over the strip); no sky pixels inside a silhouette that both levels cover (count in the strip: B <= A); B minus A is zero outside the strips
   (nearer than 0.87 ds and beyond ds of each level) and on every pixel of the real chunks.
4. **Seam unchanged**: the seam poses OC, CO, HO (ring edge 65.5 blocks ahead, seam through the frame centre) and the render distance 32 diagonal frame:
   A and B pixel-equal in the seam rows and within 16 blocks of the ring (the guard; at RD 32 the level-0 band reaches 670 blocks, so the diagonal
   frame is the one that tests the guard).
5. **Motion**: (a) a 10 s straight walk across a level line: no frame whose changed-pixel count in the strip exceeds the median x 3 (A has the pops of
   walls / trunks); (b) a slow pan (10 deg/s) over the strip with the camera still: B's changed pixels per frame inside the strip stay at the level of a
   pan over textured ground (the pattern moves with the land); compare a screen-fixed variant only if B crawls; (c) C vs B on the same pan: pick the
   cell by eye on the user's PC (1 px default).
6. **Cost**: solid sections drawn and quads (`LodStats`), and the LOD pass GPU ms at RD 12 / 32, A vs B, interleaved (GPU shared by agents);
   accept <= +10 % sections and <= +0.05 ms.
