# LOD v2: level morph, "gradual tiers" (branch `lod-next`, on `lod-forest`)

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
walked. Only tops move: walls, tree trunks and canopies (leaves are not opaque) keep the hard switch (the planned thin dither).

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
   the thin dither for walls / canopies; T3 bricks for L11's shading.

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
