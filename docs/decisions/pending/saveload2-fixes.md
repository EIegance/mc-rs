# saveload2-fixes (fable-saveload2-1125 M1, S1-S8)

Decisions the report did not settle:

- M1: `Live::send_marking` flags a command; `poll` answers `Out::Published` / `Out::PublishFailed`. The pages are marked saved on `Published`
  only. A connection lost with a marking command in flight counts as failed (the publish may or may not have arrived: the pages stay modified).
  Edits made between send and answer are marked saved too (the Publish buttons are disabled while a command is pending, the window is short).
- S1 draft: `%APPDATA%/mc-world-studio/draft/` (`MC_STUDIO_DRAFT` overrides; none in a `MC_STUDIO_SHOT` run). Written every 30 s while something is
  modified (`draft.json` = config + pack texts, `pages.mcsp` = structures / entities / loot / atmosphere as a pack; a page that does not build is left
  out), removed on a save / apply / publish (nothing modified), a clean close or an answered "Discard". Offered at start as "Recover unsaved work".
  After Restore the draft files stay until the work is saved. Not covered: a stamp being sculpted, the 3D / map view state.
- S3: `mc_worldgen_config::pack::write_synced` (create + write + `sync_all`) before each rename: pack, part, `.mcwg`, `.mcsp`, content lock.
  Parent-folder sync is not done on Windows (the `mc-core` `write_atomic` does it on Unix).
- S4: a failed pack move puts every file back; `.moving` files found at `open` get their name back (number bumped when taken).
- S5: restore and duplicate accept any single safe path component (`valid_world_folder`, up to 200 chars; no `/ \ : * ? " < > |`, no leading dot);
  profile names keep the strict `valid_name`.
- S6: backups are written to `<name>.zip.part`, synced, renamed; leftover `.part` files are swept at the next backup.
- S7: backup / duplicate / import copy skip links and junctions with an `eprintln!` line (the link itself is not copied).
- S8(b): `lod_cache_admin::prune_to_total` with `TOTAL_CAP_BYTES` = 10 GB, oldest `used.txt` first, locked folders stay. Runs at launcher start
  (also with prune age "never") and in the client when a cache folder is opened. Not a setting yet. Left open: S8(a) (rolled-back save keeps its
  cache: needs `LastPlayed` in the id file) and "delete the local folder with its world" (the launcher world delete was not reviewed).
