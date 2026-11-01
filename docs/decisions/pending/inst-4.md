# INST-4 / INST-5 decisions (setup exe: install, uninstall, import)
- Code: new crate `crates/installer` (bin `mc-installer`): `payload.rs` (package behind the exe), `install.rs`, `uninstall.rs`, `import.rs` (INST-5),
  `os.rs` (trait `Os` + `WinOs` via powershell / reg / icacls / fltmc; `FakeOs` in tests), `folders.rs`, GUI `setup_ui.rs`, `uninstall_ui.rs`, `import_ui.rs`
  (egui, plain look). `tools/scripts/make_installer.py` + `package_personal.py` build the exes. Never run on the PC; the OS actions are tested on the fake only.
- ONE exe, two forms: trailer `MAGIC|offset|len` + zip (manifest.json, manifest.sig, files/<sha>) = offline installer; no trailer = web setup
  (default host `minecraft.boak.website:25580`, `--addr` overrides). Offline unpacks the needed blobs into `.staging/blobs` and calls INST-1's `update`
  against a dead address, so offline and web share the staged all-or-nothing swap, the removal rule and the hash checks. Key = `mc_update::embedded_pubkey()`.
- Outputs: `dist/Minecraft-1.6.4-RS-Setup-<ver>.exe` (offline, ~suite size, Mojang files: personal) and `dist/Minecraft-1.6.4-RS-WebSetup-<ver>.exe`; the web
  setup is also `dist/suite-<ver>-<c8>/setup.exe`, which the Server Manager's Publish copies to `published/setup.exe` (served at `/setup.exe`).
- Folders: LocalAppData default, Program Files (UAC: the setup relaunches itself `--auto --dir ...` elevated; the elevated copy installs, the first closes),
  `<X>:\Minecraft 1.6.4 RS` for every fixed drive except the system drive, Browse (adds the `Minecraft 1.6.4 RS` subfolder unless the pick is empty / named so / an install).
  Refused: drive roots, files, non-empty folders that are not an earlier install, too little room (files +10 % +64 MB).
- Scope: Program Files = machine (HKLM, all-users Start menu / desktop, `data\` gets an icacls grant for Users so the launcher can write there); else user (HKCU).
- `<install>\install-info.json` (setup-written, not in the manifest; `valid_path` now refuses it and `uninstall.exe`) marks a setup-made folder. The launcher
  (`Layout::run_dir`) and the Server Manager (`servers`, `backups`) keep their user data in `<install>\data` when it exists, else `run\` / next to the exe as before.
  The setup writes `data\launcher.json` = `{"build":"Rust","perf_layer":true}` (the personal zip's default; a missing file would start a Java build).
- Uninstaller = `uninstall.exe` = the setup exe without the package, copied at install time (does not update with the suite). `--uninstall` copies itself to %TEMP% and
  runs `--uninstall-run <dir>` (a program cannot delete itself; the copy deletes itself via `cmd /c ping ... & del`). Asks (default keep) before `data\`.
  Removes the files the install RECORD lists (read unsigned, filtered by `valid_path`, so `data/` and `..` can never be hit), `.old`, staging, shortcuts, the entry; user
  files in the folder survive; a file in use keeps the entry and info so it can be run again. No record: only the known programs.
- INST-5: found in the setup's last page (and `uninstall.exe --import`): portable = folder with `mc-launcher.exe` + `run\` or `game\`, searched in fixed-drive roots + U:/D:
  roots (2 deep), `<drive>\Minecraft Rewrite\dist` (4), Downloads/Desktop (3), or Browse. Copies saves, options/extension settings/servers.dat, screenshots, resource packs, launcher
  profiles, local server; Server Manager `servers`/`backups` listed but unticked (can be huge). Skips existing files (never overwrites; exception: the setup's own first-start
  launcher.json), never writes to the old folder. play.bat's `game\` merges into `client-rust`. NOT done: an import prompt inside the launcher's first start.
- Open: the Server Manager's `published/` store and `builds-settings.json` still live next to its exe (fine per-user, not writable in Program Files); no code signing, so SmartScreen
  warns; Start menu entry for "Import" not added; shortcuts of an elevated Program Files install go to the all-users folders. COMPAT not bumped (no packet / block / world change).
