# LOD-FLY-LEAK (soak 2026-11-27: client RSS +14 GB/h flying at RD 32 with the distant terrain on)

Cause: `LodIngest` has ONE live worker (`lod-live`), which voxelizes the client's chunk snapshots AND rebuilds the mips. At RD 32, flying 1 block a
tick over new land, the chunks arrived faster than it worked (live 2150 s + mips 3750 s of a 6100 s run): the soak's log shows 162 670 snapshots
handed over and 78 558 done. Every waiting job owns a `ChunkSnapshot` (the chunk's non-empty sections, ~250 KB), so the queue grew linearly:
84 000 snapshots = the 21 GB. RD 16 kept up (backlog < 6 000).

Fix (no setting: a bound on a queue, no change of what is drawn when the worker keeps up):
- `LodIngest::live_waiting()` counts the snapshots whose job has not started (a guard in the job: counted out when it starts or is dropped unrun).
- `LodClient` keeps it under `MAX_LIVE_WAITING` = 128 (a few tens of MB): `tick` takes no more due chunks than there is room for (they stay in the
  debounce map: keys only, bounded by the loaded chunks); a chunk that unloads with its snapshot unsent past the cap is dropped (`dropped` counter in
  the `[lod]` debug line), not queued.
- Cost: on a flight faster than the worker, some chunks along the path are not voxelized from the live chunk; their LOD comes from the save import
  (single player, the next plan near them) or stays the seed land (identical for untouched terrain). Picked over "drop the farthest queued job"
  (more code in the pool, same effect for a straight flight).

Also: `MC_MEMSTAT` client lines now carry `lod_live_waiting`, `lod_pending`, `lod_dropped` and the connection's queues (`net_ready`,
`net_ready_KB`, `net_queue`, `net_queued_cols`, `net_chunk_decode_q`).

Open: the RD 16 soak still grew ~2.7 GB/h without a snapshot backlog: see the A/B numbers in the report (residual slope after the fix).
