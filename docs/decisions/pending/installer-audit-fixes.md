# installer-audit-fixes (audit 2026-11-25)

Fixed: M1, M2, M3, S2, S4, S5, S7. Not done: S1, S3, S8 (bigger changes, no safe small fix). S6 unconfirmed: no change.

- M1: `folders::is_kept_data_folder`: a folder holding only `data\` (with something the launcher made in it: launcher.json, profiles, client-rust, ...)
  plus the setup's own leftovers is accepted by `check_folder` and by Browse (no `Minecraft 1.6.4 RS` subfolder added). Setup then installs over it
  and never touches `data\` (an existing launcher.json is kept). Structure-based, no marker, so folders left by older uninstallers work too.
- M2: worlds in `client-rust/saves` are copied as units into `<name>.importing`, renamed into place; a taken name becomes `<name> (imported)`,
  then `(imported 2)`... The folder name changes, the LevelName inside level.dat does not (two worlds may show the same title). A second import of the
  same old install makes a second copy (nothing is skipped by name any more). Server Manager `servers\` folders still merge file by file (unchanged).
- M3: fixed in the launcher, not the client: the game's stdout/stderr go to `launcher-console.log` in its game folder (temp folder fallback), tailed
  by the launcher; no pipe can break. A client started by something else with a closed pipe would still panic on print (not changed).
- S4: offline setup uses `update_guarded` like the web source. S5: `ProgramFiles(x86)` is Machine scope. S7: "Open in the Rust port" is refused while a client runs.
- S2: `Settings::load_from` keeps `launcher.json.bad`; defaults to Rust when `install-info.json` is next to the launcher.
- S6: not confirmed: PowerShell hands the paths as UTF-16 to WScript.Shell (COM/BSTR), which stores Unicode targets; needs a VM test with a Cyrillic profile.
