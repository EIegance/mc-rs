# lod-order-2 built (follow-up of lod-order-standin, 2026-11-25)

User rules (V2-PLAN.md 2026-11-25): never a gap, no dither on first appearance, dither only when terrain already on screen changes level of detail, LOD like DH/Voxy.

1. **Swap crossfade.** A replaced mesh (quick land -> populated, or any re-mesh of a resident key) is kept as a GHOST for `birth_ms` + 48 ms (`Inner::swap_in`, `ghosts`, retired
   in `prepare`). Entry `meta` bits 31 / 30 = GHOST / NEW, bits 12..30 = the swap clock in ms mod 2^18 (`BORN_BITS` 18, was an unused 1/16 s birth stamp). Roles (`cull::swap_role`,
   mirrored in `lod_cull.wgsl`, CPU path too): ghost = `ROLE_FADE` with the swap's code, new = `ROLE_BIRTH` (child code raised to the swap's), same code on both = complementary pixel sets.
   Gated by `birth_ms` (Level Blend > 0, birth gate, dither lanes); water layer: ghost hidden at once. Where the walk draws the node as a fade candidate itself the ghost is dropped.
   Spare slots: no ghost when the table is 15/16 full. Choice: reused `ROLE_BIRTH` (no band weight) for the new mesh, so the ghost may double-draw a few pixels inside a distance band.
2. **Near stand-in cap.** `Selection::near_cap_blocks` (client default 256, `MC_LOD_NEAR_CAP=0` off / `=<blocks>`), `NEAR_CAP_LEVELS` = 2: within the reach a node more than 2 levels above
   what its distance wants never stands in (`near_capped` in `too_coarse`, shader `too_coarse`, reach in `range.w`); hidden nodes split like the old hide_coarse rule: the ready children
   draw, the rest is the seal-walled gap / quick land. Beyond the reach the never-a-gap stand-in is unchanged. Reach 256 blocks is my guess for "the first rings" (ring widths 64..128).
   Big voxels (level >= 3, `FLAT_SCALE` 8 blocks) in `lod.wgsl` take the tile's mean colour (grass-side overlay: its smallest mip) + `far_variation`; no stretched block texture.
3. **Cull cost.** `node_state` drops a refined node that cannot be a fade candidate right after its own children probes (before the ancestor walk), and `cs_cull` probes the parent only when
   its readiness can matter. Result-identical (the dropped rows were dropped by the role code anyway).

No COMPAT bump (no packet, id or world format).
