# STUDIO-P4 (audit 1127: M4, M5, S2, S5 upgrade thread)

- M4: a draft that does not restore completely (config unreadable, pages failed) is moved to `<draft base>/failed-<unix>/` (draft.json + pages.mcsp);
  the message names the folder. The pack texts and the pages are restored even when the config fails. The draft's config text is now `version_file_json()`.
- M5: every window writes to `<base>/<pid>-<nanos>-<n>/` and holds `lock` (std `File::try_lock`, ends with the process). The folder is made on the first
  write and removed on a clean clear. At start the newest draft whose folder is not locked is offered (a draft file directly in `<base>`, the old
  layout, too). Only ONE draft is offered per start; the others stay on disk for the next start (decision: no multi-draft chooser). A restored draft's
  folder stays until the window's own draft is written (or the work is saved), then goes.
- S2: `vkhost::frame_error_action(device_lost)`; on a lost device the host calls `StudioApp::emergency_save` (writes the draft now), shows an `rfd`
  error dialog and exits. The test takes a bool because `VkError::Vk` needs `ash` types the Studio does not depend on.
- S5 (upgrade thread only): worker wrapped in `catch_unwind`; a disconnected channel is an error message. The other S5 workers (farfield, mesh) are in P5.
- No setting, no packet or format change (the draft folder layout is internal; the old layout is still read).
