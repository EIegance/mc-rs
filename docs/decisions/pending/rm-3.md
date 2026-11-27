# RM-3 agent handlers (fs / worlds / backups): decisions (builder, 2026-11-26)

Plan sections 2, 3, 5, 7. Closest reading of the plan; change freely. No `mc-settings` row, `mc_update::COMPAT` not bumped (no game packet / id / format).
New deps of `mc-agent`: `cap-std 3.4`, `sha2 =0.10.9` (as mc-remote), `zip 9` (deflate, as mc-host); `Cargo.lock` carries them (generated on the VM).

- **Contract for RM-6 / RM-7 (answers).** `fs.list {server, root, path, page?}` -> `{entries:[{name, kind: file|dir|link, size, mtime}], has_more, total, page}`
  (200 per page, folders first, then name case-insensitively; `*.mcpart` hidden). **`has_more`, not the plan's `more`**: `more` is the protocol's own
  RES field (a RES with `more:true` is a header and the request never completes). `fs.write {.., size, mtime?}` / `fs.text_put {.., if_sha256?}` /
  `agent.put_lang_jar {size, sha256}` use `Conn::upload` (header RES `{resume_from}`, DATA, END, final RES `{size, sha256}`); `mtime` = unix seconds.
  `fs.read {.., offset}`, `fs.text_get`, `fs.zip {paths[]}` (`""` = the whole root without a folder name) use `Conn::download` (END `{sha256, size}` / `{entries}`).
  `fs.copy` / `fs.delete` answer `{bytes}` / `{deleted}` after `{"t":"progress","done","total"}` EVENTs (bytes for copy, items for delete).
  `fs.watch {server, names[]}`: header RES `{files:{name: sha256|null}}`, EVENTs `{"t":"change","name","sha256"|null}`, 2 s poll, ends on CANCEL.
  `worlds.list` -> `{worlds:[{name,size,files,dims}], level_name}`; `worlds.copy {world, new_name}`; `backup.now {server, world?}` -> `{file,size,world,save,deleted[]}`
  (`save`: confirmed / unconfirmed / server_gone / none); `backup.list` -> `{backups:[{file,world,size,mtime}]}` newest first; caps added: `files worlds backups`.
- **An upload that fails midway is answered only after the agent has read it to its END** (`Inbox::fail`): `Conn::upload` does not look for an early RES while it
  sends, so an early error would leave it waiting for credit for ever. A cancelled / broken upload keeps `<name>.mcpart` for the next `resume_from`; a wrong
  size or checksum deletes it.
- **Confinement.** cap-std refuses `..`, absolute paths and links out of the root (`bad_path`, also `EXDEV`/`ELOOP`); the same goes for copying a link that
  points out (cap-std will not create an absolute symlink), so the file API can never create one. Links inside the root are followed by read / write / list of the target.
- **Transfers**: at most 4 per paired PC (key), counted over `fs.read/write/text_*/zip` and `agent.put_lang_jar`; the fifth gets `busy`. Free-space check
  (statvfs, 1 GiB floor, `fs_api::MIN_FREE_BYTES`) before writes, copy, world copy and the jar: `no_space`.
- **Backups.** Retention (`keep` of the server's config, never below 1) also applies after `backup.now`, for that world's `<world>-<stamp>.zip` only. A stamp that
  exists already (two backups in one second) is bumped by a second. Locks: one backup / world task per server (`busy`), also against `worlds.delete/copy`; those
  two are `running` while the server is starting / running / stopping.
- **Schedule** (`backup::tick`, run by a daemon thread every 5 s; `DaemonOptions::schedule=false` in tests): slots are `at` (local time) and every `every_hours`
  from the latest `at` (a step that does not divide 24 drifts back to `at` each day). First sight of a server: no backup, the first one at the next slot, and the
  world counts as "played". "Played" = the agent saw a join (` joined the game`) or a player online since the last backup; kept in `state/backups/<server>.json`
  `{last_unix, played}`. A skipped / failed slot waits for the next slot (a busy one retries at the next tick). A server whose world folder has no `level.dat` is skipped.
- Touched RM-2 files: `daemon.rs` (the scheduler thread, `DaemonOptions::schedule`), `ops.rs` (three register lines), `lib.rs`, `bin/fake_serve.rs` (`join NAME`
  prints `NAME joined the game`), `tests/agent.rs` (the "unsupported op" example was `fs.list`, which is real now).
