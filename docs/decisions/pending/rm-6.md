# RM-6 Files page, local + remote (builder, 2026-11-26)

Plan `docs/extensions/remote-manager/PLAN.md` sections 4 and 7. Closest reading of the plan; change freely. No registry row (not a game setting),
`mc_update::COMPAT` not bumped (no game packet / id / format). New dep of `server-manager`: `sha2 =0.10.9` (as mc-remote / mc-agent; `Cargo.lock` edited by hand).

- **Structure.** `files_ops.rs`: trait `FileOps` (list, download, upload, zip, text_get/put, mkdir, rename, copy, delete, tail; all blocking), `LocalFiles`
  (std::fs, `RelPath` names, a link that leaves the root is `bad_path`) and `RemoteFiles` (the agent's `fs.*` over `SharedConn`, asked again per call so a
  reconnect is used at once; `HostLink::conn` became `pub(crate)`, the only edit outside the owned files besides `main.rs` / `view.rs` / `ui_misc.rs`).
  `ui_files.rs`: the page; every op runs on a worker thread, the page polls. `files_tab` / `read_text` / `FilesState.{rel,entries,open}` / `reload_files` are gone;
  `FilesState.ui` holds the page. The old "Add client update..." button stays on the main page's card only (the Files tab had a second copy).
- **Resume.** Downloads go through `<dest>.part` and continue from its length (also after a Manager restart), checked against the agent's whole-file sha256, then
  renamed. Uploads resume through the agent's `.mcpart` (`resume_from`). A lost connection (or `busy`) makes the transfer wait ("Connection lost. Waiting to
  resume...", at least 1 s, then until the host answers) and try again for ever until Cancel. A zip download has no resume (built on the fly): it starts again.
  A local read / write error inside a transfer is `io`, never "connection lost" (guarded sink / source). At most 3 transfers at a time (the agent allows 4).
- **Folder upload = one transfer** (sub-folders created first, then the files in order, one progress bar); symlinks on this PC are skipped. Existing files are
  **replaced without asking** (like the agent's `fs.write`); no overwrite prompt yet.
- **Editor.** Files up to 2 MiB that are UTF-8 open in the editor (Ctrl+S saves with `if_sha256`). Conflict: the message "The file changed on the server; your
  edit was not saved." plus "Reload from the server" and "Save mine anyway". A text file over 2 MiB shows its last 256 kB read only (not just `*.log`);
  binary files are refused with "Use Download". Closing or navigating with unsaved text asks; switching to another server does not (the view is dropped).
- **Copy / Move = Copy, Cut, Paste buttons** (and the right-click menu), no "Copy to..." dialog; a copy into a folder that has the name gets "name copy",
  "name copy 2"; between the server folder and Backups is refused. Rename F2, Delete key (Ctrl+C/X/V are not bound: egui turns them into clipboard events).
- **Links** (symlinks on a Linux host) are listed as `name (link)` and behave as files (the agent follows them inside the root); local copy skips links, the
  agent keeps them.
- **Times** are shown in this PC's time zone (`LogStamp::from_unix_local`), also for remote files.
- **Tests.** `files_ops::tests::suite` is the one op suite (list / mkdir / upload / text with conflict / copy / move / zip / download from an offset / tail /
  delete) run on `LocalFiles` and (unix) on `RemoteFiles` against an in-process agent on 127.0.0.1; plus drivers (resume, `busy`, cancel, checksum), and the page's
  model without a window (`ui_files::tests`).
