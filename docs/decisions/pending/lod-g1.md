# LOD-G1 occlusion culling of the opaque LOD

- Two-phase, in the frame, on the opaque layer only (the water layer is not tested; it is one or two draws). Phase 1 draws the sections `seen` last time (and those whose box
  crosses the near plane or covers over a quarter of the screen, and every section on a cut); the other sections that pass the frustum / range / hierarchy / face tests are
  candidates. Their boxes (grown by 1 block) are rastered against the depth the frame holds at that point (real terrain drawn just before the LOD, plus phase 1) with a forced early
  depth test; a passing fragment lights the section. Phase 2 (the same `cs_cull`, second buffer set, between `end_scope` and `resume_scope`) draws the lit ones.
- **Deviation from the row:** no depth pyramid. The spec said "HiZ pyramid from the previous frame's depth"; the frame's depth image is multisampled / scaled / not `SAMPLED`
  in several modes and the terrain's own occlusion (`terrain/occlude.rs`) already solves it with box raster against the live depth attachment, which is exact (this
  frame's depth, no reprojection, no margin for motion, so no popping and no flicker on fast turns). Same idea, hardware hierarchical-Z instead of a compute pyramid.
- Lossless by construction: a box that fails everywhere lies behind surfaces already drawn, so every fragment of its section fails the depth test. `seen` only picks the
  phase. Cuts (camera jump over 48 blocks, range change, `clear()`, first frame) draw everything first and retest, so the flags restart from what is visible. Every 8th frame
  the seen sections lose their flag and their boxes are rastered against the final depth (sections that went behind a hill leave phase 1).
- Switch: no registry row (lossless, no user-visible effect). `MC_LOD_NO_HIZ=1` turns it off, `LodRenderer::set_hiz(false)` for tests. Default on. Say if a row is wanted.
- Needs `fragmentStoresAndAtomics` (else off). Memory: about 4 MB a frame slot for the second buffer set and the boxes. The uniform block of the cull pass grew to 560 bytes
  (stride 1024).
- Stats: `LodStats::{hiz, hiz_candidates, hiz_hidden}`; `sections` / `drawn` / `quads` add both phases.
- Box area is the raster's cost, so a box over `HIZ_SCREEN_SHARE` = 1 % of the screen is not rastered (its section is drawn first). Swept on the 80-chunk shot at 1080p: opaque pass
  1.00 / 0.68 / 0.54 ms at 25 % / 5 % / 1 % against about 0.75 ms off; at 0.4 % and below too many sections are forced to hide much. `MC_LOD_HIZ_SHARE` overrides it.
- Measured (generated world radius 48 chunks, RTX 4060 Ti, GPU timestamps, median of 5 alternating runs of 20 frames, both layers, another agent used the GPU at times):
  32 chunks: sections drawn 52 % of off, vertices 47 %, GPU 0.221 -> 0.188 ms; 80 chunks: sections 33 %, vertices 28 %, GPU 0.423 -> 0.275 ms (opaque 0.331 -> 0.183); the
  seam shot (cover 12, no real terrain in the harness to hide anything near) 84 % of the sections, GPU unchanged. Pictures identical in all (0 differing bytes over 8 poses each).
  The fixed cost of the second phase (compute, scope break) is about 0.07 ms on this GPU; where almost nothing is hidden it is a small loss. No controller that switches the test
  off when it hides little (the terrain's has one); add one if weak-GPU numbers ask for it.
- Open: a true depth pyramid (compute mips, a test costing O(1) a section instead of the box's area) would hide the large sections too; it needs the frame's depth images created
  `SAMPLED` and exposed per scope (plain, render scale, MSAA). Not done here.
