# STUDIO-P13 (studio audit 1127 packages P1 + P3: M1, M3, S1)

- **M1.** Packs, the admin publish and the server's version answer write the config with `version_file_json()` (keys at their default left out;
  falls back to the full text when the stripped one would not read back equal). `pack::read`: a world gen part that does not read (unknown key,
  newer format, bad biomes.json) is a warning plus `worldgen: None`; the raw `worldgen/` entries stay in `entries` (re-export, `with_meta` and
  `merge_over` keep them; `ContentPack::worldgen_unreadable()`). Structural damage (the three parts not going together) still refuses the pack.
  `ClientSession::on_chunk` holds a pack that does not read at all (hash-checked, not cached), pushes a note into `notes` (shown in the client log),
  and the join completes with `Ready`; `packs()` already skips it. No kick, no COMPAT bump (no packet change).
- **M3.** `PackRecord.unreadable: Option<String>` (serde default, omitted when None): a pack file that does not read keeps its lock record
  (enabled, id, sha of the last good read) with the reason. The audit text said "`enabled: false`"; I kept the record as it was (enabled) so a
  repaired file comes back on by itself, and block the switch instead: `WorldContent::unreadable` + `worldgen_blocked()` (a skipped enabled file,
  or an active pack whose world gen part does not read) make `worldgen_pending()` None, with a warning in the open log. `add_pack` replaces the
  file whose recorded id matches an unreadable record (same file, no second copy).
- **S1.** `world::undo_add(world, &AddReport)` puts the packs folder and lock.json back byte for byte (from the add's backup; `AddReport.prior_lock`
  for a world that had no packs) and drops that backup folder. `Host::publish_content_merging` and Studio `apply_pack_to_world` call it when the
  world gen part does not fit / does not apply: "nothing was changed: <why>". A failure of `c.save()` after a successful worldgen publish is not
  undone (the worldgen is live by then).
- Not done: M2/M4/M5 (other packages). The host test reaches the plan failure by filling the world's biome registry (no free id).
