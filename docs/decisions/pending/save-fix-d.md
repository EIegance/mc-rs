# SAVE-FIX-D (package D of save-safety-audit-1127: F6, F9-F12)

Decisions (no setting: data safety, behaviour only changes when something fails):
- F9 (mc-server `save_writer.rs`): a failed queued write is kept (one per file) and tried again at the next `submit` (next autosave) and at every
  `drain` (`save-all`, `stop`, logout writes); a newer write of the same file replaces it. Not the host's dirty flag (that is package B's file).
- F10 (`lib.rs` login): a gzip-valid player file the reader rejects logs in fresh (a new player entity: the reader may have half filled the old one),
  kept as `NAME.dat.corrupt`, then `.corrupt.1`, `.corrupt.2` (never overwritten). Small edit in `lib.rs` login_at + a helper at the end of the file.
- F11 (Server Manager): Duplicate of a running profile uses `with_save_off` like the backup (backup already did on main); both check free space
  (`mc_host::worlds::check_backup_space`, reserve 512 MB; backup counts half the world size as the zip, duplicate the full size). Free space is only known
  on Windows (`mc_update::sysutil::free_space`); the Linux agent has its own check. The setting-free refusal text names the sizes.
- F12: `PropsFile::save`, launcher `set_server_property` and the four `*_config_file.rs` write through a synced temp + rename
  (`mc_core::atomic_io::write_atomic_text`, `mc_settings::file::write_atomic_bytes`). An unreadable or non-UTF-8 `server.properties` is refused (launcher,
  Server Manager editor reload, remote `level-name` change), only NotFound starts a new file.
- F6 (agent stop timeout): the supervisor (via `ServerProcess::stop_overdue_after`) counts the child's `/proc/<pid>/io` `wchar + write_bytes` as a sign of life
  next to console lines, so a silent save that still writes is never killed after 90 s. A hung process (no output, no writes) is still killed. Windows: no
  counter (unchanged: the manager only asks). Package B's "Saving the world: N/M" lines are not needed for this but keep working with it.
Not done: nothing of D. F9/F10 live in mc-server files named in package B (`lib.rs`, `save_writer.rs`): small, disjoint hunks; a merge conflict with B in `lib.rs` is possible.
