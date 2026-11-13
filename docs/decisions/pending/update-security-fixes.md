# Update / installer security fixes (2026-11-11), follow-up of update-security-audit.md

What changed (finding numbers of the audit):
- 1-2: `mc_update::sysutil`: `system_tool()` / `powershell_exe()` = absolute paths from `GetSystemDirectoryW`; the setup (reg, icacls, fltmc,
  cmd, powershell), the launcher's elevation helper and the Server Manager's firewall helper no longer start tools by bare name.
  `harden_dll_search()` = `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)` first thing in the setup's `main` and in `elevated_main`.
  The elevated uninstall copy goes to `<Windows>\Temp\mc-rs-uninstall-<random>\` (admin-only in effect), `create_new`, random name.
  NOT done: the exe's statically imported DLLs are resolved before `main` (the `/DEPENDENTLOADFLAG` linker flag is not available for the
  windows-gnu target); the firewall helper's inner `netsh` is still a bare name inside the elevated `cmd /c` (cwd of RunAs is System32).
- 4: manifest `sequence` (u64, signed; `update_sign.py` writes max(now, last+1), state in `suite-sequence.txt` beside the key). `suite::freshness`
  compares (sequence, created, version numbers). `check` returns `Check::Older` (not an update, no banner); the Updates page shows "Install the
  older version" (explicit); `run_update` and the elevated step refuse an older build otherwise. Equal = repair only, as before.
  No COMPAT bump: old clients ignore the new manifest fields, nothing on the wire changed.
- 5: `swap::apply_staged_checked`: staged `.mcu` must have compat above the applying launcher's and the install record's, and a newer version
  than the record; otherwise refused and pointer + staging dropped. `suite_ctl::run_update` discards a pending staged update after a suite update.
- 3: signed manifest field `setup_sha256`; Publish copies `setup.exe` only if it matches, removes a stale stored one otherwise, `/setup.exe` is
  served only while the current manifest names that exact file; the UI says when the setup was not published. `package_personal.py` passes the setup
  exe to `package_suite`. HTTPS: there is no TLS stack in the hand-rolled client (`base_url` refuses https on purpose); the site move to https is
  the user's server config (reverse proxy in front of 25580). Until then a first install over http is only as safe as the network: compare the
  hash of the downloaded setup with `setup_sha256` in `/manifest.json` (a signed value) before running it.
- 6: the elevated step's error text goes to `<install>\elevated-update-error.txt` (admin-only folder), never into `data`. ACL of `data` (Users `M`
  incl. DELETE on the folder itself) left as is: the write primitive is gone.
- 7: `--elevated-update` runs only when `<install>` is the folder of the running launcher and holds `install-info.json`; the sha256 of the
  approved manifest is passed (`--manifest`) and the elevated step installs nothing else.
- 12: build host: 15 s total deadline for the request head. No per-IP cap yet.

Decisions I made: the downgrade request is a button on the Updates page (not a setting); legacy manifests (sequence 0) compare by `created`,
then version numbers; any sequenced manifest beats a legacy one.
Left: 8 (swap journal), 9 (TOCTOU of staged files), 10 (key at rest / rotation: DPAPI needs the PC), 11, 13.
