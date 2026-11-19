# lod-keep-cache (S2 of lod-look-cache-diagnosis.md)

User answer 2026-11-18: client-built LOD on servers without the LOD service is kept on disk per server + seed stamp, regenerated only where stale (like
Distant Horizons / Voxy). No settings row (it changes no picture once loaded; the existing `lod_cache_mb` budget is unchanged).

Decisions
- Cache key: with `MCRS|Gen` from the server the client-built cache lives in `lodcache/<server>/client-built-<lineage64>/d<dim>/` (lineage = seed + bounds + generator
  config, NOT the engine/sampler version: `SeedInfo::lineage64`). Found again on reconnect, never wiped. Another seed/server/config = another folder. The message is decoded on a
  thread (`lod-cache-key`), not the frame thread. At most 4 `client-built-*` folders per server stay (`KEEP_CLIENT_BUILT`, least recently opened go; `used.txt` mtime).
- No `MCRS|Gen` (a vanilla server, or the message did not arrive within the 4 s caps wait): the world cannot be told from another one on the same address, so the old rule stays
  (`client-built`, empty once per connection). A Gen message that arrives after the cache opened does not rename it (same as before).
- Version bumps (`SAMPLER_VERSION`, `ENGINE_VERSION`): `SeedSink::purge_stale(stamp, lineage)` removes nothing when the lineage marker (`seed-lineage.txt`) matches. Old seed
  sections keep their stamp and stay drawn; the seed workers regenerate a node when the view asks (`coverage` = Missing for another stamp) and `put_node` replaces it in place
  (lod-keep-detail's sticky readiness keeps the old mesh until the new one is uploaded). Only another lineage (single player: a config edit / pack swap) purges as before.
  A cache without the marker (made before this change) is taken as the same world: a config change before upgrading would show old seed terrain until regenerated.
- Mixed sections (real voxels + seed fill) are KEPT on a bump: they cannot be regenerated lazily (the open air the fill replaced is gone) and purging them would lose
  the client-built real data for good. Their old seed fill stays until the chunk is seen again. Accepted.
- Real sections of a reconnect may be stale (the world changed while away); they show the old data until the chunk loads again, like DH.
- Eviction: the 2 GB budget still deletes the least recently used region file, but the 5x5 region files (2 regions = 1024 blocks) around the player are protected
  (`LodStore::protect_around`, set by `LodClient::tick` when the player's region changes); they go only when nothing else is left. A region file holds every level <= L4
  of its 512x512 area, so the fine levels near the player are the last to go.
- Test hook `MC_LOD_SAMPLER_BUMP=n` (added to the stamp's sampler number only; unset = identical stamps) for the cold/warm/bump measurement in
  `tools/scripts/lodcache_probe.py`.
- Not done: storing meshes next to sections (S1's stats did not show meshing as the warm bottleneck; see the numbers in U:/mcwt/reports/lod-s2-shots/README.md).
- No COMPAT bump: no packet, id or world format change (a new marker file and folder names only; old folders are left alone).

Review fixes (lod-keep-review.md)
- (1) `LodView::redo`: a section changed while its mesh job was queued/running is meshed again when that result arrives (also for a non-resident key).
- (2) Single player (`SeedSink::set_has_save`) still drops Mixed sections on a sampler bump and re-imports; seed sections stay. Server client-built caches keep Mixed.
- (3) Protection region is `chunk >> 5` (a region file = 32 chunks); `>> 4` was wrong.
- (4) Superseded by the user's decision (LOOK-PLAN.md "User answers 2026-11-18"): no automatic cap in the game. `mc_core::lod_cache_admin` (list with sizes, delete one/all, prune by
  age from `used.txt`, which the game touches on every open); the launcher's Profiles tab "Terrain cache" section uses it, plus `Settings.lod_cache_prune_days` (30, 0 = never)
  pruned at launcher start. The folder key is now seed + bounds only (`SeedInfo::world64`); a changed generator config (content pack) of the same world wipes the
  seed-made sections inside the folder on connect (`purge_stale` lineage rule), real sections stay, mixed ones are dropped only when a save can rebuild them. Folders of
  worlds never visited again are left to the age prune (a seed change makes a new folder).
- (5) `column_ready` requires the leaf in `full_nodes` (all sections resident, none stale); ancestors may be sticky.
- (7) A `MCRS|Gen` naming another world while the keyed cache is open: `LodClient::needs_reopen` -> the game reopens at the new world's folder.
- (8) A changed quality/distance sets `requeue_pending`: the next plan re-prioritises the queue.
- (6) NOT done: a world reset with the same seed/config on a server keeps old builds in unvisited land. Needs a world identity in `MCRS|Gen` (server `world-uid` plumbing into
  `gen_net`, a wire change, a COMPAT bump); `lineage64` is the place to fold it in.
