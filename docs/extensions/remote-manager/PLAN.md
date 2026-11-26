# Remote Linux host (RM) - plan

User, 2026-11-26: "a lightweight linux server manager, that can be remoted to and managed through a windows gui, copy download edit
files and folders of the server, change settings, do restarts etc". The binding answers are in `ANSWERS.md` (this folder). This plan
settles the shared contracts; builders implement slices RM-0..RM-7 without re-planning. Code-first alpha (memory `code-first-alpha`):
foundation tests (crypto, path safety, protocol, supervisor) are real; UI gets a user checklist instead of screenshot tests.

## Summary
- **`mc-agent`**: one static Linux x86-64 file. `sudo ./mc-agent install` creates the `mc-agent` system user, a systemd unit
  (starts at boot), unpacks the server build it carries, and prints a pair code. It supervises `mc_serve` (Linux build), serves
  the file / world / backup / update API on its own port (default **25590**, TCP), encrypted and authenticated.
- **Server Manager**: a remote host appears in the existing server list as a group ("This PC" / "vps1 - 203.0.113.7"); its servers
  open the same tabs (Console, Properties, Players, Worlds, Files, Extensions) plus a **Host** tab (agent and build versions,
  update, backup schedule, paired PCs, unpair).
- No game behaviour changes: **no `mc-settings` row** (see "Settings rows").

## 1. Crates and binaries

| Crate | Kind | Holds | Deps (new ones in bold) |
|---|---|---|---|
| `crates/mc-host` (new, RM-0) | lib | the non-UI server-folder logic moved out of `server-manager`: `console.rs` (Console, ServerProcess, CommandSender, with_save_off, Roster), `worlds.rs`, `launch.rs`, `profiles.rs`, `props.rs`, `lists.rs`, `layout.rs` (files moved as they are, with their tests) | mc-settings, mc-update, serde, serde_json, zip |
| `crates/mc-remote` (new, RM-1) | lib | wire protocol, framing, pairing (SPAKE2) + session (Noise) handshakes, key files, the blocking client (`Conn`) and the server-side connection plumbing (`serve_conn`), path rules (`RelPath`) | **snow**, **spake2**, **getrandom**, **zeroize**, serde, serde_json |
| `crates/mc-agent` (new, RM-2) | lib + bin `mc-agent` | daemon, CLI, supervisor, handlers (fs, worlds, backups, update) | mc-host, mc-remote, mc-update, **cap-std**, **signal-hook**, **libc** (statvfs, getuid, chown), zip |
| `crates/server-manager` | bin (changed) | `use mc_host::{console, worlds, launch, profiles, props, lists, layout};` at the crate root replaces the `mod` lines, so every `crate::console::...` path still resolves; new modules `host.rs`, `remote/*.rs`, `ui_host.rs`, `ui_files.rs` | mc-host, mc-remote |
| `crates/mc-update` | lib (changed, RM-4) | bundle `platform` field + Linux name allowlist; nothing else | - |

New crates: exact versions pinned in `Cargo.toml` (`=x.y.z`, the newest that builds with the workspace rustc). All pure Rust except
what `mc_serve` already links (zlib, zstd, mimalloc), so the Windows cross build (gnullvm) of the Manager is unaffected.

**Linux build: `x86_64-unknown-linux-musl`, fully static** (no glibc version floor, runs on any x86-64 distro with systemd).
`mc_serve` keeps `mimalloc` + `perf-layer` (musl's own malloc is slow; mimalloc replaces it). C code (zlib, zstd, mimalloc) is
built with `musl-gcc` (`apt-get install musl-tools` on the VM; `CC_x86_64_unknown_linux_musl=musl-gcc`; the same
`CFLAGS_..=-DUNALIGNED_OK` as the other targets). No PGO for the Linux build in the alpha. Fallback if a later instruction-count
bench shows musl > 5 % slower: glibc 2.28 baseline via `cargo zigbuild --target x86_64-unknown-linux-gnu.2.28` (QUEUE item, not
alpha).

**Packaging (RM-4)**
- `cross_build.py`: the same VM job also runs `cargo build --profile dist --target x86_64-unknown-linux-musl -p mc-server -p mc-agent
  --features mc-server/perf-layer,mc-server/mimalloc` and fetches `mc_serve` + `mc-agent` to `target/cross/<profile>/linux/`.
- `update_sign.py package_linux(...)` writes `dist/server-linux-<version>-<commit8>.mcl`: the `.mcu` zip format (manifest.json +
  manifest.sig + files/) with `"platform": "linux-x86_64"`, files exactly `mc_serve` and `mc-agent`, signed with the existing update
  key. Then the **one file** `dist/mc-agent-<version>`: the agent ELF, then the `.mcl` bytes, then a 16-byte trailer
  `u64 LE bundle_offset` + `b"MCRSAGT1"`. Without the signing key: no `.mcl`, no one-file, loud banner (same rule as `.mcu`).
- `package_personal.py` puts the one file in the zip as `MC-RS/linux/mc-agent` (so the suite manifest carries it to every install:
  `suite_valid_path` already accepts it) and keeps `updates/client-<version>.mcu` as today.
- `build_host.rs`: route `GET /mc-agent` = the blob of the current manifest's `linux/mc-agent` entry (like `/setup.exe`).
- `mc-update::bundle`: `Manifest.platform: String` (`#[serde(default)]` = `"windows"`); `check_manifest` uses `valid_name` for
  windows and `valid_linux_name` (`mc_serve` | `mc-agent`) for `linux-x86_64`; Windows clients refuse any other platform; the Linux
  bundle extension `.mcl` is never picked up by `mc_serve`'s `updates/*.mcu` scan.

## 2. Security

**Threat model**: a network attacker can see, change, replay and inject traffic to port 25590 and may know a pair code is active.
Paired PCs are fully trusted (answer: full control). The agent host's root is trusted.

**Pairing (once per PC)**
1. Pair code: 8 Crockford base32 symbols shown `K7QF-2MXD` (40 bits). Input normalised: upper case, `-`/spaces dropped, `O->0`,
   `I/L->1`. Made by `install` and by `mc-agent pair`; **valid 30 minutes, single use, burnt after 10 failed attempts** (then
   `mc-agent pair` makes a new one). The CLI writes it to `/var/lib/mc-agent/state/pair-code.json` (`{code, expires_unix}`, 0600,
   owner `mc-agent`); the daemon polls it every 2 s and deletes it when used, expired or burnt. While no code is active the agent
   refuses every pairing connection before any crypto.
2. Clear prelude, then **SPAKE2** (`spake2` crate, `Ed25519Group`, asymmetric: idA `b"mc-rs manager"`, idB `b"mc-rs agent"`,
   password = the normalised code) -> 32-byte key K. A network attacker gets one online guess per connection and nothing to test
   offline.
3. **Noise `XXpsk3_25519_ChaChaPoly_BLAKE2s`** (snow) with psk = K: both sides learn each other's static x25519 key, bound to the
   code. A wrong code fails at message 3; the agent counts one failure. Prologue = the prelude bytes (binds version negotiation).
4. Inside that channel the Manager sends `pair.finish{pc_name}`; the agent appends `{name, pubkey, paired_unix}` to `paired.json`
   and answers `{agent_name, fingerprint}`. The connection then continues as a normal session.

**Sessions**: **Noise `IK_25519_ChaChaPoly_BLAKE2s`**, initiator = Manager (it knows the agent's static key), prologue = prelude.
The agent accepts only initiator statics listed in `paired.json` (reloaded on mtime change; an unpaired key's live sessions are closed
within 2 s). Unknown key: close, no error text. Fingerprint = first 8 bytes of sha256(agent static pub), hex `ab12-cd34-ef56-7890`,
shown by `mc-agent status` and on the Host tab.

**Limits** (agent): 8 connections total, 3 per IP; handshake must finish in 10 s; at most 1 pairing handshake per 2 s globally;
keepalive PING every 15 s, connection dead after 45 s silent.

**Key storage**
- Linux: `/var/lib/mc-agent/state/agent.key` (x25519 secret, 0600, owner `mc-agent`), `paired.json` (0600). Directory
  `/var/lib/mc-agent` 0750 `mc-agent:mc-agent`.
- Windows: `<data>/remote/manager.key` = x25519 secret wrapped with DPAPI (`CryptProtectData`, current user; non-Windows test
  builds: plain file 0600); `<data>/remote/hosts.json` = `[{id, name, address, port, agent_pub, fingerprint, paired_unix}]`.
  `<data>` = the Manager's data dir (`Layout`'s parent of `servers_dir`). One manager key per Windows user, shared by all hosts.

**Unpair**: Manager > Host tab > "Unpair this PC" sends `pair.remove{self}` then deletes the host entry (offline host: deletes
locally and says the machine keeps the key until `mc-agent unpair`). Host tab lists all paired PCs with "Remove" (full control).
On the machine: `mc-agent unpair NAME|--all`.

**Privileges**: only `install`/`uninstall` need root. The daemon runs as `mc-agent` (system user, `/usr/sbin/nologin`, home
`/var/lib/mc-agent`), so does `mc_serve`. Unit hardening: `NoNewPrivileges=yes ProtectSystem=strict ProtectHome=yes PrivateTmp=yes
ReadWritePaths=/var/lib/mc-agent`. The daemon refuses to run as root (exit 2 with a message).

**Path safety (the file API)**
- Requests name `{server, root, path}`; `root` is `"server"` (`servers/<server>/`) or `"backups"` (`backups/<server>/`); nothing
  else is reachable. `server` must pass `profiles::valid_name`.
- `RelPath::parse` (mc-remote, shared by both sides): `/`-separated, UTF-8, no empty / `.` / `..` component, no NUL, no `\`, not
  absolute, at most 32 components and 1024 bytes; `""` = the root.
- The agent opens every root as a `cap_std::fs::Dir` and does every operation through it (cap-std resolves beneath the root;
  a symlink that points outside fails with `bad_path`). Listings report symlinks as `kind:"link"` and never follow them; copy, zip
  and delete do not descend into links (a link is copied as a link, zipped not at all, deleted as the link).
- Writes go to `<name>.mcpart` in the same folder, fsync, rename. Refused with `no_space` when free space (statvfs) would drop below
  1 GiB. `*.mcpart` files are hidden from listings.

## 3. Wire protocol (version 1)

**Transport**: one TCP connection per (Manager, host), everything multiplexed on it.

**Prelude** (clear, also the Noise prologue): client sends `b"MCRA"`, `u8 mode` (1 = pair, 2 = session), `u16 BE min`, `u16 BE max`
(protocol versions it speaks). Agent answers `b"MCRA"`, `u16 BE chosen` (0 = none in common; then `u16 min, u16 max` of the agent and
close). The Manager never treats a mismatch as fatal for other hosts; a host it cannot talk to shows "needs a newer Server Manager"
or "update the agent" (memory `no-version-kick`).

**Handshake messages and transport**: each Noise / SPAKE2 message is `u16 BE length` + bytes (<= 65535). After the handshake every
transport message is one frame, plaintext <= 65 519 bytes:

```
u8 kind | u32 BE stream | payload
```

| kind | name | payload | meaning |
|---|---|---|---|
| 1 | REQ | JSON `{"op": "...", "args": {...}}` | opens `stream` (client-chosen, odd, increasing) |
| 2 | RES | JSON `{"ok": true, ...}` or `{"ok": false, "code": "...", "msg": "..."}` | final answer; closes a non-streaming op |
| 3 | EVENT | JSON | console lines, progress, status; stream 0 = connection-wide events |
| 4 | DATA | raw bytes (<= 65 000) | file / zip / bundle bytes, either direction |
| 5 | END | JSON trailer, e.g. `{"sha256": "..", "size": n}` | sender finished the DATA of this stream |
| 6 | CANCEL | empty | abort the stream (partial uploads keep `.mcpart` for resume) |
| 7 | CREDIT | `u32 BE bytes` | flow control grant for DATA on this stream |
| 8 / 9 | PING / PONG | empty | keepalive |

- JSON payloads <= 60 KiB (one frame). Anything bigger (text files, listings over 60 KiB are paged) goes as DATA.
- Flow control: a DATA sender keeps unacknowledged bytes <= credit; initial credit 1 MiB per stream; the receiver grants as it
  writes. The writer thread sends REQ/RES/EVENT/CREDIT/PING before DATA, and round-robins DATA between streams, so the console and
  clicks stay live during a 2 GB download.
- Max 16 open streams per connection; 4 concurrent transfers; the rest get `busy`.
- Error codes: `bad_path not_found exists not_empty busy not_running running no_space too_large unsupported denied conflict
  bad_bundle io`.
- Threads, no async runtime: per connection a reader thread (decrypt, dispatch), a writer thread (priority queue), worker threads per
  long op. The Manager's `Conn` exposes `request(op, args) -> Pending<Value>` (an mpsc receiver the UI polls each frame) and
  `upload/download(...) -> Transfer` (progress atomics, cancel).

**Ops v1** (args abbreviated; `S` = `server`, `R` = `{server, root, path}`)

| op | args | answer / stream |
|---|---|---|
| `hello` | `{pc_name}` | `{agent_version, build_version, protocol, caps:[..], servers:[{name, status}], fingerprint}` |
| `pair.finish` | `{pc_name}` | pairing only (see 2) |
| `pair.list` / `pair.remove` | `{}` / `{name or "self"}` | paired PCs |
| `server.list` / `server.create` | `{}` / `{name}` | creates an empty server folder + default `manager.json` |
| `server.status` | `S` | `{status: stopped/starting/running/stopping/crashed/backoff, pid, since, players, port, restart_in}` |
| `server.start` `.stop` `.restart` `.kill` | `S` | ok when accepted; status follows as EVENTs on stream 0 |
| `server.command` | `S, line` | ok / `not_running` (echo arrives in the console stream) |
| `server.config.get` / `.set` | `S, {auto_restart, start_at_boot, backup:{every_hours, at, keep, only_if_played}}` | agent-side supervision config |
| `console.subscribe` | `S, since_seq` | EVENTs `{seq, text, level, stamp}` from `since_seq` (or the last 2 000 lines) then live; status EVENTs |
| `fs.list` | `R, page` | `{entries:[{name, kind:file/dir/link, size, mtime}], more}` (sorted dirs first, then name) |
| `fs.read` | `R, offset` | DATA from offset, END `{size, sha256 of whole file}` |
| `fs.write` | `R, size, mtime?` | RES `{resume_from}` (existing `.mcpart` length), then client DATA, END `{sha256}`; agent checks, renames |
| `fs.text_get` | `R` | DATA (<= 2 MiB, UTF-8 checked) + END `{sha256}`; `too_large` / `binary` otherwise |
| `fs.text_put` | `R, if_sha256?` | client DATA + END; `conflict` when the file changed since `if_sha256` |
| `fs.mkdir` `fs.rename` `fs.copy` `fs.delete` | `R` / `from,to` / `from,to` / `paths[]` | copy and delete are recursive with progress EVENTs `{done, total}` |
| `fs.zip` | `R, paths[]` | DATA = a zip stream (`ZipWriter::new_stream`, deflate) of the folders/files; END `{entries}` |
| `fs.watch` | `S, names[]` | EVENTs `{name, sha256}` when one of these server-root files changes (2 s mtime poll) |
| `worlds.list` | `S` | `mc_host::worlds::list` result incl. sizes |
| `worlds.delete` / `worlds.copy` | `S, world` / `S, world, new_name` | refused with `running` while the server runs / `busy` during a world task |
| `backup.now` / `backup.list` / `backup.delete` | `S, world` / `S` / `S, file` | backup files are downloaded with `fs.read` on root `backups` |
| `update.upload` | `size, sha256, kind: "server" or "client_mcu"` | like `fs.write` into `state/incoming/` |
| `update.apply` | `{sha256, when: "now" or "next_start", allow_older}` | verify, install, report `{version}` |
| `update.status` / `update.rollback` | `{}` | `{current, builds:[..]}` / back to the previous build |
| `agent.put_lang_jar` | `size, sha256` | upload of the user's own `client.jar` for English console text (see 5) |

`caps` for v1: `console files worlds backups update multi_server`. The Manager greys a control whose cap is missing ("Update the
agent to use this").

## 4. Manager integration

**Host abstraction (RM-5)**
- `host.rs`: `ProfileKey { host: HostId, name: String }` with `HostId::Local | HostId::Remote(u32)`. `App.selected`, `procs`,
  `finished`, `restart`, `ports`, `tasks.profile` use `ProfileKey` instead of `String`.
- `enum Proc { Local(ServerProcess), Remote(RemoteProc) }` with the methods the pages call today: `console() -> Arc<Mutex<Console>>`,
  `send`, `sender` (a `CommandSender`-like handle; `with_save_off` is only used locally: remote backups run on the agent),
  `is_running`, `exit_text`, `request_stop`, `stop_overdue`, `keep_waiting`, `kill`. `RemoteProc` feeds the same
  `mc_host::console::Console` from `console.subscribe` EVENTs (via `push_at` with the server stamp), so Console and Players tabs
  need no change. A remote "stop" that stays silent asks the user exactly like local (then `server.kill`).
- **Config mirror** (`remote/mirror.rs`): for each remote server a cache folder `<data>/remote/<host id>/<server>/` holds
  `server.properties`, `ops.txt`, `white-list.txt`, `banned-players.txt`, `banned-ips.txt`, `manager.json` and the extension
  parameter files (`mc_settings::ext_files` names). `ProfileView::load` runs on that folder unchanged, so **Properties, Players
  (lists), Extensions pages work as they are**. Pull: on connect (`fs.text_get` of each) and on `fs.watch` EVENTs. Push: the six
  save sites (`save_props`, list writes, ext page save, `persist_settings`, `set_serving_updates`, `save_edits`) call
  `view.after_write(rel)`; for a remote view that queues `fs.text_put{if_sha256}`. `conflict` -> re-pull and the message "The file
  changed on the server; your edit was not saved" (the local model: the server's rewrite wins when nothing is dirty). Offline: the
  write stays queued and the status line says "not saved yet (host offline)".
- `ProfileView` gets `remote: Option<RemoteRef>`; `reload_worlds` / backups list branch to `worlds.list` / `backup.list`
  (results arrive over a receiver like `size_rx` today). Explorer buttons are hidden for remote views.
- Not on remote in the alpha (tab shows "Not available for remote servers yet"): Content tab, Uploads (art), world upgrade, art scan,
  World Studio button, client-update card's "Add client update..." (the build push carries it).

**Server list**: the left panel groups by host: "This PC" (local profiles, as today), then each remote host as a header row
`name - address` with a status dot (green connected, amber reconnecting, red failed + reason on hover) and its servers below.
Clicking the header opens the **Host** tab. Buttons under the list: "New server", "Import...", and new "Add Linux host...".

**Add Linux host dialog** (RM-5): fields Address (host or IP), Port (25590), Pair code, Name (default: the address), checkbox
"Copy the game's English console text to the host" (on; uploads `layout.jar` when present). A "How to install" expander shows the
copyable command with the trusted hash from this install's signed suite manifest:
`curl -fO http://<this PC's update host>/mc-agent && echo "<sha256>  mc-agent" | sha256sum -c && chmod +x mc-agent && sudo ./mc-agent install`
(or "copy `linux/mc-agent` from the install folder with WinSCP"). Pair -> shows the fingerprint, saves the host, connects.

**Connection loss**: reconnect with backoff 1, 2, 5, 10, 30 s (then every 30 s) forever while the Manager is open; pages keep the
last data, controls are disabled with "Reconnecting to vps1...". On reconnect: `hello`, re-pull the mirror, `console.subscribe`
with the last seq (no gap while the ring holds it; otherwise a line "... lines missed while disconnected"), transfers resume
(download: the local `.part` length as `offset`; upload: `resume_from`).

**Files page (RM-6, local and remote)**: `ui_files.rs` replaces `files_tab` for both kinds, over a trait `FileOps` (`list, read,
write, text_get, text_put, mkdir, rename, copy, delete, zip`) with `LocalFiles` (std::fs on the profile folder, same `RelPath` rules)
and `RemoteFiles` (`Conn`). Layout: breadcrumb path bar, left folder tree (lazy), right list (name, size, modified; multi-select
with ctrl/shift; double-click opens a folder or a text file). Toolbar: Upload files..., Upload folder..., Download (files as files,
folders or a multi-selection as one zip), New folder, Rename (F2), Copy to..., Move to..., Delete (confirm; recursive), Refresh.
Drag files from Explorer onto the list = upload. Text editor: files <= 2 MiB that decode as UTF-8 open in a monospace `TextEdit`
with Save (`text_put` with `if_sha256`) / Revert; dirty marker; the existing `read_text` tail view stays for `*.log` > 2 MiB.
A transfers strip at the bottom: one row per transfer (name, bytes / total, speed, Cancel); a finished download offers "Show in
Explorer". Root switch "Server folder / Backups".

**Host tab (RM-7)**: agent version, server build version + "Update to <this install's version>" (pushes `linux/mc-agent`'s bundle
and `updates/client-<v>.mcu`; choice "Restart now" / "At next start"; "Roll back"), backup schedule editor + backup list with
Download / Delete / "Back up now", supervision switches (Restart after a crash, Start when the machine boots), paired PCs with
Remove, "Unpair this PC", fingerprint.

## 5. Agent behaviour

**Layout on the machine**
```
/var/lib/mc-agent/bin/mc-agent                    the daemon (copied by install; replaced by agent updates)
/var/lib/mc-agent/builds/<version>-<commit8>/      mc_serve, updates/client-<v>.mcu   (newest 3 kept)
/var/lib/mc-agent/builds/current -> <version>-..   symlink, swapped atomically (rename of a new link)
/var/lib/mc-agent/servers/<name>/                  a Manager-style server folder (server.properties, manager.json, worlds)
/var/lib/mc-agent/backups/<name>/<world>-<stamp>.zip
/var/lib/mc-agent/state/  agent.key paired.json pair-code.json config.json servers/<name>.json incoming/ lang/client.jar
/etc/systemd/system/mc-agent.service
```
`config.json`: `{port: 25590, bind: "0.0.0.0", name}`. `state/servers/<name>.json`: `{desired_running, auto_restart: true,
start_at_boot: true, backup: {every_hours: 24, at: "04:00", keep: 7, only_if_played: true}}`.

**CLI**: `install [--port N] [--server-port N] [--name NAME]` (root; idempotent: a rerun repairs / upgrades and keeps keys, pairs and
servers), `pair` (new code), `unpair NAME|--all`, `status` (service state, version, fingerprint, servers, paired PCs, active code),
`uninstall [--purge]` (stops, disables, removes the unit and bin; `--purge` also deletes `/var/lib/mc-agent` after typing the
host name), `run` (the unit's ExecStart). Install steps: check root, systemd, x86-64; `useradd --system`; directories; copy self to
`bin/`; extract and verify the appended bundle into `builds/` (signature check as for pushed updates); `agent.key`; server
`default` (with `server.properties` `server-port`) if there is none; write + `systemctl enable --now mc-agent`; if `ufw` is active,
`ufw allow 25590/tcp` and the game port; print the pair code, the machine's addresses and the fingerprint.

**Unit**: `Type=simple User=mc-agent ExecStart=/var/lib/mc-agent/bin/mc-agent run Restart=always RestartSec=3
KillMode=mixed TimeoutStopSec=300 LimitNOFILE=65536` + the hardening of section 2.

**Supervision** (per server, `supervisor.rs`): spawn `mc_host::launch::server_command` with a `Layout` whose `mc_serve` is
`builds/current/mc_serve` and `jar` is `state/lang/client.jar` when present; cwd = the server folder; `mc_host::console::ServerProcess`
reads stdout/stderr into a ring of 20 000 lines with a global `seq`.
- Stop: `stop` on stdin; the local rule holds (never kill while it prints): kill only after `STOP_TIMEOUT` (90 s) of silence, or on
  an explicit `server.kill`.
- Auto-restart (when `auto_restart` and the exit was not requested): wait 5 s, then 10, 20, 40 ... capped at 300 s; the delay
  resets after 10 minutes of uptime; 5 crashes within 15 minutes -> status `crashed`, no more tries until Start. Status `backoff`
  carries `restart_in`.
- Boot: the daemon starts every server with `start_at_boot && desired_running` (desired_running is set by start, cleared by stop).
- SIGTERM to the daemon (shutdown, `systemctl stop`): `stop` to every server, wait up to 240 s (same silence rule), exit 0.

**Backups** (`backup.rs`): the schedule fires at `at` (machine local time) and every `every_hours` after; skipped when
`only_if_played` and no player joined since the last backup (the Roster's joins). The backup is `with_save_off(sender, 120 s,
worlds::backup(..))` for the `level-name` world (and `backup.now` for any world), into `backups/<name>/`; then retention deletes the
oldest `<world>-*.zip` beyond `keep`. A backup and a world delete / copy / update never run at once (per-server lock -> `busy`).

**Updates** (`update.rs`): `update.upload` stores `state/incoming/<sha>.mcl` (<= `MAX_BUNDLE_BYTES`); `update.apply` verifies sha256,
the manifest signature against the agent's embedded key (`mc_update::embedded_pubkey`; a build without one refuses: "this agent
build cannot take updates"), platform, names, then extracts to `builds/<version>-<commit8>/`; a `client_mcu` upload is verified
with `bundle::open_verified` and put in that build's `updates/`. Older than current is refused unless `allow_older`. `when: now`
stops the server (graceful), swaps `current`, starts it; `next_start` swaps when the server is stopped. If the bundle's `mc-agent`
differs from the running one: write `bin/mc-agent.new`, rename over `bin/mc-agent`, finish the server swap, exit 75; systemd
restarts the new agent, which starts the servers whose `desired_running` is set. Keep the 3 newest builds; `update.rollback` points
`current` at the previous one.

## 6. Settings rows

None in `crates/mc-settings`: the agent and the remote pages change no game behaviour (hard rule 3 applies to game behaviour). The
remote servers use the same `server.properties` keys and extension rows the Manager already edits. Tool preferences live in tool
files: `hosts.json` (Manager), `state/config.json` and `state/servers/*.json` (agent). The Files page replaces the local Files tab
for everyone (no switch; it is a tool UI).

## 7. Slices

| # | Slice | Files (owned) | Done when | Size |
|---|---|---|---|---|
| RM-0 | Extract `mc-host` | new `crates/mc-host/**`; `server-manager/src/{console,worlds,launch,profiles,props,lists,layout}.rs` moved; `server-manager/src/main.rs` mod lines; `server-manager/Cargo.toml` | Manager builds and behaves the same; moved tests pass in `mc-host`; `preland --quick` | S-M |
| RM-1 | `mc-remote`: prelude, SPAKE2 + Noise XXpsk3 pairing, Noise IK sessions, frames, credit flow control, `Conn` client + `serve_conn`, `RelPath`, key files | new `crates/mc-remote/**` | tests: pair OK; wrong code fails and is counted; IK with an unknown key closed; tampered frame closes; 3 streams interleave with a 50 MB DATA stream while REQ/RES latency stays < 100 ms; `RelPath` rejects `..`, absolute, `\`, NUL | M-L |
| RM-2 | `mc-agent` core: CLI (install/pair/unpair/status/uninstall/run), daemon, state files, supervisor (start/stop/kill/restart, backoff, boot), console ring + `console.subscribe`, `server.*` ops, `hello`, pair ops | new `crates/mc-agent/{Cargo.toml,src/main.rs,lib.rs,cli.rs,daemon.rs,state.rs,supervisor.rs,ops.rs}` + `src/bin/fake_serve.rs` (test stand-in: prints `Done. Listening on`, answers `save-all`/`save-off`/`stop`, `crash` exits 1) | tests (127.0.0.1, temp root, `fake_serve`): pair + start + console lines + stop; crash -> backoff -> restart; 5 crashes -> `crashed`; `install --root <tmp> --no-systemd` dry path writes the unit text and state files | L |
| RM-3 | Agent handlers: `fs.*` via cap-std, `fs.watch`, `worlds.*`, `backup.*` + scheduler + retention, `agent.put_lang_jar` | new `crates/mc-agent/src/{fs_api.rs,worlds_api.rs,backup.rs}`; one registration line each in `ops.rs` | tests: upload/resume/download/zip round trip; `..`, absolute and a symlink to `/etc` refused; `text_put` conflict; backup with `fake_serve` sees save-off/save-all/save-on in order; retention keeps N | M |
| RM-4 | Linux build + packaging + bundle platform + `/mc-agent` route | `tools/scripts/{cross_build,update_sign,package_personal}.py`, `crates/mc-update/src/bundle.rs`, `server-manager/src/build_host.rs` | VM job produces static `mc_serve` + `mc-agent` (`file` says "statically linked"); `.mcl` + one-file written and verified by a Python and a Rust test; Windows clients refuse a linux manifest; `/mc-agent` served | M |
| RM-5 | Manager: `ProfileKey`, `Proc`, host list + Add host / pair dialog, `remote/conn.rs` (reconnect), `RemoteProc`, config mirror, Host tab skeleton (status, fingerprint, unpair) | `server-manager/src/{main.rs,view.rs,host.rs,remote/*.rs,ui_host.rs}`, `Cargo.toml` | headless test: in-process agent (`mc-agent` dev-dep) + `fake_serve`: pair, start, console line reaches `Console`, edit `server.properties` through the mirror lands on the agent, conflict path; user can do checklist steps 1-4 | L |
| RM-6 | Files page (local + remote), transfers strip, text editor | new `server-manager/src/ui_files.rs`, `server-manager/src/files_ops.rs`; `ui_misc.rs` (`files_tab` removed); `view.rs` `FilesState` only; `main.rs` one dispatch line | tests: `LocalFiles` and `RemoteFiles` pass the same op suite (list/copy/move/delete/zip/text conflict) | M-L |
| RM-7 | Remote worlds + backups UI, Host tab complete (schedule, supervision switches, paired PCs), build push + agent `update.rs` (apply, self-replace, rollback) | new `server-manager/src/ui_worlds_remote.rs`; `ui_host.rs`; new `crates/mc-agent/src/update.rs` + one line in `ops.rs`; `main.rs` one dispatch line | tests: a test-signed `.mcl` applies, a wrongly signed one is refused, rollback; user can do checklist steps 9-12 | M-L |

**Order and parallel lanes**
- Wave 1 (parallel, disjoint): **RM-0**, **RM-1**, **RM-4**.
- Wave 2: **RM-2** (needs RM-0, RM-1).
- Wave 3 (parallel): **RM-3** (agent handler files) and **RM-5** (Manager). Shared contract = section 3's op table; RM-5 tests only
  the RM-2 ops.
- Wave 4 (parallel): **RM-6** and **RM-7** (both need RM-3 + RM-5; RM-7 needs RM-4's bundle part). Overlap: one dispatch line each in
  `main.rs` and one registration line in `ops.rs`; the land INTEG resolves it.
- Every slice: tests on the VM (`preland.py --quick`, `--vm civo`), servers and agents bind 127.0.0.1. No oracle, no screenshots.
  RM-4 needs `musl-tools` on the VM (the job installs it if missing, like `mingw-w64`).

## 8. User test checklist (alpha, a real x86-64 Linux VPS)

1. Build with `package_personal.py`; install it on the PC. In the Manager: Add Linux host > How to install > copy the command.
2. On the VPS (Ubuntu/Debian, root or sudo): run the command. It prints a pair code, addresses and a fingerprint. `systemctl status
   mc-agent` is active; `ps -o user= -C mc-agent` says `mc-agent`.
3. Manager: Add Linux host with the VPS address, port 25590 and the code. The fingerprint matches `sudo mc-agent status`. A second
   try with a wrong code fails; after 10 wrong tries the code is dead (`mc-agent pair` makes a new one).
4. The host appears under "This PC" with its server `default`. Start it; the console shows the start (English text); join from the
   game at `<vps>:25565`; type a command in the console.
5. Properties: change `motd`, save, restart from the Manager; the server list shows the new MOTD. Change an extension switch on the
   Extensions tab; it is in the VPS's `server.properties`.
6. Files: browse, upload a file and a folder, download a file and a world folder (zip), edit `ops.txt` and save, rename, copy, move,
   delete. Upload a 1 GB file, pull the network cable / disable Wi-Fi mid-way, reconnect: it resumes.
7. Crash test: `sudo kill -9 $(pgrep mc_serve)`: the server comes back by itself within ~5 s; the console says so.
8. `sudo reboot` the VPS: the Manager shows Reconnecting, then the server is running again without a click.
9. Worlds: list sizes, new world (level-name), back up now, download the backup, delete a world (refused while running).
10. Host tab: set the schedule to every hour; an hour later a backup exists (only if someone played); old ones beyond "keep" go.
11. Make a new build on the PC; Host tab > Update > Restart now: the server restarts on the new version (Host tab shows it); Roll
    back works; players with an older game get the in-game update prompt from the VPS.
12. Unpair this PC from the Host tab: the host is gone and re-adding needs a new code. Pair again, then `sudo mc-agent unpair --all`
    on the VPS: the Manager shows "This PC is not paired with vps1 any more" (after 3 refused session handshakes) with a Pair again button.
13. Close the Manager for a day: the server keeps running and the backups keep happening.

## Open for the user (the plan's defaults until answered)
- Backup schedule default: daily at 04:00 (machine time), keep the newest 7, skipped when nobody played since the last one.
- `install` opens the firewall (`ufw`, when active) for the agent port 25590 and the game port by itself.
- The new Files page also replaces the local servers' Files tab (upload, edit, copy, move, delete for local servers too).
