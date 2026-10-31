# Installer + suite updates (INST) - plan

User, 2026-10-31: replace the portable zip with a full installer that includes the Minecraft assets (private project, for
now only the user) and every app (game, launcher, Server Manager, World Studio, dedicated server). Easy to set up, install
and manage; the user's main PC holds the full package and publishes it; the other PC downloads the whole suite from
**minecraft.boak.website** without moving folders by hand.

## The user's decisions (2026-10-31)
| Question | Answer |
|---|---|
| App shape | One app, kept lightweight: **the launcher is the main app**; it gets buttons that start the Server Manager and World Studio as separate programs (they only use resources when opened). The launcher also does install management and updates. |
| Hosting | **The Server Manager hosts the builds** on the main PC: a "Publish build" action picks a package_personal zip and serves it over HTTP on its own port, independent of any game server running. Address: minecraft.boak.website. |
| Download | **Changed files only**: a signed manifest lists every file of the full suite (programs, DLLs, Minecraft assets, backport assets, docs) with sha256; the launcher fetches only what differs; resumable. Every update brings the full suite. |
| Update flow | **Ask, then install**: check on start and every so often while open, show what's new + an Update button, install while no app of the suite is running. |
| Install folder | **The setup asks**: default `%LOCALAPPDATA%\Minecraft 1.6.4 RS`; also offers Program Files and the root of each other drive (e.g. `D:\Minecraft 1.6.4 RS`, the user's usual choice). Program Files needs admin for install and updates. |
| First install | **Both**: package_personal.py builds a full offline installer (~200 MB), and a small web setup downloads everything from the Server Manager. |
| Access | **Anyone with the address** (no key) - until the user says otherwise later in the project. |
| Old portable installs | **Import on first run**: find old portable installs (or point at one), copy worlds, servers.dat, options, screenshots into the new data folder; the old folder stays untouched. |
| Data folder | **Inside the install folder** (`<install>\data`); updates never touch it; uninstall asks before deleting it. |
| Test builds | **Stable only**: only package_personal.py builds are published; tools/build-test.bat builds stay local. |
| Main PC | **Same launcher, updating from its own Server Manager on localhost**: both PCs run exactly the published files. |
| Name | **Minecraft 1.6.4 RS** (Start menu, window titles, uninstall entry). |

## Design
- **Suite manifest** (crates/mc-update): `{version, commit, compat, created, files: [{path, size, sha256}], notes}` signed with
  the existing ed25519 update key (`%APPDATA%\mc-rs\update-signing.key`, never committed; public key in
  crates/mc-update/update_pubkey.txt). Files are content-addressed on the host (`/files/<sha256>`), so unchanged assets are
  never sent again. Downloads go to `<install>\.staging`, are hash-checked, then swapped in (existing `swap` module),
  with rollback on failure. `data\` is never part of the manifest.
- **Update host** (crates/server-manager): a "Builds" page: Publish (pick a zip from dist, default the newest), the list
  of published versions, the port (default 25580), bound to all interfaces (the existing firewall prompt via UAC), a
  plain HTTP server serving `/manifest.json`, `/manifest.sig`, `/files/<sha>`; keeps the last 3 versions.
- **Launcher as the hub** (crates/launcher): an Updates area (source address, default `minecraft.boak.website:25580`;
  `localhost:25580` on the main PC), check on start + every 30 min, "What's new" + Update; buttons "Server Manager" and
  "World Studio" that start those programs; the launcher replaces itself through a tiny updater step (it cannot overwrite
  its own running exe).
- **Setup** (new small crate `installer`): folder choice (LOCALAPPDATA default, Program Files, drive roots), Start menu +
  desktop shortcuts, the Windows uninstall entry (HKCU, or HKLM for Program Files), first-run import of old portable
  installs. The offline installer embeds the suite; the web setup downloads it from the host.
- The in-game server-delivered client update (`.mcu`, COMPAT) stays as is for other players later.

## Slices
| # | Slice | Size |
|---|---|---|
| INST-1 | Suite manifest + signing + delta download / verify / staged swap / rollback (mc-update), package_personal.py writes the suite manifest | M |
| INST-2 | Server Manager "Builds" page + HTTP update host | M |
| INST-3 | Launcher: Updates area, check/ask/install, self-update step, Server Manager / World Studio buttons | M |
| INST-4 | Installer app: folder choice, shortcuts, uninstall entry, offline + web setup; package_personal.py builds the offline installer | M-L |
| INST-5 | First-run import of old portable installs | S |
