# PERF-SERVER-TICK: three lossless server tick speed-ups (2026-10-30)

Bench: `remote.py perf --vm oracle --rev 4dccbca62 --rev 944fdd00f --rounds 5 --scene survey-busy` (Oracle, load ~1, tick-thread
user-space instructions and cycles, 5 interleaved rounds). Determinism: `perf_probe --digest fly crowd busy tnt` on both
binaries, 2305 per-tick digests (packet stream hash, `World.random` seed, counts) byte-identical.

| phase | instructions (Minsn/tick) A -> B | cycles (Mcyc/tick) A -> B | mean ms A -> B |
|---|---|---|---|
| busy | 86.15 -> 85.80 (+0.40 %) | 52.66 -> 50.50 (+4.1 %) | 14.50 -> 13.91 (+4.1 %) |
| tnt | 112.78 -> 113.27 (-0.43 %) | 66.56 -> 64.87 (+2.5 %) | 18.35 -> 17.89 (+2.5 %) |
| crowd | 109.58 -> 108.84 (+0.68 %) | 54.10 -> 54.08 (0) | 15.27 -> 15.22 |
| fly | 61.00 -> 61.14 (-0.23 %) | 24.76 -> 24.92 | 6.98 -> 7.01 |

The instruction count barely moves because the main win is memory traffic (large-struct moves, `rep movs` count as one
instruction) and pointer-chasing searches (low IPC); cycles and wall time are the honest figure here. Per-round ranges do not
overlap on busy (A 14.31-14.66 ms, B 13.87-14.19 ms). Profile of B (callgraph, busy): libc copies directly under
`tick_entity_with` 5.35 % -> 2.08 % of the tick thread, `TreeBin<ChunkPos>::find_from` 2.05 % -> 0, ChunkPos map total
5.2 % -> 3.3 %.

## What
1. `tick_entity_with`: the ticked working copy and the map's entity change places with `mem::swap` (the old state goes to the
   scratch list as before; an entity that left the map during its tick is re-inserted as before) instead of
   `HashMap::insert` + returned old + `entity_scratch_put` (each moved the multi-KB `Entity` by value 4-6 times).
2. `JavaHashMap::insert_absent` (caller guarantees the key is not in the map; `debug_assert`ed): no `equals` along the chain and
   no one-time search of both subtrees in a tree bin. Tree shape, chain order, iteration order are those of `insert`.
   Used by the ticking-chunk set and the natural spawner's chunk map (`tick::fill_ticking_set` / `fill_spawn_set`), which
   know from a bitmap over the players' bounding box whether an earlier player's square already holds a chunk (skip: a
   `HashSet.add` of an equal key changes nothing; spawn map: only the value is set to false for an inner cell). The identity
   hash is still drawn for every cell. Bounding box over 2^18 chunks: the plain path. Tests: `set_fill_tests` (bitmap vs plain,
   300 random player sets, entries, identities, values and order equal), `insert_absent_equals_insert`.
3. `leaves_tick`: the four spreading passes run only while the previous level has a cell inside the box (none with no log in
   reach), neighbours by index offset. Not visible in the survey scene (logs present); exact by construction (oracle_leaves).

## Decisions
- No setting: lossless core, default on (docs/SERVER_PERF.md convention).
- Not done: batching `entity_order.remove(i)` (Vec shift, 1.4 % of busy in libc): `entity_order` is read by many callers mid-loop.
- The ticking set is still rebuilt every tick (SP18 needs the identity-hash tie argument); its inserts are 3.3 % of busy now.
