# audit-leftovers-1125 (leftovers of lodsvc-audit-2, combat-cleric-fixes S4, downloads-audit-fixes S3)

- LOD refresh: `run_refresh` checks every commit and the mip rebuild. On a failure the region is forgotten (`forget_regions` + `forget_chunk_times`: not ready, no
  stamp, no state row, no session mark), the run stops, and the server's next look finds a not-ready region and imports it again (the import's failure path).
- LOD corrupt record: `LodStore::get` that drops a record that does not decode also reports the whole region on the eviction feeds (`note_lost`), so the ingest
  forgets it was imported (re-imported, the section is put again) and a client view asks for the nodes again. Not done: `get_bytes` (the server's wire path) does not
  decode, so a bit-rotted payload is still sent once; the receiving client's `get` heals it and asks again. A checksum per record would fix it (format change).
- Cleric summon cooldown: `VoxVillager::summon_cd` (world time), saved as `Summon` in the `Vox` compound, `nbt::VERSION` 6 -> 7 (a V6 record loads ready). The
  runtime `MinionRt::cd` map is gone. `mc_update::COMPAT` 52 -> 53 (world format).
- Offer cap: client side, `OfferLimiter` (6 offers per 60 s, always on, no setting); the offers past it are ignored with a note and the packs held stay. A join is
  one offer and a live publish one more. The empty offer (drop the packs) is not counted. No server-side limit (the server only sends what changed).
