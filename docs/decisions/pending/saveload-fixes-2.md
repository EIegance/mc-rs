# saveload-fixes-2 (2026-11-25): S2-S4, S6-S10 of fable-saveload-1125.md

Data safety, no setting. Rule: a file that exists but cannot be read is never overwritten; an undecodable one is copied to `.corrupt` first.
Continues `saveload-fixes.md` (M1-M3, S1, S5).

- S2: a region file `RegionFile::open` rejects (damaged sector table) is moved to `r.X.Z.mca.corrupt` (`.corrupt.N`, never replaced) and the
  region starts empty, so what is built there is saved. Vanilla kept the file and dropped every save of that region; the bytes are kept and the
  chunks regenerate as before. A move that fails (or a newer session lock) keeps the old behaviour (nothing written).
- S3: `load_maps` raises the map counter to the highest `map_N.dat` on disk (idcounts missing / behind / undecodable); a bad idcounts is kept `.corrupt`.
- S4: map / scoreboard / villages / idcounts are read with retry. Unreadable = marked (`VOX_LOAD_FAILED`) and every save of it skipped (this session's
  changes to that file are not saved, said in the log; the world still opens: refusing the open for a scoreboard seemed too hard). Undecodable =
  `.corrupt` copy, then replaced.
- S6: stats files: temp synced, `.old` not deleted before the rotation; a file that does not parse falls back to `.old`, then `.tmp`. This changes
  vanilla's "damaged file = empty record" for a damaged file only (the existing test `a_corrupt_file_is_ignored_and_the_old_one_is_the_fallback`
  asserted 0 and now asserts the `.old` value); no setting, it is recovery of a state normal play never reaches.
- S7: launcher exit waits like the Server Manager (90 s without a console line, 10 min cap) instead of 5 s.
- S8: client: `shutdown_signal` handlers + a watcher thread that saves the open world (`exit_save`, 20 s) and ends the process; human runs only
  (not `--screenshot` / test windows).
- S9 / S10: fallbacks.json and backports.json go through a synced temp file. Unparseable: `.corrupt` copy, then rewritten. Unreadable or newer format:
  never replaced. A bad / unreadable backports stamp keeps every backport block and the mounts on load (nothing erased); the next save repairs it.
- Skipped: none. S6's sync / no-delete-before-rotate changes have no test that distinguishes them (the fallback to `.old` has).
