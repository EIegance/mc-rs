# Unloaded-chunk fixes (follow-up of unloaded-chunk-audit.md, 2026-11-11)

1. Map over an unloaded chunk (finding 1): `FilledMapItem.update` now calls `chunk_at` (loads or generates, vanilla `getChunk`). A world
   without a chunk source skips the pixel (vanilla `if (!chunk.isEmpty())` on an `EmptyChunk`). No SPX "skip unloaded columns" switch.
2. Ticks and spawner outside the held view (finding 2): the audit text and the task say "match vanilla", but the decompiled 1.6.4
   (`World.purgeTickingChunks`, `ServerWorld.tickChunks` -> `getChunkAt`, `NaturalSpawner.tick`) really loads/generates the whole 7 / 8
   ring whatever the view distance. Decision (the task's intent, no unheld chunks): `World::held_view` (set only by `Host::open` via
   `Server::limit_ticking_to_view`) caps the tick radius at `view` and the spawner radius at `view` (the held area is `|dx| <= view`).
   View >= 8 (default 10) is untouched, so tests/oracle/`perf_probe` (`Server::new`, view 10) are identical. A dedicated server with
   `view-distance` 3..7 now ticks/spawns in fewer chunks than vanilla would (and generates none past the view).
3. Client sink (finding 3): ported in `living_travel_inner` (ground branch): `is_multiplayer` and no chunk in `chunks` at (int)x/(int)z
   -> velocity_y = -0.1, or 0 at `y <= min_y()` (vanilla's literal 0 for vanilla bounds, the lower bound for a deep world).
   "Loaded" = the chunk is in the client's map (the `EmptyChunk` answer of `empty_for_missing`).
4. Findings 6 and 7 done (drop silently instead of panic, comment fixed).

Not done (extensions, need a setting and the user's default): finding 4 (SPX unload of holderless, untouched chunks: path finding, reinforcement,
spawner group wander, observers, hoppers at the view edge) and finding 5 (server-relight edge chunks never lit).
