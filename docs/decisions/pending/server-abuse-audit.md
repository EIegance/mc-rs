# Server abuse audit (2026-11-13, read-only, main c3880a42e)

Threat: one connected (offline-mode) client, malicious or broken, against the dedicated / LAN server (`netio.rs` socket layer, tick-thread
handlers, extension channels). Out of scope: authentication and name impersonation (offline mode by design), panics (packet-fuzz hunt).
Key fact for every row: the socket layer runs on the tick thread (`Listener::poll_until`, about every 1 ms between ticks), so CPU spent
reading, parsing or decrypting for one client stalls the whole server. "Vanilla" = 1.6.4 has the same hole; fixing it changes vanilla
behaviour, so it needs a setting (hard rule 3). Transport fixes (buffers, deadlines, crypto) are not gameplay and can go in core.

## Findings, most severe first

| # | Vector | Where | Current limit | Impact | Suggested limit / fix | Effort |
|---|---|---|---|---|---|---|
| 1 | Long move in one packet (any survival player). The speed check uses `min(|delta|, |velocity|)` per axis, so a far target with small velocity passes; `player_move` then sweeps the stretched box: up to 3.2e7 block columns (x/z) or 2^31/16 section steps per column (y up to ~1e15 still passes the stance check). With no collision the player stays there: a teleport anywhere, and `chunk_map_move_player` loads/generates the (2v+1)^2 view synchronously | `handler.rs:336-358` (check 339, move 358); sweep `mc-core world/entities.rs:1693-1712`; load `chunk_map.rs:133,621` | only `|x|,|z| <= 3.2e7` (`handler.rs:311`) and stance 0.1..1.65 | one packet = seconds of tick; 1001/tick = frozen server; teleport + unbounded world generation (disk) | setting `server-hardening`: 1.7 rule `dx²+dy²+dz² - v² > 100` -> set back; `y` outside world bounds +-64 -> "Illegal position" | S |
| 2 | Far "place" packet loads chunks (any player, empty hand). `handle_player_use` answers every packet with two `BlockUpdate`s read by `world.get_block`, which loads or generates the chunk at any x/z within 3.2e7 | `interact.rs:826-838` -> `proto2_net.rs:456` -> `mc-core world.rs:2217` `get_block_slow` | none (distance check only gates the use, not the answer) | 1001 packets/tick = ~2000 chunk generations/tick; permanent region-file growth | `server-hardening`: answer only for a loaded chunk (`is_chunk_loaded_at`); vanilla has the same hole | S |
| 3 | Closing connection keeps reading: after `close_after_flush` the read loop still appends to `rbuf` while parsing stops; the 30 s timeout (283) and the 2 MB overflow (433) are skipped; `close_at` starts only once `wbuf` is empty (440), so a client that stops reading is never reaped | `netio.rs:259-287, 283, 433, 440` | none | unbounded memory per socket (line rate into `rbuf`), leaked fd + up to ~2 MB `wbuf` forever; repeat with join + spam kick, or ping (254) then stream | stop reading (or discard) once closing; hard close 5 s after the close regardless of `wbuf`; cap `rbuf` (256 KB -> fail) | S |
| 4 | Read loop has no per-poll cap: `loop { read 8192 }` until `WouldBlock`, CFB8-decrypting each byte | `netio.rs:259-273` | none | a sender faster than decrypt (LAN, ~100-200 MB/s) pins the tick thread and grows `rbuf` | at most 64 KB per connection per poll; with #3's `rbuf` cap | S |
| 5 | RSA per login packet on the tick thread: a second `252` is not refused, each costs two RSA-1024 private decrypts; any pre-login socket may send them back to back | `netio.rs:515-519` | none | ~0.5 ms each: one connection at 1 MB/s = seconds of CPU per second | `252` once per connection (repeat -> "Protocol error"); login crypto budget per poll | S |
| 6 | Connections: every `accept` is taken; no total, per-IP or pending-login cap, no connect throttle; each socket is polled about every ms; a silent socket lives 30 s, a login 600 ticks; join/leave loops cost a login, chunk burst and player save each | `netio.rs:182-203, 283, 369` | none (vanilla: none; Bukkit had `connection-throttle` 4000 ms) | fd exhaustion (legit players refused), O(sockets) syscalls per ms, rejoin CPU floods, one player.dat per invented name | pending logins <= 64 total / 4 per IP; 4 s reconnect throttle per non-loopback IP (setting `connection-throttle`) | M |
| 7 | Book bomb (survival, craftable book and quill): `MC|BEdit/BSign` checks only page length <= 256, not page count; NBT budget 2 MB lets ~3,400 pages / ~1.7 MB per book. Every send of that stack re-serialises and gzips it (`Out::compound`): window contents, equipment, item entity, plus saves | `menu_net.rs:1104-1109`; `mc-core nbt.rs:53`; `mc-net lib.rs:286` | 2 MB decoded per item | a chest of 27 such books: ~0.1-0.3 s CPU per open, x1001/tick; huge player.dat / chunk (oversize stub) and autosave stalls; vanilla 1.6.4 "book exploit" | `server-hardening`: <= 50 pages (1.8 rule), whole `pages` <= 32 KB decoded | S |
| 8 | NBT inflate amplification on every item packet (15, 102, 107, `MC|BEdit`): ~32 KB gzip in -> up to 2 MB inflated and parsed, twice (socket layer to find the length, handler again) | `netio.rs:309` + `handler.rs` re-read; `nbt.rs:53` | 2 MB, depth 64 | ~2-6 ms per 32 KB packet: 10-40 Mbit/s from one player saturates the tick | per-packet budget 64 KB for 15/102/250 (keep 2 MB only for creative 107); hand the parsed packet to the handler | M |
| 9 | Outbox grows without bound inside a tick: `Net::send` appends; the 2 MB overflow is checked only after the socket write | `lib.rs:873-889`; `netio.rs:433` | none within a tick | 1001 big answers (book chests, `ListMine`, tab-complete) = hundreds of MB allocated in one tick | in `send`: outbox > 2 MB -> mark overflow, drop the rest, disconnect at flush | S |
| 10 | Custom Art Delete/Restore toggling (owner of any art file): each message rewrites the whole `index.json` (pretty JSON + rename) synchronously; `ListMine` scans the store per request; no rate limit | `art_net.rs:892-901` -> `art_store.rs:453-457` | none | 1001 full index writes per tick: disk and tick stall | 4 art ops per tick per player; debounced save (dirty flag, once per second) | S |
| 11 | Move-packet flood = one full player tick per packet (vanilla timer hack): regen, eating, bow draw, potion timers run up to 1001x | `handler.rs:492-512` -> `server_tick_player` | 1001 packets/tick | speed hack + up to ~50 ms tick CPU per player | `server-hardening`: process at most 2 moves per tick, coalesce the rest to the newest | M |
| 12 | Creative spam: spawn eggs and TNT at 1001 uses/tick; creative slot (107) takes any NBT <= 2 MB into any of 45 slots | `mc-core spawn_eggs.rs:27`; `menu_net.rs:329-350` | creative drop cooldown only; no entity or explosion cap | thousands of mobs/TNT per second; 90 MB inventories | `server-hardening`: creative egg/TNT budget (20/s), creative stack NBT <= 256 KB; optional per-chunk entity cap | M |
| 13 | Voice TCP fallback frames (248) bypass the incoming queue and its limits; `tcp_frame` scans the shared queue under a mutex per frame | `netio.rs:481-486`; `mc-voice relay.rs:218` | relay: 150 fps, queue 4096 / 256 per conn (after the scan) | ~100k tiny frames/s = O(4096) scan each on the tick thread | per-conn counter map; netio budget ~60 frames/s per connection | S |
| 14 | Ledger lists unbounded: a king adds any number of 24-char names; every VillageEdit answers with a full VillageInfo; no edit rate | `mc-core vox_ext/ledger.rs:163,211`; `vox_net.rs:239-306` | name length 24 | village data and answers grow without bound | kings + members <= 64; 4 edits per tick | S |
| 15 | Proto2 `deep_view` toggles reset the pass throttle (`poke`) | `proto2_net.rs:208-213` | per-pass column budget | a full window pass every tick | honour at most one toggle per second | S |
| 16 | Tab completion (203) has no rate (vanilla); `MCRS|Sugg` has 4/tick | `commands/mod.rs:697` | none | answers flood the requester's own outbox (#9) | `server-hardening`: 4 per tick | S |
| 17 | Update download: a thread is spawned per request before the limits are checked | `mc-update server.rs:345-347` | 8 active, 2 per IP, 30/min (inside the thread) | thread churn on pre-handshake floods | check the limits before spawning | S |
| 18 | `MC|AdvCdm` with an unpaired surrogate: `expect` panics (op level 2 + creative only) | `interact.rs:496` | op only | a crash-safety save/kick path for an op | `from_utf16_lossy` | S |
| 19 | Not player-facing: rcon password has no attempt limit (`rcon.rs:203`); query tokens map grows with spoofed handshakes for 30 s (`query.rs:191`) | | off by default | brute force / small memory | 3 failures -> 10 s lockout per IP | S |

Checked and fine: chat spam (`chat.rs:103-107`, vanilla +20/200, commands counted, ops exempt); string caps (chat 119, sign
lines 15, anvil 30, command block 256 for ops, book title 16); NBT depth 64; incoming queue 4096 packets / 1 MB and 1001 per tick
(`netio.rs:101-102`, `lib.rs:143`); send buffer 2 MB after a write; dig and interact distances 36 / 9; sign update only in loaded
chunks; LOD wants 16/tick, queue 4096, reasks 64/tick; `MCRS|Sugg` 4/tick; skin `MAX_UPLOADS`; voice groups `MAX_GROUPS` and failure
backoff; art partials 32, one validation per player, quotas, OGG check on a worker; content `Need` deduped; far ring distance clamped
by `far_max`; REGISTER handlers idempotent (ext answers one small packet); oversize chunks go to the external stub (no chunk ban);
keep-alive answers are cheap, and idle players fall to `player-idle-timeout`. Sonar and sort have no server channel.

## Decisions for the user

- `server-hardening` (rows 1, 2, 7, 11, 12, 16): one switch, server and single-player rows (memory `sp-switch-for-server-extensions`).
  Recommendation: on for dedicated servers (it matches what later vanilla enforces), user decides the default.
- `connection-throttle` (row 6): milliseconds, loopback exempt; Bukkit's 4000 is the suggestion.

## Fix packages (disjoint files)

- **P1 transport (core, no setting)**: `crates/mc-server/src/netio.rs` (rows 3, 4, 5, 6 caps; 13 netio budget), `lib.rs` `Net::send`
  overflow (9), `crates/mc-voice/src/relay.rs` (13), `crates/mc-update/src/server.rs` (17). Contract with P2: `Listener::throttle_ms: u64`
  (0 = off), set by `bin/mc_serve.rs` from the property P2 adds. Tests: a closing socket that streams stays under the cap and closes in 5 s;
  a second 252 is "Protocol error"; 65 pending sockets -> the 65th is refused; the outbox stops at 2 MB inside a tick.
- **P2 gameplay hardening (setting)**: `handler.rs` (1, 11), `interact.rs` (2, 18), `menu_net.rs` (7, 12), `commands/mod.rs` (16),
  `crates/mc-settings` rows + `properties.rs` / `settings.rs` (`server-hardening`, `connection-throttle`). Tests: with the switch on, a
  1e6-block move is set back within 1 ms and loads no chunk; a far place loads no chunk; a 51-page book is refused; off = today's behaviour.
- **P3 extension channels**: `art_net.rs` + `art_store.rs` (10), `vox_net.rs` + `mc-core vox_ext/ledger.rs` (14), `proto2_net.rs` (15).
  Tests: 1000 Delete/Restore in one tick -> at most 4 handled, one index write; the 65th member is refused.
- **P4 NBT budget (after P1 and P2 land: touches their read paths)**: `mc-core nbt.rs` budget per call, `mc-net lib.rs` `In::item_with_budget`,
  handler takes the socket layer's parsed packet (row 8). Test: a 32 KB packet inflating past 64 KB fails the connection; creative 107 keeps 2 MB.
