# Sharing a build with a friend, and hosting a server

For playing with one friend: build a zip of the Rust port's programs, give it to them, run `mc_serve` on your PC
and let them join. Offline accounts only (the username is the identity); nothing here contacts Mojang or Microsoft
servers. Read "Before sharing a build" first.

## 1. Make the zip

```
python -I tools/scripts/package_friend.py              # builds, then packages
python -I tools/scripts/package_friend.py --no-build   # packages the existing target/release binaries
```

It runs `cargo build --release -p client -p launcher -p mc-server` and writes `dist/mc164-rust-<commit>.zip`:
`mc-launcher.exe`, `mc-client.exe`, `mc_serve.exe`, `README.txt` (from `tools/friend/README.txt`: install steps, how
the friend points the client at their own 1.6.4 files, how to join, limitations) and `VERSION` (the commit). Every
entry of the finished zip is checked. The packaging fails and deletes the zip if an entry is Mojang material or
derived from it: `vendor-private/`, `reference/`, `oracle/` or `golden/`, `assets/`, `libraries/`, `natives/`, `.jar`,
`.class`, `.ogg`, images (`.png`, `.jpg`; textures or screenshots), regions, `.dat`, `.lang`, `.mcmeta`, Mojang's
version JSON, nested zips, and the owner's `run/`, `saves/` and `world-rs/`. Tests:
`python -I tools/scripts/test_package_friend.py`. `dist/` is gitignored.

The friend's own game files (see the README for the steps). The client takes its resources from the jar given
with `--jar` (any path, e.g. `%APPDATA%\.minecraft\versions\1.6.4\1.6.4.jar` from the official launcher). It takes
sounds from the first folder holding `sound/` among `MC_ASSETS`, `<jar folder>\assets\virtual\legacy`,
`<gameDir>\assets\virtual\legacy` and `%APPDATA%\.minecraft\assets\virtual\legacy` (`crates/client/src/sound.rs`
`find_assets`). The launcher looks for `vendor-private\1.6.4\1.6.4.json` next to or above `mc-launcher.exe` (or the
working directory) and passes `vendor-private\1.6.4\client.jar` to `mc-client.exe`, found next to the launcher
(`crates/launcher/src/game.rs` `Layout`). So the friend copies their `1.6.4.jar` (renamed `client.jar`) and
`1.6.4.json` there, and picks the "Rust port" build.

The programs need the Microsoft Visual C++ Redistributable (x64; `VCRUNTIME140.dll`) and OpenGL, nothing else.

## 2. Run the server

`mc_serve.exe` (`crates/mc-server/src/bin/mc_serve.rs`) needs no game files. Options:

| Option | Default | Meaning |
|---|---|---|
| `--host H` | `127.0.0.1` | address to listen on. **Loopback only by default**: use `--host 0.0.0.0` so others can connect |
| `--port P` | `25565` | TCP port |
| `--world DIR` | `level-name` (`world-rs`) | world folder (Anvil regions + `level.dat`, vanilla 1.6.4 format); loaded when present, else created |
| `--seed N` | `level-seed` | seed of a **new** world (ignored when the world exists); without it the seed is the original's: empty or 0 = random, a number, else the text's `hashCode()` |
| `--view D` | `10` | view distance in chunks |
| `--max N` | `20` | maximum players |
| `--spawn-protection N` | `16` | spawn protection radius |
| `--motd TEXT` | `A Minecraft Server` | the server list message |

`server.properties` (in `--files`, default the current folder) is read as the original server reads it, and completed with the
defaults it did not have; the options above override it. Every key of the vanilla 1.6.4 file is supported: server-ip, server-port, max-players,
view-distance, motd, level-name, level-seed, level-type (DEFAULT, LARGEBIOMES, DEFAULT_1_1, FLAT), generator-settings, generate-structures,
gamemode, force-gamemode, difficulty, hardcore, pvp, allow-flight, allow-nether, spawn-animals, spawn-monsters, spawn-npcs, spawn-protection,
op-permission-level, enable-command-block, max-build-height, white-list (`whitelist on|off` writes it back), and so on. Offline accounts only:
online-mode=true is ignored with a warning. Nothing stops the start any more (`DedicatedSettings::unsupported()` is empty since the superflat generator
landed); a setting the port treats differently from vanilla prints a note at the start. The extension keys (the ones below, and every other
`server.properties` row of the settings registry) are listed with their defaults in `docs/ref/SETTINGS.md` and on the Server Manager's
Extensions tab; a key that is not in the file keeps its default.

Pause When Empty (extension, default on): `pause-when-empty-seconds=300` (0 = off, restart to change). After that many seconds with nobody on
the server saves and stops ticking; it still answers the server list and the next join resumes it at once. The log says `[pause] paused: ...` and
`[pause] resumed: ...`; the Server Manager shows "Paused (no players)". The single-player (integrated) server has no such switch.

Spawning and spawn point (extensions, not vanilla):

- `monster-spawn-max-light` (0..15, read only when the file has it; vanilla is 7): hostile mobs spawn only where the BLOCK light
  (torches, lava; not the sky) is at most this, on top of vanilla's unchanged rule (so the night surface still spawns). `0` keeps
  every lit area spawn-free. Swamp slimes follow it. Mob caps and the sky / underground split: `mob-cap-monsters`, `mob-cap-animals`,
  `mob-cap-ambient`, `mob-cap-water`, `mob-cap-split-monsters`, `mob-cap-monsters-surface`, `mob-cap-monsters-underground`
  (docs/extensions/mob-caps-and-spawn-light.md; all default to vanilla). The Deep's own cap in a world with a Deep: `deep-mob-cap` (default
  true), `mob-cap-deep-monsters`, `-animals`, `-ambient`, `-water` (same section of that file).
- `announce-achievements` (default `false`; EXT-ACH, not vanilla): the first time a player earns an achievement on this server, every
  player gets a chat line `<player> has just earned the achievement [X]` (X in green). The server keeps each player's earned ids in
  `players/<name>.achievements`; a repeat is not announced. Off: vanilla (no line). openInventory is not announced (a local statistic, never
  sent to the server). Vanilla clients see the line too; they show no hover text.
- `enchanting-rework` (default `false`; ENCH-1, not vanilla; read only when the file has it): the enchanting / anvil / repair rework
  (docs/extensions/enchanting-rework-design.md). Its numbers are `enchanting-rework.properties` next to `server.properties`, read only when the
  switch is on: a missing file is written with every default, missing keys are appended, unknown keys are reported and ignored, an invalid value
  stops the start with its line number. In this build the switch only loads the parameters (nothing uses them yet). Off: vanilla.
- `/setworldspawn [x y z]` (console, op at level 2, or rcon; no coordinates = the executor's block, the console's is 0 0 0) sets the
  world spawn of the overworld, saves it with the level data and tells every player. It is not listed by `/help` or tab completion,
  so the vanilla help output is unchanged. Vanilla 1.6.4 has no such command: a vanilla client sees only the chat reply.

View distance (an extension, not vanilla):

- `view-distance` may go up to 80 (vanilla 1.6.4 refuses more than 15; the owner's decision 2026-11-16: no separate `extended-view-distance`
  switch, an old line with that key is ignored). More than 80 is limited to 80 and the server says so at start. It costs memory, chunk
  generation and bandwidth per player. Vanilla clients work (they hold what they are sent; they draw only as far as their own render
  distance). `--view` obeys the same limit.
- `max-lod-render-distance=0..80` (default 0 = off): the far ring. Past `view-distance`, up to this many chunks and up to the player's own
  render distance, a Rust client is sent the chunks your save already holds (read from the region files on separate threads; nothing is
  loaded, generated or ticked, no mobs and no block updates there). It pulls in by itself while ticks run long. Vanilla clients are not sent
  anything extra. Block changes in the ring show up when the world saves them (looked at every few minutes) or when the player comes near.

For a friend:

```
mc_serve.exe --host 0.0.0.0 --port 25565 --world C:\Games\mc164-world --max 2 --seed 12345
```

Console commands (type them in the server's window; every vanilla 1.6.4 command works there, `op NAME` makes a player an operator who
may type them in chat with a slash). The ones for running a playtest, as the original server has them:

| Command | Does |
|---|---|
| `op NAME`, `deop NAME` | operators (`ops.txt`, written at once; names are lower-cased) |
| `whitelist on`, `off`, `add NAME`, `remove NAME`, `list`, `reload` | the white list (`white-list.txt`; `on`/`off` also writes `white-list=` in `server.properties`) |
| `ban NAME [reason]`, `pardon NAME`, `ban-ip ADDRESS-or-NAME [reason]`, `pardon-ip ADDRESS`, `banlist [ips]` | `banned-players.txt`, `banned-ips.txt` (1.6.4 format: `name|date|source|expires|reason`) |
| `kick NAME [reason]` | sends the player away with the reason |
| `list`, `say TEXT`, `tell NAME TEXT` | who is on, a server message to everybody, a private one |
| `save-all`, `save-off`, `save-on` | save now; stop / resume the automatic saves |
| `stop` | kicks everybody with "Server closed", saves, exits 0. Always stop this way |
| `give`, `tp`, `gamemode`, `time`, `weather`, `difficulty`, `gamerule`, ... | as in the original |

The four list files live in `--files` (default the current folder), are read at start, and are written at once when a command changes
them. `whitelist add` keeps the name as typed (the original's bug, kept): the login check lower-cases the name, so type
`whitelist add steve`, not `Steve`; a `whitelist reload` (or a restart) lower-cases every line of the file. Operators get in even
when they are not on the white list. The world is saved every 900 ticks (45 s). A panic while handling one player's packet kicks
that player ("Internal server error", logged as `Failed to handle packet for NAME/ADDRESS` with the panic's place) and the server
goes on; a panic anywhere else in the tick (a feature that is not ported) writes `crash-reports/`, saves the world and exits with
code 1: start it again with the same `--world` (at most ~45 s of play is lost). To restart by itself, run it in a loop, e.g.
PowerShell `while ($true) { .\mc_serve.exe --host 0.0.0.0 --world W; if ($LASTEXITCODE -eq 0) { break } }`. A client that goes
silent is dropped after 30 s ("Read timed out"). Back up the world folder now and then. `python -I tools/scripts/check_world_export.py`
checks that a saved world loads in the original server.

Playtest aids: `MC_TICKSTAT=60` (environment variable) prints, every 60 s, the mean / p95 / max milliseconds a tick took, the player
count and (Linux) the process memory, and the whole run's figures at `stop`. A tick has 50 ms; "Can't keep up!" appears when the
server falls more than 2 s behind. Every 900 ticks (45 s) the world is saved on the tick thread:
players feel a hitch of a few tenths of a second, up to ~3 s with a dozen players spread over a large explored area (the
tickstat line `slow tick N: ... (tick % 900 = 0)` shows it; asynchronous region IO is the known fix, `docs/PERF.md` item 8).
`save-off` stops the periodic world save (players are still saved) until `save-on`. `tools/scripts/soak_serve.py` (admin commands, then bots) and `tools/scripts/check_mixed_clients.py`
(a Rust client, the original client and bots on one server) are the checks that were run before the first big playtest (D-pending
PT1).

You join your own server with `localhost` (or `localhost:PORT`).

### Remote console (RCON) and query

`enable-rcon=true` (needs `rcon.password`) and `enable-query=true` work as in the original 1.6.4 dedicated server (F1; the
replies are checked against the original, `tools/scripts/rcon_query_probe.py all`). Both listen on the address of the game
port (`--host`, `127.0.0.1` by default), not on every address:

- `rcon.port`: TCP, default `server-port + 10` (written back to the file). The Source RCON protocol: `auth`, `command`.
- `rcon.password`: empty means RCON stays off (the original's warning). A wrong password gets id -1.
- `query.port`: UDP, default `server-port` (written back with `debug=false`). GameSpy 4: handshake, basic and full stat.

## Server manager (`mc-server-manager.exe`)

A small window (egui, like the launcher) that runs `mc_serve` for you. It sits next to `mc_serve.exe` (in the personal build:
`MC-RS\`) and keeps everything in its own folder, so the whole thing can be copied to another PC:

```
mc-server-manager.exe
mc_serve.exe                 started from the same folder (else target\release of a source checkout)
servers\<name>\              one profile = one full 1.6.4-style server folder: server.properties, ops.txt, white-list.txt,
                             banned-players.txt, banned-ips.txt, the world folder (with DIM-1 / DIM1), logs, manager.json
backups\<name>\<world>-<time>.zip
```

- **Start / Stop / Restart / Kill**: `mc_serve` runs inside the profile folder (`--host` from the profile's listen address,
  default `0.0.0.0`; `--jar` for the console's English text when `vendor-private\1.6.4\client.jar` is found). Stop sends `stop`
  and waits (it saves; killed after 90 s). Closing the window stops every running server first and closes when they are done.
  Several profiles can run at once on different ports (a clash is refused at start).
- **Console**: live stdout and stderr (errors red, warnings yellow, your commands blue), a command line (Enter; Up / Down =
  history) that writes to the server's stdin: `say`, `op`, `save-all`, `stop`, any console command; quick buttons, Copy all, Clear.
- **Import server folder**: pick an existing 1.6.4 server folder (it needs `server.properties` and / or a world with
  `level.dat`). The properties, the four list files, the world named by `level-name` (all dimensions, without `session.lock`) and
  the logs are copied into a new profile; a report lists what was copied and skipped (jars, scripts, plugins, other world
  folders). The source is never changed. `online-mode=true` is set to `false` in the copy (`mc_serve` is offline only). **Import
  world folder** makes a profile around a save folder. Importing a server that is running copies a world that may be mid-save:
  stop it first.
- **Properties**: every key `mc_serve` reads with its type, default and help, the extension keys (
  `max-lod-render-distance`, `lod-server-cache`, `simulation-distance`, `share-skins`) in their own group, and "Other keys" (anything else in the
  file, e.g. keys of later extensions, can be edited, removed or added). Comments, order and unknown keys are kept: only the lines
  you change are rewritten. The server reads the file at its start.
- **Players**: who is online (from the log and `list`), Op / Whitelist / Kick / Ban buttons; operators, white list, banned players
  and IPs. While the server runs the editors send the commands (`op`, `whitelist add`, `ban`, `pardon` ...); stopped, ops and
  white list are edited in the files.
- **Worlds**: size and dimensions, Backup to a zip (a running server is told `save-off` / `save-all` first and `save-on`
  after), Duplicate, Delete (confirmed), and the backups with Restore (server stopped; a world folder of the same name is kept as
  `<name>.before-restore-<time>`). **Files**: browse the profile folder, read text files (the tail of big logs), open in Explorer.
  **Extensions**: switches for the extension keys with short descriptions, RCON / query, and the profile's listen address,
  performance layer (`MC_PERF_LAYER=0` when off) and extra `mc_serve` arguments (`manager.json`).
- Not covered: the manager does not open ports in the firewall or router (sections 3 to 6 apply), and a manager that crashes leaves
  its servers running without a console (stop them from the task manager or `stop` over RCON).

## 3. Windows Firewall (you do this yourself)

The first time `mc_serve.exe` listens on `0.0.0.0`, Windows asks whether to allow it. Allow **Private networks**
only, and make sure your home network is set as Private (Settings -> Network & internet -> your connection ->
Network profile type). If the prompt was dismissed: Windows Security -> Firewall & network protection -> Allow an
app through firewall -> Change settings -> Allow another app -> `mc_serve.exe`, tick Private, untick Public. The
alternative is an inbound rule for TCP 25565 on the Private profile (Windows Defender Firewall with Advanced
Security -> Inbound Rules -> New Rule -> Port).

## 4. Router port forwarding (only for a friend outside your home)

A friend on the same Wi-Fi joins with your PC's LAN address (`ipconfig` -> IPv4 Address, e.g. `192.168.1.20`) and
needs nothing more. Over the internet the router must forward the port:

1. Give your PC a fixed LAN address (a DHCP reservation in the router, or a static IP).
2. In the router's admin page (often `192.168.0.1` or `192.168.1.1`; the section is called Port Forwarding,
   Virtual Server or NAT), forward **TCP 25565** (external) to your PC's LAN address, port 25565 (or the `--port`
   you chose). No UDP is needed.
3. Remove the rule when you stop hosting.

It does not work behind carrier-grade NAT (common on mobile and some fibre ISPs: the router's WAN address differs
from your public IP, or is `100.64.x.x`). Use section 6 instead.

## 5. The address your friend types

Find your public IP by searching "what is my IP" in a browser or in the router's status page. Your friend opens
Multiplayer -> Direct Connect and types `<public IP>` (or `<public IP>:<port>` if not 25565), e.g. `203.0.113.7` or
`203.0.113.7:25570`. Home IPs can change; check it again before each session (or use a dynamic DNS name from your
router). Test it yourself first: from outside your network (e.g. a phone hotspot), or ask the friend.

## Updates: your players' games update themselves when they join

Players on an older build of this game do not have to download anything by hand. When they join your server and it needs a newer
version (a new block, a changed packet), the game asks "Update and rejoin" (with an "Always update automatically" switch), downloads
the update from your server on the same address and port, checks that it is signed with the owner's key, installs it and joins again.
The launcher does the same for the server a player joined last, before the game starts. **The first install of a build that has the
update key is manual** (an older build cannot update itself); after that it is automatic.

What you do as the host: **nothing beyond installing the new build.** Every zip made by `package_personal.py` / `package_friend.py`
carries its signed update as `updates/client-<version>.mcu` next to `mc_serve.exe`; the server (and the Server Manager) finds it there
by itself, and offers it to clients that are too old. The packager signs it with the key at `%APPDATA%\mc-rs\update-signing.key` and
tells you loudly if that key is missing. The Server Manager's main page shows one line per server ("Client update: offering v0.6.23
(from this install) - 3 players updated") with a switch (`serve-client-updates`, on by default) and **Add client update...** to
override it with another signed `.mcu`. Details: `docs/extensions/server-updates.md`.

## Security: offline mode

`mc_serve` is always offline mode (no login check). **Anyone who knows the address and port can join, under any
name, including yours.** So:

- Share the address only with your friend, privately; run the server only while you play, and close the port
  forward afterwards.
- Use the white list for a playtest with known names (`whitelist add steve`, `whitelist on`): in offline mode it keeps strangers
  out, but it cannot stop someone who types a listed name. `ban`, `ban-ip`, `kick` and `op` / `deop` work as in the original.
  `--max N` limits the players.
- Prefer section 6 when you can: then the server is not reachable from the internet at all.

## 6. Without port forwarding: a virtual LAN

Mesh-VPN tools such as Tailscale or ZeroTier (or similar) put your PC and your friend's on one private virtual
network over the internet. Both install the client and join the same network (you invite your friend). Each PC gets
a private address (e.g. `100.x.y.z`), and your friend types yours in Direct Connect. No router change is needed, it
works behind carrier-grade NAT, and only members of your network can reach the server, which is the closest thing to
a whitelist here. Run `mc_serve` with `--host 0.0.0.0` (or with `--host` set to your virtual-network address). You may
have to allow `mc_serve` on the virtual adapter's network profile in Windows Firewall.

## Before sharing a build

Giving the zip to a friend is **distribution**. Under GPL-3.0 or LGPL-3.0, any code copied from such a project
would then require offering the friend the corresponding source under the same licence (D191).

Grep of the source (2026-10-14, `crates/`, `tools/`, `oracle/`, `tests/`, all `.rs`, `.py`, `.toml`, `.java`) for
comments naming Pumpkin, FerrumC, Valence, Lithium, C2ME, FerriteCore, ImmediatelyFast, Krypton, Dynamic FPS or Better
Block Entities as a code source:

| File | Project (licence) | What the comment says |
|---|---|---|
| `crates/client/src/bg_fps.rs:11` | Dynamic FPS (MIT) | idea only: "No code is taken from it" |
| `crates/mc-core/src/world/explosion.rs:167` | Lithium (LGPL-3.0) | idea of `world.explosions.block_raycast`: "no code taken" |
| `crates/mc-net/src/cfb8.rs:5` | Krypton (LGPL-3.0) | idea of the native cipher: "no code taken" |

No comment names Pumpkin, FerrumC, Valence, C2ME, FerriteCore, ImmediatelyFast or Better Block Entities as a code
source. The other "pumpkin" matches are the block, and `docs/PERF.md` only surveys these projects. **So, as far as the
attribution comments show, nothing was copied, and no GPL or LGPL obligations follow from these projects.** D191
requires a comment on every copied piece. Grep again before each build you share, and if a source comment appears,
either replace that code or ship the source with the build.

Other points:

- Third-party crates from crates.io (in `Cargo.lock`) are mostly MIT / Apache-2.0. Those licences ask that their
  notices go with binaries. For a private gift this is low-stakes, but `cargo about` or `cargo license` can produce
  the list if you want to include it.
- The port is a transcription of decompiled Mojang code, and the binaries embed tables generated from Mojang's
  client jar (sprite names, block bounds, tooltips; `crates/client/src/*_table.rs`). The zip carries no jars,
  assets or textures, but the build still is not something to publish. Keep it to one friend (D171, the repo stays
  private).

## Flight recorder (the Rust client)

An always-on in-memory record of the client's last seconds (default 30), for the bugs nobody can reproduce on demand. Hold **F3 and
press R** (1.6.4 uses F3 + S, T, F, A, H, B, P, C, D, so R is free): the chat says `Saved flight recorder: flight-<date>.txt` and
`<game dir>/flight-recorder/flight-<date>.txt` plus `flight-<date>.png` (the frame, OpenGL only) are written. A panic anywhere
(also one a path catches and goes on from, at most 5 a session, 5 s apart) and a crash write `flight-<date>-panic.txt` /
`-crash.txt` by themselves. `MC_FLIGHT_RECORDER=0` turns it off (the hooks then cost one atomic load), `MC_FLIGHT_SECONDS=5..120`,
`MC_FLIGHT_KEY=<letter>`; the launcher's Extensions page has all three and a button for the folder.

The file: a context block (renderer, GL strings, options, `MC_` variables, screens open, the game's prediction and dig state), the
frame-time summary and the last 200 frames, then one timeline of `TICK` (body feet, box, motion, flags, angles, held item, keys,
mouse, use cooldown / use state, dig state, health, teleports), `PKT` (`>` sent, `<` received: id, size, the packet's field dump;
chunk-sized ones and typed chat are not decoded) and `EVT` lines (`health` with its source: packet 8 / entity status / none seen;
`status` / `anim` hurt-shake triggers; `place` the client's own block placement with the own box; `dig`; `teleport`; `sound`;
`input`; `warn` port diagnostics; `panic`), and the entity draws of the last two seconds (id, type, position, yaw, light level,
lightmap coordinates, draw order in the frame, GL lighting / rescale / texture / colour at the draw). Chat lines the server sent are
in the packets. Code: `crates/client/src/flight.rs`.
