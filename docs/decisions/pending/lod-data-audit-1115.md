# LOD data audit 1115: decisions

Source: U:/mcwt/reports/lod-data-audit-1115.md. Look of correct LOD terrain unchanged; only data now matches the world.

- H1 "known empty": real air a chunk reports (a row with no block) is `voxel::KNOWN_AIR` (air, biome 0, sky 15) and an all-air
  section holding it IS stored (`Section::is_no_data` decides removal, not `is_all_air`). Cost: one small (usually uniform)
  record per empty row of every explored column, at every level the mips reach. `OPEN_AIR` stays "no data" (see M3). Mips,
  `put_node` fill and `commit_l0` only take seed blocks where a voxel is `OPEN_AIR`.
- M3: `OPEN_AIR` biome is now 255 (`NO_DATA_BIOME`); a mip group casts no biome vote with it unless the whole group is no data.
  Plain 0 (`Section::empty`) still counts as "no data" for storage.
- H2: the store keeps `seed-stamp.txt` (the stamp its Mixed sections' seed terrain is from). `SeedSink::purge_stale` with another
  stamp removes ALL Mixed sections (real and seed voxels are not separable), deletes `import-d*.txt`, and the next tick plans the
  last import again; mips are rebuilt from the surviving Real sections. Real data outside the import radius is re-read only when
  the player gets there; edits of an unsaved live chunk return with the next snapshot.
- M4: `LodStore::take_evicted` reports deleted region files; the ingest drops those save regions from the import state files,
  ready set, refresh bookkeeping and session set (done on the live worker from `tick_flush`).
- L7: region file times are nanoseconds (old `import-d*.txt` seconds values never match: one re-import).
- M5: `lod_tables::tint_color` uses `client_bands::get(id)` for ids > 22 (grass, foliage, water); the table is rebuilt when the
  band list generation changes.
- L6: `net_client::chunks::unload` snapshots chunks the LOD client still waits for (watch set) before removing them; the
  snapshots are submitted from `LodClient::chunk_unloaded`.
- Versions: `codec::FORMAT` 4, `lod_channel::VERSION` 5, `COMPAT` 37. `codec.txt` in the client cache root: another format
  removes `import-d*.txt` and `seed-stamp.txt` (the store itself rebuilds on a format byte mismatch).
- Not done: a server-side stamp for Mixed sections (servers have no seed); `lod_seed` sections still hold "known" biome air in
  their own Dense slabs (harmless: only block voxels are copied out of seed sections).
