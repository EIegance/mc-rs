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

Rig (arm c cold, then arm f warm revisit, same exe, `MC_LOD_MESH_CACHE=0 MC_LOD_DEFER=0` as the A/B; `[lod-order]` lines, pictures `U:/mcwt/reports/pt22-keep/`):
rings 1-8 full 4.7 s with the cache vs 8.0 s without (the 16-22 s of the 0.7.22 arm f is mostly slice 1); unready leaves 1678 vs 2296 at 8 s, 1202 vs 1513 at 16 s;
BUT 606 vs 316 at 32 s and 740 vs 418 at 56 s (the tail of the warm flight is slower with the cache: more uploads, 21.5k vs 16.5k, cause not found). Cold flight (arm c): 48.5k jobs
for 17.5k uploads, half of the jobs give a mesh equal to the resident one (now unsent: 15 % fewer uploads than the old arm c). Mesh jobs per upload on the warm flight: 1.7 (was 3.0 at 8 s).
The target < 3 s for rings 1-8 and < 1.2 jobs per upload is NOT met. **Default is on; the user decides whether to keep it on** (`MC_LOD_MESH_CACHE=0` is the switch).

Not done / left: the first warm revisit still misses most records (stale = another version of the same key: the near nodes are made quick land -> populated on each
session, and coarse mips change as more fine land arrives); jobs per upload stays above 1.2 (6 neighbours are asked for again with every landing section, now cheap
and unsent when equal). A per-section mesh LRU on hits (repack) and a seed that does not rewrite equal content are the next steps.

Compat: no packet, id or world format change (the cache is client-local and rebuilds), so `mc_update::COMPAT` is not bumped.

## KEEP-2 (second try, 2026-11-26)
- **Keys were already content hashes** (section content version = hash of voxels + fill; no session counters). The misses are *states*, not instability: the cache
  kept only the newest record per key, so a section meshed in several neighbourhood states (a neighbour absent, quick land, populated, ...) lost the one a revisit
  needs. Now a key keeps its newest `MAX_PER_KEY` = 4 records, one per version, and a mesh equal to one the key already has is a 72-byte alias record, not a copy
  (pack format 2: `MAGIC` changed, first-try packs are discarded at open; `MESHER_VERSION` unchanged). The header carries the seven versions the record was made
  from; `[lod-order]` prints why lookups went stale (`stale N: own a nb b`).
- **Tail regression: not a code fault.** The first try's A/B ran the off arm on a seam folder earlier flights had already filled. From identical copies of one cold
  folder the cache-on arm is better or equal at every time point, with the first-try exe too (oon vs ooff), and `deferred` is 0 on a warm flight (the neighbour wait
  and the pack I/O are not involved).
- **Unchanged input**: a re-asked section whose resident mesh was made from the same input (versions of itself and its neighbours, options) answers "unchanged" from
  the store index alone: no read, no mesh, no send (`res_unchanged`). Measured effect small (<= 400 of 48k cold jobs): the repeats that remain have another
  neighbour version whose change the mesh does not read (`results same` is half the cold jobs). Next step: key on what the mesher reads of the neighbours (face
  layers, the lowest layers of the section above, the fill plane) instead of their whole version; needs a border hash in the store index (codec change).
- Hit rate: warm revisit 1 65 % in the first 8 s, revisit 2 83 % in the first 8 s, 57 % over the 60 s flight (later jobs are for sections that landed in a new
  state). Jobs per upload stay 1.6-1.9 (hits count as jobs; jobs that made a mesh per upload: 0.3 at 8 s). The < 3 s / < 1.2 targets are not met.
- A/B table: report `U:/mcwt/reports/agent-abafd6aa02e804115.md`. The cache stays on by default.
