## D-pending: save-off keeps chunks loaded; a new world keeps its light-gap flags into its first session

Parity lane, every extension off. From `parity-read-light-chunks.md` (items 1, 2, 3, 4).

**1. save-off (fixed).** `ServerChunkCache.tick` runs its unload loop only `if (!world.savingDisabled)`. Rust unloaded (and wrote)
up to 100 queued chunks per tick regardless. `World.saving_disabled` (copied from `Net.saving_disabled` before each dimension's
`tick_server`) now gates `chunk_cache_tick`. Also found: `MinecraftServer.saveWorlds` -> `ServerWorld.save` does nothing under
save-off, so a `stop` under save-off writes the players only (Rust wrote the whole world); `save-all` lifts the flag around its own
save. `Host::save_worlds(wait, force)`: `save()` (save-all) is forced, `shutdown()` is not.
Evidence: probe `savesoak3` (`ScenarioSavesoak3`, suite `worldsavesoak3`: the savesoak contraption, save-off at 250 / 620, save-on at
350 / 700, the player away 300-410 / 640-750; `lc i:tick i:size` = `ServerChunkCache.size()` every 5 ticks plus the cell deltas of the
contraption, which keeps running in the unloaded-in-Rust area). Golden deterministic on oracle, gcp and ibm (same sha256).
Test `oracle_savesoak::savesoak3_matches_oracle`; unit test `host::stop_under_save_off_writes_no_world_but_save_all_does`.

**2. Light-gap flags of a new single-player world (fixed, by persisting).** The create path generates in memory, runs the 15 x 15 gap
pass, saves, and the integrated server loads the folder: flags (and `lowestHeight`) of the 25 x 25 spawn area outside the pass were
lost; vanilla's first session holds the chunks in memory with them. `Chunk::write_nbt_first_session` adds `MCRS.Gaps` (256 bytes)
and `MCRS.LowestHeight` to the chunk of the world just created (client `world_load.rs` only); `create_from_nbt` reads them when
present. Server saves never write them (vanilla loses the flags when a chunk is saved). Alternative: recompute at load (vanilla
cannot know the flags again) or keep the client pass only (what it was). Unit test `the_first_session_writer_keeps_the_gap_flags`.
No oracle probe: the integrated create path has no Java equivalent (the original keeps the world in memory).

**3. Autosave / stop writes every loaded chunk (left).** Vanilla's `shouldSave` needs `dirty` (93 `markDirty` sites), `lastSaveHadEntities`,
`lastSaveTime`; Rust models none of it. Not contained; disk-only difference (`InhabitedTime` / `LastUpdate` of clean chunks, region
layout). Open.

**4. Client full chunk packet on a held chunk (left, low).** Vanilla replaces the `WorldChunk` object; Rust keeps it. The entity lists
live in `World.entity_sections` separate from the chunk, so a faithful replace touches the client entity bookkeeping. Rare (resend
without an unload packet). Open.
