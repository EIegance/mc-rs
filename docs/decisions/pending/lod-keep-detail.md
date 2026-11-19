# lod-keep-detail (S1 of lod-look-cache-diagnosis.md)

Playtest 0.7.16: moving made the far LOD fall back to big coarse voxels. Cause: a ready node turned unready whenever the plan listed a new section key under it
(or the data was revalidated), and the GPU walk then drew a coarser ancestor; and the mesh queue was cancelled and rebuilt every 8 blocks / horizon sweep.

Decisions (all in `client/src/lod_render.rs`, `mc-lod/src/pool.rs`):
- Sticky readiness: a node already ready that still has at least one resident section stays ready (also while `settled` would say "landed, not yet planned").
  It goes unready when it leaves the plan, when no section is resident, or after a resident section was removed for good (`ready_strict`: upload failed,
  store deleted it, pyramid cleanup) until all its sections are resident again. Nodes with no sections (no-hole rule) keep today's rule.
- The queue is kept: `JobPool::submit_tagged` + `reprioritize` (new priorities; only jobs of sections that are neither in the plan nor resident are dropped).
  Used on 8-block moves, cone class changes and horizon class changes instead of `cancel_queued` + requeue.
- New sections under an already-ready node get +2^14 priority (unready nodes first, normal order otherwise).
- No settings row: it changes no picture once loaded. `MC_LOD_KEEP=0` restores the old rules (A/B, way back), like `MC_LOD_V22`.
- Counters in the `[lod-ttd]` line (MC_LOD_LOG): `ready_flips`, `fallback_leaves`, `fallback_view`, `queue_cancelled`, `queue_reprio`.
- Risk accepted: a kept node draws its old meshes until the replacement is uploaded, so a changed section can show stale content for a moment (the rule the
  server-fed path already had with `stale_nodes`).
- Not done (S2/S3): the cache wipe on servers without LOD service, SAMPLER_VERSION purges, DH/Voxy-like look.

Rig: `tools/scripts/lod_keep_bench.py` (A/B flight; numbers and pictures in U:/mcwt/reports/lod-s1-shots/).
