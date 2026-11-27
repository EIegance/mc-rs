# Hosting and the remote Linux manager

Part of the project handbook (`docs/handbook/README.md`). Verified against the code at commit ed83f181a on 2026-11-27.

This file covers four crates that exist so a person can run a Minecraft server without typing commands:

| Crate | Kind | Builds | Purpose |
|---|---|---|---|
| `crates/server-manager` | bin (Windows GUI, eframe/egui) | `mc-server-manager.exe` | Profiles, live console, properties and extensions editor, players, worlds, files, imports, content packs, the Builds page, and the **remote host** pages. |
| `crates/mc-host` | lib | - | The non-UI server-folder logic: server process and console, worlds, launch command, profiles, `server.properties`, player lists, layout. Shared by the Manager and the agent. |
| `crates/mc-remote` | lib | - | The secure wire protocol: SPAKE2 pairing, Noise sessions, multiplexed streams with flow control, the `RelPath` type. No game dependencies. |
| `crates/mc-agent` | lib + bins | `mc-agent` (Linux daemon + CLI); test bins `fake_serve`, `agent_soak` | The Linux agent: supervises `mc_serve`, serves files / worlds / backups / updates over `mc-remote`. |

Everything about the remote manager was built in one wave (slices RM-0..RM-8, 2026-11-26/27). The binding design is
`docs/extensions/remote-manager/PLAN.md`; the user's answers are in `ANSWERS.md` next to it. Where the code departs from
the plan, this file follows the code.

## 1. Where it sits

```
 Windows PC                                              Linux VPS / home PC (x86-64, systemd)
+--------------------------------+   one TCP connection  +------------------------------------------+
| mc-server-manager.exe          |   port 25590, Noise   | mc-agent run   (user `mc-agent`)         |
|  server-manager                |<--------------------->|  mc-agent  (daemon, ops table)           |
|   remote/  (links, mirror)     |   mc-remote frames    |   mc-remote (Acceptor, Handler)          |
|   ui_*.rs  (egui pages)        |                       |   mc-host  (console, worlds, launch ...) |
|  mc-host, mc-remote            |                       |   supervises  builds/current/mc_serve    |
|  also runs local mc_serve.exe  |                       |   (the same mc_serve the Manager runs)   |
+--------------------------------+                       +------------------------------------------+
```

Dependencies (from the `Cargo.toml` files):

| Crate | Depends on |
|---|---|
| `mc-host` | `mc-settings` (registry rows for the properties editor, log stamps), `mc-update` (suite data dir for `Layout`), serde, serde_json, zip |
| `mc-remote` | `snow =0.9.6` (Noise), `spake2 =0.4.0`, `sha2 =0.10.9`, `getrandom`, `zeroize`, serde, serde_json (versions pinned with `=`) |
| `mc-agent` | `mc-host`, `mc-remote`, `mc-update`, `mc-settings`, `cap-std 3.4` (confined file API), sha2, zip, `libc` (unix only: uid, chown, signals) |
| `server-manager` | `mc-host`, `mc-remote`, `mc-settings`, `mc-content` (Content tab), `mc-update` (checks client update bundles, signed Linux bundles), eframe 0.36, rfd, png, lewton (disc preview), sha2, zip |
| dev only | `server-manager` dev-depends on `mc-server`, `mc-net`, and (unix only) on `mc-agent`, so its tests run the real agent in-process |

Who depends on them: `mc-host` is used by `server-manager` and `mc-agent`; `mc-remote` by both and by `agent_soak`. Nothing in
the game client or `mc-server` depends on these four crates. `mc_serve` (the server binary) is started by them as a child
process; it is not linked.

No async runtime anywhere: plain threads and `std::sync::mpsc`.

## 2. Module map

### `crates/mc-host/src` (2 800 lines)

| File | Holds |
|---|---|
| `console.rs` | `Console` (a ring of 20 000 `Line`s with `Level`), `Roster` (players online, parsed from the log), `ServerProcess` (spawns the child, reads stdout and stderr, writes stdin, clean stop), `CommandSender`, `with_save_off` / `save_for_backup` (the `save-off`, `save-all`, `save-on` dance for backups), `STOP_TIMEOUT` (90 s of silence). |
| `launch.rs` | `server_command(layout, profile_dir, settings)`: the `mc_serve --managed [--host H] [--jar J] <extra args>` command line, `MC_PERF_LAYER=0` when the profile's perf layer is off; also the upgrade / art-scan / studio commands. |
| `layout.rs` | `Layout { app_dir, servers_dir, backups_dir, mc_serve, world_studio, jar }`; `Layout::discover()` (env `MC_MANAGER_DIR` or the exe's folder). Setup-made installs keep `servers/` and `backups/` under `<app>/data/`. |
| `profiles.rs` | `ProfileSettings` (`manager.json` per server: host, perf_layer, extra_args, UI state), `valid_name` / `valid_world_folder`, `SERVER_FILES`, `create_empty`, `import_server`, `import_world`, `copy_tree`. |
| `props.rs` | `PropsFile` (line-preserving `server.properties` editor), `KEYS` (vanilla keys), `extension_rows()` built from the `mc-settings` registry (Dedicated and Integrated rows). |
| `lists.rs` | ops / white list / bans files: read, add, remove. |
| `worlds.rs` | `list`, `list_quick`, `measure`, `backup` (zip), `list_backups`, `restore` (extract beside, keep the old world as `<world>.before-restore-<stamp>`), `delete`, `duplicate`. |

### `crates/mc-remote/src` (3 400 lines) and `tests/remote.rs`

| File | Holds |
|---|---|
| `wire.rs` | Constants (`MAGIC = "MCRA"`, `MIN_VERSION`, `MAX_VERSION`, `MAX_DATA` 65 000, `MAX_JSON` 60 KiB, `INITIAL_CREDIT` 1 MiB), `kind::*` frame kinds, `Prelude`, `choose_version`, `Frame`, `Sealer` / `Opener` (Noise transport with counter nonces). |
| `handshake.rs` | Pairing (SPAKE2 then Noise `XXpsk3`) and session (Noise `IK`) handshakes, `AgentPolicy` trait, `ConnGate` (connection and handshake limits, eviction), `Acceptor` (agent side: `handle`, `serve`). |
| `conn.rs` | `Conn` (client), `Stream`, `Request`, `Handler` trait, `ConnHandle`, `Pending`, `Transfer`; the reader thread, the writer thread, credit flow control. |
| `keys.rs` | `Keypair` (x25519, zeroized), key file rules, `fingerprint`, `PairCode` (generate, normalise, burn counter), `write_private_file`, `create_private_dir`. |
| `relpath.rs` | `RelPath`: the only path type that crosses the wire. |
| `options.rs` | `Options`: every timing and limit (tests shorten them). |
| `error.rs` | `Error` (`Io Protocol Crypto Rejected Version Closed Cancelled Timeout Remote{code,msg}`). |

### `crates/mc-agent/src` (5 400 lines) and `tests/`

| File | Holds |
|---|---|
| `main.rs`, `cli.rs` | `mc_agent::cli::main`: `install`, `pair`, `unpair`, `status`, `uninstall`, `run`; `unit_text()` (the systemd unit); the install steps. |
| `daemon.rs` | `Daemon::start(DaemonOptions)` (listener, policy, supervisor, threads), `run()` (signals, root check, update trial), `sweep_stale`, `broadcast_status`. |
| `state.rs` | `Paths` (every path under the root), `AgentConfig`, `ServerConfig` / `BackupCfg`, `PairedStore` (`paired.json`), pair-code file, `FilePolicy` (the `AgentPolicy` over those files). |
| `supervisor.rs` | `Supervisor`, `Server`, `Status`, `Timing`, the numbered console `Ring`, crash backoff, boot and shutdown, `server_paths_ok`. |
| `ops.rs` | `Ctx`, `Table`, `Dispatcher`, and the ops `hello`, `pair.*`, `server.*`, `console.subscribe`. |
| `fs_api.rs` | `fs.*` (cap-std confined), transfer slots, free-space floor, `fs.watch`. |
| `worlds_api.rs` | `worlds.list/delete/copy`, `agent.put_lang_jar`. |
| `backup.rs` | `backup.now/list/delete`, the schedule (`tick`), retention, per-server task lock. |
| `restore.rs` | `backup.restore` with zip-bomb limits. |
| `zips.rs` | resumable folder zips `fs.zip_build / zip_read / zip_drop`. |
| `update.rs` | `update.upload/apply/status/rollback`, self-replace, trial start, `activate_pending`. |
| `bin/fake_serve.rs` | test stand-in for `mc_serve` (prints `Done. Listening on`, answers `save-all`, `stop`, `crash`, `join NAME`). |
| `bin/agent_soak.rs` | headless soak driver used by `tools/scripts/soak_night.py` (lane `agent`). |
| `tests/` | `agent.rs`, `files.rs`, `rm8.rs`, `robust.rs`, `update.rs`, `lowspace.rs` (one binary each). |

### `crates/server-manager/src` (18 000 lines)

| File | Holds |
|---|---|
| `main.rs` | `App`, the `Tab` enum (Console, Properties, Players, Worlds, Content, Files, Extensions), the profile list, tasks, the eframe loop. |
| `view.rs` | `ProfileView`: what the UI holds for the selected profile; `RemoteRef { link, server }` marks a remote view. |
| `host.rs` | `HostId`, `ProfileKey`, `Proc::{Local, Remote}`, `RemoteProc`. |
| `remote/` | `mod.rs` (`Remote`: all hosts, pairing, unpair), `link.rs` (`HostLink`: one thread per host), `mirror.rs` (config mirror), `shared.rs` (`SharedConn`), `store.rs` (`hosts.json`, manager key, DPAPI), `jobs.rs` (bundle push, backup download, `Fetch`, `Tasks`), `tests*.rs`. |
| `ui_host.rs` | "Add Linux host" dialog and the Host page (overview, update, backups and supervision, paired PCs). |
| `ui_files.rs`, `files_ops.rs` | Files page; `FileOps` trait with `LocalFiles` and `RemoteFiles`; resumable download / upload / zip drivers. |
| `ui_worlds_remote.rs`, `ui_content_remote.rs` | Worlds tab and Content tab of a remote server. |
| `ui_props.rs`, `prop_tree.rs`, `ext_groups.rs`, `ext_pages.rs`, `ui_ext.rs` | Properties tab (category tree + search), Extensions tab (nine theme groups of switches, one page per extension parameter file). |
| `ui_misc.rs`, `ui_content.rs` | Players, Worlds and (local) Files tabs; the local Content tab (packs from `mc-content`). |
| `builds.rs`, `ui_builds.rs`, `build_host.rs` | the "Builds" page: publish suite builds, serve them over HTTP (`/manifest.json`, `/files/<sha256>`, `/setup.exe`, `/mc-agent`). |
| `client_update.rs` | "Add client update..." (checks a signed `.mcu`, copies into the server's `updates/`). |
| `art_*.rs`, `ui_art.rs`, `firewall.rs`, `single.rs`, `log_view.rs`, `live_tests.rs` | Uploads page (custom art store, local only); Windows Firewall rule for `mc_serve.exe`; one Manager per data folder (`manager.lock`, `manager.focus`); console time column (`console-view.json`); a live test with the real server. |

## 3. Main types and data flow

### 3.1 A local server (the original Manager)

`App` (main.rs) keeps `procs: HashMap<String, Proc>` keyed by profile name. Start builds a command with
`mc_host::launch::server_command` and `ServerProcess::spawn`; reader threads push every stdout/stderr line into an
`Arc<Mutex<Console>>`; the UI reads it each frame. `--managed` makes `mc_serve` save and stop when the Manager's stdin pipe
closes, so a crashed Manager leaves no hidden server. Stop sends `stop` and waits; it is never killed while it still prints
(only after `STOP_TIMEOUT` of silence, with a question to the user).

### 3.2 The remote architecture end to end

1. **Pairing** (once per PC and host). The Manager dialog calls `Remote::begin_pair` (`remote/mod.rs`) which runs
   `pair_host` on a thread: `Conn::pair_with(addr, code, key, opts)` (SPAKE2 + Noise `XXpsk3`), then `pair.finish {pc_name}`.
   The result is a `HostEntry` (`id, name, address, port, agent_pub, fingerprint, paired_unix`) saved to `hosts.json`.
2. **A link per host.** `HostLink::start` (`remote/link.rs`) spawns one thread. It loops: connect (`Conn::connect_with` using
   the pinned `agent_pub`, Noise `IK`), `hello`, create a `RemoteServer` for each server the agent lists (name must pass
   `profiles::valid_name`), start a console pump per server (`console.subscribe` with the last `seq`), run the **mirror**
   pull, then loop: drain connection-wide EVENTs (status), `server.list` every 5 s, push local edits every 400 ms, pull the
   host's copies every 4 s. On loss it sets `LinkState::Reconnecting` and retries with backoff 1, 2, 5, 10, 30 s, then
   every 30 s, for ever.
3. **Console and status.** The agent's `console.subscribe` answers a header RES (`more: true`) with
   `{server, first_seq, next_seq, missed, reset, status}`, then EVENTs `{"t":"line","seq","text","level","stamp","approx"}`
   and `{"t":"status",...}`. The link feeds the same `mc_host::console::Console` the local servers use, so the Console and
   Players tabs need no change. Stream-0 EVENTs `{"t":"status","server","status","pid","since","players","restart_in"}` go to
   every paired connection when a status changes.
4. **Config mirror** (`remote/mirror.rs`). For each remote server a cache folder `<data>/remote/<host id>/<server>/` holds
   `server.properties`, `ops.txt`, `white-list.txt`, `banned-players.txt`, `banned-ips.txt`, `manager.json` and the extension
   parameter files (`mc_settings::ext_files::SPECS`). `ProfileView::load_remote` runs on that folder, so the Properties,
   Players and Extensions pages work unchanged. The six save sites are not hooked: a save writes the cache file and the link
   thread finds the difference and pushes with `fs.text_put {if_sha256}`. A `conflict` answer re-pulls the host's copy and
   the user is told the edit was not saved. The first pull of a server makes the host's copy the base (a stale cache file never
   overwrites the host). The plan's `fs.watch` is implemented on the agent but the Manager polls instead.
5. **Keys of the App maps.** A remote server is keyed `@<host id>/<name>` (`host.rs`, `ProfileKey::encode`); `valid_name`
   allows neither `@` nor `/`, so local and remote keys never collide, and a remote key never reaches `layout.profile_dir`.
   `Proc::Remote(RemoteProc)` exists for a server the agent reports alive; Stop sends `server.stop`, Kill sends `server.kill`.
   The agent applies the silence rule itself, so `stop_overdue()` is always false for remote.
6. **Files, worlds, backups, updates.** The pages call ops through `SharedConn` (a `Mutex<Conn>` held only while a request is
   opened; `Conn` has a non-`Sync` receiver). Long jobs (bundle push, backup download, zip) are `Job`s in `remote/jobs.rs`
   or drivers in `files_ops.rs` with resume.

### 3.3 Inside the agent

`daemon::Daemon::start` binds the listener, builds `Ctx` (paths, `Supervisor`, `FilePolicy`, config, public key, live
connections, caps, update key and lock) and starts threads: accept (`Acceptor::serve`), policy poll (pair code file), status
broadcast, backup schedule, daily sweep. Each accepted connection gets a reader and a writer thread (in `mc-remote`); each
REQ runs the registered handler on its own thread. A handler gets `(&Ctx, Request)` and must answer exactly once with
`req.ok(json)` or `req.err(code, msg)`; streaming ops use `req.stream` (`res_more`, `event`, `data`, `end`).

`Supervisor` runs one thread per server with a small state machine over `mc_host::console::ServerProcess`:
`stopped, starting, running, stopping, crashed, backoff`. Output is pumped into a numbered `Ring` (20 000 lines, `seq` never
repeats while the agent runs).

### 3.4 The wire protocol (version 1)

- **Prelude** (clear text, also the Noise prologue): `"MCRA"`, `u8 mode` (1 pair, 2 session), `u16 BE min`, `u16 BE max`.
  The agent answers `"MCRA"`, `u16 BE chosen`; 0 means no common version (then its min/max follow, and `Error::Version` is
  raised on the client).
- **Handshake messages**: `u16 BE length` + bytes. After the handshake every transport message is one frame:
  `u8 kind | u32 BE stream | payload`, plaintext <= 65 519 bytes, nonce = a counter (replay or reorder fails to decrypt and
  closes the connection).
- **Frame kinds** (`wire::kind`): 1 REQ `{op,args}` (opens a client-chosen odd stream), 2 RES (`{ok:true,...}` or
  `{ok:false,code,msg}`; `"more":true` makes it a header that leaves the stream open), 3 EVENT, 4 DATA (<= 65 000 bytes),
  5 END (JSON trailer), 6 CANCEL, 7 CREDIT (`u32`), 8 PING, 9 PONG.
- **Flow control**: initial credit 1 MiB per stream and direction. The writer sends control frames first and round-robins DATA
  between streams, so the console stays live during a 2 GB download. Limits: 16 open streams per connection, 4 concurrent
  transfers per paired PC (`busy` beyond), JSON <= 60 KiB (bigger things go as DATA or are paged).
- **Error codes**: `bad_path not_found exists not_empty busy not_running running no_space too_large binary unsupported denied
  conflict bad_bundle io`, plus `bad_args` for a malformed request.

## 4. Pairing and trust model

**Who trusts what.** A paired PC has **full control** of the agent (user decision): it can start and stop servers, read and
write every file under the agent root, and push a program that runs as the `mc-agent` user. The agent trusts only keys in
`paired.json`. The Manager trusts only the agent key it pinned at pairing (`HostEntry.agent_pub`); `Conn::connect_with` uses
Noise `IK`, so a different key at that address fails the handshake (the Manager then says this PC is not paired or the
host's key changed).

**Pairing steps** (`mc-remote/src/handshake.rs`, plan section 2):

1. `install` and `mc-agent pair` write a code to `<root>/state/pair-code.json` (`{code, expires_unix}`): 8 Crockford base32
   symbols, shown `K7QF-2MXD`, valid 30 minutes (`CODE_TTL`), single use, burnt after 10 failures (`MAX_FAILURES`). The daemon
   polls the file every 2 s and deletes it when used, expired or burnt. With no active code the agent closes every pairing
   connection before any crypto. Input is normalised (`normalise_code`: upper case, dashes and spaces dropped, `O` becomes
   `0`, `I` and `L` become `1`).
2. SPAKE2 (`Ed25519Group`, ids `mc-rs manager` / `mc-rs agent`, password = normalised code) gives a 32-byte key.
   A network attacker gets one online guess per connection and nothing to test offline.
3. Noise `Noise_XXpsk3_25519_ChaChaPoly_BLAKE2s` with that key as PSK: both sides learn the other's static x25519 key,
   bound to the code. A wrong code fails at message 3 and counts a failure. At most one pairing handshake per 2 s globally.
4. Inside the channel the Manager sends `pair.finish {pc_name}`; the agent appends `{name, pubkey, paired_unix}` to
   `paired.json` (a name already used by another key becomes `name (2)`) and answers `{agent_name, fingerprint, name}`.
   Pairing must finish within 10 s of the handshake.

**Sessions**: `Noise_IK_25519_ChaChaPoly_BLAKE2s`, initiator = Manager, prologue = prelude (a version downgrade changes the
prologue and fails). The agent re-asks the policy every `recheck_interval` (2 s) whether the key is still paired, in both the
reader and the writer, so `unpair` closes live sessions within about 2.5 s. A refusal is a silent close (the client sees
EOF and reports `Error::Rejected`). Fingerprint = first 8 bytes of sha256 of the static public key, hex in groups
`ab12-cd34-ef56-7890`; it is shown by `mc-agent status`, after pairing in the Manager status line, and on the Host page.
The fingerprint is compared only after the fact: the key is learned inside the code-bound handshake.

**Where identity files live** (never print or copy these):

| Side | File | Content |
|---|---|---|
| Agent | `/var/lib/mc-agent/state/agent.key` | x25519 key (64 bytes: secret, then public), mode 0600; `Keypair::load_or_create` refuses a file group/other can read and a key folder they can write. |
| Agent | `state/paired.json` | list of `{name, pubkey (hex), paired_unix}`; reloaded when mtime or length changes; a corrupt file reads as empty (fails closed). |
| Agent | `state/pair-code.json`, `state/config.json`, `state/servers/<name>.json` | active code; `{port, bind, name, remote_access}` (`"lan"` default, `"any"`); per-server supervision settings. |
| Manager | `<data>/remote/manager.key` | this PC's x25519 key, wrapped with Windows DPAPI (`CryptProtectData`, current user); on non-Windows (test) builds a plain 0600 file. One key per Windows user, shared by all hosts. |
| Manager | `<data>/remote/hosts.json` | the paired hosts (including the pinned agent public key). |
| Manager | `<data>/remote/<host id>/<server>/` | the mirror's cache folders. |

`<data>` is the parent of `Layout::servers_dir` (the Manager folder, or `<app>/data` for a setup-made install).

**Unpair**: Host page > "Unpair this PC" sends `pair.remove {name: "self"}` and deletes the host entry (on a worker thread; an
unreachable host is dropped locally with a note that the machine keeps the key until `mc-agent unpair`). A self-unpair is
answered first and the key removed 300 ms later (otherwise the recheck closes the session before the answer is written).
On the machine: `mc-agent unpair NAME|--all`.

**Connection limits** (`Options`, all tunable in tests): keepalive PING 15 s, dead after 45 s of silence; handshake 10 s, the
9-byte prelude within 2 s; 8 live sessions, 3 per address (IPv6 per /64); 4 unauthenticated handshakes in flight (2 per
address) with eviction of the busiest address's oldest handshake, and a separate pool for handshakes whose first message
names a paired key; stream queue 4 MiB, connection queue 32 MiB, 1024 control frames, 4096 connection events.

**Who may connect (LAN-only, RM-FIX-C, 2026-11-27).** `config.json` `remote_access` is `"lan"` by default (an unreadable value or a
config without the key reads as `lan`: fail closed) or `"any"`. In `lan` mode `state::is_private_ip` accepts only 10/8, 172.16/12,
192.168/16, link-local 169.254/16, loopback 127/8, **100.64/10 (Tailscale / CGNAT)**, IPv6 `fc00::/7`, `fe80::/10` and `::1`
(v4-mapped addresses count as their IPv4 form). Anyone else gets a refusal sent before any crypto: the agent's 6-byte version answer carries
the word `0xFFFF` and then `len u8, text` (`Error::Refused`, no protocol version bump; old Managers see a failed handshake). The text is
`state::LAN_ONLY_REFUSAL` ("This agent only accepts managers on its local network; on the Linux PC run `sudo mc-agent install --allow-internet`
or switch it on the Host tab"). At most 8 refusal threads run at once; the journal line is rate-limited to one a minute and names the address.
`install --allow-internet` / `--lan-only` set it (a rerun without a flag keeps the config's choice); the Host tab's **Manage from the
internet** checkbox calls `agent.access.get` / `agent.access.set` (live, saved), but cannot touch the firewall (the service is not root). A
Manager that arrives from a public address cannot switch the internet off (it would lock itself out): `denied`.

**Privileges**: `install` / `uninstall` need root. `pair`, `unpair`, `status` also need `sudo` but, as root, first `setgroups(0)` / `setgid` /
`setuid` to `mc-agent` (`state::Privileges`), so root never walks the service's tree; `install` stops a running unit, then ends with
`chown -R -h -P mc-agent:mc-agent -- <root>`. The daemon runs as the system user `mc-agent` and `daemon::run` refuses to run as root (exit
2). The game server runs as the same user. The admin copy of the program is **root-owned** at `/usr/local/bin/mc-agent` (a copy, not a
link: a link to the service-writable `bin/mc-agent` would be a root escalation); self-updates replace `bin/mc-agent` only, so rerun `install` to refresh it.

**Path safety**: requests name `{server, root, path}`; `root` is `"server"` (`servers/<server>/`) or `"backups"`
(`backups/<server>/`); `server` must pass `profiles::valid_name`. `RelPath::parse` (shared by both sides) rejects: empty or `.`
or `..` components, NUL, backslash, absolute paths, `:`, characters Windows refuses (`<>"|?*`, controls), Windows device
names (`CON`, `COM1` ...), components ending in `.` or space, more than 32 components or 1024 bytes. The agent opens every root
as a `cap_std::fs::Dir`; a symlink that points outside fails with `bad_path`. Listings report links as `kind: "link"` and never
follow them; copy keeps a link a link, zip and backup skip links, delete removes the link. Writes go to `<name>.mcpart`, are
fsynced, then renamed; `*.mcpart` is hidden from listings. A write is refused with `no_space` when free space would drop below
1 GiB (`fs_api::MIN_FREE_BYTES`).

## 5. The op list

`S` = `server`; `R` = `{server, root, path}`. All handlers are in `crates/mc-agent/src`. Capabilities (`hello.caps`) are
registered next to the ops with `t.cap(..)`; the Manager greys a control whose cap is missing.

| Op | Args | Answer / stream | Cap |
|---|---|---|---|
| `hello` | `{pc_name}` | `{agent_version, agent_name, build_version, protocol, caps, servers[{name,status}], fingerprint}` | - |
| `pair.finish` | `{pc_name}` | only on a pairing connection (`denied` otherwise) | - |
| `pair.list` / `pair.remove` | `{}` / `{name or "self"}` | `{pcs:[{name,fingerprint,paired_unix,you}]}` / `{removed}` | - |
| `server.list` / `server.create` | `{}` / `{name}` | list; creates an empty server folder + default config (first free port from 25565) | `multi_server` |
| `server.status` | `S` | `{status, pid, since, players, port, restart_in}` | - |
| `server.start/stop/restart/kill` | `S` | `{}`; status follows as stream-0 EVENTs | - |
| `server.command` | `S, line` | one line only (`bad_args` otherwise); `not_running` | - |
| `server.config.get/set` | `S, {auto_restart, start_at_boot, retry_crashed_hourly, backup:{every_hours,at,keep,only_if_played}}` | whole validated config | - |
| `console.subscribe` | `S, since_seq?` | header RES, then EVENTs until CANCEL | `console` |
| `fs.list` | `R, page?` | `{entries:[{name,kind,size,mtime}], has_more, total, page}`, 200 per page, dirs first (`has_more`, not `more`: `more` is the protocol's own RES field) | `files` |
| `fs.read` | `R, offset` | DATA from offset, END `{sha256,size}` | `files` |
| `fs.write` | `R, size, mtime?` | header RES `{resume_from}`, client DATA, END; final RES `{size, sha256}` | `files` |
| `fs.text_get` / `fs.text_put` | `R` / `R, if_sha256?` | <= 2 MiB UTF-8 as DATA (`too_large`, `binary`); put gives `conflict` when the file changed | `files` |
| `fs.mkdir/rename/copy/delete` | `R` / `from,to` / `from,to` / `paths[]` | copy and delete are recursive with progress EVENTs `{"t":"progress","done","total"}` | `files` |
| `fs.zip` | `R, paths[]` | DATA = a zip made while sent (cannot resume); END `{entries}` | `files` |
| `fs.zip_build` / `fs.zip_read` / `fs.zip_drop` | `R, paths[]` / `{id, offset}` / `{id}` | resumable zips under `state/zips/` (6 h TTL); `no_space` makes the client fall back to `fs.zip` | `zip_resume` |
| `fs.watch` | `S, names[]` | header `{files:{name: sha256}}`, then EVENTs `{"t":"change",...}` (2 s poll). Implemented; the Manager does not use it. | `files` |
| `worlds.list/delete/copy` | `S` / `S, world` / `S, world, new_name` | list incl. sizes and `level_name`; `running` while the server runs, `busy` during a world task | `worlds` |
| `backup.now/list/delete` | `S, world?` / `S` / `S, file` | `{file,size,world,save,deleted[]}`; backups are downloaded with `fs.read` on root `backups` | `backups` |
| `backup.restore` | `S, file, stop_first?, start_after?` | zip checked entry by entry (RelPath, no links, size and ratio limits), extracted beside, old world kept as `<world>.before-restore-<stamp>` | `restore` |
| `update.upload` | `size, sha256, kind: "server" or "client_mcu"` | like `fs.write` into `state/incoming/` | `update` |
| `update.apply` | `{sha256, when: "now" or "next_start", allow_older, ...}` | verify signature, install, swap `current`, restart servers; `rolled_back: true` + `reason` (still `ok`) when a server did not come up | `update` |
| `update.status` / `update.rollback` | `{}` | `{current, version, previous, builds[], pending_next_start, can_update, agent_version}` / back to the previous build | `update` |
| `agent.put_lang_jar` | `size, sha256` | upload of the user's own `client.jar` to `state/lang/client.jar` (English console text) | `worlds` |

## 6. Threading and timing

**mc-remote, per connection**: one reader thread (decrypt, dispatch, recheck pairing) and one writer thread (priority queue:
control first, DATA round-robin), plus one thread per running request (a handler). `Pending` is an `mpsc` receiver the UI
polls each frame (`try_get`); `Transfer` has progress atomics and `cancel()`.

**Agent**: threads `mc-agent-accept`, `-policy`, `-status`, `-backups` (tick every 5 s), `-sweep` (daily); one supervisor
thread per server; short helper threads (`mc-agent-unpair-self`, `mc-agent-restart`). Locks: `ctx.conns` is never held while
sending (status events use `ConnHandle::try_event`, which drops the event for a peer whose queue is full); one update at a time
(`update_lock`); one backup / world task per server (`try_task_lock`, `busy`).

**Supervision rules** (`supervisor.rs`, `Timing`): stop sends `stop` on stdin and kills only after 90 s with no console line
(or on `server.kill`). An exit nobody asked for is a crash: restart after 5 s, 10, 20, 40 ... capped at 300 s; the delay resets
after 10 minutes of uptime; 5 crashes within 15 minutes give `crashed`. From `crashed` the agent starts the server again once
an hour when `retry_crashed_hourly` is on (default on, user answer 2026-11-27); not when "Restart after a crash" is off, never
for a stopped server. A start that cannot even begin (no `builds/current/mc_serve`, a path option in the extra args) goes
straight to `crashed`. Boot starts every server with `start_at_boot && desired_running` (`desired_running` is set by start,
cleared by stop and kill, kept by a crash and by a SIGTERM shutdown). SIGTERM or SIGINT: stop every server, wait up to 240 s,
exit 0.

**Backups** (`backup.rs`): the slot is `at` (machine local time) and every `every_hours` after it; skipped when
`only_if_played` and no join was seen since the last backup (`state/backups/<server>.json`); `with_save_off(120 s)` wraps the
zip; retention keeps `keep` newest per world; a clock jump into the future is clamped. Free space is checked first (M2 fix).

**Manager**: the egui thread never blocks on the network; every file op, list and pairing runs on a worker thread or through a
`Pending`. One link thread per host. Timings are in `remote::link::Timing` (push 400 ms, pull 4 s, list 5 s, request timeout 15 s).

## 7. Files, formats and versioning

**Agent layout on the machine** (`Paths` in `state.rs`; the whole tree can be moved with `--root DIR`, tests use a temp dir):

```
/var/lib/mc-agent/                       0750 mc-agent:mc-agent
  bin/mc-agent                           the daemon (copied by install, replaced by agent updates; bin/mc-agent.prev during a trial)
  (and /usr/local/bin/mc-agent           root-owned admin copy for `sudo mc-agent ...`; --no-systemd: <root>/usr-local-bin/mc-agent)
  builds/<version>-<commit8>/            mc_serve (+ updates/client-<v>.mcu); the newest 3 are kept
  builds/current -> <version>-<commit8>  symlink swapped atomically (a new link renamed over it)
  servers/<name>/                        a Manager-style server folder (server.properties, manager.json, world, server.log)
  backups/<name>/<world>-<stamp>.zip
  state/  agent.key paired.json pair-code.json config.json  servers/<name>.json  backups/<name>.json
          incoming/ lang/client.jar zips/ update-next.json update-trial.json
/etc/systemd/system/mc-agent.service, mc-agent-rollback.service
```

`config.json` = `{port: 25590, bind: "0.0.0.0", name: <hostname>, remote_access: "lan"}`. `servers/<name>.json` defaults:
`desired_running false, auto_restart true, start_at_boot true, retry_crashed_hourly true, backup {every_hours 24, at "04:00", keep 7, only_if_played true}`.
All state files are written with `write_private_file` (0600, tmp + fsync + rename) and the state folders are 0700.

**systemd unit** (`cli::unit_text`): `After/Wants=network-online.target`, `Type=simple User=mc-agent Group=mc-agent
WorkingDirectory=<root> ExecStart=<root>/bin/mc-agent run Restart=always RestartSec=3 KillMode=mixed TimeoutStopSec=300
LimitNOFILE=65536 UMask=0027 ReadWritePaths=<root>`, the `HARDENING` block (NoNewPrivileges, ProtectSystem=strict, ProtectHome, PrivateTmp,
kernel / cgroup / clock protections, RestrictSUIDSGID / Namespaces / Realtime, LockPersonality, empty CapabilityBoundingSet and
AmbientCapabilities, RestrictAddressFamilies, SystemCallArchitectures=native; not added: MemoryDenyWriteExecute, ProtectProc),
`OnFailure=mc-agent-rollback.service`, `WantedBy=multi-user.target`. `Restart=always` plus exit code 75 is how an agent update restarts
itself. **Rollback fallback**: `mc-agent-rollback.service` (a oneshot run as the service user in the same sandbox; written by `install`,
removed by `uninstall`) starts on every failure of the agent; when `state/update-trial.json` exists (armed) and `bin/mc-agent.prev` exists it
`mv`s the old program back, clears the trial and runs `systemctl reset-failed` + `restart --no-block` (the two `+` privileged, fixed commands).
It uses nothing of the new program. With nothing to roll back it exits 1 and restarts nothing. No `StartLimit*` lines (OnFailure fires on
every failure; a tight limit would leave the host down after a transient boot problem).

**Install** (`cli::install`, run as root): checks x86-64 Linux, root and `/run/systemd/system`; `useradd --system` with
`/usr/sbin/nologin`; creates the folders; copies itself to `bin/`; extracts and verifies the signed bundle appended to its own
file into `builds/` and points `current` at it; creates the key and config; creates server `default` if none exists; writes the unit;
writes a new pair code; `systemctl daemon-reload / enable / restart`; opens the machine's own firewall when one is active, `ufw`
(`cli::ufw_commands`) or else `firewalld` (`firewalld_commands`, `--permanent` rich rules then `--reload`): the **agent port only for the
private ranges** in lan mode (6 IPv4 + 2 IPv6; the old "allow to everyone" rule is deleted; to everyone with `--allow-internet`), and each
server's **game port for TCP and UDP** (the voice relay shares the game port; a profile's `voice-port` is opened too, re-run `install` after
**New server** to open its port); also links the admin copy (above); prints the lines `Pair code`, `Address` (`hostname -I`), `Managers:
from the local network only (...)` or `from any address (the internet too)`, `Fingerprint`, `Servers: game port N` and a `Ports:` reminder
that the provider's firewall is not touched. Install ran on Debian 12, Ubuntu 24.04 and Fedora 43 (RM-9); the agent listens on IPv4 and IPv6,
`mc_serve` on IPv4 only. It is idempotent: a rerun repairs and
upgrades and keeps keys, pairs and servers (it also issues a new pair code). `--no-systemd` writes the unit to `<root>/mc-agent.service`
and skips user, systemctl and the firewalls (the test path). `uninstall` stops and removes both units, the admin copy and `bin/` (firewall
rules stay); `--purge` also deletes the root after you type the host name (what `hostname` says), and refuses a folder without `state/` or `bin/`.

**Protocol versioning** (`wire.rs`): `MIN_VERSION = MAX_VERSION = 1`. `choose_version(min, max)` picks `max.min(MAX_VERSION)` if it
is `>= min.max(MIN_VERSION)`. The version is bound into the Noise prologue. The Manager (`remote/link.rs` `classify`) turns
`Error::Version` into "The agent needs a newer Server Manager" or "The agent is too old for this Server Manager: update the
agent", shown as a `Failed` link state that is retried every 30 s. Nothing kicks a client on a mismatch of the game (`COMPAT`,
`crates/mc-update/src/lib.rs`): none of RM-0..RM-8 bumped `COMPAT` (no game packet, id or format changed).
Feature growth inside version 1 is **additive**: new ops plus a new capability string; an old agent answers `unsupported`, and the
Manager falls back (zips) or greys the control. Bump `MAX_VERSION` only for a wire-incompatible change (frame layout, handshake).

**Versions of the pieces**: `agent_version` is the crate version (`CARGO_PKG_VERSION`, the workspace version); `build_version` in
`hello` is the folder name of `builds/current`, `<version>-<commit8>`. Server build bundles are `.mcl` files: the `.mcu` zip format
(`manifest.json`, `manifest.sig`, `files/`) with `"platform": "linux-x86_64"`, files exactly `mc_serve` and `mc-agent`, signed with
the project update key. `mc-update::bundle` has `PLATFORM_LINUX`, `valid_linux_name`, `read_verified_for(.., platform)`. The
**one-file installer** is the agent ELF, then the `.mcl` bytes, then 16 bytes: `u64 LE bundle_offset` + `"MCRSAGT1"`
(`bundle::appended_bundle`, `AGENT_MAGIC`; Python mirror in `tools/scripts/update_sign.py`). A build without the embedded public
key (`mc_update::embedded_pubkey()`) refuses every bundle ("this agent build cannot take updates").

**Build and packaging**: the agent is built static, `x86_64-unknown-linux-musl`, by the same VM job as the Windows cross build
(`tools/scripts/cross_build.py`, `--linux-only` / `--no-linux`; `musl-gcc` for the C code; `mc_serve` keeps mimalloc and the perf
layer). `package_personal.py` puts the one file in the zip as `MC-RS/linux/mc-agent` (so every install carries it), plus the guide
`linux/LINUX-SERVER.html`; `build_host.rs` serves it at `GET /mc-agent` (the blob of the current manifest's `linux/mc-agent`
entry). The Manager's "How to install" text gives the command to run on the VPS (copy the file with scp/WinSCP, then
`chmod +x mc-agent && sudo ./mc-agent install`).

**Update flow** (`update.rs`): the Manager finds the newest signed `.mcl` (`jobs::find_server_bundle`: the bundle inside
`linux/mc-agent` of the install, or `*.mcl` in the install folder, `dist/`, `linux/`, `updates/`; with an embedded key a bundle that
fails its signature is not offered), uploads it with `update.upload`, then `update.apply`. The agent verifies sha256, manifest
signature, platform and names, extracts to `builds/<v>-<commit8>/`, `when: now` stops the servers gracefully, swaps `current`,
starts them and **rolls back** (old `current`, old agent file) when one does not come up in 180 s. A different `mc-agent` in the
bundle first passes a **probe** (RM-FIX-B: `<new mc-agent> --version` with a cleared environment, 10 s, ETXTBSY retried; exit 0 and stdout
starting `mc-agent `, else `bad_bundle` and nothing is swapped; the same probe guards `update.rollback` and `activate_pending`), then replaces
`bin/mc-agent` (old one kept as `mc-agent.prev`) after the new server runs, then the agent exits 75; a crash-loop guard
(`update-trial.json`, `TRIAL_MAX_STARTS = 3`; for the `next_start` path the record is `armed: false` until the new file's first start, so
the old agent's 30 s `trial_ok` cannot end the trial early) puts the old agent back at the 4th start when the 3 before did not reach 30 s of
uptime; a new agent that dies before it can do that is rolled back by the systemd fallback above. Files and folders written by the update
path are fsynced (M6). `when:
next_start` records `update-next.json`; the supervisor swaps right before the next spawn. Older than current needs `allow_older`.

**Manager files**: `manager.lock` / `manager.focus` (one Manager per data folder), `console-view.json`, `servers/`, `backups/`,
`packs/` (content pack library), `published/` (the Builds store), `remote/` (above).

## 8. Settings and extensions in these crates

- **No `mc-settings` row** belongs to the remote manager (plan section 6): it changes no game behaviour. Tool preferences live in tool files
  (`hosts.json`, `state/config.json`, `state/servers/*.json`, `manager.json`).
- `mc-host` and the Manager's properties pages **read** the registry: `props::extension_rows()` lists every `Dedicated` and
  `Integrated` row of `mc_settings::SETTINGS` (labels, defaults, hints come from the game), minus `Shown::FileOnly` rows that
  have no UI; `mc_settings::ext_files::SPECS` names the extension parameter files the Extensions tab and the mirror handle;
  `mc_settings::logtime` stamps console lines. A new extension row therefore shows up in the Manager without code here (the
  Extensions tab groups it by its registry page; see `ext_groups.rs`).
- `serve-client-updates` (a server property) is toggled by the Manager's client-update card.
- Vanilla path: the Manager only edits `server.properties` and parameter files; a server with every extension key absent or off runs vanilla.

## 9. Entry points

| What | Where |
|---|---|
| Manager `main` | `crates/server-manager/src/main.rs` (`fn main`, `App::new`; env `MC_MANAGER_DIR`, `MC_MANAGER_SIZE`, `MC_MANAGER_MULTI`, `MC_NO_FOCUS`) |
| Agent `main` | `crates/mc-agent/src/main.rs` -> `mc_agent::cli::main(args)` |
| Agent CLI | `mc-agent install [--port N] [--server-port N] [--name NAME] [--allow-internet | --lan-only]`, `pair`, `unpair NAME|--all`, `status`, `uninstall [--purge]`, `run`, `--version`; options `--root DIR`, `--no-systemd`, `--from FILE` |
| Embed the agent in a test | `mc_agent::daemon::Daemon::start(DaemonOptions { port: Some(0), serve_override: Some(fake_serve), schedule: false, .. })` |
| Client side of the protocol | `mc_remote::Conn::{pair_with, connect_with}`; `conn.request(op, args) -> Pending`, `conn.open`, `download`, `upload` |
| Agent side of the protocol | `mc_remote::Acceptor::new(key, policy, opts).serve(&listener, handler, &stop)` with a `Handler` |

## 10. Invariants and gotchas

- **Never kill a stopping server while it prints** (local and agent): tearing region files during a save is the failure this rule
  prevents. The agent kills only after 90 s of console silence or on explicit `server.kill`.
- **`more` is reserved**: a RES with `"more": true` is a header and the request never completes, so list answers use `has_more`.
- **An upload that fails midway is answered only after the agent has read it to END** (`Inbox::fail`): `Conn::upload` does not look
  for an early RES while sending.
- **Unpair-self order**: answer first, drop the key 300 ms later (see section 4).
- **Manager keys are strings**: `ProfileKey` exists but `App` maps use `@<id>/<name>`. Any new code path that takes a profile name
  must go through `host::remote_of` before touching `layout.profile_dir`.
- **Agent-supplied names are untrusted**: a host server name must pass `profiles::valid_name` before it becomes a `RemoteServer`,
  a cache folder or a request; backup rows that are not a bare `*.zip` are dropped (audit M5).
- **The agent never trusts the Manager's path check**: `RelPath` is checked on both sides and cap-std confines the open.
- **A paired PC controls `manager.json`**, so the agent refuses to start a server whose `extra_args` hold `--world --files --jar
  --upgrade-world --art-scan` (also `--flag=value`) or whose `level-name` is not a plain folder name (audit L2).
- **Zip restore is never trusted**: every entry through `RelPath`, no link or device entries, caps on entry size, total size,
  entry count and compression ratio (`restore::MAX_*`; the ratio cap sits under deflate's limit).
- **Daemon tests run one at a time** (ETXTBSY when several write and exec the same script). The agent's unix-only code is behind
  `cfg(unix)`, so `mc-agent` tests and the Manager's `remote/tests*.rs` only run on Linux (the VM).
- **Do not print or log keys.** `Keypair`'s `Debug` prints only the fingerprint; keep it that way.
- **Pause When Empty** (`pause-when-empty-seconds`, server page, default 300): `mc_serve` prints `[pause] paused: ...` / `[pause] resumed: ...`;
  `mc_host::Console` turns them into `Console::paused`, and the Manager header shows "Paused (no players)" (remote servers too, the lines
  come through the agent). A backup of a paused server runs `save-off` / `save-all` / `save-on`, which run paused without waking it. The agent's
  own idle loops were slowed for the same reason (supervisor 50 -> 500 ms while a server runs steadily, status 100 -> 500 ms, backup thread
  parks 1 s, main loop 200 -> 500 ms, accept loop backs off 20-200 ms while idle): measured 90 -> 10.5 wakeups/s with one idle server
  (`docs/decisions/pending/server-pause.md`).

### Known gaps (state at commit `b2b1c6d3b`, 2026-11-27)

1. **QUEUE rows are stale.** `docs/QUEUE.md` row `RM-0..RM-7` still lists restore, the upload overwrite prompt, zip resume and the remote
   Content tab as open. All four landed with RM-8 (`backup.restore`, `ui_files.rs`, `fs.zip_build/read/drop`, `ui_content_remote.rs`;
   `docs/decisions/pending/rm-8.md`) and were tested end to end on a real Ubuntu 24.04 VPS plus Debian 12 and Fedora 43 containers in RM-9
   (`rm-9.md`; the Manager exe driven by `MC_MANAGER_CTL`, plus the headless `rm_selftest` bin). What no one has done yet is the owner's own run
   of `docs/playtest/PLAYTEST-0.7.24.md`.
2. **Audit `docs/decisions/pending/rm-audit-1127.md` is fixed** by packages A (transport: slow-reader revocation, accept-loop errors, handshake
   pool fairness: `rm-fix-a.md`), B (agent update safety: `--version` probe, armed trial, fsync: `rm-fix-b.md`), C (root privilege drop, admin
   copy, hardened unit, LAN-only mode, rollback unit: `rm-fix-c.md`), D (backup free space, status broadcast, argument refusals, sweeps, hourly
   crash retry: `rm-fix-d.md`) and E (untrusted names, async unpair: `rm-fix-e.md`). Residual of A: an attacker with 3 or more addresses can
   still evict a legitimate handshake in the few ms between prelude and message 1. Residual of B: a file that answers `--version` but crashes
   later is only covered by the trial logic inside the new program and the systemd fallback; a file that crashes before `daemon::run` and
   before systemd's `OnFailure` could act is not covered by anything else.
3. **Open from RM-9**: no ARM build; no `curl` one-liner in the Add dialog (it shows scp / WinSCP); RHEL-family with SELinux enforcing is
   untested (a binary run from `/var/lib` may be blocked: `restorecon` / `chcon -t bin_t`); `uninstall` does not remove its firewall rules;
   a rollback shows no success line (the Installed / Before rows change); the provider's cloud firewall / security group (25590, 25565 TCP +
   UDP) is never touched. RAM numbers in the guide are estimates (idle `mc_serve` about 300 MB RSS, the agent about 1 MB).
4. **Not available for a remote server**: World Studio, "Upgrade to deep & tall" (the buttons say why; use the console
   `/worldgen ...`), art thumbnails and the Uploads page of a stopped remote server (it explains instead), deleting a server on a host
   (no op; **New server** on the Host tab exists, `server.create`), the
   host's own `packs/` list in the preset dropdown, the blend frontier / world gen state in the Content tab. A new world is made by
   setting `level-name`; there is no create-world op.
5. **Defined but unused by the Manager**: `fs.watch` (the mirror polls every 4 s). `agent.put_lang_jar` is used by the Add dialog's box
   "Copy the game's English console text" (shown only when the Manager finds `client.jar`; without it the console shows `commands.players.list`
   style keys). The plan's checklist item "fingerprint matches at pairing" is checked after pairing, not before (the key is learned by the
   code-bound handshake); a **Pair again...** button appears on a host that forgot this PC, and pairing with an address that is already
   listed replaces the row.
6. **Platform limits**: x86-64 Linux with systemd only; the agent installs nothing on ARM. Servers per machine: the code supports
   several, the UI and tests target one.
7. **Too-old agent**: it cannot update itself from the Manager if it lacks the `update` cap or key; the fix is to copy the new
   file and run `sudo ./mc-agent install` again (it keeps servers, worlds, keys and pairs but restarts the agent and issues a new code).

## 11. Tests

| Where | What | Run |
|---|---|---|
| `crates/mc-remote/tests/remote.rs` (24) + unit tests in `conn.rs`, `handshake.rs`, `keys.rs`, `relpath.rs` | pairing OK / wrong code counted, unknown key closed, tampering closes, replay, limits, 3 streams interleave under a 50 MB transfer, `RelPath` rejections | `cargo test -p mc-remote --release` |
| `crates/mc-host` unit tests (about 49) | console parsing, roster, profiles and imports, props editor, worlds backup / restore, launch args, layout | `cargo test -p mc-host --release` |
| `crates/mc-agent/tests/*.rs` | real daemon on 127.0.0.1 in a temp root with `fake_serve`: `agent.rs` (pair, start, console, crash backoff, stop), `files.rs` (fs, worlds, backups, path escape), `update.rs` (signed `.mcl`, wrongly signed, rollback), `rm8.rs`, `robust.rs`, `lowspace.rs` | `python -I tools/scripts/remote.py test -- --profile release -p mc-agent` (Linux only) |
| `crates/server-manager/src/remote/tests*.rs` | Manager side over the in-process agent: pair, console line reaches `Console`, mirror edit lands, conflict, reconnect, unpair, bundle push, backup resume, Content tab, zip resume | same, `-p server-manager` (unix) |
| `crates/server-manager` unit tests | `files_ops` (LocalFiles / RemoteFiles op suite), props, ext pages, builds, build_host routes, firewall, art data | `cargo test -p server-manager --release` |

No golden files or oracle data are needed. Heavy runs go to a Linux VM (`remote.py test`), never to the user's PC. Servers and agents in
tests bind `127.0.0.1`. UI pages have no screenshot gate (code-first alpha); the user checklist is section 8 of the plan.
For a live soak: `python -I tools/scripts/soak_night.py run --lanes agent` (see its header).

## 12. How to add a new agent op

1. Pick the name `area.verb` and the args (`server` plus what you need). Decide the answer shape: a plain RES, a header RES
   (`res_more`) plus DATA/END, or EVENTs. Keep a JSON RES under 60 KiB; page long lists (`page`, `has_more`).
2. Write the handler in the right file of `crates/mc-agent/src` (or a new module with `pub mod` in `lib.rs`):
   `fn my_op(ctx: &Ctx, req: Request)`. Validate args with `str_arg` / `u64_arg` (`bad_args`), open the root only through
   `fs_api::open_root` (never `std::fs` on a client path), check the running state (`running` / `not_running`), take
   `backup::try_task_lock` if it touches a world, and call `check_space` before writing. Answer **exactly once**:
   `answer(req, Ok(json!({...})))` or `Err(SupErr::new("code", msg))`. Use only codes from section 3.4.
3. Register it: in your module's `pub fn register(t: &mut Table)` add `t.cap("my_cap"); t.op("my.op", my_op);`, and add one line
   `crate::my_module::register(t);` in `ops.rs` `register()`. A new cap string is what the Manager tests (`HelloInfo.caps`).
4. Add a test in `crates/mc-agent/tests/` using the shared pattern (daemon on port 0, temp root, `fake_serve`, `mc_remote::Conn` as
   client). Cover the refusal paths and a path-escape attempt if a path is involved.
5. Manager side: call it with `link.call(op, args, "what it does")` (fire and forget; a refusal goes to the status line),
   `Tasks::start` + `poll` (answer needed), `Fetch::poll` (periodic question), or `SharedConn::download / upload` for DATA.
   Disable the control when the cap is missing, and handle `unsupported` for an older agent. Add a test in
   `crates/server-manager/src/remote/tests_*.rs`.
6. Do not change the version for an additive op. Bump `wire::MAX_VERSION` (and keep `MIN_VERSION` if both ends can speak the old one)
   only for a frame or handshake change. Update the op table in `docs/extensions/remote-manager/PLAN.md` section 3 (or write the
   decision to `docs/decisions/pending/<slug>.md`), and the agent's `hello` caps if the Manager needs to know.
7. Never add a game setting for this: tool behaviour needs no `mc-settings` row (hard rule 3 covers game behaviour only).

Other common changes: a new **server-folder file the Manager edits** goes into `mirrored_files()` (`remote/mirror.rs`) through
`profiles::SERVER_FILES`, `SETTINGS_FILE` or `mc_settings::ext_files::SPECS`; a new **per-server agent setting** is a field with
`#[serde(default)]` in `state::ServerConfig` plus a key in `ops::config_set` and a checkbox in `ui_host.rs`; a new **Manager tab for
remote** branches on `view.remote` (see `ui_worlds_remote.rs`).

## 13. Further reading

- `docs/extensions/remote-manager/PLAN.md` - the design: contracts, op table, security, slices RM-0..RM-7, user test checklist.
- `docs/extensions/remote-manager/ANSWERS.md` - the user's binding answers (scope, install style, trust model, defaults).
- `docs/guides/LINUX-SERVER.md` (and `.html`, made by `tools/scripts/make_linux_guide.py`) - the end-user guide (home Linux PC first, VPS in section 9), checked against the landed code on 2026-11-27.
- `docs/decisions/pending/rm-0.md` .. `rm-9.md`, `rm-10-linux-guide.md` - per-slice decisions and deviations (RM-3 holds the answer shapes,
  RM-2 the console EVENT contract, RM-7 the update and self-replace rules, RM-8 restore, zip resume, Content tab).
- `docs/decisions/pending/rm-1-security-review.md`, `rm-audit-1127.md`, `rm-fix-a.md` .. `rm-fix-e.md` - the security reviews and what was fixed.
- `docs/HOSTING.md`, section "Server manager" - the Manager's local features for users; `docs/extensions/server-manager/LOG-TIMES.md` - console times.
- `docs/extensions/installer/PLAN.md` - the suite builds and update host the Manager's Builds page and `/mc-agent` route belong to.
- `../ARCHITECTURE.md`, `../BUILD-AND-RUN.md`, `./launcher-installer-update.md` (the `mc-update` bundle and suite formats), `./server-and-net.md` (`mc_serve`, the process the agent supervises).
