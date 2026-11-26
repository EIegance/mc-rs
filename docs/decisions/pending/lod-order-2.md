# lod-order-2 (follow-up of lod-order-standin; NOT built, hand-over notes, 2026-11-25)

Branch lod-order-2 = origin/main (lod-seal + lod-atomic-sidebuf in) + a clean merge of lod-order-standin bd4d9e75b. The merge itself was not built or tested.

1. Quick land -> populated crossfade (render-vk `lod/mod.rs`). `apply_pending_quads` (the `for p in done` loop) calls `self.retire(o)` for the replaced `Sec`: keep it instead as a GHOST
   for `BIRTH_MS` (do not zero its table row, keep its quad ranges, push the slot to a `ghosts: Vec<(Sec, until_ms)>` list that `prepare` retires). Mark the two rows: the entry's
   `meta` word has `born` bits 12..32 (`cull.rs` l.200, `BORN_BITS`) that nothing reads in the shaders: use the top bit as GHOST and the next as SWAP-NEW, the rest as the swap stamp.
   `cs_cull` / `cull::reference` / the CPU path: for a section whose walk role is 0, a ghost gets `pack_role(ROLE_FADE, 0, code)` and the swap-new `pack_role(ROLE_CHILD, code, 0)`
   with `code = birth_code(BIRTH_MS, now, stamp)`: the same complementary pixel sets as the stand-in -> children swap (`lod.wgsl dither_keep`). Gate it on `birth_ms` (Level Blend).
   Test: upload a key twice, assert both rows are drawn with codes during the fade and only the new one after (`cull::reference` + the GPU parity test on llvmpipe).
2. Near stand-ins: `fly-branch-0100.png` (5 s) shows L4/L5 stand-ins as giant tiled-texture blocks beside the camera. Cap the stand-in's coarseness by distance in `CullPass::refines` /
   `lod_cull.wgsl node_state`: a node over the camera whose level is more than 1-2 above `accepted`'s level is not a stand-in (draw nothing: the seal walls show a cliff, or wait for
   the quick land); and in `lod.wgsl` sample big voxels (level >= 3) as flat colour + `far_variation` instead of the block texture.
3. Perf: the extra ~1.9 ms (LOD pass p90, same quad count as main) is most likely `node_state`: with `too_coarse` off every ancestor probes its four children (up to 5 x 4 hash probes)
   and, since the swap guard, the parent of every section. Options: one probe per parent (the four siblings' readiness in one 64-bit cell), or the CPU precomputes the finest ready
   ancestor per node into the table row (the view knows `ready_nodes`).

Measured on the PC (cold fly, y 160, still, RD 12, LOD 80, `MC_GPU_PASS=1`, same rig as lod-order-standin): gp_lod median / p90 = 2.58 / 5.74 ms (branch) vs 1.15 / 3.87 ms (main, with gaps: it draws a third of the quads).
