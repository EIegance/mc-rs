# INST polish decisions (host data folder, first-run import prompt, Program Files updates, HOW-TO)
- Server Manager host files: `published/`, `builds-settings.json`, `firewall-builds.json` live in `<install>\data` when the folder has `install-info.json`
  (`builds::data_dir`), else next to the exe. First start moves an older store over (`migrate_to_data`: rename, else copy + delete; never overwrites; a name
  already in `data` leaves the old one where it is). The default build source is still searched from the exe folder.
- New crate `crates/portable-import` (std only): INST-5's finder / describe / copy moved out of `installer` (which re-exports it) so the launcher reuses the
  same code without a build.rs / icon resource clash. `INITIAL_LAUNCHER_JSON` and `dir_size` moved with it.
- Launcher import offer (`import_prompt.rs`), Play page banner: only for a setup-made install (`install-info.json`), no `data\client-rust\saves` entries and no
  `data\import-prompt.json` with `never`. Search runs in a background thread (fixed drives via GetDriveTypeW, the setup's search roots); the old install with
  worlds and the most data is offered. Import = the setup's default ticks (Server Manager servers/backups stay out); nothing existing is overwritten; the old
  folder is only read. After the copy the launcher offers "Restart now" (it reads settings/profiles/options at start). **Not now = hidden until the next
  launcher start** (asked again while there are no worlds); **Never = flag file**. Not shown in screenshot mode. Not screenshot-checked.
- Program Files updates: when the install folder is not writable for the user (`elevated_update::needs_admin`, a probe file) the Update button runs
  `mc-launcher --elevated-update <install> <base>` through PowerShell `Start-Process -Verb RunAs -Wait` (one UAC prompt per update); it re-checks the host and runs
  the same `run_update`, writes the record, and for a new launcher starts the self-update helper elevated with `--deelevate` (the new launcher is started via
  Explorer so the game does not run as admin). Exit codes 0 / 10 (launcher staged: the normal launcher closes) / other = failed (reason in
  `data\elevated-update-error.txt`). No progress bar or Cancel in that mode. Writable installs never prompt. Left behind in Program Files: the helper copy
  `.staging\launcher-updater.exe` until the next update (the normal user cannot delete it); the automatic check cannot write the install record there when it is missing.
- COMPAT not bumped (no packet / block / world change). HOW-TO.md written (one page).
