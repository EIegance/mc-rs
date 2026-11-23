# SRV-SAVE-THREAD (code-only, not compiled)

- Only the autosave (`Host::autosave`, the 900-tick path incl. the `save-off` player save) queues file writes (`save_writer::asynchronous`). `save-all`, `stop`, logout saves and tests write at once, after waiting for the queue, so no older queued write lands after a newer one.
- Dirty flags (villages, scoreboard, maps) are cleared when the write is queued, not when it succeeded; a failure is logged by the writer thread (`<label>: <error>`), and the data is rewritten at its next change (as a failed sync write was).
- A queued, not yet started write of the same file is replaced by the newer bytes (coalescing).
- `mcrs_villages.dat` is no longer read before each save. The checks moved to the load: undecodable -> `.corrupt` (as before), unreadable or newer version -> `VOX_LOAD_FAILED` (new: the newer-version case); saves leave that file alone.
- Readers of `players/` (login, saved spawns, saved-name list) call `save_writer::drain_pending()` first.
- Not moved: chunk NBT/gzip building, `write_backport_stamp`, `write_fallbacks_file`, the session-lock check (tick thread, no fsync of note).
