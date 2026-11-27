# Architecture

Part of the project handbook (`docs/handbook/README.md`). Checked against the code at commit `ed83f181a` (2026-11-27).
This file is the cross-cutting overview; each crate group has a deep file under [crates/](crates/) with module maps,
entry points, gotchas, tests and "how to add" recipes.

## 1. Programs and processes

| Program (exe) | Crate | Runs on | What it is |
|---|---|---|---|
| `mc-client.exe` | `crates/client` | Windows | The game. Window, GUI, input, multiplayer client, renderer (Vulkan or OpenGL). Single player starts an **integrated server** thread in the same process. Reads textures / sounds / language from the owner's own `client.jar` (`--jar`). |
| `mc_serve(.exe)` | `crates/mc-server` (`src/bin/mc_serve.rs`) | Windows, Linux (static musl) | The dedicated server. Speaks protocol 78 (vanilla clients with every extension off can join) plus the project's `MCRS|*` plugin channels. |
| `mc-launcher.exe` | `crates/launcher` | Windows | Offline profiles, settings pages (same registry as the game), starts the client. |
| `mc-server-manager.exe` | `crates/server-manager` | Windows | GUI for local servers (child `mc_serve --managed`) and, through a paired agent, servers on Linux machines; also hosts build/suite updates. |
| `mc-agent` | `crates/mc-agent` | Linux | Daemon + CLI that supervises `mc_serve` on a Linux box for the Manager (Noise-encrypted TCP 25590). |
| `mc-world-studio.exe` | `crates/world-studio` | Windows | World generation editor: config pages, seed map, 3D preview (render-vk), packs, live link to a running server. |
| `mc-installer.exe` | `crates/installer` | Windows | The "Minecraft 1.6.4 RS" setup: offline (signed suite appended) or web (downloads the suite). |
| `mc_bot`, `fake_serve`, `agent_soak`, `voice_loopback`, `voice_relay_bench` | various | dev | Soak / test / bench helpers. |

```
 Windows PC                                                         Linux box
 +-----------------------------------------------+                 +-----------------------------+
 | mc-installer -> mc-launcher -> mc-client      |                 | mc-agent (systemd)          |
 |                                 |  main thread |   Noise TCP     |   supervises mc_serve       |
 |                                 |  render thr. |   25590         |   console ring, files,      |
 |                                 |  workers     |  <------------> |   backups                   |
 |               integrated server thread <-pipe-+                 +--------------^--------------+
 | mc-server-manager --stdin/stdout--> mc_serve  |                                |
 | mc-world-studio --admin socket--> a server    |                                |
 +-----------------------------------------------+                                |
        ^ suite / update downloads (HTTP 25580 from the Manager's build host;     |
        | signed .mcu over the game port, byte 0xE5)                              |
        +-------- game port TCP 25565 (protocol 78 + MCRS|*), voice UDP ---------+
```

## 2. Crate graph

Direct internal dependencies (`[dependencies]` of each `Cargo.toml`; dev-dependencies left out):

```
leaf crates (no internal deps): mc-jvm, mc-settings, mc-update, mc-lod, mc-voice, mc-model, mc-remote, mc-backports,
                                mc-golden (tests only), art-image (package mc-art-image), disc-audio (mc-disc-audio),
                                render-gl
mc-worldgen-config  <- mc-jvm
mc-content          <- mc-worldgen-config
mc-core             <- mc-jvm, mc-backports, mc-content, mc-lod, mc-worldgen-config
mc-net              <- mc-jvm, mc-core, mc-update
mc-server           <- mc-jvm, mc-backports, mc-core, mc-lod, mc-settings, mc-net, mc-voice, mc-worldgen-config,
                       mc-content, mc-update
render-vk           <- render-gl, mc-lod
client              <- render-gl, render-vk, mc-jvm, mc-backports, mc-core, mc-lod, mc-net, mc-content, mc-model,
                       mc-voice, mc-disc-audio, mc-art-image, mc-server (integrated server), mc-settings, mc-update
world-studio        <- mc-update, render-vk, mc-core, mc-worldgen-config, mc-content, mc-model, mc-jvm
mc-host             <- mc-settings, mc-update
mc-agent            <- mc-host, mc-remote, mc-update, mc-settings
server-manager      <- mc-settings, mc-host, mc-remote, mc-content, mc-update   (mc-server and mc-net only as dev-dependencies, for tests)
launcher            <- mc-backports, mc-core, mc-jvm, mc-settings, mc-update, portable-import
installer           <- mc-update, portable-import
portable-import     <- mc-update
```

Design rules visible in the graph:
- **Shared data crates have no game dependency** (`mc-settings`, `mc-update`, `mc-worldgen-config`, `mc-content`,
  `mc-remote`, `mc-lod`, `mc-voice`, `mc-backports`): they are read by the game, the server, the launcher, the Manager
  and the Studio alike, so a format is defined once.
- **mc-core does not depend on mc-settings.** The host (mc-server, the client) reads settings and sets `World` fields;
  a plain `World::new` is vanilla.
- `mc-agent` and `mc-host` do not link `mc-server`; they start the `mc_serve` binary.

## 3. The base layer and the extensions

```
   crates/mc-settings/src/registry.rs   one row per setting: key, page, label, hint, default, Apply (Live / NextWorld /
                                          Restart), renderer, side (client / integrated / dedicated), old env names
           |                         |                                    |
   client store                 launcher pages                     server.properties keys
   <gameDir>/rust-extensions.txt  (same file, re-read on mtime)     (mc-server settings.rs; extension keys are read
   (format 2, non-default keys)                                     only if present, never written into the file)
           |                                                              |
   client ExtOptions / GfxOptions  ---- single player: HostConfig::integrated(client settings) ---> HostConfig + Net fields
           |                                                              |
   client-side features (graphics, UI, input)                      World fields: vox, dmd, mob_caps, backports,
                                                                    bedrock_tnt, set_bounds, set_deep_rules ...
```

- With a switch off, the code path is the ported vanilla one: every extension hook tests its own switch first, draws no
  `Random`, sends no byte (channels return early) and changes no field. This is what lets the oracle tests keep proving
  the base layer while features are added.
- Server-side extensions have a single-player switch with the same default (the integrated server builds its
  `HostConfig` from the client's settings: `crates/client/src/integrated_start.rs`).
- Some optimisations are always on with no setting because they are provably lossless (same output as the vanilla data
  structure): e.g. `pos_hash`, uniform nibble storage, pending-tick buckets in mc-core.
- The **perf layer** (cargo feature `perf-layer`, on in shipped builds; `MC_PERF_LAYER=0` disables at run time) computes
  pure functions of the seed and position (terrain, Deep sections, region I/O, meshes) on worker threads and commits the
  results on the owning thread at the exact moment and order the serial code would have; results whose inputs changed
  are discarded. Tests run with and without it.
- Full list of extensions: [EXTENSIONS.md](EXTENSIONS.md); generated settings table: `docs/ref/SETTINGS.md`
  (`python -I tools/scripts/gen_settings_doc.py`).

## 4. One owner per state: threads

The central rule on both sides: **game state has exactly one owning thread.** `World` (mc-core) and the client's
`Ctx` / `Game` are `!Send` (they use `Rc`, `RefCell`, `Cell`). Worker threads receive copies or read-only inputs and
hand back bytes or finished values; the owner applies them in the original order. Packet order and `Random` draw order
are part of the determinism the tests check.

| Process | Thread | Owns / does |
|---|---|---|
| server | tick thread (`mc_serve` main thread or the client's "Server thread", 256 MiB stack) | every `World` (one per dimension), `Net` (all server state), every NBT and packet built, RCON / query / admin socket polls |
| server | net I/O (accept + reader/writer per connection; `MC_NETIO=inline` keeps it on the tick) | decrypt, frame, encrypt; the tick sees packets as if read inline |
| server | File IO Thread (per world), Save Writer | compress and write region files; atomic small-file writes; `save-all` / `stop` wait for both |
| server | perf workers, compression workers, `far-ring-N`, `lod-*`, `voice-relay`, art validation, watchdog (integrated server only), update download | pure work, UDP voice relay, PNG/Ogg checks, 90 s tick watchdog |
| client | main / frame thread | winit loop, ticks (20 Hz `Timer`, at most 10 per frame), GUI, client game state, issues GL-style calls |
| client | render thread (`render-vk/src/emu/thread.rs`) | runs the queued GL-emulation commands, records Vulkan command buffers, submits and presents |
| client | `mesh-ahead` workers (perf layer), `chunk-decode`, `net-decode`, sort / cull / graph / `entity-par-N`, `lod-*`, `audio`, `voice` | meshing from copies (used only if the copy still equals the world), decoding, culling proofs, LOD seed/mesh, cpal mixer, voice pipeline |
| Manager / agent | one link thread per host (Manager); accept, policy, status, backup, sweep and one supervisor per server (agent); reader + writer + one thread per request (mc-remote) | no async runtime anywhere |
| Studio | UI thread + preview / generation workers; the server side of its admin link runs jobs only between ticks (`AdminServer::poll`) | |

Detail: [crates/server-and-net.md](crates/server-and-net.md) section 5, [crates/client-and-render.md](crates/client-and-render.md)
section 5, [crates/hosting-and-remote.md](crates/hosting-and-remote.md).

## 5. A server tick

`Server::tick_with` (`crates/mc-server/src/lib.rs`, line 2505) runs 20 times a second on a 50 ms schedule.
`Server` is a `Box<World>` whose hook slot holds the `Net`, so much server work happens inside `World` methods through
`ServerHooks`. Order: tick counter and time sync -> Overworld `World::tick_server()` (weather, spawning, scheduled and
random block ticks, villages ...) and `tick_entities()`, then transfers, `ragdoll_tick`, `entity_map_tick` (the
tracker), `sonar_tick`, VOX title flushes -> the same for the Nether and the End (`Net::swap_to(dim)` swaps that
dimension's `World`, chunk map and entity map into the single slot) -> transport work -> every player's handler tick in
connection order (read its packets, `tickPlayer`, send chunks, id / voice / art work) -> queued console commands ->
`Host::after_tick`: autosave every 900 ticks (hands chunks to the File IO Thread), `save-all` / `stop` requests. Planned
mod hooks run before and after this vanilla body, never inside it (comment in `tick_with`). The same `World` type runs on the dedicated server, the integrated
server, and in client-side contexts (`is_multiplayer`). A tick over 2 s behind prints "Can't keep up!". A panic in the
tick writes `crash-reports/`, saves and exits 1; a panic inside one player's packet handler only kicks that player.

Ported logic lives in mc-core: [crates/mc-core.md](crates/mc-core.md) sections 4-5.

## 6. A client frame

`App::frame` (`crates/client/src/main.rs`): apply live option changes -> advance the vanilla timer and run due ticks
(network poll, game tick, screens, sound) -> move decoded chunks into the world within a time budget -> begin the
frame -> `Game::render_world` (camera, lightmap, sky, cull, chunk mesh integrate / upload, clouds, opaque terrain,
entities, block entities, particles, translucent terrain, outline, weather, hand) -> HUD (cached command stream) and the
top `Screen` -> frame limiter -> present.

**How drawing works.** The client's drawing code is written against GL calls (`render-gl` generates the wrappers).
With the `client/vulkan` feature every `gl::X` dispatches to a GL emulator in `render-vk/src/emu` that keeps GL state on
the CPU and records Vulkan. The heavy paths (terrain, particles, entities, GUI glyphs, items, sky, LOD) bypass the
emulator through **sink traits** (`TerrainSink`, `EntitySink`, `ParticleSink`, ...) with a native Vulkan
implementation. The GL renderer stays the vanilla-parity reference (the screenshot oracle compares it pixel for pixel).
WGSL shaders in `crates/render-vk/shaders` are compiled to SPIR-V by `build.rs` with naga; no runtime compiler.

Single player is not a separate simulation: the client connects to the in-process integrated server through
`mc_server::integrated::MemoryPipe` and is a network client like any other.

## 7. Network

| Link | Port / transport | Format | Code |
|---|---|---|---|
| Game | TCP 25565 (configurable) | vanilla protocol **78** packets (`mc-net`), AES/CFB8 after login, offline login only | `crates/mc-net`, `crates/mc-server/src/netio/` |
| Our extensions on the game link | plugin channels `MCRS|*` (custom payload packet) | one channel per feature, each with its own `VERSION` byte; the client `REGISTER`s what it understands, the server only sends to registered peers, a vanilla peer sees nothing | `crates/mc-net/src/*_channel.rs` |
| Taller / deeper worlds | `MCRS|Proto2` handshake switches a connection to protocol v2 | adds packets 240..247, 249; core band 0..255 bytes unchanged | `crates/mc-net/src/proto2.rs` |
| Voice | UDP beside the game port (+ packet 248, `MCRS|Voice` control) | Opus frames, encrypted, relayed by the server without decoding | `crates/mc-voice` |
| Client update download | the game port, pre-login request byte `0xE5` | signed `.mcu` bundle, resumable | `crates/mc-update` |
| Studio admin link | admin socket of a server (worldgen admin protocol 1) | config jobs run between ticks | `crates/mc-worldgen-config`, `crates/mc-server/src/worldgen_admin.rs` |
| Remote manager | TCP 25590 | SPAKE2 pairing, Noise XXpsk3 then IK sessions, multiplexed streams; wire version 1 | `crates/mc-remote`, `crates/mc-agent` |
| Suite updates | HTTP 25580 from the Manager's build host | signed suite manifest + content-addressed files | `crates/mc-update/src/suite.rs`, launcher, installer |
| RCON / query | vanilla ports | vanilla | `crates/mc-server` |

Plugin channels at this commit: `MCRS|Art`, `Biomes`, `Bite`, `Chunks`, `Content`, `Day`, `Dust`, `Ench`, `Ext`, `Far`,
`Gen`, `Hook`, `Ids`, `Lod`, `Pick`, `Prec`, `Proto2`, `Ragdoll`, `Skin`, `Sonar`, `Sort`, `Spec`, `Sugg`, `Vehicle`,
`Vox`, `Voice`, `Zstd` (each defined as `pub const CHANNEL` in its file; `MCRS|Content` in `mc-content/src/wire.rs`,
`MCRS|Voice` in `mc-voice/src/control.rs`, the rest in `mc-net/src/`). `MCRS|Ext` carries a u32 of feature flag bits
(backports; bits 0-26 used; version byte `ext_channel::VERSION_2` = `mc_backports::EXT_VERSION` = 2).

## 8. Versions: which number means what

| Number | Value (2026-11-27) | Where | Meaning / rule |
|---|---|---|---|
| Build version | `0.7.24` (next build) | `VERSION`, `docs/BUILDS.md`, baked in as `mc_update::build_stamp::VERSION` | For humans. `0.MINOR.PATCH`. |
| Protocol | 78 | `mc-server/src/netio/mod.rs` | Vanilla handshake number; never changes. |
| **COMPAT** | 56 | `crates/mc-update/src/lib.rs` (`pub const COMPAT: u32 = 56;`, read by `update_sign.py`) | Compatibility level of our client/server pair. Bump when a client must learn something to play well on a server (new block / item / entity / block-entity id, changed packet meaning, changed world format). Drives only the update offer and the fallback stand-ins. **Never a kick.** |
| Fallback floor | `FLOOR_LEVEL` 32 | `crates/mc-core/src/fallback.rs` | Oldest client level the stand-in table serves; every fallback row has `since <= COMPAT`. |
| Chunk record format | `FORMAT_VERSION` 2 | `crates/mc-core/src/chunk.rs` | No `MCRS.Format` tag = format 1 = vanilla Anvil. v2 adds bands (`MCRS.Bands`, `MCRS.Deep`, `MCRS.High`, 3D biome cells) only for chunks with content outside 0..255. |
| Region chunk compression | 1 gzip, 2 zlib (vanilla), **5 zstd** (ours) | `crates/mc-core/src/region.rs` `COMPRESSION_ZSTD` | |
| Worldgen config | `FORMAT_VERSION` 3, `ENGINE_VERSION` 1 | `mc-worldgen-config/src/document.rs`, `store.rs` | Chunks carry `MCRS.Gen {config hash, engine}`. Any generator output change needs an engine bump and re-blessed `tests/data/worldgen_frozen.txt`. A new optional config key must be stripped from the hash at its default. |
| Packs | `pack_format` 1 (`.mcwg`) / 2 (`.mcsp`), content `FORMAT` 1, `MCRS|Content` `VERSION` 1 | `mc-worldgen-config`, `mc-content` | |
| LOD | codec `FORMAT` 8 and `lod_channel::VERSION` 9 (bump together), `SAMPLER_VERSION` 9, client `MESHER_VERSION` 2 | `mc-lod/src/codec.rs`, `mc-net/src/lod_channel.rs`, `mc-core/src/lod_seed.rs`, `client/src/lod_mesh_cache.rs` | A changed version empties the matching cache; a peer on another version is ignored, never kicked. |
| VOX (villagers) | `VERSION` 7, `VILLAGES_VERSION` 5 | `mc-core/src/world/vox/nbt.rs` | `data/mcrs_villages.dat`; a newer file leaves the feature off for that world and is never overwritten. |
| Sidecars | `mcrs/fallbacks.json` `format` 1, `mcrs/backports.json` `format` 1, `custom_art/index.json` `version` 2, `data/mcrs_played.dat` `version` 1 | mc-core, mc-backports, mc-server | |
| Settings store | `rust-extensions.txt` format 2 | `crates/mc-settings/src/file.rs` (`FORMAT_HEADER`) | Only non-default keys are written; a format-1 file is migrated (old file kept as `.old`). |
| Update bundles / suite | `bundle::FORMAT` 1, `suite::FORMAT` 1, download `proto::VERSION` 1 | `crates/mc-update` | ed25519 signed; public key `crates/mc-update/update_pubkey.txt`. |
| Remote manager wire | `MIN_VERSION = MAX_VERSION = 1` | `crates/mc-remote/src/wire.rs` | New ops are additive, announced in `hello` capabilities. |
| Vulkan pipeline cache | magic `MCRSPC01` + shader fingerprint | render-vk | Invalidated when shaders change. |
| Rust | 1.99.1 | `rust-toolchain.toml` | One pin for every machine. |

**How our older worlds keep loading** (`crates/server-and-net.md` 6.3): every file versions itself and readers accept
lower versions; a *newer* file is left alone (its feature stays off for that world) and never overwritten; an
unreadable file is never replaced and an undecodable one is kept as `.corrupt`; a missing sidecar means "feature never
used". `level.dat` carries `mcrsBuild` / `mcrsBuildCommit`; opening a world from a newer build warns and refuses only
with `refuse-newer-world=true`. Tests: `crates/mc-server/tests/old_world_versions.rs`, `old_server_folder.rs`,
`singleplayer_migrated.rs`.

## 9. Ids

Vanilla 1.6.4 uses blocks 0..173 and its own item / entity ids. Our additions use fixed reserved ranges (from
[crates/media-and-content.md](crates/media-and-content.md)): backports blocks 200-231 and items 2300-2399, Custom Art
blocks 232-239 and items 2400-2419, the Sonar block 240; other features add theirs in `mc-core` tables (unverified that
this list is complete; grep `fallback.rs`). **Every new block, item, entity or block-entity kind needs a row in
`crates/mc-core/src/fallback.rs` in the same commit** (the stand-in an older client sees); tests and exhaustive matches
fail otherwise. Then bump `COMPAT`.

## 10. On disk

- **World folder** = vanilla Anvil (`level.dat`, `region/*.mca`, `DIM-1`, `DIM1`, `players/`, `data/`) plus our sidecars:
  `mcrs/` (fallbacks, backports), `worldgen/` (config versions, frontier, blend, bounds), `content/` (packs, lock),
  `custom_art/` (content-addressed blobs), `lod/` (server LOD store), `data/mcrs_*.dat`. Table:
  [crates/server-and-net.md](crates/server-and-net.md) 6.3.
- **Server folder** (`--files`): `server.properties`, `ops.txt`, `white-list.txt`, bans, `server.log`, `crash-reports/`,
  `updates/`, `packs/`, and extension parameter files (`villagers.properties`, `mob-difficulty.properties`,
  `enchanting-rework.properties`, `bedrock-tnt.properties`) created only when their switch is on.
- **Game folder** (client `--gameDir`): `options.txt` (vanilla), `rust-extensions.txt` (all our settings), `saves/`,
  `resourcepacks/`, `screenshots/`, `flight-recorder/`, `lodcache/`, `packs/`, logs. An installed suite keeps user data in
  `<install>\data` when `install-info.json` sits next to the exe (worlds in `data\client-rust\saves`), else `<root>\run`.
  [crates/launcher-installer-update.md](crates/launcher-installer-update.md) "The user's data folder".

## 11. Determinism and verification hooks

- Java semantics are ported in `mc-jvm` (`java.util.Random`, `StrictMath`, `HashMap` iteration order, modified UTF-8,
  float rules); ported code uses explicit `wrapping_*` arithmetic, and the `dev` / `checked` profiles run with overflow
  checks so a stray `+` that overflows is caught. Conventions: `docs/ref/CONVENTIONS.md`.
- Differential tests read goldens recorded from the original jars (`crates/mc-golden`); the screenshot oracle compares
  frames. Unported vanilla paths `panic!` with a not-ported message rather than guess (`docs/NOT_PORTED.md`, generated by
  `np_triage.py`). See [PARITY.md](PARITY.md).
- Worldgen output is pinned per preset and seed (`tests/data/worldgen_frozen.txt`) and checked across platforms
  (`det_check.py`: Linux vs cross-built Windows).

## 12. Where to change what

| I want to ... | Start in |
|---|---|
| change vanilla game logic (only for a parity bug) | [crates/mc-core.md](crates/mc-core.md), [PARITY.md](PARITY.md) |
| add a gameplay extension (server side) | [EXTENSIONS.md](EXTENSIONS.md), [crates/mc-core.md](crates/mc-core.md) 11, [crates/server-and-net.md](crates/server-and-net.md) 11 |
| add a packet or a plugin channel | [crates/server-and-net.md](crates/server-and-net.md) 11 |
| add a graphics option or a screen | [crates/client-and-render.md](crates/client-and-render.md) 11 |
| work on distant terrain | [crates/lod.md](crates/lod.md) |
| world generation, presets, Studio pages | [crates/worldgen-and-studio.md](crates/worldgen-and-studio.md) |
| voice, custom art, content packs, backports, fallbacks | [crates/media-and-content.md](crates/media-and-content.md) |
| Server Manager, Linux agent, remote ops | [crates/hosting-and-remote.md](crates/hosting-and-remote.md) |
| launcher, installer, updates, packaging | [crates/launcher-installer-update.md](crates/launcher-installer-update.md) |
| tests, oracle probes, screenshots, land, VMs | [crates/tooling-and-oracle.md](crates/tooling-and-oracle.md), [BUILD-AND-RUN.md](BUILD-AND-RUN.md) |
