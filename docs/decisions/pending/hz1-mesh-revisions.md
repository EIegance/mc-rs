# HZ-1: revision counters for the mesh-ahead check

Slice: `MeshInput::matches` (client `mesh_ahead.rs`) no longer compares ~280 KB per pick. No setting (pixel-identical).

## Design
- `Chunk::rev` (mc-core): `ChunkLookup::get_mut` bumps it (the only way to write a chunk in `World.chunks`: `Deref` is read-only),
  `ChunkLookup::insert` gives the chunk a fresh epoch (`NEXT_EPOCH << 32`, process-wide), so a clone, a reloaded chunk or a chunk of
  another dimension never shares a revision with a snapshot taken from another lineage. `Chunk::touch()` is for chunks held outside the map.
- `LightChunk::rev` (client relight overlay): bumped in `set` (when a cell changed) and `block_changed` (heights); fresh at creation.
- `snapshot()` / `LightMap::window` copy the revision. `matches`: a column (blocks, or overlay chunk) whose revision equals the copy's
  is taken as equal; a column whose revision moved is compared exactly as before (so no new refusals: a spurious bump costs the old compare, not a mesh).
- Cross-check: `MC_MESH_REV_CHECK=1` (and `MeshInput::matches_with(.., true)` in tests) compares equal-revision columns too and counts a
  violation (panic in tests). `MC_MESH_REV=0` turns the shortcut off (A/B).

## Decisions
- Granularity is the column (chunk), not the section: `get_mut` hands out the whole `Chunk`. The exact compare after a moved revision restores section precision.
- A chunk unloaded and reloaded with identical data (and overlay) is still accepted (the data decide); the brief said "rejected" for a stale mesh,
  which holds whenever the data differ (tested). Accepting an equal mesh is byte-identical.
- Block entities / entity lists are not read by the mesh, so a bump from them only moves the revision (then the exact compare).
- Not done: shared copy-on-write section snapshots (`Arc<Section>`); the worker-side column copies (`ColumnCache`) are unchanged.

## Numbers (Azure VM, release, perf-layer, wall time of single-thread loops, not instruction counts)
- `rev_check_bench`: `matches` 5000 ns (data) -> 42 ns (revision) per check, unchanged world, sections with blocks.
- `ahead_bench` (spawn area, 4 workers): take 0.0082 -> 0.0005 ms per picked section; main thread 0.0205 -> 0.0128 ms per picked section (-38 %).
- Real-game hit rate: frame log counters `#ahead_rev_cols` (taken by revision) and `#ahead_cmp_cols` (compared). Not measured with a live client.
