# Launcher, Installer, Portable Import and the Update System

Part of the project handbook (`docs/handbook/README.md`). Verified against the code at commit ed83f181a on 2026-11-27.

This file covers four crates and the Python scripts that package what they ship:

| Crate | Package / binary | One line |
|---|---|---|
| `crates/launcher` | `launcher` -> `mc-launcher.exe` | The Windows hub app: offline profiles, build selection, Extensions page, Worlds import, suite updates, starts the client and the Java builds. |
| `crates/installer` | `installer` -> `mc-installer.exe` | The setup of "Minecraft 1.6.4 RS": offline mode (signed suite appended to the exe) and web mode (downloads from the update host). A copy of it is the installed `uninstall.exe`. |
| `crates/portable-import` | `portable-import` (lib, std only) | Finds an old portable install and copies worlds, options and profiles into a new install's `data\` folder. |
| `crates/mc-update` | `mc-update` (lib, no game dependencies) | Signed update bundles, the ed25519 check, the suite manifest and delta update, the download protocol on the game port, the file swap with rollback, `COMPAT`. |

## HARD RULE: offline accounts only

There is no Mojang or Microsoft login anywhere in this code base (`CLAUDE.md`, hard rule 1). A launcher profile is a name plus
an optional skin and cape image copied from disk (`crates/launcher/src/profiles.rs`, doc comment: "nothing is fetched").
`write_server_properties` (a free function) in `crates/launcher/src/game.rs` forces `online-mode=false` in every Java server the launcher
starts. Java builds are started with `--session -` (no token). Do not add any authentication, session-server or profile-lookup
code. Every update is verified with the owner's ed25519 key instead of any account system.

## Where it sits

```
                      mc-settings (registry, rust-extensions.txt format 2)
                           ^
 mc-core, mc-backports,    |
 mc-jvm  ------------> launcher --------> starts mc-client.exe / mc-server-manager.exe / mc-world-studio.exe
                           |   \--> --apply-update, --apply-self-update, --elevated-update (headless modes of the same exe)
                           v
   portable-import <--- installer          (both use portable-import; installer embeds/downloads the suite)
          \                |
           v               v
                       mc-update  <--- client, mc-server, mc-net, server-manager, world-studio, mc-host, mc-agent
```

- `launcher` depends on `eframe` (egui, glow), `mc-backports`, `mc-core`, `mc-jvm`, `mc-settings`, `mc-update`, `portable-import`,
  `png`, `rfd`, `serde`, `serde_json`, `zip`. On non-Windows hosts (the Linux test VMs) eframe also gets the `x11` and `wayland`
  features so it compiles; the app itself is Windows-only (`#![windows_subsystem = "windows"]`, `.exe` names, PowerShell).
- `installer` depends on `eframe`, `mc-update`, `portable-import`, `rfd`, `serde`, `serde_json`, `zip`.
- `portable-import` depends on `mc-update` only (for `suite::INSTALL_INFO`).
- `mc-update` depends on `serde`, `serde_json`, `zip` only. Cargo feature `test-signing` exposes an (insecure, not constant time)
  ed25519 signer for other crates' tests; the launcher and installer enable it as a dev-dependency.
- `mc-update` is used by: `client` (server-update screens and chat line, `crates/client/src/server_update.rs`), `mc-server` (serves
  bundles on the game port, `world_stamp.rs`, `host.rs`), `mc-net` (hashes; the `ids_channel` payload is the client's `COMPAT`; the test that
  every `mc_core::fallback` row has `since` <= `COMPAT` lives here, `mc-core` itself does not depend on `mc-update`), `server-manager` (the build host, "Add client update"), `world-studio`,
  `mc-host`, `mc-agent` (Linux bundle `.mcl`).
- The launcher's build scripts (`crates/launcher/build.rs`, `crates/mc-update/build.rs`) read `VERSION` at the repo root.
  `launcher/build.rs` sets `MC_VERSION` (must be `0.MINOR.PATCH`, asserted); `mc-update/build.rs` sets `MC_STAMP_VERSION` and
  `MC_STAMP_COMMIT` (git short hash; the env var `MC_COMMIT` overrides it, a build without git says `unknown`).
  Both `launcher` and `installer` use `build-support/icon.rs` (`winresource`) for the exe icon.

## Module map

### `crates/launcher/src`

| File | Holds |
|---|---|
| `main.rs` | `main`, `App` (egui app), the six tabs (`Play, Profiles, Worlds, Extensions, Updates, NBT viewer`), `play`/`launch_game`/`open_in_rust`/`start_server`. |
| `game.rs` | `Layout` (project / install discovery, data folder, command lines), `Build` (`Original`, `Named`, `Recompiled`, `Rust`), `Settings` (`launcher.json`), `Running` (child process with a console-file tail), `refuse_second_client`. |
| `ext_store.rs` | `ExtStore`: reads and writes the game folder's `rust-extensions.txt` (format 2), polls its mtime, migrates older files. |
| `extensions_tab.rs` | The Extensions page built from the `mc-settings` registry (categories, rows, Defaults). |
| `legacy.rs` | One-time migration of values the launcher kept before format 2 (`launcher.json` copies, `rust-graphics.txt`). |
| `build_features.rs` | Reads `mc-rs-feature:vulkan;` / `perf-layer;` markers from the client exe bytes (never runs it). |
| `profiles.rs`, `profiles_tab.rs` | Offline profiles (`profiles.json`, `profiles/<name>/skin.png|cape.png`), texture packs UI, terrain-cache prune UI. |
| `packs.rs` | 1.6.4 resource packs (zip or folder with `pack.mcmeta`), copied to `resourcepacks/`. |
| `profile_stats.rs` | Sums a profile's non-creative statistics across worlds and servers. |
| `worlds.rs`, `tabs.rs`, `rustreport.rs` | World / player-data import (byte copies verified by hash), NBT viewer, "what the Rust port can load" report. |
| `suite_ctl.rs`, `suite_ui.rs` | INST-3: update source, check, install rule, `run_update`, the Updates page, Server Manager / World Studio buttons. |
| `self_update.rs` | The launcher replacing its own exe through a helper copy (`--apply-self-update`). |
| `elevated_update.rs` | Updates of a Program Files install: relaunch elevated (`--elevated-update`). |
| `update_cli.rs` | `startup()`: parses the headless modes before any window; applies a waiting update at start. |
| `prelaunch.rs` | SRV-UPDATE-2: before Play (Rust build) ping the server joined last; ask / auto-download the update. |
| `import_prompt.rs` | First-run offer to import an old portable install (uses `portable-import`). |
| `theme.rs`, `shots.rs`, `version.rs` | Generated-texture look (no image files), screenshot mode (`MC_LAUNCHER_SHOTS`), version label. |
| `*_tests.rs` | Test modules split out of `ext_store`, `extensions_tab`, `import_prompt`, `self_update`, `suite_ctl`, `elevated_update`. |

### `crates/installer/src`

| File | Holds |
|---|---|
| `main.rs` | `main`: hardens DLL search, parses `cli::Mode`, opens the setup / uninstall / import window. |
| `cli.rs` | `Mode` and flags (`--addr`, `--auto --dir --desktop --older-ok`, `--uninstall`, `--uninstall-run`, `--import`). |
| `payload.rs` | The appended suite: `Payload::find`, trailer layout, `extract_blob`. |
| `install.rs` | `install_with` (the whole install), `InstallInfo`, `read_info`, `scope_for`, `older_question`, uninstaller copy, shortcuts. |
| `folders.rs` | The folder choices (LocalAppData, Program Files, other drive roots, Browse) and folder checks. |
| `os.rs` | The `Os` trait (drives, special folders, elevation, shortcuts via PowerShell, `reg add` uninstall entry), `WinOs`, a fake for tests. |
| `setup_ui.rs`, `import_ui.rs`, `uninstall_ui.rs` | Wizard pages: Welcome (web: address) -> Folder -> Installing -> Done (+ import); uninstall window; `--import` window. |
| `uninstall.rs`, `uninstall_copy.rs` | Removal by install record; the self-delete copy of `uninstall.exe` in a private temp folder. |

### `crates/mc-update/src`

| File | Holds |
|---|---|
| `lib.rs` | `COMPAT`, `MAX_BUNDLE_BYTES` (200 MB), `PUBKEY_TEXT`, `embedded_pubkey()`, `UpdateError`. |
| `ed25519.rs`, `sha.rs` | Dependency-free ed25519 verify and SHA-256 / hex helpers. |
| `bundle.rs` | `.mcu` / `.mcl` bundles: manifest, verify, `valid_name`, `stage`, `verify_staged`, `check_compat`, the agent one-file trailer. |
| `suite.rs` | INST-1 suite manifest: `SuiteManifest`, `verify`, `valid_path`, `freshness`, `installed_data_dir`, install record I/O. |
| `suite_update.rs` | Delta update: `plan`, `fetch_manifest`, `update` / `update_guarded`, `UpdateLock`, free-space rule, `APPS` / `running_apps`. |
| `swap.rs` | File swap with rollback and journal, `updater_main`, `apply_staged_checked`, `.old` cleanup, `Relaunch`. |
| `proto.rs`, `server.rs`, `announce.rs`, `probe.rs`, `job.rs`, `addr.rs` | The download protocol on the game port, the server side, the server-list announcement, probing, the player's job, address parsing. |
| `build_stamp.rs` | WORLD-STAMP: version/commit baked in, warning for a world saved by a newer build (`mcrsBuild`, `mcrsBuildCommit` tags in `level.dat`). |
| `sysutil.rs` | Absolute system tool paths and `harden_dll_search` for elevated programs. |

### `crates/portable-import/src/lib.rs`

Single file: `is_portable_install`, `find_portable_installs`, `default_search_roots`, `describe` (list of `Item`s), `copy`,
`copy_worlds` (per-world temp folder `<name>.importing`, renamed into place), `INITIAL_LAUNCHER_JSON`.

## Main types and data flow

### Launcher start

1. `main()` calls `update_cli::startup()` first (no window). It handles the headless modes `--apply-update`, `--apply-self-update`,
   `--elevated-update`; for a normal start it cleans `.old` files, applies a staged self-update, and installs an update left waiting
   by the client (pointer file `update-pending`), then restarts itself.
2. `App::new` calls `Layout::discover()`: it walks up from the exe (then the cwd) looking for `vendor-private/1.6.4/1.6.4.json`.
   That is the "project root" (a source checkout, or an install folder, which ships `vendor-private/1.6.4/client.jar` and the json).
3. `Layout::run_dir()` is the data folder: `<install>/data` when `install-info.json` is next to the exe (a setup install, via
   `mc_update::suite::installed_data_dir`), else `<root>/run` (portable zip or checkout).
4. Settings are `run_dir/launcher.json` (`Settings::load_from`; an unparsable file is copied to `launcher.json.bad`, defaults take over;
   in an installed suite the default build is `Rust`, otherwise `Named`). Profiles are `run_dir/profiles.json`.
5. The Rust client's options are NOT in `launcher.json`: they are the game folder's `rust-extensions.txt` (see Settings below).
6. A background thread prunes terrain caches (`mc_core::lod_cache_admin`: older than `lod_cache_prune_days`, default 30, and a total cap).
   Another thread reads the client exe for feature markers and sends them over an `mpsc` channel.

### Play (Rust build)

`App::play` -> if `update_from_servers` is on and this build has an embedded key, `prelaunch::address_to_check` reads
`last-server.txt` from the game folder and pings that server (2.5 s). `prelaunch::decide` gives `Launch`, `Ask(announce)` or
`Download(announce)` (when `update_auto` is on). A download uses `mc_update::job::Job` (shared with the game), stages the bundle in
`<game dir>/update-staging/`, and the launcher exits after starting the updater. Otherwise `launch_game` builds the command with
`Layout::client_command` and spawns `Running`.

`client_command(Build::Rust, ...)` builds: `mc-client.exe --jar <vendor-private/1.6.4/client.jar> --username <name> --user`, with
`--skin`, `--cape`, `--resourcepack`, `--open play:<folder>`, `--stats-dir <profile>/stats` and
`--extensions <game dir>/rust-extensions.txt`; it clears the option environment variables (`mc_settings::file::option_variables`,
`MC_GRAPHICS`) so the file is the only say. The cwd is the game folder `run_dir/client-rust`. The client exe is looked up next to
the launcher, then `target/release/mc-client.exe`.

Java builds (`Original`, `Named`, `Recompiled`) need `tools/jdk/zulu8/bin/java.exe` and the reference jars and exist only in a
source checkout; the installed suite carries none of them. They use `-Xmx<memory_mb>M`, `net.minecraft.client.main.Main`,
`--gameDir run/client-<build>`, and set `skin:<pack>` in `options.txt`. The local server (`Start server`) is Java only:
`server_command(Build::Rust, ..)` returns "The Rust port is not playable yet." from `classpath`. The Rust dedicated server is
`mc_serve.exe`, run by the Server Manager or `host-server.bat`, not by the launcher.

### Process output

`Running::spawn` redirects stdout and stderr of the child to a FILE (`launcher-console.log` in the game folder, temp-folder
fallback) and tails it on a thread (`tail_into`), keeping the last 5000 lines. Pipes were removed after a closed launcher broke
the client's `println!` (installer audit 2026-11-25, M3; `docs/decisions/pending/installer-audit-fixes.md`). On Windows the child is
spawned with `CREATE_NO_WINDOW`.

### Suite update (INST-3), from the Updates tab

1. `suite_ctl::check(install, base, key, full)`: `mc_update::suite_update::fetch_manifest` (GET `/manifest.json` + `/manifest.sig`,
   signature verified with the embedded key), compared with the install record (`suite-installed.json` / `.sig`) by
   `suite::freshness` (by `sequence`, then `created`, then version numbers). Result: `UpToDate`, `Available`, or `Older` (a downgrade,
   only installed on an explicit button).
2. Check on start, every 30 minutes (`CHECK_EVERY`), and "Check now" (a full file hash comparison).
3. `run_update` refuses a source checkout (`is_suite_install`: no `.git` or `Cargo.toml` next to the exe) and refuses while another
   app of this install runs (`running_apps`: mc-client, mc-server-manager, mc-world-studio, mc_serve; detected by trying to open the
   exe for writing). It waits and installs by itself once they close.
4. `suite_update::update_guarded` downloads only differing blobs (`GET /files/<sha256>`, `Range` resume) into
   `<install>/.staging`, hash-checks each, swaps them in with `swap::apply_files` (all or nothing, journal), deletes files the new
   manifest no longer lists, and `suite::write_installed` writes the new record. `data/` is never read, written or deleted.
5. The launcher's own exe stays staged (`defer`); `self_update` starts a helper copy `launcher-updater` which waits for the old
   process, renames the old exe to `.old`, moves the new one in, starts it, waits up to 15 s for `launcher-started.ok`, and rolls
   back (old exe restarted) if the new one never says it is up. A staged launcher is retried at start at most `MAX_TRIES` = 2 times.
6. Program Files installs: the folder is not writable by the user (`elevated_update::needs_admin`), so the launcher starts
   `mc-launcher --elevated-update <install> <base>` through PowerShell `Start-Process -Verb RunAs`; exit codes: 0 ok, 10 installed and
   launcher staged, 1223 declined. Errors go to `elevated-update-error.txt` in the install folder (never into `data\`).

## Threading and timing

- The launcher and installer are single-UI-thread egui apps (`eframe::run_native`); everything slow runs on `std::thread::spawn`
  workers that report through `mpsc` channels or `Arc<Mutex<..>>`/`AtomicBool` (cancel flags) and call `ctx.request_repaint()`:
  feature scan, cache prune, update check/download (`suite_ui`), pre-launch ping and download (`prelaunch`), world import
  (`tabs.rs`), console tail (`game.rs`), portable-install search and copy (`import_ui`, `install.rs` worker).
- `Settings` are saved when their JSON changes (`persist`); `rust-extensions.txt` is written at once on each edit (temp file + rename)
  and re-read when its mtime changes (polled at most twice a second in `read_back_extensions`), so the game and the launcher can both edit it.
- Update safety is not about determinism but about crashes at any point: the swap journal (`.staging/swap-journal.jsonl`) is written
  before each file is touched, `recover_journal` runs at the next start, and `UpdateLock` (`.staging/update.lock`, opened with no
  sharing on Windows) prevents two updaters in one install.
- `mc_server`'s side of the download runs on a thread per request (not the game tick), at 8 MB/s per download, with per-IP limits.

## Files, formats and versioning

### Version constants

| Constant | Where | Meaning |
|---|---|---|
| `VERSION` file | repo root, `0.MINOR.PATCH` (now `0.7.24`) | The NEXT build's number. `package_personal.py` names files with it, appends a row to `docs/BUILDS.md`, then bumps PATCH (`buildver.record_build`). MINOR changes by hand. Baked in at compile time. |
| `mc_update::COMPAT` | `crates/mc-update/src/lib.rs`, currently `56` | Network/world compatibility level. See below. `update_sign.py` reads the line `pub const COMPAT: u32 = N;` by regex (a test in `lib.rs` checks the line shape). |
| `suite::FORMAT` | `crates/mc-update/src/suite.rs` = 1 | Suite manifest layout. Adding fields keeps `min_reader` at 1; a change an old reader would misread raises `min_reader`. |
| `bundle::FORMAT` | `bundle.rs` = 1 | `.mcu` / `.mcl` manifest layout (exact match required). |
| `proto::VERSION` | `proto.rs` = 1 | Download request version byte. |
| `announce::MARK` | `announce.rs`, `MCRSU1` | Marker in the server-list answer. |
| `rust-extensions.txt` header | `mc_settings::file::FORMAT_HEADER` = `# Rust client extensions (format 2)` | Settings file format. |
| Payload trailer | `installer/src/payload.rs` `MAGIC` = `MCRS-SUITE-PAY\x01\0` | Offline installer layout. |
| Agent trailer | `bundle::AGENT_MAGIC` = `MCRSAGT1` | Linux agent one-file installer. |

### What bumps `COMPAT`

Bump it when a client must update to play on a server of this build: a new block, a new or changed packet, a changed world format
(`lib.rs` doc comment; `docs/extensions/server-updates.md`). A server announces its own number; a client with a lower number is
offered the update. Joining is NEVER refused over a different compat (user 2026-11-11 and 2026-11-16: no version kick): an older
client just lacks features. The number also travels in the client's `ids_channel` registration (`mc_net::ids_channel::encode(COMPAT)`),
and every `mc_core::fallback` row has a `since` level that must be <= `COMPAT` (a test fails otherwise). Changes that add only
client-side options, or only new optional keys, do not bump it (decision records say "no `COMPAT` bump").
Display version (`VERSION`) plays no part in the update decision, but a staged bundle's version must also be above the
installed suite's version (`apply_staged_checked`).

### Signed `.mcu` bundle (client update)

A zip: `manifest.json` (`format`, `version`, `commit`, `compat`, `files[{name,size,sha256}]`, optional `platform`), `manifest.sig`
(64 bytes, ed25519 over the exact manifest bytes), `files/<name>`. Rules enforced both by `update_sign.py` and by the Rust reader:
names are one path component ending `.exe` or `.dll`, at most 48 characters, no leading dot (`bundle::valid_name`); at most 16
files, 300 MB per file, 400 MB unpacked. The Python signer only allows `mc-client.exe`, `mc-launcher.exe`, `mc-world-studio.exe`,
`vcruntime140.dll`, `vcruntime140_1.dll`, `msvcp140.dll`. **Never a Mojang file.** A Windows bundle has no `platform` field; the
Linux server build is a `.mcl` with platform `linux-x86_64` holding exactly `mc_serve` and `mc-agent` (`valid_linux_name`).
Plain readers take Windows bundles only.

Gate order (`bundle::stage`): public key present -> read manifest + sig only -> verify signature -> check manifest limits ->
`check_compat(manifest.compat > own, >= wanted)` -> extract each file checking size and sha256 into `<game dir>/update-staging/`
(plus `manifest.json`, `manifest.sig`, then the marker `STAGED` last). `verify_staged` repeats the check before the swap.

### Signed suite manifest and host layout

`manifest.json` = `{format, name, version, commit, compat, created, sequence, setup_sha256, files:[{path,size,sha256}], notes,
min_reader}`, `manifest.sig` = signature, blobs content-addressed as `files/<sha256>`. Limits: 100,000 files, 2 GB per file, 8 GB total,
32 MB manifest. `suite::valid_path` forbids the first components `data`, `.staging`, `suite-installed.*`, `install-info.json`,
`uninstall.exe`, plus `..`, `:`, backslashes, trailing dot/space; the same rule is mirrored in `update_sign.suite_valid_path`.
`sequence` only grows (`max(now, last + 1)`, remembered in `suite-sequence.txt` next to the signing key) and is what defeats replay of an
old signed manifest. `setup_sha256` binds the web `setup.exe` to the signed manifest (the host serves only a matching setup).

The update host is the Server Manager's build host (`crates/server-manager/src/build_host.rs`): plain HTTP/1.1 on port 25580
(`suite_update::DEFAULT_PORT`), routes `/manifest.json`, `/manifest.sig`, `/files/<sha256>` (with `Range`), `/setup.exe`, `/mc-agent`, `/`.
No access key, no https (user decision 2026-10-31). The launcher's default source is `minecraft.boak.website:25580`
(`suite_ctl::DEFAULT_SOURCE`); the main PC points it at `localhost:25580`. Details of the host are in `./hosting-and-remote.md`.

### Install-folder files (written by setup or updates)

| File / folder (in `<install>`) | Written by | Purpose |
|---|---|---|
| `install-info.json` | setup (`install.rs`) | Marks a setup install; lists shortcuts, Start menu dir, uninstall entry, scope (`User` / `Machine`), `partial` while unfinished. Its presence switches the data folder to `data\`. |
| `suite-installed.json` + `.sig` | `suite::write_installed` (temp file then rename) | Verified manifest as installed: tells updates which files are ours to delete. |
| `uninstall.exe` | setup (copy of the setup program without the payload) | Uninstaller and `--import` tool. |
| `.staging/` | updates | Downloads (`blobs/`), `update.lock`, `swap-journal.jsonl`, `launcher-started.ok`. |
| `update-pending` | game / launcher | Pointer to a staged `.mcu` waiting for the launcher. |
| `bundle-applied.txt` | `swap::record_applied` | Hashes of files a server-offered bundle put there, so "Check now" does not call them damaged. |
| `update-apply.log`, `launcher-update.log`, `elevated-update-error.txt` | updater, helper, elevated step | Logs. |
| `*.old` | swap | Rollback copies, deleted at the next start (a lone `X.exe.old` is renamed back to `X.exe` by `cleanup_old`). |

### The user's data folder on Windows (as far as the code shows)

Setup install: `<install>\data\` (default install `%LOCALAPPDATA%\Minecraft 1.6.4 RS`, or `Program Files\Minecraft 1.6.4 RS`, or a drive
root such as `D:\Minecraft 1.6.4 RS`). Portable zip or checkout: `<root>\run\` (play.bat uses `game\` or `run\sandbox`).

```
<install>\data\                      (= run_dir)
  launcher.json                      launcher settings (username, build, memory_mb, server_port, update_source, ...)
  launcher.json.bad                  copy of an unparsable launcher.json
  profiles.json, profiles\<name>\    offline profiles; skin.png, cape.png, stats\*.noncreative.dat
  resourcepacks\                     texture packs the launcher copied
  import-prompt.json                 {"never": true} once the import offer was dismissed for good
  client-rust\                       THE RUST CLIENT'S GAME FOLDER (cwd of mc-client.exe)
    saves\<world>\                   worlds (level.dat, region files)
    options.txt, servers.dat         vanilla-format options and server list
    rust-extensions.txt              every extension setting (format 2), edited by game AND launcher
    screenshots\, crash-reports\, flight-recorder\, stats\, lodcache\, last-server.txt
    launcher-console.log             the game's stdout/stderr
    update-download\, update-staging\   a server-offered .mcu in flight
  client-<build>\, server-<build>\   Java builds only (source checkout)
  published\, builds-settings.json   Server Manager build host store (moved here from beside the manager exe)
  servers\                           Server Manager servers (see ./hosting-and-remote.md)
```

Only the first group is read by the launcher directly; names of folders inside `client-rust` come from the client (`saves`,
`screenshots`, `crash-reports`, `flight-recorder`, `servers.dat`, `last-server.txt`) and `mc_core::lod_cache_admin::cache_root` (`lodcache`).
Updates never touch `data\`; uninstall asks before deleting it (default keep).

## Settings and extensions in this crate

- **`rust-extensions.txt`** (SET-5) is the single source for every extension option of the Rust client. `ExtStore` (`ext_store.rs`):
  `open(game_dir, launcher_json, build_features)` parses the format-2 file (`mc_settings::file::parse_file`); if it finds an older file it
  migrates (`legacy.rs`: `rust-graphics.txt`, the old `rust-extensions.txt`, `launcher.json` fields, then the files "written by the game"
  win) and keeps the old files as `.old`, never deleting. Only values that differ from the registry default are written. Keys this
  build does not know are kept. `is_on(key)` reads a bool, `set(key, Some(value))` writes.
- **Extensions page** (`extensions_tab.rs`): rows come from `mc_settings::launcher_page_settings(PageId)` = page rows plus
  launcher-only rows (`Shown::Launcher`, used by the Backports switches `backports` and `bp_*`). A row of the renderer not selected
  is greyed; Vulkan-only rows are hidden when the client exe lacks the `vulkan` marker. Hints show only with Option Hints on (extensions keep vanilla text).
- **Keys read by launcher code**: `update_from_servers` (default on; `App::play`) and `update_auto` (default off; `prelaunch`, "Always
  update automatically" button sets it). Both are registry rows on the Multiplayer page (`crates/mc-settings/src/registry.rs`).
- **`launcher.json` fields** (`Settings`, all `serde(default)`): `username`, `build`, `memory_mb` (1024), `server_port` (25565),
  `join_local_server`, `profile`, `texture_pack`, `launcher_dark`, `update_source`, `lod_cache_prune_days` (30). A setup install's first
  file is `{"build": "Rust", "perf_layer": true}` (plus `update_source` for a web install from a non-default host), see `portable_import::INITIAL_LAUNCHER_JSON`.
- The vanilla path is kept by the registry: an extension off behaves like 1.6.4; the launcher only edits values, it does not interpret them.
  The launcher changes no vanilla behaviour of the Java builds except the texture pack and `online-mode=false`.

## SRV-UPDATE: client updates from a server

Full design: `docs/extensions/server-updates.md`. Summary of what the code does:

- **The one rule**: a bundle is accepted only if its manifest is signed by the owner's key whose public half is baked into the build
  (`include_str!("../update_pubkey.txt")`). A build with an empty key file ("dev build") refuses every update and does not even probe servers.
  Every file is then checked against the signed size and sha256. Nothing in the transport is trusted.
- **Announcement** (`announce.rs`): after the six vanilla fields of the `0xFE` server-list answer, the server appends
  `\0MCRSU1\0<compat>\0<version>\0<size>\0<sha256>`, only when a servable bundle exists and the answer fits the kick's 256 characters.
- **Download** (`proto.rs`): fresh TCP connection to the game port, `0xE5, version(1), sha256(32), offset(8 BE)`; the server answers
  `[status u8][total u64 BE]` then bytes from the offset. Statuses: Ok, NotFound, Busy, BadRange, BadVersion. Up to 6 attempts, resuming
  at the offset. With the server extension off `0xE5` is a bad packet id as in 1.6.4.
- **Server side** (`server.rs`): bundles live in `<server dir>/updates/*.mcu` and in the server's own install `updates/` folder (the
  packager puts `updates/client-<version>.mcu` inside the zip, so installing a build on a host is enough). Only a bundle that verifies
  against the build's key with compat >= the server's own is served; chosen by hash, never by path; limits 2 downloads per IP, 8 total, 30
  requests per IP per minute, 8 MB/s; rescan every 30 s; completed downloads counted in `updates/downloads.json`. The `serve-client-updates`
  key in `server.properties` switches it.
- **Player side**: since 2026-11-16 the player is never blocked. The client joins at once; a chat line says "This server runs 0.7.x -
  update from the launcher." With `update_auto` on the bundle is downloaded in the background and the launcher installs it at its next
  start. From the launcher (Play button) the check happens before the game starts (`prelaunch.rs`). A failed apply restarts the old
  client with `--update-failed "<reason>"` (`swap::UPDATE_FAILED_ARG`).
- **Apply** (`swap::updater_main`): `mc-launcher --apply-update <staging> [--then-connect host:port]` runs without a window,
  re-verifies the staging folder, applies `apply_staged_checked` (the staged bundle must be newer by compat than both the launcher
  and the install record, and newer by version than the installed suite; otherwise it is dropped permanently), then starts `mc-client.exe`
  with the old command line (`relaunch.json`). Each target file is first renamed `<name>.old` (a running exe can be renamed on Windows),
  the new file moved in; any failure restores everything from the journal.
- A suite update calls `discard_pending` afterwards, because it brings newer binaries than any bundle staged before it.
- `Job::run_job` refuses when the install folder is not writable for the player (for example Program Files) before downloading.

## Installer details (INST-4, INST-5)

- **Modes** (`cli::parse`): none = setup wizard; `--addr host:port` = web setup host; `--auto --dir <folder> [--desktop 0|1] [--older-ok]` =
  the elevated second start after the UAC prompt (a `--dir` without `--auto` is ignored on purpose); `--uninstall`, `--uninstall-run <folder>`, `--import`.
- **Offline vs web**: `Payload::find(exe)` looks for the 32-byte trailer `MAGIC | zip offset | zip length`; present = offline
  (the zip holds `manifest.json`, `manifest.sig`, `files/<sha256>`), absent = web. Offline: `seed_staging` extracts every blob (verified)
  into `<dir>/.staging/blobs/` and the same engine runs against an unreachable address (`http://127.0.0.1:9`), so it never connects.
  Web: the engine downloads from the host.
- **Install sequence** (`install_with`): scope (`Program Files` and `Program Files (x86)` = Machine, needs elevation, else User);
  refuse an older version over a newer install unless `allow_older`; refuse while programs of that install run; write a
  `partial: true` `install-info.json` FIRST (so an interrupted install can be resumed or removed); update engine; write the install
  record; create `data\` (granting users write access in Program Files); write the first `launcher.json` if none; copy the
  uninstaller; Start menu (and optional desktop) shortcuts via PowerShell `WScript.Shell`; Windows uninstall entry via `reg add`
  (`HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Minecraft 1.6.4 RS`, or HKLM for Machine); final `install-info.json`.
- **Elevation hygiene** (update audit 2026-11-11): system tools are started by absolute path from `GetSystemDirectoryW`
  (`sysutil::system_dir`, test `no_tool_is_started_by_a_bare_name`), `harden_dll_search()` is the first call in `main`, the elevated uninstall
  copy goes into a new private folder under `<Windows>\Temp`. The setup is not code-signed (Windows SmartScreen warns: "More info, Run anyway").
- **Uninstall** (`uninstall.rs`): removes the files in the install record (fallback: the 5 programs and 3 runtime DLLs), shortcuts, the app-list entry,
  and `data\` only if asked. A folder is only touched if it has `install-info.json`. Running programs are reported and the uninstall can be repeated.
- **Portable import**: `find_portable_installs` searches drive roots (plus `U:\` and `D:\` if present), Downloads, Desktop, and project build
  folders to a small depth, skipping `windows`, `program files`, `appdata`, `saves`, `servers`, `run`, `game`, `data` and others (max 20,000
  folders). `is_portable_install` = has `mc-launcher.exe` and a `run\` or `game\` folder and no `install-info.json`. `describe` lists items
  (worlds, options/servers.dat, launcher settings/profiles/packs, local server, Server Manager servers unticked by default); `copy` never
  overwrites an existing file, imports a world whose name is taken as `<name> (imported)`, `(imported 2)`..., and only reads the old folder.
  The launcher shows the same thing as a first-run banner (`import_prompt.rs`) when the install has no worlds yet.

## Packaging scripts (what goes into the zip, suite and installers)

Heavy builds run on Linux VMs, never on the user's PC. See `../BUILD-AND-RUN.md` and `docs/ref/COMMANDS.md`.

| Script | Role |
|---|---|
| `tools/scripts/cross_build.py` | Cross-compiles the Windows programs on a VM (`x86_64-pc-windows-gnullvm`, llvm-mingw UCRT, `dist` profile) and fetches them to `target/cross/<profile>/`. Constants: `PACKAGES = client, launcher, mc-server, server-manager, world-studio, installer`; `FEATURES = mc-server/perf-layer, client/perf-layer, client/vulkan, mc-server/mimalloc, client/mimalloc`; `EXES` = the six `.exe`; also builds the static Linux `mc_serve` (and `mc-agent`) with musl. Uses a PGO profile `vendor-private/pgo/mc.profdata` when its rustc matches. |
| `tools/scripts/package_personal.py` | The user's build: cross build, smoke test, signed `.mcu`, Linux bundle, the zip, the signed suite, the installers, then record the build. |
| `tools/scripts/package_smoke.py` | Starts the exact exes of the zip once: new world on Vulkan for ~120 frames with inventory, then `mc_serve` on 127.0.0.1 and a client that joins. Budget 120 s, background window. Failure = exit 4, nothing packed, VERSION unchanged. |
| `tools/scripts/update_sign.py` | Keys, ed25519 (pure Python, RFC 8032), `.mcu`/`.mcl` bundles, the agent one-file installer, the suite folder, `verify`, `selftest`. |
| `tools/scripts/make_installer.py` | `mc-installer.exe` + a zip of the suite folder + 32-byte trailer = offline installer; a copy of `mc-installer.exe` = web setup. |
| `tools/scripts/buildver.py` | `VERSION` read/bump, zip names, `docs/BUILDS.md` rows. |
| `tools/scripts/package_friend.py` | The older "portable" zip for a friend: four programs, never a Mojang file (no jar, assets). Not the user's own build. |

`package_personal.py` order (flags: `--no-build`, `--no-bump`, `--highlights`, `--fast`, `--local-build`, `--no-pgo`, `--vm`,
`--allow-missing-assets`, `--no-smoke`, `--smoke-validation`):

1. `asset_problems`: refuse (exit 2) when the legacy sound folder or the backport files are missing, because a suite update DELETES whatever
   the new manifest lacks from every install. `--allow-missing-assets` is for throw-away builds.
2. Cross build on the VM (or `--no-build` = last fetched build, which must be of HEAD, clean, same `VERSION`, else exit 2).
3. Smoke test (exit 4 on failure).
4. `update_sign.package_bundle`: `dist/update-<version>-<commit8>.mcu` from `mc-client.exe`, `mc-launcher.exe`, `mc-world-studio.exe` (+ DLLs on a local MSVC build); also placed INSIDE the zip as
   `MC-RS/updates/client-<version>.mcu` so a server run from that install announces it by itself.
5. Linux: `update_sign.package_linux` -> `dist/server-linux-<version>-<commit8>.mcl` and `dist/mc-agent-<version>`; `dist/linux-server-<version>/` with the guide.
6. The zip `dist/mc164-rust-personal-v<version>-<commit8>.zip`, top folder `MC-RS/`: the five Windows exes, `vendor-private/1.6.4/client.jar`
   and `1.6.4.json` (the user's own Mojang files), the legacy sound folder, the listed backport assets (each sha1-checked), villager look
   PNGs, `run/launcher.json` (`{"build":"Rust","perf_layer":true}`), `play.bat`, `host-server.bat`, `README.txt`, `VERSION`, the Linux guide files.
   Personal use only; never share, upload or commit it (it contains Mojang files; `dist/` is gitignored).
7. `update_sign.package_suite` -> `dist/suite-<version>-<commit8>/` (signed manifest + `files/<sha256>`), top-level `data`, `run`, `game`,
   `servers`, `updates` (except `updates/*.mcu`), `.staging` are NOT in the suite. The web setup's sha256 is put into the signed manifest.
8. `make_installer.package_installers` -> `dist/Minecraft-1.6.4-RS-Setup-<version>.exe` (offline) and `...-WebSetup-<version>.exe`
   (also `suite folder/setup.exe`).
9. Unless `--no-bump`: add a row to `docs/BUILDS.md`, bump PATCH in `VERSION` (left uncommitted for the coordinator). Exit code 3 if any
   signing step failed ("the zip is written", but a build that cannot update players must fail loudly).

Per `CLAUDE.md`, the sequence before a build for the user is `land.py --full` (whole verify and screenshots, about 70 minutes) and then `package_personal.py`.

## Signing keys: where they are expected, and what a person without them must do

Facts from `tools/scripts/update_sign.py` (the key itself was not read):

- **Private key**: a 32-byte seed as 64 hex characters in `%APPDATA%\mc-rs\update-signing.key` on Windows (`~/.config/mc-rs/update-signing.key`
  or `$XDG_CONFIG_HOME/mc-rs/...` elsewhere). The path comes from `update_sign.key_path()`; there is NO environment variable for it
  (the functions take an optional `key_file` argument for tests). It is never in the repo. `keygen` refuses to overwrite an existing key. If it is
  lost, no build already out there can ever be updated again, so back it up. `suite-sequence.txt` lives in the same folder (not secret).
- **Public key**: `crates/mc-update/update_pubkey.txt`, 64 hex digits, committed (the file is 66 bytes: the key plus a newline; present in the repo now).
  It is baked in at compile time with `include_str!`. `package_bundle`/`package_suite` compare it with the public key of the local private
  key and print a loud "WRONG PUBLIC KEY" banner (and fail with exit 3) if they differ.
- **A person without the owner's private key**:
  - The game, launcher, installer and server all BUILD and RUN. Verifying needs only the public key, so a build from this repo accepts the owner's
    signed updates and suites. They can run `cargo test` (the tests sign with throwaway keys via `test-signing`).
  - They CANNOT publish updates that other builds accept. `package_personal.py` still writes the zip but prints a banner
    "NO UPDATE BUNDLE / NO SUITE MANIFEST", writes no `.mcu`, no suite folder and so no installers, and exits 3.
  - To run their own update line: `python -I tools/scripts/update_sign.py keygen` (creates the key, prints the public key, writes it to
    `update_pubkey.txt` only if that file is empty; otherwise replace the file's content by hand with the output of `... pubkey`), commit the public key, rebuild. Every build made with the OLD
    key will refuse the new signatures (and the reverse): old installs must be reinstalled by hand once.
  - With `update_pubkey.txt` empty (a dev build) every update is refused (`UpdateError::NoPublicKey`), servers are not probed, and
    `serve-client-updates` serves nothing signed.
  - The package scripts also need the user's own Mojang files in `vendor-private/1.6.4` (`client.jar`, `1.6.4.json`, the legacy sound assets)
    and the backport assets fetched by `tools/scripts/backport_assets.py`; none is in the repo (`vendor-private/` is never committed, rule 2).
- `update_sign.py selftest` checks the RFC 8032 test vectors and a bundle round trip; `crates/mc-update/testdata/python-made.mcu`,
  `.mcl` and `python-made-agent` (seed = bytes 0..32) prove the Rust reader accepts what the Python signer writes.

## Entry points

| What | Where |
|---|---|
| Launcher | `crates/launcher/src/main.rs::main`; flags `--apply-update <staging> [--then-connect host:port]`, `--apply-self-update <install> <exe> <sha256> [--deelevate]`, `--elevated-update <install> <base> [--allow-downgrade] [--manifest <sha256>]` (parsed by `update_cli::parse`). Env: `MC_LAUNCHER_SHOTS=<folder>` (screenshot mode, `shots.rs`), `MC_LAUNCHER_STARTUP_ONLY=1`. |
| Installer | `crates/installer/src/main.rs::main`; modes in `cli.rs`. |
| Updater main | `mc_update::swap::updater_main` (called by the launcher's `startup`). |
| Server-side update host for game clients | `mc_update::server::UpdateServer` (used by `mc-server/src/netio/mod.rs`). |
| Build/publish | `tools/scripts/package_personal.py`; publish = Server Manager > Builds > Publish this build. |
| Key setup | `python -I tools/scripts/update_sign.py keygen` / `pubkey` / `verify X.mcu` / `selftest`. |

## Invariants and gotchas

- **Never change vanilla behaviour without a setting; never add online auth.** See the hard rules at the top.
- **A bundle or suite is trusted only after its signature check.** Do not read any field of a manifest before `verify`. `bundle::read_verified_for` checks
  the key exists before parsing anything.
- **`data/` is untouchable**: `suite::valid_path` rejects it even in a signed manifest, so an update can neither install over nor delete user data.
  Keep `update_sign.suite_valid_path` and `suite::valid_path` in sync (the Rust list also includes the setup's own files).
- **A suite update deletes what the new manifest lacks.** A package built without backport assets or sound files would delete them from installs;
  that is why `asset_problems` refuses. Never publish such a build.
- **Downgrades are never automatic**: `Freshness::Older` is shown as "Older" and installed only by an explicit button; setup asks (default No)
  before installing an older version over a newer one (`older_question`).
- **Source checkouts are never updated** (`is_suite_install`), so a launcher run from the project cannot overwrite the project with a published build.
- **A running exe cannot be overwritten on Windows but can be renamed**: the whole swap design relies on `<name>.old`, the journal, and
  the helper-copy self-update. Do not "simplify" it to overwrite-in-place.
- **Do not kick on a COMPAT mismatch** (user 2026-11-11). Do not bump `COMPAT` for a client-only change.
- **Program Files** installs need administrator rights for setup, update (UAC prompt per update) and uninstall; other folders never ask. The elevated
  update step never writes into `data\` (a replaced junction would become an arbitrary file write as admin).
- **Option variables are dropped** when starting the Rust client; only `rust-extensions.txt` carries options. Putting a new option on the command line
  or in an env var breaks "the file is the only say" (`ext_store_tests.rs` checks the `--extensions` path of the command).
- **Two clients on the same save corrupt it** (two integrated servers): `open_in_rust` refuses a second one (`refuse_second_client`).
- **Mojang material**: the package scripts include the user's own files in the personal zip/installer only. The repo, the `.mcu` and the `package_friend` zip never carry them.
- Heavy jobs: not on the user's PC (`CLAUDE.md`). Test windows never take focus (`MC_NO_FOCUS`, but the launcher removes it for a real player start).

## Tests

- Unit tests are inline (`#[cfg(test)]`) in every file of these crates; the launcher has `*_tests.rs` modules for `ext_store`, `extensions_tab`,
  `import_prompt`, `self_update`, `suite_ctl`, `elevated_update`. Counts of `#[test]`: `mc-update` ~107, `installer` ~47, `portable-import` 8.
  There are no `tests/` folders in these four crates. Integration coverage lives elsewhere: `crates/mc-server/tests/srv_update.rs`
  (the download on the game port), `crates/mc-agent/tests/update.rs`, and the client's `server_update.rs` / `connect.rs` tests.
- The installer tests use the fake `Os` of `os.rs` (it touches nothing outside a temp dir) and sign a throwaway suite via `mc-update`'s `test-signing` feature.
- Run (normally on a VM): `python -I tools/scripts/remote.py test -- --profile release -p mc-update -p launcher -p installer -p portable-import`;
  locally `cargo test -p mc-update --release`. No golden files are needed. Python side: `python -I tools/scripts/test_update_sign.py`,
  `test_package_personal.py`, `test_package_smoke.py`, `test_build_version.py`, `test_cross_build.py`, `test_package_friend.py`,
  `python -I tools/scripts/make_installer.py --selftest`, `python -I tools/scripts/update_sign.py selftest`.

## How to add something

### A new setting that the launcher shows
1. Add the registry row in `crates/mc-settings/src/registry.rs` (page, label, default, hint). That is all the Extensions page needs;
   `launcher_page_settings` picks it up. Use `Shown::Launcher` for a launcher-only row.
2. If the launcher must act on it, read it with `ExtStore::is_on("key")` where you need it (as `App::play` does for `update_from_servers`).
3. Do not add a command-line flag or an env var for it; the client reads `rust-extensions.txt`.
4. Add the key's default to docs per `../EXTENSIONS.md`; record non-obvious choices in `docs/decisions/pending/<slug>.md`.

### A new launcher field (not an extension)
Add a `serde(default)` field to `Settings` in `game.rs` plus its default; old files keep loading. Add the control in `main.rs` / `suite_ui.rs`.

### A change that needs a `COMPAT` bump
Edit only the number in `crates/mc-update/src/lib.rs` (keep the line shape `pub const COMPAT: u32 = N;`). Check `mc_core::fallback` rows (`since`
<= `COMPAT`), and the `ids_channel` consumers. Build with `package_personal.py`; the signing script stamps the bundle with the new number.

### A new program in the suite
1. Add its package to `cross_build.PACKAGES` and its exe to `EXES` / `PKG_EXE`, and to the `exes` loop in `package_personal.main`.
2. If the launcher should start it, add a button in `suite_ui.rs` using `suite_ctl::start_app(install, stem)`.
3. Add it to `suite_update::APPS` if a running copy must block updates, and to `uninstall.rs` `FALLBACK_FILES`.
4. If it should travel in a server-offered `.mcu`, extend `update_sign.ALLOWED_NAMES` (the Rust `valid_name` already allows any simple `.exe` name) and the `update_files` selection in `package_personal.main`.

### A new file or manifest field in the suite
A file put under `MC-RS/` in `package_personal.py` becomes a manifest entry unless its first path component is in `SUITE_SKIP_TOP` or it fails
`suite_valid_path`. A new manifest field is `#[serde(default)]` in `SuiteManifest` (`min_reader` stays 1) plus `update_sign.build_suite`; a change an
old reader would misread raises `min_reader` above `suite::FORMAT`.

## Changes after this file was written (2026-11-27, commit `b2b1c6d3b`)

- **Start-failure texts** are one shared function, `mc_update::sysutil::start_failure_text(GpuKind, err)`, shown by `show_error_box` (skipped under
  `cfg(test)`, `MC_NO_FOCUS`, `MC_NO_ERROR_BOX`) by the installer, Server Manager, World Studio and launcher when a window cannot open, then exit 1
  (`install-fix-a.md`). The elevated "Start now" runs `explorer.exe` by absolute path.
- **Launcher** (`install-fix-b.md`): one window per data dir (`launcher.lock` + `launcher.focus`; `MC_LAUNCHER_MULTI` for tests); the cheap 30-minute
  check stats only the listed `.exe` / `.dll` files; a failed client exit shows its code in the Play page; texts for a missing build name the Rust port.
- **Update swap** (`install-fix-d.md`): `apply_staged` takes `UpdateLock::acquire(install)` before verifying and swapping (busy = `Refused`, nothing touched).
- **Linux guide packaging**: `linux/` in the zip holds `mc-agent`, `LINUX-SERVER.md`, `LINUX-SERVER.html` (made by `tools/scripts/make_linux_guide.py`), `README.txt`;
  the Manager's "Open the full guide" button opens the html.

## Further reading

- `docs/extensions/installer/PLAN.md` - the INST design, the user's decisions (2026-10-31) and the INST-1..5 slice list.
- `docs/extensions/installer/HOW-TO.md` - the one-page operator guide: main PC publishes, second PC installs and updates.
- `docs/extensions/server-updates.md` - SRV-UPDATE design: wire format, limits, client and launcher flows, settings.
- `docs/decisions/pending/update-security-audit.md` - the 2026-11-11 update audit (findings referenced in code comments as "update audit 2026-11-11, finding N").
- `docs/decisions/pending/installer-audit-fixes.md`, `installer-fix-1122.md` - installer audits (S/M findings).
- `docs/BUILDS.md` - one row per handed-out build; `docs/ref/COMMANDS.md` - build, land and VM commands; `docs/ref/WORKFLOW.md` - the build gate.
- `./hosting-and-remote.md` (build host, `.mcl` agent), `./client-and-render.md` (client half of SRV-UPDATE), `../EXTENSIONS.md`, `../BUILD-AND-RUN.md`, `../ARCHITECTURE.md`.
