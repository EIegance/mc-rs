# LOD-PT22-KEEP (slice 3 of PT22-PLAN.md): decisions

Branch: worktree-agent-a07da0c8fd6ebae49. No new setting; env knobs only: `MC_LOD_MESH_CACHE=0` (cache off), `MC_LOD_DEFER=0` (no neighbour wait), `MC_LOD_RETAIN_MB=<n>` (as before).

1. **Mesh disk cache** (`client/src/lod_mesh_cache.rs`): `<lod cache folder>/meshes/pack-<n>.msh`, append-only packs of at most 16 MB; index (section key -> newest
   record) built from the headers at open on a background thread. Key of a record = section key + the content version the mesh job already computed (section +
   six neighbours + merge key) + an option byte (light plane, plane merge, morph) + `MESHER_VERSION`. **Bump `MESHER_VERSION` whenever `mc_lod::mesh` or what `mesh_job_full`
   puts into a mesh changes** (slice 8's column mesher must). A hit checks the payload checksum; a bad record is a miss. Empty meshes are kept too.
2. **Budget**: a quarter of `lod_cache_mb` (`share_of`); the store gets the rest (`LodStore::reserve`, never under half of the budget). Eviction = the oldest
   pack file goes whole (no LRU on hits: a revisit of old land that sits in the oldest pack is lost with it). Chosen for simplicity; a repack on hit is the upgrade.
3. **Neighbour wait**: a wanted section is not meshed while a horizontal same-level neighbour node is in the plan, has no section in the store and is not answered
   (gated caches only: server or seed fed); released when the neighbour lands or after 2.5 s (`DEFER_MAX`). Vertical neighbours are in the same node. An ungated cache
   (imported save) holds nothing back.
4. **Retain budget by tier**: 64 MB iGPU (as before), 256 MB discrete, 512 MB discrete with resizable BAR ("Ultra"); `vk_backend::lod_retain_tier`. The renderer
   already drops what it has no room for (held sections go first), so a larger budget cannot overfill it.
5. **Populated swap**: nothing to do in the client. `render-vk` `swap_in` already crossfades any replaced section (ghost + new entry) when the hierarchy walk and
   Level Blend are on, so the quick-land -> populated replacement goes through the swap crossfade as long as it arrives as a replacement of the same key (the view hands it over
   as one). Not touched: `render-vk/src/lod/*` belongs to the SHADE builder.
6. **A mesh's version is its own checksum** (`lod_mesh_cache::mesh_sum`), not the neighbourhood hash: a neighbour that changed where the mesh does not read gives the
   same mesh, the same version, and nothing is sent to the renderer (no re-upload, no swap ghost). Half of the cold flight's jobs were such repeats. The neighbourhood
   hash (own + six neighbours' content versions) stays the disk key. The disk lookup is made from the store's version index (`LodStore::meta`), so a hit reads and decodes
   no section; a miss reads them as before and keys its record from what it read. Records are zstd level 1 (uncompressed, one flight overran the 512 MB share).
7. Items (3) and (4) of L4 (empty mesh keeps its key, gate start flips) were slice 1.

Not done / left: the first warm revisit still misses most records (stale = another version of the same key: the near nodes are made quick land -> populated on each
session, and coarse mips change as more fine land arrives); jobs per upload stays above 1.2 (6 neighbours are asked for again with every landing section, now cheap
and unsent when equal). A per-section mesh LRU on hits (repack) and a seed that does not rewrite equal content are the next steps.

Compat: no packet, id or world format change (the cache is client-local and rebuilds), so `mc_update::COMPAT` is not bumped.
