# RM-10: Linux server guide and packaging (decisions)

- **Guide**: `docs/guides/LINUX-SERVER.md`; `tools/scripts/make_linux_guide.py` makes `LINUX-SERVER.html` (own small converter, no
  dependency, one inline stylesheet + copy-button script, no external links). `<!-- TODO(coordinator) -->` notes stay in the .md only
  and are stripped from the html (a test checks it). `grep -n "TODO(coordinator)" docs/guides/LINUX-SERVER.md` lists them.
- **Zip layout**: `MC-RS/linux/` keeps `mc-agent` (the Manager's `find_server_bundle` and the suite's `/mc-agent` route depend on that name)
  and gains `LINUX-SERVER.md`, `LINUX-SERVER.html`, `README.txt`. The `.mcl` is NOT copied into the zip (the one file already contains it;
  a second copy would double the size). `dist/linux-server-<ver>/` has all of it: `mc-agent-<ver>`, the `.mcl`, the guide twice, `README.txt`.
  The offline / web installers take their files from the suite built from the zip, so they carry the same files with no extra code.
- **Guide names the file `mc-agent`**: `scp .\mc-agent-<ver> user@ip:mc-agent` renames it on the VPS, so every later command is the same
  whichever of the two names the user has.
- **Step 3.4 of the guide** (`ln -sf /var/lib/mc-agent/bin/mc-agent /usr/local/bin/mc-agent`): the installer does not put `mc-agent` on the
  PATH, yet the Manager's texts say `sudo mc-agent pair`. Better fix: `install` makes the symlink (and `uninstall` removes it).
- **LAN first (coordinator 2026-11-27)**: the guide's main case is a Linux PC at home (Manager on the same network, router forwards only 25565
  TCP/UDP, never 25590); the VPS is the short section 9 (`--allow-internet`, provider firewall). Section 8 "Power" names the not-yet-landed
  setting "Pause When Empty" (5 min after the last player leaves) and gives BIOS tips. Everything about the LAN-only agent, `--allow-internet`,
  the Host-tab switch and Pause When Empty is written from the coordinator's description and carries a TODO(coordinator) to re-check after those
  slices land.
- **Manager**: "Open the full guide" in the How to install section opens `linux/LINUX-SERVER.html` (also the install folder itself,
  `docs/guides/`, the newest `dist/linux-server-*`); a missing file shows a message in the dialog. No `mc-settings` row (tool UI).
- No packet / format / id change: `mc_update::COMPAT` not bumped.
