# INST-1 decisions (suite manifest + delta update)
- Code: crates/mc-update `suite.rs` (manifest, verify, install record), `suite_update.rs` (plan, HTTP fetch, staged swap); tools/scripts/update_sign.py `package_suite`.
- Removal rule: a file is deleted only if the install RECORD (`suite-installed.json/.sig`, the verified manifest as last installed) lists it and the
  new manifest does not. No record (first run, old portable import) = nothing deleted, so user files and INST-4's uninstaller are never at risk.
  INST-4 must call `suite::write_installed` after the first install.
- Not in the manifest: `data/` (refused by `valid_path`, signed or not), and from the portable zip also `run/`, `game/`, `servers/` (user data /
  launcher.json defaults would overwrite settings every update) and `updates/*.mcu` (the host serves the files, not the bundle).
- Blobs stage in `.staging/blobs/<sha>` (+ `.part`, resumed with `Range`), are laid out in `.staging/files/<path>`, then `swap::apply_files`
  (all-or-nothing). A failed run keeps verified blobs for the next try; a hash mismatch deletes the bad blob and aborts before any file is touched.
- Self-update: pass the launcher's path in `defer`; it stays in `.staging/files/` and is reported in `Report::deferred` for INST-3's updater step.
  `Report::old_left` lists `.old` copies of running files that could not be deleted.
- HTTP: plain http only (no https, no chunked), default port 80; the Server Manager (INST-2) must send Content-Length and honour `Range`.
- The `.mcu` path is unchanged; package_personal now also fails (exit 3, zip still written) when the suite folder could not be signed (no key).
- COMPAT not bumped (no game packet / block / world format change).
