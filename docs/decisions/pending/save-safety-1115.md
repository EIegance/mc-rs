# save safety audit 1115 (fixes)

Source: U:/mcwt/reports/save-safety-audit-1115.md. Finding 2 (villager chest edits not dirtying chunks) is fixed on
worktree-agent-a99e539e4cb9531bd (7830624a2) and not touched here.

Coordinator decisions
- (3) Spectator saved while `spectator-mode` is off: the player file keeps `playerGameType 3`
  (`Net::kept_spectators`; the next save writes 3 back while the player is still in the survival mode the load made of it; any
  `/gamemode` or `set_game_mode` drops the keep), and the player logs in at the top non-air block of their column (feet one above it;
  an all-air column leaves the saved position). Under `force-gamemode` the server's mode replaces the saved one, as in vanilla: not kept.
- (4) Worldgen version files (`worldgen/versions/*.json`) are written by `WorldgenConfig::version_file_json`: the hash's default strips
  (added keys at their default, default deep / cave-builder / empty bands) apply, the graph editor positions stay. The strip is used only
  if the text reads back as the same config (else the full document is written). Old files with every key still read. `pretty_json`
  (packs, Studio) is unchanged.

My own choices
- (9) `world/vox/nbt.rs` `VERSION` 2 -> 3 (`Dry`, `Killed` were added without a bump). A rolled-back build keeps V3 villager records raw and
  leaves a V3 `mcrs_villages.dat` alone (VOX village features are inert there; no data is dropped). Rule from now on: bump on every added key.
  `mc_update::COMPAT` not bumped (server-side data only, no client or packet change).
- (5) `mcrs_villages.dat`: a file that does not decode is copied to `mcrs_villages.dat.corrupt` (first time only) before it is replaced; one
  that could not be read at the load (or at the save) is left alone; the write goes through `guard_file` + `write_atomic`.
- (8) A rider whose vehicle chain does not read is kept whole in `foreign_entities` (chunk entities); a player's `Riding` that does not read
  is kept per player name (`Net::kept_riding`) and written back by each save until the player leaves. Changes a vanilla-world case only
  when a vehicle tag cannot be read (before: the vehicle and its contents were dropped).
- (1) Art scan reads `MCRS.Deep` / `MCRS.High` blobs; a blob that does not inflate counts as `unreadable` (prune refuses).
- (6) Sonar: chunk marked dirty when a ping takes a dust. (7) Egg on spawner: chunk marked dirty. No tests (low).
