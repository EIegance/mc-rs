# LOD-FLY-LEAK (soak 2026-11-27: client RSS +14 GB/h flying at RD 32 with the distant terrain on)

Two unbounded queues, both behind a consumer slower than a fast flight over new land (found with `MC_MEMSTAT` + a counting-allocator build):

1. LOD live snapshots (client). `LodIngest` has ONE live worker that voxelizes the client's chunk snapshots AND rebuilds the mips. The soak's
   RD 32 log: 162 670 snapshots handed over, 78 558 done; each waiting job owns a `ChunkSnapshot` (~185-260 KB): the 84 000 waiting = most of the 23 GB.
   Fix (no setting: a queue bound, nothing changes while the worker keeps up): `LodIngest::live_waiting()` counts the snapshots whose job has not
   started; `LodClient` keeps it under `MAX_LIVE_WAITING` = 128 (~30 MB). Due chunks past it stay in the debounce map (keys only); a chunk that unloads
   with its snapshot unsent past the cap is dropped (`dropped` in the `[lod]` line). Cost: some chunks of a fast flight are not voxelized live; their
   LOD comes from the save import (single player) or stays the seed land. Picked over "drop the farthest queued job" (more pool code, same effect).

2. Pending block ticks of unloaded chunks (integrated server; vanilla behaviour). 1.6.4 saves a chunk's ticks without removing them
   (`getPendingBlockUpdates(chunk, false)`) and drops at most 1000 a tick; population schedules ~600 ticks a chunk, so at RD 32 the set grew
   2.5 M -> 10 M ticks in 3 minutes of flight (the slab doubled to 768 MB, plus the per-chunk maps). New extension `drop_unloaded_ticks`
   (`drop-unloaded-ticks` in server.properties, Simulation page, NextWorld, default ON, off = vanilla): a chunk that unloads takes its own ticks out of
   the set after the pass's saves (they are in its save and come back when it loads). Default on: same reasoning as `tick_limit_to_view` (a
   resource fix nobody sees); USER DECISION wanted on the default. Batch removal `PendingTicks::remove_chunks` (one pass over the touched time
   buckets; a tick at a time searched queues of thousands).

Seen, not changed (report): the server's region files are held whole in memory up to 256 (vanilla's cache size; ~1 GB on a long flight, the save-fix
LRU branch); `World::changed_blocks` reaches 4-8 M entries (96 MB) in one tick of heavy population before the chunk map drains it (transient);
memstat builds (System allocator) hit the 90 s server watchdog under the PC's 4-core soak load twice (`MC_WATCHDOG_SECONDS=0` for those runs).

`MC_MEMSTAT` now also prints `lod_live_waiting`, `lod_pending`, `lod_dropped`, the connection's queues (`net_ready*`, `net_queue`,
`net_queued_cols`, `net_chunk_decode_q`), `pending_ticks` / `tick_slots`, and (memstat feature builds) the live heap by size class plus a backtrace of
every allocation over 48 MB.
