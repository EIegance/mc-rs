# srv-tick-pkg3 (findings 6-12 of server-tick-audit-1123), measured on oracle (user-space instructions, tick thread, release)

All core, no setting, same output. Benches are env-gated tests (`PKG3_BENCH=1`: `mc-server` `pkg3_bench`, `mc-core` `patrols::tests::pkg3_optio_bench`), old and new code on the same input in one binary.

| finding | change | before -> after |
|---|---|---|
| 6 saved spawns | `SavedSpawnCache`: re-reads only player files whose (len, mtime) changed; a file younger than 3 s is always re-read | scan of 300 player files: 75 437 248 -> 1 080 394 instr (the first scan after start is a full read) |
| 7 pending chunks | `PendingChunks` (Vec API + count map) | 1000 probes of a chunk not pending: 441 pending 2 215 132 -> 45 792; 30 pending 160 132 -> 38 868 instr |
| 8 menu check | `MenuViewer` (id, x, y, z, kind) instead of a deep `PlayerEntity` clone | per check, full inventory: 6 318 -> 33 instr |
| 9 VOX block-write hooks | `PoiIndex.chunks` and `VoxWorld.stores` on the position hasher (SipHash before) | chunk lookup 262 -> 71 instr, cell lookup 264 -> 96; hook in a listed chunk 284 (new) vs ~475 (old, by the lookup difference) |
| 10 Optio check | `vox_patrol_has_optio`: same walk and filter, no GuardInfo list / clone / sort, stops at the first Optio | 4040 entities, 40 guards: Optio present 90 858 -> 14 013, absent 90 878 -> 34 540 instr per question |

Dropped / skipped:
- 9 (the interest-index half: a chunk map of cells VOX cares about): invasive (five mutation sites; a stale index would change behaviour); the two hasher swaps take the measurable part. The `scaffold` `all(empty)` walk stays.
- 10 (`vox_village_at` cache per guard per tick): `vox_village_at` creates village records, so caching it would change when they appear. Left.
- 11 (LOD `list_regions` off the tick): the listing would be used one tick later, a timing change of the LOD service. Skipped as a behaviour change.
- 12: the audit says leave it (cheap).

Notes: `stores` iteration order is now deterministic (was random per run); every iteration over it is order-independent or sorted (the file writes sorted by position).
