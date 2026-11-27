# AUDIT-0723-MESHCACHE (P1: F1-F5, F8 of audit-0723-new-code)

Files: `client/src/lod_mesh_cache.rs`, `lod_render.rs`. No format change, no MESHER_VERSION / COMPAT bump (record layout unchanged).

- F1: a failed pack write or pack creation sets `write_failed` (no more puts this session); the empty pack just created is deleted; `scan` deletes 0-valid-length packs.
- F2: a record that fails read / checksum / decode is removed from the index (with every entry pointing at the same payload), so the next put writes it again.
- F3: decompress buffer sized from the zstd frame header; no content size or `> MAX_RAW` (64 MB) is a miss. A header `len > MAX_RAW` is a miss before the read buffer is allocated.
- F4: `scan` reopens the newest pack for append while `< PACK_MAX` (one pack per join no longer); read handles capped at 64 (lowest pack id dropped).
- F5: a hit compares the full seven `parts`, not only the 32-bit version.
- F8 (decision): the mesh cache lives in `LodView`, `lod_client.rs` only holds the store. Instead of calling the cache from `LodClient::apply_settings`, `LodView::update` compares `store.budget()` once a second (cheap lock) and, on a change, calls `MeshCache::set_budget(share)` + `store.reserve(share)`. lod_client.rs is unchanged. Lowering the setting trims within about a second.
- Write latch is per session (LodView lifetime); a transient failure disables mesh caching until the next join. Accepted: the cache is only an accelerator.
