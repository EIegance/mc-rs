# Server and network protocol (`mc-server`, `mc-net`)

Part of the project handbook (`docs/handbook/README.md`). Verified against the code at commit ed83f181a on 2026-11-27.

## 1. Purpose

Two crates make up the multiplayer half of the game.

- **`crates/mc-net`** is the wire format. It holds the codecs of the 1.6.4 packets (protocol number 78), ported bug for bug
  (same field names, same failure modes, same `getSize()`), the AES/CFB8 stream cipher of a connection, and the project's own
  **plugin channels** (`MCRS|...`) that carry everything vanilla 1.6.4 cannot. It has no game logic and no sockets.
- **`crates/mc-server`** is the server side of the game. It builds one library (`mc_server`) and two executables:
  - `mc_serve` (`src/bin/mc_serve.rs`): the dedicated server (offline accounts only, TCP listener, console, saves).
  - `mc_bot` (`src/bin/mc_bot.rs`): a headless protocol bot that soaks `mc_serve` (`docs/SOAK_SERVE.md`).
  - An example `perf_probe` (`examples/perf_probe`, feature `perf-probe`) and `examples/autosave_bench.rs`.
- The **integrated server** that single player uses is in the same library (`src/integrated.rs`): the same `Host` and `Net`
  as the dedicated server, run on a thread inside the client process and joined to the client by an in-memory pipe instead of
  a socket. There is no separate "single-player simulation": the game world always lives on a server.

The game rules themselves (blocks, entities, worldgen, the `World` type) are in `mc-core` ([`./mc-core.md`](./mc-core.md)).
`mc-server` is the layer that turns a `World` into a multiplayer server: who joins, which chunks and entities each player is
told about, what is saved, which commands exist.

## 2. Where it sits

```
mc-jvm  (Java Random, HashMap order, DataInput/Output, JString)
   ^
mc-core  (World, chunks, entities, NBT, fallback table, level.dat)      mc-update (COMPAT, signed update bundles)
   ^                 ^                                                      ^    ^
mc-net  --------------------------------------------------------------------+    |
(packets, channels, cfb8; needs mc-core for NBT/items and mc-update for a sha256)  |
   ^                                                                              |
mc-server  (also: mc-backports, mc-lod, mc-settings, mc-voice, mc-content,        |
   ^         mc-worldgen-config, mc-update)  -------------------------------------+
   |
client (integrated server + multiplayer client)      server-manager (starts mc_serve, reads its files)
```

`crates/mc-server/Cargo.toml` depends on: `mc-jvm`, `mc-backports`, `mc-core`, `mc-lod` (the LOD service), `mc-settings` (only the
parameter-file comment schema and registry defaults), `mc-net`, `mc-voice` (relay, no audio chain), `mc-worldgen-config`,
`mc-content` (content packs), `mc-update` (serves the signed client update), plus `rsa`/`aes` (login), `socket2`, `rand`, `zip`,
`png`/`lewton` (validation of uploaded art), `rapier3d` (server-simulated ragdolls, pinned, `enhanced-determinism`),
`serde_json`, optional `mimalloc`. Dev-dependencies: `mc-golden` (oracle recordings) and `mc-update` with `test-signing`.
`crates/mc-net/Cargo.toml` depends on `mc-jvm`, `mc-core`, `aes`, `mc-update` (only for the sha256 of `MCRS|Art`).

Used by: `crates/client` (integrated server, `mc_net` codecs, the multiplayer client) and `crates/server-manager` (it starts `mc_serve` as a child process with `--managed`; it has `mc-server` only as a dev-dependency, its art tests read the Custom Art store with `mc_server::art_store`). The Linux agent (`mc-agent`) and `mc-host` do not
link `mc-server`; they start the `mc_serve` binary. See [`./hosting-and-remote.md`](./hosting-and-remote.md).

Cargo features of `mc-server` (none on by default): `perf-layer` (compress chunk packets on worker threads, mimalloc, see
`docs/PERF.md`; `verify.py` runs both configurations), `mimalloc`, `memstat` (counting allocator, `MC_MEMSTAT=1`), `perf-probe`.

## 3. Module map

`crates/mc-server/src/` is flat and large (about 54 000 lines in `src/`). The important files:

| File | What it holds |
|---|---|
| `lib.rs` | `Net` (all server state), `ServerPlayer`, `Server` (the handle), `Server::tick_with` (the tick order), `login_at`, `send`, `broadcast*`, constants (`MEMORY_PACKETS_PER_TICK`, outbox caps) |
| `host.rs` | `Host` / `HostConfig`: opens a world folder, `tick`, `save`, `autosave`, `shutdown`, `crash`; writes/reads every data file of the world (`write_world`, `load_maps`, `save_vox_villages` ...) |
| `integrated.rs` | The integrated server: `IntegratedServer`, `Handle`, `MemoryPipe` (the in-memory connection), `Clock` + `RunLoop` (the `MinecraftServer.run` loop), `HostConfig::integrated(..)`, `apply_rules` |
| `bin/mc_serve.rs` | Dedicated server `main`: CLI, `server.properties`, listener, console thread, 50 ms loop, shutdown |
| `netio/` | Sockets. `mod.rs`: `Listener`, handshake / key exchange / login, ping answer, `IoMode`. `codec.rs`: the pure framing state machine `ConnCodec`. `threaded.rs`: the reader / writer threads (NIO-2) |
| `handler.rs` | `ServerPlayNetworkHandler`: one handler per client packet id (move, use, click, custom payload dispatch) |
| `chunk_map.rs`, `pending_chunks.rs`, `data.rs` | `ChunkMap`/`Holder` (which player sees which chunk, block-change batching); the per-player send queue; builders of chunk / block-update packets |
| `tracker.rs` | `EntityMap` / `Tracked`: which player is told about which entity, spawn / move / velocity / data packets, the `fallback_sub` rewrite hooks |
| `dimension.rs`, `respawn.rs` | Portal travel (`PlayerManager.changeDimension`), the respawn path |
| `menu_net.rs`, `interact.rs`, `chat.rs`, `singleplayer.rs`, `spectator.rs` | Windows / clicks, mining and hand packets, chat, the `isSingleplayer()` branches, game mode 3 |
| `commands/` | All commands (`mod.rs` registry + dispatch; `admin.rs` op/ban/whitelist/stop/save; `selector.rs`, `scoreboard.rs`, `modern.rs`, `art.rs`, `worldgen.rs`, `village.rs`, `dmd.rs` ...). the console entry is `src/console.rs` (`console::run`), outside `commands/` |
| `properties.rs`, `settings.rs` | `server.properties` read exactly as `DedicatedServer.init()` reads it; `DedicatedSettings` (every key, extension keys included) |
| `*_config_file.rs` | Parameter files of the bigger extensions (`enchanting-rework`, `mob-difficulty`, `villagers`, `bedrock-tnt`) |
| `save_writer.rs`, `world_stamp.rs`, `crash.rs`, `crash_watch.rs`, `shutdown_signal.rs`, `serverlog.rs` | Async small-file writer, build stamp check, crash reports, watchdog, Ctrl+C, log format |
| `query.rs`, `rcon.rs`, `lan.rs` | GameSpy-4 query, Source RCON (both polled by the tick, no threads), Open to LAN |
| `hardening.rs`, `chan_gate.rs` | `server-hardening` limits; gating of channels to peers that registered them |
| `<name>_net.rs` | The server end of one plugin channel (see section 4.6): `ext_net`, `ench_net`, `vox_net`, `sort_net`, `sonar`, `ids_net`, `proto2_net`, `biome_net`, `gen_net`, `content_net`, `chunk_pace_net`, `prec_net`, `pick_net`, `vehicle_net`, `skin_share`, `voice_net`, `art_net`, `disc_net`, `easel_net` |
| `lod_service.rs`, `far_ring.rs`, `shared_chunks.rs`, `deferred.rs` | Server-side LOD store service (`MCRS\|Lod`), the far ring (`MCRS\|Far`), compression memo, compression workers (perf-layer) |
| `art_*.rs` | Custom Art store, validation, limits, pruning, scan (uploaded paintings and music discs) |
| `fallback_sub.rs` | Rewrites blocks / items / entities for clients that lack them (section 6.2) |
| `ragdoll/` | Server-simulated ragdolls (rapier3d) |
| `worldgen_admin.rs` | Loopback admin socket of the World Studio ([`./worldgen-and-studio.md`](./worldgen-and-studio.md)) |
| `*_tests.rs`, `far_ring_bench.rs`, `pkg3_bench.rs` | `#[cfg(test)]` modules inside the library |

`crates/mc-net/src/`:

| File | What it holds |
|---|---|
| `lib.rs` | `Packet` trait, `In` / `Out` (Java `DataInput` / `DataOutput` semantics), `NetError` (Java exception class names), `NetItem`, the `Dump` format |
| `registry.rs` | `create(id)`: packet id -> constructor (`Packet.ID_TO_TYPE`) |
| `packets_gen.rs` | Generated codecs of the simple packets (do not edit by hand) |
| `packets.rs` | Hand-written codecs of the irregular packets (chunks, entity data, login, custom payload, scoreboard) |
| `cfb8.rs` | AES/CFB8/NoPadding with the secret as IV (the stream cipher after the key exchange) |
| `keepalive.rs` | Pulls keep-alive answers out of a read buffer before the frame loop (client side) |
| `proto2.rs` (+ `proto2/tests.rs`) | Protocol v2 packets (ids 240..249) for worlds taller / deeper than 0..255 |
| `voice_packet.rs` | Packet 248 `VoiceFrame` (TCP fallback of voice chat) |
| `*_channel.rs`, `far_ring.rs`, `chunk_pace.rs` | One file per `MCRS\|` channel: constants, message enums, `encode` / `decode` (section 4.6) |
| `art_client.rs` | Client-side state machine of `MCRS\|Art` (uploads and downloads) |
| `crates/mc-net/gen_names.json` | Output of the generator (next to `src/`, not in it): packet id -> Rust name (generated and registry) |

## 4. Main types and data flow

### 4.1 Packets (`mc-net`)

Every packet is a struct implementing `Packet` (`crates/mc-net/src/lib.rs`): `id()`, `read(&mut In)`, `write(&mut Out)`,
`size()` (the original's `getSize()`), `dump()` (the oracle's reflection dump, used by differential tests). A packet on the wire is
`[id u8][body]`; there is no length prefix, so a reader must parse a packet to learn where it ends (an `Eof` means "wait for more
bytes"). `In` and `Out` reproduce Java stream behaviour: a string is a signed short length plus UTF-16 units (`In::string(max)`,
`Out::string` fails above 32 767), NaN floats are canonicalised, `compound` is a gzip-compressed NBT. Errors are `NetError`
variants that map to Java exception names (`java_class()`), because the goldens compare them.

`registry::create(id)` lists every id. Highlights beyond vanilla: 240..247 and 249 (protocol v2), 248 (voice frame), 250 (custom
payload, the carrier of every `MCRS|` channel), 252 / 253 / 254 / 255 (key reply, key, ping, disconnect, as in 1.6.4).

### 4.2 The tick (`Server::tick_with`, `crates/mc-server/src/lib.rs`)

`Server` is a `Box<World>` whose hook slot (`world.hooks`) holds a `Net`. The world calls back into `Net` (via `ServerHooks`) while
it ticks, so most server work happens *inside* `World` methods. The order of one server tick:

1. `Net.ticks += 1`; once a second the time sync (`MCRS|Day` follows it).
2. Overworld: `world.tick_server()`, `tick_entities()`, then `process_transfers`, `ragdoll_tick`, `entity_map_tick` (the entity tracker),
   `sonar_tick`, villager title flushes.
3. For the Nether and the End (when they exist and `allow-nether`): `swap_to(dim)` puts that dimension's `World` into the slot
   (the `Net`, chunk map and entity map are swapped with it: `OtherDimension`), runs the same steps, swaps back.
4. `connection(self)`: the transport's own work runs here (integrated: the pending local login; see 5).
5. Every connected player's handler tick, in connection order (`handler_tick`: reads the packets the client sent, runs
   `ServerPlayerEntity.tickPlayer`, sends the chunks, `ids_flush`, `disc_join`, `voice_sample`), then `voice_publish`, `art_tick`,
   `player_manager_tick` (one player's ping re-sent every 600 ticks), `resolve_deferred` (perf-layer), `memo_tick`.
6. Queued console commands (`pending_console`) run last (`DedicatedServer.runPendingCommands`).
7. `Host::after_tick`: every 900 ticks (45 s) the autosave; `save-all` / `stop` requests; the WG-UPG upgrade request.

Mod hooks, when they come, are planned to run before and after this vanilla body, never inside it (comment in `tick_with`).

### 4.3 Login and joining

`netio::Listener` handles the pre-play phase (`State::Login`, `crates/mc-server/src/netio/mod.rs`):

1. `Handshake` (2): name checks ("Invalid username!"), **protocol version must be 78** (`> 78` "Outdated server!", else "Outdated
   client!"; this is the protocol number, not `COMPAT`). Sends `Key` (253) with an RSA public key and a nonce.
2. `ClientReply` (252): the RSA-encrypted secret and nonce are decrypted where the packet is framed; the empty reply goes out in
   the clear, then both directions switch to AES/CFB8 (`mc_net::cfb8`). Offline mode: no session-server call, `ClientStatus` (205)
   status 0 accepts at once. `online-mode=true` makes `mc_serve` refuse to start.
3. `Server::login_at(name, tick)` (`lib.rs`): builds the `PlayerEntity`, loads its data (the owner of an integrated world from the
   `Player` compound in `level.dat`; anyone else from `players/<name>.dat`; an unreadable file is kept as `.dat.corrupt` and the
   player starts fresh), enters the right dimension, then `on_login` sends the `Login` packet, spawn, inventory, abilities, the
   first chunk requests and the entity tracker adds the player to everyone.
4. A ping (254) in the login state is answered with the server-list string. After the six vanilla fields it can carry the
   `MCRSU1` update announcement (section 6.1).
5. Right after login a Rust client sends `REGISTER` on packet 250 (a NUL-separated list of channel names). The handler
   (`handler.rs`, the `250 =>` branch) fans it out to every `*_register` function; each opens its channel only if the client listed
   it. Late registrations resend what was missed (`chan_gate::channels_resend`, `ids_register` resends stand-in blocks).

### 4.4 Chunks and entities per tick

- `ChunkMap` (`chunk_map.rs`) keeps a `Holder` per chunk with the players that hold it and the changed blocks of the tick. On
  a block change `on_block_changed` marks it; after the world tick `sendChanges` sends single changes (53), batches (52), or a
  whole chunk (51) when too many cells changed. Each player has a `pending_chunks` list (`PendingChunks`, a `Vec` plus counts
  so `contains` is O(1)); every tick the player's handler sends up to `chunk_send_rate` chunks as bulk packet 56.
- `chunk-send-rate` (extension, `lib.rs: chunk_send_rate_for`): vanilla is 5 a tick (`VANILLA_CHUNK_SEND_RATE`). With the
  `perf-layer` feature the setting applies; `0` = **Auto** (`MCRS|Chunks`): the client acks how many sections still wait to be
  meshed and the server follows (`chunk_pace_net.rs`, `mc_net::chunk_pace`). A dedicated server also caps raw chunk bytes per player
  per tick (`REMOTE_CHUNK_BYTES_PER_TICK`, about 80 Mbit/s once compressed).
- Chunk data is zlib (a client that registered `MCRS|Zstd` gets zstd frames; the receiver tells them apart by the zstd magic).
  `shared_chunks::Shared` memoises compression: two players loading the same area get the first one's compressed bytes. With
  `perf-layer`, `deferred.rs` compresses on worker threads and reserves the packet's place in each player's stream, filled by
  `resolve_deferred` before anything reads the stream.
- `EntityMap` (`tracker.rs`) ports `EntityTracker` / `TrackedEntity`: visibility by range, position packets every N ticks (relative
  move 31..33 or teleport 34), velocity, head angles, synced data (40), attributes (44), equipment. `Net::send` is the one place a
  packet enters a player's outbox; it applies the channel gate and the fallback rewrite for old clients.
- The **far ring** (`MCRS|Far`, `far_ring.rs`) sends chunks beyond `view-distance` read from the region files on `far-ring-N`
  threads, never loaded into the `World`. The **LOD service** (`MCRS|Lod`, `lod_service.rs`) keeps an on-disk LOD store of the
  world under `<world>/lod/` and answers a client's section requests; see [`./lod.md`](./lod.md). Both stay silent unless
  `max-lod-render-distance` > 0 (and `lod-server-cache` for the store).

### 4.5 Sending (`Net::send` and the transports)

`Net::send(player, tick, packet)` encodes into `send_scratch` and appends to the player's `outbox` (and, in log mode, to a
`Sent` log of `(tick, id, len, fnv-hash)` that the oracle tests compare). A transport then moves the outbox: the dedicated
server's `Listener` writes it to the socket at the end of the tick; the integrated server's `Link` (`integrated.rs`) hands it to
the `MemoryPipe`. Limits: `MAX_TICK_OUTBOX` (64 MB) and `MAX_TICK_ANSWER_OUTBOX` (8 MB of non-chunk packets) per player per tick
kick the player with `disconnect.overflow`; packets read per tick: `SOCKET_PACKETS_PER_TICK` 1001, `MEMORY_PACKETS_PER_TICK` 2501
(the original's `LocalConnection` / `RemoteConnection` counts).

### 4.6 Plugin channels (`MCRS|...`)

Packet 250 carries `channel` (a string of at most 20 chars) and `data` (under 32 767 bytes). The project's own channels follow one
convention (see `crates/mc-net/src/biome_channel.rs` head for a fresh example):

- The client lists the channel in its `REGISTER` (a NUL-separated list). The server sends on a channel only to peers that listed it;
  with the extension off or nothing to say it sends not one byte. A vanilla peer never sees any of it.
- Every message is `[VERSION u8][kind u8][body]`, big endian. A payload that is malformed (wrong version, unknown kind, bad length,
  trailing bytes) is ignored, never a kick and never a panic. Lengths are checked against the payload before any allocation.

| Channel | Purpose | mc-net file | Server end |
|---|---|---|---|
| `MCRS\|Skin` | player skins shared between Rust clients | `skin_channel.rs` | `skin_share.rs` |
| `MCRS\|Ext` | extension flags that change client prediction (`modern-trapdoors`, backports) | `ext_channel.rs` | `ext_net.rs` |
| `MCRS\|Ench` / `MCRS\|Sort` | enchanting rework config; one-step inventory sort | `ench_channel.rs`, `sort_channel.rs` | `ench_net.rs`, `sort_net.rs` |
| `MCRS\|Vox`, `.Enter`, `.Setup`, `.Station` | Balanced Villager Overhaul (trades, titles, setup) | `vox_channel.rs` | `vox_net.rs`, `vox_patrol_net.rs` |
| `MCRS\|Ids` | client announces its `COMPAT` so the server can substitute unknown ids | `ids_channel.rs` | `ids_net.rs`, `fallback_sub.rs` |
| `MCRS\|Proto2` | negotiates vertical bounds of a tall / deep world | `proto2.rs` | `proto2_net.rs` |
| `MCRS\|Biomes`, `MCRS\|Gen` | band biomes; seed and generator config for client-side LOD | `biome_channel.rs`, `gen_channel.rs` | `biome_net.rs`, `gen_net.rs` |
| `MCRS\|Chunks`, `MCRS\|Far`, `MCRS\|Lod`, `MCRS\|Zstd` | client-paced chunk sending; far ring; server LOD store; zstd chunk data | `chunk_pace.rs`, `far_ring.rs`, `lod_channel.rs`, `zstd_channel.rs` | `chunk_pace_net.rs`, `far_ring.rs`, `lod_service.rs` |
| `MCRS\|Prec` | exact entity positions (`entity-net-smooth`) | `prec_channel.rs` | `prec_net.rs` |
| `MCRS\|Day`, `MCRS\|Spec`, `MCRS\|Dust`, `MCRS\|Hook`, `MCRS\|Bite` | played-time counter, spectators, redstone cross cells, fishing hook | `*_channel.rs` | gated in `chan_gate.rs` |
| `MCRS\|Pick`, `MCRS\|Vehicle`, `MCRS\|Ragdoll`, `MCRS\|Sugg`, `MCRS\|Sonar` | pick-block NBT, client-driven boats, ragdolls, command suggestions, Sonar pings | `*_channel.rs` | `pick_net.rs`, `vehicle_net.rs`, `ragdoll/`, `commands/suggest.rs`, `sonar.rs` |
| `MCRS\|Art` | custom paintings and music discs (upload / download by sha256) | `art_channel.rs`, `art_client.rs` | `art_net.rs`, `art_store.rs`, `disc_net.rs`, `easel_net.rs` |
| `MCRS\|Content` | content packs of the world, offered by hash | `mc-content/src/wire.rs` | `content_net.rs` |
| `MCRS\|Voice` (+ packet 248, UDP) | proximity voice chat control and TCP fallback | `mc-voice/src/control.rs`, `voice_packet.rs` | `voice_net.rs` |

The channel list grows often; the authoritative list is `grep -rn 'CHANNEL: &str = "MCRS|' crates`. Name length is capped at 20
characters by the packet 250 reader.

## 5. Threading and timing

The `World` is `!Send`: a `Host` is built and used on one thread, and **all game state changes happen on one thread, the tick
thread**, 20 ticks a second (a 50 ms schedule). Everything else is I/O and number crunching that hands finished bytes back.

| Thread | Where | What it does |
|---|---|---|
| Tick thread | `mc_serve` main thread (256 MiB stack from `build.rs`); in single player the `"Server thread"` (256 MiB, `IntegratedServer::spawn`) | The whole tick of section 4.2; builds every NBT and packet; polls RCON / query / admin socket |
| Console reader | `mc_serve` (`std::thread::spawn` on stdin) | Sends lines through an `mpsc` channel; the tick moves them to `pending_console`. With `--managed`, a closed pipe sends `stop` |
| Net I/O (`network-io-threads`, default on) | `netio/threaded.rs`: one accept thread; per connection a reader (`ConnCodec`: decrypt, frame, RSA of the key reply) and a writer (encrypt, write) | The tick only drains decoded events and pushes plain packets, in exactly the order and tick boundaries of the inline transport. `IoMode::Inline` keeps everything on the tick thread; the parity tests and goldens use it. `MC_NETIO=threaded\|inline` overrides the setting |
| File IO Thread | one per world, in `mc-core` `RegionStorage` queued mode | Compresses queued chunk NBT and writes region files; the tick thread builds the NBT |
| Save Writer | `save_writer.rs` | Writes the small files of an autosave (`level.dat`, players, maps ...) with `write_atomic`; `save-all` / `stop` wait (`drain`) |
| Compression workers | `deferred.rs`, `shared_chunks.rs` (perf-layer) | zlib of chunk packets |
| `far-ring-N`, `lod-send`, `lod-svc-open`, `lod-list`, LOD ingest | `far_ring.rs`, `lod_service.rs`, `mc_core::lod_ingest` | Read-only region reads, voxelising, section encoding. Never touch a `World` chunk |
| Voice relay | `mc_voice::relay`, started by `Net::start_voice` | UDP socket beside the game port; relays encrypted frames; never runs game code, never decodes audio |
| Art validation worker | `art_net.rs` | PNG / Ogg checks of uploads |
| `Server watchdog` | `crash_watch.rs`, started in `integrated.rs` | Integrated server only (`mc_serve` has none): if a tick lasts over 90 s (`MC_WATCHDOG_SECONDS`, 0 = off) writes a crash report and ends the game |
| Update download | `mc_update::server::UpdateServer` | A bundle download is handed to its own thread, outside the tick |
| LAN pinger / detector, World Studio admin | `lan.rs`, `worldgen_admin.rs` | Small helper threads |

Rules that follow from this:

- **Packet order is determinism.** The tests compare the stream of each connection (tick, id, length, hash). Threads may decode
  early, but the tick must see packets as if read inline.
- The 900-tick autosave only *hands* chunks to the File IO Thread and file bytes to the Save Writer; `save-all`, `stop`, a crash
  and the first save wait until everything is on disk.
- The loop (`mc_serve`): `host.tick` runs `listener.poll` before and after the tick; in the wait to the next 50 ms the sockets are
  polled so a keep-alive answer is stamped on arrival. A gap above 2 s prints "Can't keep up!" (at most every 15 s).
- A panic in the tick is caught at the top (`catch_unwind`): a crash report is written to `crash-reports/`, the world is saved,
  exit code 1. A panic inside one player's packet handler only kicks that player ("Internal server error").
- `win_timer.rs` sets a 1 ms Windows timer period for the whole process (`MC_TIMER_1MS=0` off).

## 6. Files, formats and versioning

### 6.1 Version scheme: protocol, `COMPAT`, build stamp (the "no version kick" rule)

There are four different numbers; do not mix them up.

| Number | Where | Meaning |
|---|---|---|
| Protocol **78** | `netio/mod.rs` (`h.version != 78`), `ping_reply` | The 1.6.4 wire protocol. A different number is the vanilla "Outdated client!" / "Outdated server!" kick. Never changes |
| **`COMPAT`** (56 at this commit) | `crates/mc-update/src/lib.rs`, `pub const COMPAT: u32 = 56;` | The compatibility number of *this game's* client + server pair. Bumped when a client must update to play well on a server of this build (a new block, a new or changed packet, a changed world format). `tools/scripts/update_sign.py` reads that exact line to stamp bundles |
| Display version (`VERSION` file, `docs/BUILDS.md`) | `0.MINOR.PATCH`, `mc_update::build_stamp::VERSION` | For humans only. Plays no part in compatibility |
| Format versions | inside files (`MCRS.Format` in chunks, `"format"` / `"version"` keys in JSON sidecars, `VERSION` byte per channel) | Each file or channel versions itself independently |

**The rule (user, 2026-11-11, memory `no-version-kick`, quoted in `docs/extensions/fallbacks/USER-NOTE.md`, the `COMPAT` doc comment and
many comments): a client is never kicked on join for a `COMPAT` mismatch.** An older client lacks the new features, a newer client
connects normally. `COMPAT` only drives the *update offer*. How each side copes:

1. **Announcement.** The server's ping answer carries, after the six vanilla fields, `MCRSU1`, its `COMPAT`, the bundle version,
   size and sha256 (`mc_update::announce`), only when a signed bundle in `<files>/updates/` (or the install's own `updates/`) can
   be served and the answer stays under the 256-char kick limit. Setting `serve-client-updates` (default on). A vanilla client
   ignores the extra fields.
2. **The client offers the update.** With `update_from_servers` on, the client's multiplayer screen pings first; if the server's
   `COMPAT` is above its own it shows "This server needs a newer version" and downloads the bundle from the *game port*
   (pre-login request: byte `0xE5`, version, sha256, offset; resumable; per-IP limits, 8 MB/s, 200 MB max), verifies the ed25519
   signature of the manifest and every file's sha256, then hands over to the updater. Declining, or a client with the option off,
   still joins (and then simply lacks features). Details: `docs/extensions/server-updates.md`; code: `crates/mc-update`.
3. **Older client on a newer server: stand-ins.** `MCRS|Ids` makes a Rust client announce its `COMPAT` (a client that does not is
   inferred from its `REGISTER`: `MCRS|Sonar` -> 31, `MCRS|Ext`+`MCRS|Vox` -> 30, nothing -> 0 = vanilla). `fallback_sub.rs`
   then rewrites everything the player is sent according to the `mc_core::fallback` table: a block / item / mob / window / block
   entity that appeared at `COMPAT = since` is sent as its closest vanilla stand-in to every client below `since`. When a client's
   level rises (late `MCRS|Ids`), the stand-ins already sent are resent (rate-limited: `IDS_RESEND_GAP`, `MAX_IDS_RISES`).
   A tagged message that an old client cannot decode (for example villager sounds `vox:bell|...`, COMPAT 46) is sent in its plain form.
4. **Newer client on an older server.** The client draws ids the server does not know as the `mcrs_unknown` cube / "Unknown item".
5. **A world from an older or newer build** (section 6.3): stamps and sidecars, never refusal by default.

Consequences for anyone changing the protocol:

- Adding a block, item, entity kind or block entity id **requires a fallback row in the same commit**
  (`mc_core::fallback`, tests fail otherwise; the `since <= COMPAT` test lives in `crates/mc-net/src/ids_channel.rs`).
- Bump `COMPAT` (one line) when an older client would misbehave or lack the feature; a new optional channel that only
  registered clients see usually needs no bump. The bump is what triggers the update offer.
- New optional behaviour rides a new channel or a new `VERSION`/`kind`; a payload an old peer cannot decode must be ignored by it.
- Never add a kick, a "please update" disconnect or a hard version check at login.

### 6.2 Plugin-channel wire details

Channel messages are described in the doc comment at the head of each `*_channel.rs`; read that file before changing a channel.
Two cases worth knowing:

- `MCRS|Proto2` (`proto2.rs`): server sends `[VERSION][min_y i16][max_y i16]` only if the world has bands (taller / deeper than
  0..255); the client echoes the same bytes to accept, which switches the connection to v2 for that world. v2 adds packets
  240..247, 249; packets for the core band 0..255 are byte-identical to v1.
- `MCRS|Zstd`: no payload; the registration itself is the announcement.

### 6.3 The world folder on disk

A world is a normal 1.6.4 (Anvil) world folder with extra files. There is no separate "save file": the integrated server writes the
same folder layout the dedicated server does. Written by `host.rs` (`write_world` and the `save_*` functions) and the crates it calls.

| Path (under `<world>/`) | Format | Written by / notes |
|---|---|---|
| `level.dat`, `level.dat_old` | gzip NBT `{Data: ...}` | Vanilla fields plus `mcrsBuild` / `mcrsBuildCommit` strings (WORLD-STAMP, setting `world-newer-warning`). Written atomically (temp file + rename); the previous file becomes `level.dat_old`. In single player it also holds the owner's `Player` compound |
| `session.lock` | 8 bytes, the start time | `mc_core::session_lock`: before each save the file is read back; if another process opened the world later, this one stops saving ("The save is being accessed from another location") |
| `region/r.X.Z.mca` | Anvil regions | Chunk NBT, zlib. A chunk too big for 255 sectors goes to `region/c.X.Z.mcc` with a stub in the region (SAVE-AUDIT 4) |
| `DIM-1/region`, `DIM1/region` | Anvil | Nether, End. Also `DIM-1/mcrs_villages.dat`, `DIM*/bedrock-tnt.dat` when those extensions have data |
| `players/<name>.dat` | gzip NBT | One per player; `<name>.dat.corrupt` keeps an unreadable one; `<name>.achievements` (EXT-ACH, one id per line). Names with path characters are refused (`path_safe`) |
| `data/*.dat` | gzip NBT `{data: ...}` | `villages.dat`, `scoreboard.dat`, `map_N.dat`, `idcounts.dat` (uncompressed), one `<Feature>.dat` per structure feature (mineshaft, village, stronghold, temple, Nether fortress; name from `data_name()`), plus ours: `mcrs_villages.dat` (VOX, versioned), `mcrs_played.dat` (`{version: 1, PlayedTicks}`, the F3 day counter) |
| `mcrs/fallbacks.json` | JSON, `"format": 1` | `mc_core::fallback::world_file`: this build's stand-in table, `compat` and `build` that wrote it, and declarations of ids an older build lacked, so a rollback keeps new blocks as "unknown" cubes and a roll-forward loses nothing. A newer format is ignored |
| `mcrs/backports.json` | JSON, `"format": 1` | `mc_backports::stamp`: ids of backport blocks / enchantments this world stored (and a `mounts` flag) |
| `worldgen/` | `engine.txt`, `versions/NNNN-<hash>.json`, `active.txt`, `biome_ids.json`, `bounds.txt`, `frontier/`, `blend/`, `upgrade.txt` | World generation project, see [`./worldgen-and-studio.md`](./worldgen-and-studio.md). Absent folder = vanilla generation and bounds |
| `content/` | `packs/*.mcsp`, `lock.json`, `backups/` | Content packs (`mc-content`) |
| `custom_art/` | `blobs/<hh>/<sha256>.png\|ogg`, `index.json` (`"version": 2`), `players.json`, `uses.json` | Custom Art store, content addressed. A newer index version is an error, not overwritten |
| `lod/` | `version.txt` = `lod-server-store 1 codec N`, store files | Server LOD cache. A different version string empties the store and it is rebuilt |

Chunk record format (`mc-core` `chunk.rs`, `FORMAT_VERSION = 2`): a record without `MCRS.Format` is format 1, exactly vanilla Anvil.
A chunk of a world with extended bounds that has content outside 0..255 adds `MCRS.Format`, `MCRS.Bands`, `MCRS.Heights` and zlib
blobs `MCRS.Deep` / `MCRS.High`; every other chunk is still written as v1. A newer format number is refused by the reader.

**How our own older worlds still load.** (1) Every format is versioned and readers accept lower versions; a file of a *newer*
version is left alone (`mcrs_villages.dat`, art index): the matching feature is off for that world and saves never replace it
(`VOX_LOAD_FAILED`, `skip_unread_data_file`). (2) A file that cannot be read is never replaced; an undecodable one is kept as `.corrupt`
first. (3) A sidecar that is missing means "feature never used": no `worldgen/` folder -> vanilla, no `custom_art/` -> none,
`mcrs_played.dat` missing -> played time starts from the world age. (4) The build stamp: opening a world saved by a *newer* build warns
("Back the world up first", in the server log or the single-player screen) and only refuses with `refuse-newer-world=true`; it never
makes a backup by itself (`world_stamp.rs`, `mc_update::build_stamp`). (5) Tests: `crates/mc-server/tests/old_world_versions.rs`
(a world from build 0.7.11 with `worldgen/` versions 0..5), `old_server_folder.rs` (server folder of 0.6.9), `singleplayer_migrated.rs`,
`save_audit.rs`, `player_file_odd.rs`, `content_existing_world.rs`.
No compatibility with original 1.6.4 *clients* or servers is required for new work (user 2026-10-26: "It's just our version now"),
but the base layer (vanilla behaviour with every extension off) is kept and `tools/scripts/check_world_export.py` checks that a saved
world loads in the original server.

### 6.4 Server folder files (`--files`, default the current folder)

`server.properties` (read as `DedicatedServer.init()` reads it, bug for bug: ISO-8859-1, `Properties.load` rules, a missing key is
written back with its default), `ops.txt`, `white-list.txt`, `banned-players.txt`, `banned-ips.txt` (1.6.4 formats; written at once when a
command changes them), `server.log` (with `server-log-times`), `crash-reports/`, `updates/` (signed client bundles, `downloads.json`),
`packs/` (worldgen presets, `worldgen-preset`), and the extension parameter files created only when their switch is on:
`enchanting-rework.properties`, `mob-difficulty.properties`, `villagers.properties`, `bedrock-tnt.properties` (a missing file is
written with defaults, missing keys appended, unknown keys reported, an invalid value stops the start with its line).

## 7. Settings / extensions in this crate

Every extension is a row in the registry (`crates/mc-settings/src/registry.rs`). A row with `Side::Dedicated` or `.integrated("key")`
has a `server.properties` key. `mc_settings::server_keys()` lists them; `docs/ref/SETTINGS.md` is the generated table (do not edit).

- **Reading** (`settings.rs`): `DedicatedSettings::read(&mut props, ...)` reads each key with `get_bool` / `get_int` / `get_string`. An
  *extension* key is usually read only `if p.contains(key)` with the registry default otherwise, and is **never added to the file**
  (example: `spectator-mode`), so a vanilla server file is not polluted. Vanilla keys are written back as vanilla does.
  Dedicated defaults that differ from the single-player default are listed in `mc_settings::SERVER_DIFFERENCES` (`registry.rs`; one row today:
  `server_view_distance` 10).
- **Applying** (`bin/mc_serve.rs`): the values go into `HostConfig` (world-level: applied to all three dimensions) and onto `Net` fields in
  the `Host::open` setup closure (`net.chunk_send_rate`, `net.far_max`, `net.lod_cache`, `net.hardening`, `net.share_skins`, ...).
  The integrated server builds the same `HostConfig` from the client's own settings (`HostConfig::integrated`, then
  `crates/client/src/integrated_start.rs`).
- **Vanilla path when off.** With a switch off, the code path is the ported one and not one extra byte is sent: channels check
  `if feature off { return }` as the first line (`voice_net.rs`, `lod_service.rs`, `proto2_net.rs`, `content_net.rs` all state it);
  `HostConfig::integrated` defaults most switches to vanilla. `server-hardening` (`hardening.rs`, off in core) caps packet sizes
  and REGISTER counts; always-on limits are separate constants named `*_ALWAYS`.
- **Extension commands** (`commands/mod.rs`, `EXTENSION_COMMANDS`): `setworldspawn`, `mobdifficulty`, `art`, `worldgen`, `summon`
  (content variants), `locate` / `setblock` / `fill` / `clone` (`modern-commands`), `village` (VOX). `find_command` returns them only
  when `extension_command_on(name)`, so a server with the switch off answers "unknown command", as vanilla does.
- Key families you will see in `settings.rs`: `view-distance` (up to 80), `simulation-distance`, `chunk-send-rate`,
  `max-lod-render-distance`, `lod-server-cache`, `lod-share-worldgen`, `far-upload-limit`, `network-io-threads`,
  `max-connections-per-ip`, `login-timeout`, `max-pending-logins`, `server-hardening`, `world-newer-warning`, `refuse-newer-world`,
  `serve-client-updates`, `voice-*`, `ca-*` (Custom Art), `worldgen*`, `content-packs`, `share-skins`, `sort-assist`,
  `modern-commands`, `enchanting-rework`, `mob-difficulty`, `villager-overhaul`, `breakable-bedrock`, `sonar-block`, `spectator-mode`,
  `ragdoll-physics`, mob caps (`mob-cap-*`).

## 8. Entry points

- **Dedicated server**: `crates/mc-server/src/bin/mc_serve.rs`. Flags: `--world DIR`, `--host H` (default `127.0.0.1`: loopback, no firewall
  prompt; `0.0.0.0` for others), `--port P` (25565), `--seed N` (new world only), `--view D`, `--simulation-distance N`, `--max N`,
  `--spawn-protection N`, `--motd TEXT`, `--no-monsters`, `--op NAME` (repeatable), `--allow-flight`, `--files DIR`, `--jar FILE`
  (a 1.6.4 jar from `vendor-private/1.6.4` gives the console English text; without it the console shows message keys),
  `--managed` (the Server Manager's pipe closing stops and saves). Maintenance modes that run and exit:
  `--upgrade-world DIR [--preset ID] [--range tall|MIN:MAX]` (backup, then upgrade to the deep and tall range) and `--art-scan DIR`
  (writes `custom_art/uses.json`). An unknown flag panics. A flag wins over `server.properties`.
  Environment: `MC_TICKSTAT=SECONDS`, `MC_NETIO`, `MC_WATCHDOG_SECONDS`, `MC_TIMER_1MS`, `MC_MEMSTAT`.
- **Startup order**: properties -> `serverlog::install` -> refuse `online-mode=true` -> parameter files -> world-stamp gate ->
  `Listener::bind_with` (the port is bound *before* the world opens, so a second server on a busy port never takes `session.lock`) ->
  `Host::open` -> voice relay -> update server -> query / rcon -> admin socket (worldgen) -> `Done. Listening on ...` -> loop.
- **Shutdown**: `stop` (console, op, rcon), Ctrl+C / SIGTERM / console close (`shutdown_signal`) all save first. Players get "Server closed".
  Kill does not save: you lose up to 45 s.
- **Console / chat commands**: every vanilla 1.6.4 command, run through `Net::run_command` with `Source::Console`, `Rcon`, `Player(conn)` or
  `Block`. Dedicated-specific (`commands/admin.rs`): `op`, `deop`, `stop`, `save-all`, `save-off`, `save-on`, `kick`, `list`,
  `setidletimeout`, `ban`, `ban-ip`, `pardon`, `pardon-ip`, `banlist`, `whitelist add|remove|on|off|list|reload`. Permission levels:
  `source_can_use`; `op-permission-level` sets what an op may do; `tell`, `help`, `me` are open to everyone.
- **Programmatic**: `Host::open(HostConfig, |net, level| ...)` then `host.tick(|server| ...)`; tests use `Server::new` + `login` +
  `tick`, or `IntegratedServer::step`. The integrated server: `IntegratedServer::spawn(IntegratedConfig::new(host_config, owner))` returns a
  `Handle` with the `MemoryPipe` (`send`, `connect`, `set_lag`).
- **Packet tools**: `python -I tools/scripts/gen_packets.py` regenerates `packets_gen.rs` (section 11).
- **Bot**: `mc_bot --host H --port P --bots N --minutes M [--portal] [--fuzz] [--churn]` (start the server with `--op Bot1 ...`).

## 9. Invariants and gotchas

- **One thread owns the game.** A `World` is `!Send`. Do file I/O, voxelising, encoding and compression on workers, but build the NBT
  and packets on the tick thread, in the original's order. Workers hand back bytes, never touch a `World`.
- **Byte equality with the original is a test, not a hope.** The goldens compare `(tick, id, length, hash)`; `perf-layer` and the
  threaded transport are only allowed because they produce the same bytes in the same order.
- **A panic means "feature not ported".** Unported behaviour panics by design (`other => panic!("handling packet {other} is not ported")`);
  the tick loop catches it and writes a crash report. A panic in one connection's handler kicks only that player.
- **Never kick for a version.** See 6.1. Any new "unknown X" path must degrade (stand-in, ignore, off), not disconnect.
- **Server-only values are not trusted.** Update announcements, REGISTER lists, channel payloads, LOD wants, art uploads are all
  bounded and validated; limits live in constants near the code (`MAX_REGISTERS`, `MAX_WANTS_PER_TICK`, `art_limits.rs`).
  The art store never joins a network-supplied name to a path unless it is exactly 64 hex digits.
- **Do not replace a file you could not read.** Data files that failed to load are recorded and skipped by every later save
  (SAVE-LOAD-FIX S3/S4); an undecodable one is kept as `.corrupt`.
- **Files are replaced atomically** (`mc_core::atomic_io::write_atomic`: temp, `sync_all`, rename, folder sync). Never write a world file
  with a plain `fs::write`; use `save_writer::write` / `write_guarded` so the autosave can queue it and the guard can check `session.lock`.
- **`save-off` still saves players;** a `stop`, Ctrl+C or crash always writes chunks too (SAVE-LOAD-FIX M3).
- **Bind before opening the world** (see 8) and bind loopback by default.
- **Channel names are at most 20 chars** (packet 250 reader), and a channel must be listed in the client's `REGISTER` before the server
  sends on it; `chan_gate.rs` drops sends to unregistered peers and resends after a late `REGISTER`.
- **Offline accounts only.** No Mojang / Microsoft login, `online-mode=true` is rejected. Do not add authentication.
- **Docs that are out of date**: `docs/HOSTING.md` section 2 still lists settings that "stop the start" (`spawn-npcs=false`,
  `hardcore=true`, `level-type=FLAT` ...); `DedicatedSettings::unsupported()` now returns an empty list, so those work. Trust the code.

## 10. Tests

All commands normally run on a Linux VM (`python -I tools/scripts/remote.py test --summary -- --profile release -p mc-server`; goldens
live on the VMs, the repo never contains them). Quick agent check: `python -I tools/scripts/preland.py --quick` (see
`docs/ref/COMMANDS.md`). Locally, `cargo test -p mc-server --release` and `cargo test -p mc-net --release` work for everything that needs no golden.

- **`crates/mc-net/tests/`**: `oracle_packets.rs` (every packet's read / write / getSize / dump against `oracle/golden/packets.golden`,
  needs goldens), `raw_chunks.rs`, `synced_data_slots.rs`, `ench_repair_nbt.rs`, `use_cursor.rs`. Unit tests sit in the modules
  (`proto2/tests.rs`, the channel files).
- **`crates/mc-server/tests/`** (about 550 files): the bulk are `oracle_*.rs` differential tests (a scenario runs on the original's jars and the
  Rust server; the recorded packet stream and world state must match; helpers in `tests/common/`; e.g. `oracle_join.rs` joins and
  runs 300 ticks); they need `oracle/golden/*.golden` and use `mc-golden`. Others are plain integration tests:
  `integrated_loopback.rs`, `netio_threaded.rs` (inline vs threaded transport equivalence), `crash_safety.rs`, `save_audit.rs`,
  `packet_fuzz.rs` / `fuzz_regress.rs` / `chaos_*.rs` / `abuse_1115.rs` (robustness), `server_hardening.rs`, `srv_update.rs`,
  `rcon_query.rs`, `art_*.rs`, `content_*.rs`, `worldgen_*.rs`, `wg_*.rs`, `lod`-related tests in `src/lod_service_tests.rs`.
- **In-library tests**: `#[cfg(test)]` modules in `src/` (`far_ring_*_tests.rs`, `shared_chunks_tests.rs`, `tracker_moved_tests.rs`, ...).
- **Benches**: `src/far_ring_bench.rs`, `src/pkg3_bench.rs`, `examples/autosave_bench.rs`, `tests/srl4_bench.rs`, `tests/siege_bench.rs`,
  `tests/zstd_bench.rs`; judge server performance by tick-thread instruction counts, not wall time (memory `perf-bench-instructions`).
- Parity-lane rule: a vanilla mismatch means following `docs/ref/PARITY.md` (capture a golden with the oracle, then fix). Extension work
  (feature lane) needs tests of its own behaviour, not oracle captures.

## 11. How to add something

**A new optional channel (the common case for a new client/server feature).**
1. `crates/mc-net/src/<name>_channel.rs`: `pub const CHANNEL: &str = "MCRS|Name";` (at most 20 chars), a `VERSION` byte, message enums
   with `encode` / `decode` (return `None` on anything malformed, check lengths before allocating), a `registers(data)` helper;
   add `pub mod` in `crates/mc-net/src/lib.rs`. Put a table of the messages in the file's `//!` head and unit tests next to it.
2. `crates/mc-server/src/<name>_net.rs`: `impl Net { pub(crate) fn name_register(&mut self, idx, data) ... }`; the first line returns when
   the extension is off. Add the per-player flag to `ServerPlayer` and any state to `Net` (`lib.rs`); declare `pub mod` in `lib.rs`.
3. `handler.rs`: call `name_register` from the `REGISTER` fan-out (the `250 =>` branch) and route the channel's own messages
   (`if ch == mc_net::name_channel::CHANNEL { return self.name_message(...) }`). If the server sends to everyone, gate it in `chan_gate.rs`
   so a peer that did not register is sent nothing.
4. The client end is in `crates/client` (`net_client`); see [`./client-and-render.md`](./client-and-render.md).
5. If an older client would misbehave, bump `COMPAT`; if it adds ids, add fallback rows (6.1).

**A new setting read by the server.**
1. Add the row to `crates/mc-settings/src/registry.rs` (`tog` / `slider`, `.integrated("key")` for a key shared with single player,
   a default, `Restart` / `NextWorld` / `Live`); run `python -I tools/scripts/gen_settings_doc.py` to refresh `docs/ref/SETTINGS.md`.
2. `settings.rs`: a field in `DedicatedSettings`, read in `DedicatedSettings::read`; a test that the registry default and the parsed
   default agree (the existing tests at the bottom loop over `server_keys()`).
3. `bin/mc_serve.rs`: copy the value into `HostConfig` or a `Net` field; for a single-player value also fill it in
   `HostConfig::integrated` / `integrated_start.rs`. Every server-side extension also gets a single-player switch with the same default.
4. Keep the vanilla path: the extension off must change nothing and add the key to the file only if vanilla does.

**A new packet (rare; our own packets mostly ride channels).**
- Simple field sequences: regenerated from the decompiled classes by `tools/scripts/gen_packets.py` (`reference/` is needed, so this is a
  parity-lane tool; it writes `packets_gen.rs` and `gen_names.json`). Irregular ones (nullable fields, compression, synced data) are written by
  hand in `packets.rs` and listed under "manual" by the generator. Register the id in `registry.rs`, add the id to `C2S`
  in `netio/mod.rs` (the ids a client may send) and to `HANDLED_IDS` in `handler.rs`, with a handler arm.
- A packet of our own (like `VoiceFrame`, `proto2`): a hand-written struct plus an id in `registry.rs`, and a negotiation so only peers
  that asked for it are sent one.

**A new console / chat command.** Add the definition to `COMMANDS` or `EXTENSION_COMMANDS` in `commands/mod.rs` (level, usage key), implement
it in the matching `commands/*.rs` file as a method on `Net`, gate it in `extension_command_on` if it belongs to an extension, and add
tab-completion in `commands/suggest.rs`. Commands run for the console, RCON, players and command blocks through the same code.

**A new file in the world folder.** Write it with `save_writer::write` / `write_guarded` (atomic, guarded), version it (a `format` or
`version` field), read it tolerantly (missing = feature unused, newer = leave alone and tell the log, undecodable = keep as `.corrupt`),
and mention it in the world-folder table above and in `docs/guides/SERVER-GUIDE.md` (backups).

## 11b. Changes after this file was written (2026-11-27, commit `b2b1c6d3b`)

- **Pause When Empty** (`mc-server/src/pause_empty.rs`, `bin/mc_serve.rs`): with `pause-when-empty-seconds` > 0 (default 300) the main loop,
  after that many seconds with no player, saves (`save_for_pause`: `save-all`, but only the players when `save-off` is set) and enters
  `pause_empty::wait_paused`: it polls the listener, query and rcon, runs world-free console lines without waking, and wakes on a login, a
  packet (the threaded transport's doorbell) or a console line that needs the world. `[pause] paused` / `[pause] resumed` are the lines the
  Manager reads. A World Studio admin connection wakes it and keeps it awake. `docs/decisions/pending/server-pause.md`.
- **MCRS|Ext forward compatibility** (`mc-net/src/ext_channel.rs`): a payload of version >= 2 decodes and ignores a longer tail; later versions only
  append. **Voice over the TCP fallback**: packet 248 frames go to `voice::net::on_tcp_voice` as soon as the decoder batch returns, not through
  the tick queue. `Net::forget_conn` / `drop_departed` forget `former_eids`, `ragdoll_rate` and `achievement_records` of a connection
  (`mps-fix.md`).
- **Save safety** (`save_writer.rs`, `lib.rs` login): a failed queued write is kept and retried at the next submit and at every drain; a player file
  the reader rejects logs in fresh and is kept as `NAME.dat.corrupt[.n]`; config files are written through a synced temp + rename
  (`mc_core::atomic_io::write_atomic_text`) (`save-fix-d.md`).
- **Settings clamps**: the server clamps ragdoll odds to 0..10000 and `max-pending-per-ip` to 0..100 (`settings-audit-fix.md`).

## 12. Further reading

- `docs/guides/SERVER-GUIDE.md`: the server owner's guide (install, settings in plain words, backups, updates and compatibility, section 7).
- `docs/guides/LINUX-SERVER.md`: running the server on a Linux machine through the Linux agent ([`./hosting-and-remote.md`](./hosting-and-remote.md)).
- `docs/HOSTING.md`: sharing a build, running `mc_serve`, firewall, RCON and query, offline-mode security (partly dated, see 9).
- `docs/extensions/server-updates.md`: `COMPAT`, the update offer, the signed bundle, wire format of the download.
- `docs/extensions/fallbacks/SPEC.md` and `USER-NOTE.md`: stand-ins, levels, the rollback floor.
- `docs/decisions/pending/net-io-off-tick.md`: the threaded transport design and its ordering guarantee.
- `docs/decisions/pending/srv-save-thread.md`, `save-audit.md`, `saveload-fixes*.md`: how saving is split and hardened.
- `docs/decisions/pending/server-abuse-audit.md`: the limits and `server-hardening`.
- `docs/extensions/worldgen/PLAN.md`: bands, protocol v2, the `worldgen/` folder; `docs/extensions/lod/PLAN.md`: the LOD service.
- `docs/extensions/voice/PLAN.md`, `docs/extensions/custom-art/PLAN.md`: voice relay, art channel.
- `docs/SOAK_SERVE.md`, `docs/SERVER_PERF.md`, `docs/PERF.md`: soak bots, server performance rounds, the perf layer.
- `docs/ref/ORACLE.md`, `docs/ref/PARITY.md`: how the differential tests and goldens work.
- Sibling handbook files: [`./mc-core.md`](./mc-core.md), [`./client-and-render.md`](./client-and-render.md), [`./lod.md`](./lod.md),
  [`./media-and-content.md`](./media-and-content.md), [`./launcher-installer-update.md`](./launcher-installer-update.md),
  [`../ARCHITECTURE.md`](../ARCHITECTURE.md), [`../EXTENSIONS.md`](../EXTENSIONS.md).
