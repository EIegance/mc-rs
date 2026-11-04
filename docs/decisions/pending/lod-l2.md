# LOD L2 - decisions (2026-11-04)

Slice L2 of `docs/extensions/lod/PLAN.md`: the voxelizer, the ingest service and the single-player wiring. No wire change, no COMPAT bump (L5 takes 13).
No registry rows changed (the L1 rows are enough); nothing is drawn yet (L3).

1. **Where the code lives:** `mc-core/src/lod_vox.rs` (Chunk -> level-0 slabs, class table from the block registry, level-0 commit) and
   `mc-core/src/lod_ingest.rs` (workers, deferred mips, save import); mc-lod stays free of mc-core (L1 decision 7). L5's server reuses both.
2. **Two sources, both Real:** (a) chunks the client holds (single player: the integrated server's chunks arrive as packets), (b) the save's region
   files read through `FarReader` (read-only, never generated) for explored land that is not loaded. The importer skips chunks the client holds (the save
   lags a loaded chunk) and records `len + mtime` of each imported region in `<cache>/import-d<dim>.txt`; a region is read again only when its file changed.
3. **Frame thread:** a note per event, <= 4 chunk snapshots a tick (`ChunkSnapshot::take`: only non-empty sections, no block entities), then channels. The
   cache is opened on the frame thread once per world (a directory listing). Voxelizing, mips, compression and all file access are on two workers
   (`lod-live`, `lod-import`), asserted by a test (thread names, work not done when the call returns).
4. **Debounce:** a loaded chunk is ingested 3 s after it arrived, an edited one 5 s after its last change (the plan said 30 s / on unload; a chunk is gone
   from the world when its unload event arrives, so "on unload" cannot snapshot it - a chunk unloaded before it was due is picked up by the save import
   next session). Block changes come from the world's dirty list (`collect_dirty`), partial chunk packets and band packets.
5. **Level 0 is written at once, the mips in batches** (after 400 ms of quiet, 3 s at the latest, 128 sections): sixteen neighbouring chunks share their
   parents. A crash can lose the mips of the last seconds (L0 is durable); they are repaired when those sections change again. Leaving a world finishes the
   queued snapshots and rebuilds the mips on a detached thread.
6. **mc-lod change:** `update_pyramid` no longer rewrites a parent whose voxels, source and edge mask are unchanged but whose stamp is newer (stamp = max
   child stamp, so every re-ingest of identical blocks would have rewritten all levels above). Test added.
7. **Voxel content:** block id + metadata, the column biome (255 = plains; 3D band biome cells not read), sky + block light (a section without sky light
   array reads 15 in a dimension with sky). A 32-block row with no block is not stored; a chunk replaces only its own 16 x 16 quarter of a level-0 section
   (blocks that are gone are cleared). Bands: every row of the chunk's bounds (-128..512 = 20 rows); bounds of a chunk widen nothing in the store.
8. **Block classes:** water translucent+water, lava opaque, leaves translucent (always), `solid_render` blocks opaque, snow layer and cactus opaque,
   cross plants / torches / fire / redstone / crops / rails / ladders / vines / lily pads / stems / cocoa / tripwire / flower pots = plant (dropped from L1 up),
   everything else (glass, ice, slabs, stairs, fences, panes, farmland...) translucent.
9. **Scope:** overworld and End only (the Nether has a ceiling and thick fog: PLAN section 4). Single player only: on a server the cache folder needs the
   world uid of the L5 hello; the hooks are inert there. Cache folder `<game dir>/lodcache/local/<folder>-<id>`, the id in `<save>/lod-world-id.txt`
   (a deleted-and-recreated or copied world gets its own cache). Active only with `lod` on and the Vulkan renderer running; checked once a second, so
   the switch is live; the cache budget follows `lod_cache_mb`.
10. **Not done (later slices):** drawing (L3/L4); the server side and versions on the wire (L5); seed sections (L6+); invalidation of Seed sections.
