# STUDIO-P5: minor robustness fixes (audit 1127, package P5)

Scope: S3, S4, S5 (farfield, mesh), S6 of `studio-audit-1127.md`. Only the files P5 names, plus `farfeed.rs` (the one accessor the
view needs) and `view3d.rs` (shows the far-field error in the status line).

Decisions taken alone (not settled by the audit):

- S3: a PNG is refused when its header is over 64 Mpx (width x height, checked after the header is read and before the pixel buffer is
  allocated), and a file over 256 MiB is refused before it is read (`sculpt::read_png_file`). Error text: "at most 64 megapixels".
- S4: the preset scan runs on a worker thread (`preset-scan`), at most every 10 s. The menu shows the last finished scan (empty until the
  first one ends) and the thread asks for a repaint. Per file, the parse result is cached by (length, mtime); a file over 4 MiB is skipped
  without being read; the 200-file cap is kept. The built-in presets are computed on the worker too.
- S5 farfield: a generator panic is caught in the worker; the chunk is answered with an error (so `pending()` reaches 0 and the worker
  lives on); the first error of the current inputs is shown in the status line ("far field failed: ..."); new inputs clear it.
- S5 mesh: each chunk's panic is caught (that chunk is a hole in the mesh), and the scope's panic is caught too, so `MeshMsg::Done` is
  always sent. The `Scene::new` call is not wrapped (it does not panic on any input the UI can make).
- S5 upgrade thread (`main.rs`) is P4's, not touched here.
- S6: `flythrough::sweep_stale` removes `flythrough-<pid>-…` and `mc-studio-blend-<pid>-…` folders whose process is gone (Windows:
  OpenProcess; elsewhere /proc), last written at least 1 day ago, not our own pid, and without the `KEEP` marker. A kept fly world now
  gets a `KEEP` file, so the sweep never removes it. The sweep runs at `TempWorld::create` and at each blend preview's temp folder.
  Sweep is the only user of the process check.
- Tests: PNG header 60000x60000 refused; 5 MiB pack skipped and an unchanged folder parsed zero times; generator panic ends its tiles and
  shows the error; stale dead-pid folders swept, kept / live / foreign folders stay.
- Not done: the audit's "PNG header of 60000x60000 refused before the allocation" is tested by header only (no allocation counter).
