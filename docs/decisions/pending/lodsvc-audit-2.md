# lodsvc-audit-2 (audit lod-service-audit-1124: S1 rest, S3, S4, S5, S6)

- S3: `Core::commit` and `flush_pyramid` return success. A region whose commit, mip rebuild or fsync failed is not recorded as imported, not marked ready,
  its `chunk_saved` times are dropped, and the run stops (the next plan / 30 s refresh reads it again; the rest would fail the same way). The refresh path
  (`run_refresh`) still ignores a failed commit (left).
- S4: `LodStore::sync_all` (fsync of the files appended to since the last call, closed ones by path) runs before `record_imported`; the compaction copy is
  synced before its rename; `import-d<dim>.txt` is written to a temp name and renamed. A torn tail cut or a file dropped (bad magic) when a store file is
  first loaded is reported on the eviction feeds (`take_evicted` / `take_evicted_view`, not counted as a budget eviction), so the ingest forgets the region
  (state file, ready, session) and the next refresh imports it again, and a client view asks for its nodes again. Not covered: a file that lost whole
  records at a record boundary without a sync (only the fsync before the record helps there); a single corrupt record (`get` drops it, no re-import).
- S5: `LodService::open` (version bump `remove_dir_all`, store scan) runs on a `lod-svc-open` thread; until it is there `lod_tick` returns early (Hello
  stays due, Caps come after). The region folder listing runs on a `lod-list` thread every 100 ticks; a node is "not ready" until the first listing is in.
- S6: a new plan does not stop the region being imported (only closing the ingest does); the old job ends before its next region. The pause wait of the import no
  longer ends on a new plan either. REPLAN_CHUNKS 24 -> 8 (= IMPORT_MARGIN) so a player never sees a region outside the plan radius (a hole at the rim until
  the next replan); replans are cheap now.
- S1 rest: a region outside the last plan's radius (`DimInfo::in_plan`, planned centres + radius) counts as ready for `node_ready`; the node is answered as it
  is and a `Dirty` follows when a later plan imports it.
- No wire change, COMPAT not bumped. Client constants (`lod_client.rs` REPLAN 24 / MARGIN 32) untouched.
