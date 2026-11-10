# REPLAY: record sessions, play them back with a free camera, edit and export (QUEUE row REPLAY)

User roadmap 2026-11-03: "replay mod + editor app", ReplayMod in spirit. Client-side: the client records what the server sent (our
protocol, decrypted, as read) plus its own player's state, and plays it back through the normal client code with a free camera, speed
control, a timeline with markers, then camera paths and video export. No server change. With recording off nothing is copied or written.

## 1. What the player gets

- **Record.** With `replay_record` on, every game (single player and servers) is recorded from the login to the disconnect into
  `<game dir>/replays/<date>_<world or server>.mcrr`. A small red dot in a HUD corner while recording (option). A marker key drops a named
  marker on the timeline.
- **Replay Viewer.** Title screen "Replays" button (the slot of the hidden Realms button): a list (name, world / server, date, length,
  size; rename, delete, open folder). Open = the world as it was, with:
  - a free camera (fly through blocks, mouse look, wheel = fly speed), or the recorded player's eyes (POV), or "follow entity";
  - pause (Space), speed 0.1x .. 8x, skip +-5 s / +-30 s, jump to marker; a timeline bar with the time, markers and the playhead (click
    or drag to seek); the HUD of the game hidden (chat kept, option);
  - Esc menu: back to replay list, editor, export.
- **Editor (in game).** Camera keyframes (place, look, roll, FOV) on the timeline, time keyframes (speed ramps), path preview, in / out
  points; save a trimmed copy.
- **Export.** Render the path to a video at a fixed frame rate (PNG sequence, or MP4 through ffmpeg, D5).

## 2. Ideas taken from ReplayMod (ideas only, no code)

ReplayMod (CrushedPixel / johni0702), as publicly documented: records the server-to-client packets with a millisecond timestamp into
a zip (`.mcpr`: the packet stream, `metaData.json`, markers, keyframe paths), adds packets for the recording player (it is not in its own
packet stream: a spawn plus movement packets made from the client's player), plays back by feeding the stream into a fake connection so
the normal client code builds the world; the camera is a client-only entity; backward seeks restart from the start and fast-forward
("Quick Mode" precomputes entity positions for instant seeks); camera paths are position / time keyframes with Catmull-Rom or linear
interpolation; rendering runs with a fixed time step and pipes frames to ffmpeg; the "Replay Editor" trims and joins files by squashing
the packets before the cut into the state they leave. We take the same architecture, adapted to our client (tick-stamped stream, our
`Connection` / `Remote` code, our channels).

## 3. Design

### 3.1 The architecture: a recorded connection
The client's world is built only from packets (`net_client::Remote::apply`, `apply_chunk_slot`), also in single player (the integrated
server's `MemoryPipe`, in the clear). So:
- **Record** = keep every packet the `Connection` parsed, with the client tick it was taken at, plus one "own state" record per tick.
- **Play** = a `Connection` whose transport is the file: it releases the recorded bytes as the playback clock reaches their tick, drops
  everything the client sends, and the unchanged `Remote` + `Game` remote path build the world, entities, weather, chat, sounds,
  particles, block breaking, signs, maps, custom art, Deep sections, as they did live.

### 3.2 Recording (tap points)
- **Bytes**: `crates/client/src/net_client/conn.rs`, `Parser::parse` has each packet's plaintext bytes (`self.rbuf[self.rpos..self.rpos +
  used]`, after decryption, before typing) and each chunk packet's body (`Parsed::Chunk.body`). With recording on, `Parsed::Packet` gets
  `rec: Option<Vec<u8>>` (a copy of the bytes; the typed path never keeps them otherwise) and the chunk body is cloned before it goes to
  the decoder. `Item::Raw` / `Item::Chunk` carry it up to `Remote::fetch` (`net_client/mod.rs` ~1132), which hands `(tick, bytes)` to
  the recorder in stream order. The parser's flag is a new `Job::Record(bool)` so the decoder thread learns it in order.
- Not recorded: keep-alives (packet 0, answered inside `Connection`), the login handshake before packet 1 (2, 252, 253: the replay starts
  at `Login`), anything the client sends.
- **Tick stamp**: a counter in the recorder incremented by `Remote::tick` (one per client tick). Chunk packets fetched by `pump_chunks`
  between ticks get the current count. Playback releases records by this count, so ordering is exact and timing is within a tick.
- **Own state** (the recording player is not in its own stream): after the body's tick (`game/remote.rs::tick_remote`, after
  `tick_remote_body`), one `Own` record: x, y, z (f64), yaw, pitch, head yaw, body yaw (f32), on ground, sneaking, sprinting, swing started
  this tick, using an item, sleeping, riding entity id, held item (id, damage, enchanted glint), armor (4 ids, written only on change),
  health (for the death), dimension. ~40 bytes / tick, ~0.8 KB/s.
- **Markers**: `key.replayMarker` writes a `Marker` record (name defaults to "Marker n"; renamed in the viewer).
- **Writer**: a thread (`mc-replay::Writer`) takes records over a channel, packs them into blocks of 64 KiB (or 5 s, whichever first),
  deflates each (flate2, already in the lock file via mc-core), appends. A crash loses at most the last 5 s. The footer (block index,
  duration, markers) is written on close; a file without one is still readable (scan).
- **Size** (estimate; confirm in slice 2): chunk packets dominate when moving (zlib already, deflate gains little): 1-4 MB per minute
  while exploring, under 0.5 MB per minute standing in a base. `replay_warn_gb` warns in the list when the folder passes it; nothing is
  deleted automatically.

### 3.3 File format `.mcrr` (crate `crates/mc-replay`, pure, no client deps)

```
header   "MCRR" | u16 format=1 | u32 compat (mc_update::COMPAT at record time) | u32 meta_len | meta JSON (utf-8)
blocks   repeated: u32 packed_len | u32 raw_len | u32 first_tick | deflate(records)
footer   index: u32 count, then (u64 offset, u32 first_tick) each | u32 duration_ticks | u64 index_offset | "MCRE"
record   varint tick_delta | u8 kind | varint len | payload
  kind 0 Packet  payload = packet id + body, exactly as parsed (chunk packets 51 / 56 too)
  kind 1 Own     payload = own-state v1 (3.2), little endian, fixed layout + optional armor tail
  kind 2 Marker  payload = u16 len + utf-8 name
  kind 3 Note    payload = utf-8 (client-side events worth seeing in the timeline: "joined", "died", "dimension -1")
meta JSON {name, world, server, player, entity_id, started_utc, client_version, compat, view_distance, proto2: bool, duration_ticks}
```
Side file `<name>.mcrr.json`: markers' names, the editor's keyframes, in / out points (edited without rewriting the stream).

Version policy: a file whose `compat` differs from the client's is refused with a clear message (D6), unless a converter is listed for
that pair (none in v1). Packet ids we add later keep old files valid as long as old packets parse the same.

### 3.4 Playback
- **Transport**: `conn.rs` `Transport::Replay(ReplaySource)`. `fill()` asks the source for the records up to the playback tick and submits
  their bytes as `Job::Bytes` (the normal parser, so the typed decoder thread and the chunk decoder work unchanged); `send` / `flush`
  drop; `closed` = "End of replay" at the end of the stream (the viewer turns it into "replay ended", not a disconnect screen).
- **Start**: `Remote::replay(source, settings)` = `Remote::start(conn, Phase::WaitLogin, "replay", 0, player, settings)` with the resets
  `Remote::new` does for a network server (backports, custom art flags) so the recorded channels set them again.
- **The recording player**: the source rewrites the `Login` packet's entity id to a reserved id (`i32::MAX - 7`), so `own_id` is no longer
  the recorded player; then the recorded player's entity id is a normal remote entity: the source synthesizes `NamedEntitySpawn` (20) at the
  first `Own` record and after each respawn / dimension change, and per tick `EntityTeleport` (34, fixed point), `EntityHeadRotation` (35),
  `Animation` (18) on a swing, `EntityEquipment` (5) on a change, `EntityMetadata` (40) flags (sneak, sprint, use) on a change. The entity
  interpolation then draws them like any player. Packets the server sent about the own id (status 2 / 3, metadata, velocity, effects)
  now reach that entity.
- **Own-only packets** neutralised on playback (the camera is not the recorded player): 13 (position + look: dropped), 8 (health: dropped,
  so no death screen), 43 (XP), 100-106 (windows), 200 (stats), 202 (abilities), 70 reason 3 (game mode; reasons 1 / 2 rain kept), 16
  (held slot), 133 (sign editor), 9 (respawn: kept for the dimension change, its game mode forced to spectator), 255 (kick: the end).
- **Channels on playback** (`Remote::apply` 250 arm): the answers they send are dropped. To audit in slice 3 with the equivalence test:
  `MCRS|Proto2` (bounds set on receipt: fine; the playback ignores `proto2_off`), `MCRS|Chunks` (pace acks: dropped, fine), `MCRS|Art` /
  disc / painting downloads (data packets are in the stream; files already in the art disk cache show; missing ones show the placeholder),
  `MCRS|Content` (packs are recorded data), `MCRS|Ench`, `MCRS|Ext`, `MCRS|Spec`, `MCRS|Sugg` (unused), `MCRS|Far` (recorded: the far
  ring shows), `MCRS|Lod` (not recorded, D4), voice (UDP, not recorded, D3).
- **Camera**: the local body exists (the game code expects one) in spectator mode (`apply_mode(SPECTATOR)`: no clip, flying, touches
  nothing, sends nothing: the transport drops it anyway). Slice 3 moves it with the normal spectator flight at 1x. Slice 4 detaches it: the
  camera moves per frame by real time (fly speed, mouse), so it is independent of the replay clock.
- **Clock** (slice 4): `TickTimer.tps = 20 * speed` (`timer.rs`): the whole client world (entities, particles, sky, block cracks) runs at
  the replay speed with the one partial tick everybody already uses; pause = no ticks, partial frozen; the camera, being per frame, keeps
  moving. Sounds: muted while paused and during seeks, normal pitch otherwise (D7).
- **Game tick on playback**: `Game::tick_replay` runs the world half of `tick_remote` (weather, global entities, items, pistons, the
  connection, `tickChunks`, entity ticks, random displays, particles) and none of the player half (input, clicks, menus, body, sends).
  Slice 3 first extracts that world half into one function both call (a behaviour-identical refactor: the existing remote tests are its
  gate).

### 3.5 Seeking (slice 5)
- Forward: fast-forward. Run `tick_replay` back to back without rendering, with the chunk budgets lifted (`begin_frame(Duration::MAX)`,
  `set_chunk_cap(u32::MAX)`), sound and particle events dropped, until the target tick; a progress overlay if it takes over 0.3 s. Section
  meshing happens only when drawing, so skipped minutes cost the packet application and entity ticks only.
- Backward: leave the world, rebuild it from the start (a new `Remote::replay`), fast-forward to the target. Estimate: 1 hour = 72 000
  ticks, 10-40 s on a laptop; good enough for v1.
- Later (RP-9): snapshots every 60 s while fast-forwarding (the client world's chunks and the entity table, synthesized as packets, held
  in memory up to a budget) to make backward seeks a few seconds at most.

### 3.6 Editor and export (slices 7-8)
- Keyframes in the side file: camera `{tick, x, y, z, yaw, pitch, roll, fov}`; time `{video_ms, tick}`. Position by centripetal
  Catmull-Rom, angles unwrapped then Catmull-Rom, roll and FOV linear; preview plays the path in the viewer.
- Trim: in / out points. The output file = a synthesized snapshot of the state at the in point (chunks, entities with their state, time,
  weather, scoreboard, player list; the same code as RP-9's snapshots and a mid-session recording start) + the records from in to out.
- Export: fixed-step rendering: each frame sets replay time = time keyframes(frame / fps) and the camera = path(frame / fps), waits until
  the mesh queue is empty for the visible sections (so no frame shows holes), renders off screen at the chosen resolution, reads it back
  (the screenshot path `hotkeys::take_screenshot`; the Vulkan side copies the offscreen image to a host buffer), writes PNGs or pipes RGBA
  to ffmpeg (D5). Runs slower than real time; the window shows a progress screen.

### 3.7 Settings (registry rows, `crates/mc-settings/src/registry.rs`; page "Replays" under Interface)

| key | kind | default | notes |
|---|---|---|---|
| `replay_record` | choice off / single player / servers / always, Live (takes effect at the next join) | D1 | |
| `replay_rec_dot` | toggle | on | the red recording dot |
| `replay_warn_gb` | slider 1..200 | 20 | list warning only |
| `replay_menu` | toggle | on | the title-screen Replays button (off = the vanilla title screen) |
| `key.replayMarker` | key binding (index 23) | unbound until recording is on? D2 | |

Playback keys are fixed in the viewer (shown in its help line): Space, arrows, +/-, M (marker), P (POV), K (keyframe), H (hide UI).
No server setting: recording is client-side (D8 asks whether servers may forbid it).

## 4. Files

New:
- `crates/mc-replay/` (lib): `format.rs` (header, meta, records, varints), `writer.rs` (thread, blocks, footer), `reader.rs` (index, scan
  recovery, `records_until(tick)`, restart), `own.rs` (own-state codec), `keyframes.rs` (side file, interpolation), tests.
- `crates/client/src/replay/mod.rs` (state in `Game`: `Recording` / `Viewing`), `record.rs` (the recorder: tick counter, own records,
  markers), `source.rs` (`ReplaySource`: id rewrite, own-packet filter, synthesized packets), `viewer.rs` (clock, camera, keys, seek),
  `hud.rs` (timeline, dot), `list_screen.rs` (Replays list), `editor.rs`, `export.rs`.

Changed:
- `crates/client/src/net_client/conn.rs`: `Parsed::Packet.rec`, `Job::Record`, chunk body clone, `Transport::Replay`, `Connection::replay`.
- `crates/client/src/net_client/mod.rs`: `Remote::replay`, recorder hand-off in `fetch`, tick count in `tick`, playback guards in `apply`
  (the own-only packet list, 9's game mode), `Remote::recorder: Option<Recorder>`.
- `crates/client/src/game/remote.rs`: the world half of `tick_remote` extracted; `tick_replay`; own record after `tick_remote_body`.
- `crates/client/src/game.rs`, `main.rs`: entering / leaving the viewer, per-frame camera, HUD hide, export loop.
- `crates/client/src/title.rs` (Replays button), `options.rs` (marker key), `timer.rs` (speed, pause).
- `Cargo.toml` (workspace member `mc-replay`; `flate2` for it).

## 5. Slices (each lands with tests; `preland.py --quick`)

| # | Slice | Size | Tests |
|---|---|---|---|
| RP-1 | `mc-replay` format, writer thread, reader with index + scan recovery, own-state codec | S-M | round trip of 100 k records; a file cut at any byte reads up to its last whole block; index seek finds the block of a tick; meta round trip |
| RP-2 | Recording in the client: parser tap, recorder, own records, markers, `replay_record`, REC dot | M | integrated live game (the `live_game` helpers of `net_client/mod.rs` tests) records 200 ticks: packet counts in the file = `packets_in` minus keep-alives, in order, ticks non-decreasing; recording off = no copies (parser flag false), no file; SP and a TCP server both record |
| RP-3 | Playback at 1x: `Transport::Replay`, `Remote::replay`, id rewrite + synthesized player, own-only filter, world-half extraction, `tick_replay`, Replays list screen, spectator camera | M-L | **equivalence**: record a scripted integrated game (walk, break and place blocks, a mob dies, rain starts, a chest opens, a sign is written, a dimension change), then play the file into a fresh client: at the last tick the client world's chunk hashes, the entity table (ids, kinds, positions within 1/32), time, weather and the chat lines equal the live client's; the recorded player is drawn as a player entity; no packet is sent; channel audit table filled |
| RP-4 | Viewer: clock (speed, pause), per-frame free camera, timeline HUD, markers, keys, sounds | M | clock: at speed 2 the replay advances 40 ticks per real second (fake time source); pause holds the tick; camera moves while paused |
| RP-5 | Seeking: fast-forward and restart + fast-forward; progress overlay | M | seeking to t equals linear playback to t (same equivalence checks); a seek back then forward ends in the same state |
| RP-6 | POV and follow-entity camera | S | the POV camera equals the recorded `Own` states (interpolated) |
| RP-7 | Editor: keyframes, path preview, side file | M | interpolation unit tests (passes through keyframes, C1 at joins, angle unwrap); side file round trip |
| RP-8 | Export: fixed-step render, mesh-complete wait, PNG / ffmpeg | M | a 2 s export writes 2 * fps frames of the asked size; frames are the same across two runs (fixed step; compare hashes on lavapipe) |
| RP-9 | Snapshots: synthesized state packets (chunks via a client-side encoder of packets 51 / 56, entities, time, weather, players, scoreboard); fast backward seeks, trim, and starting a recording mid-session | L | a snapshot played into a fresh client reproduces the snapshotted client state (same checks as RP-3); trimmed file equals the original from the in point |

RP-1..RP-5 is the useful product (record, watch, scrub). RP-6..RP-9 by the user's priority.

## 6. Risks

- **Playback side effects**: code on the packet path that assumes a live server (answers awaited, timers that kick, the own-player
  handlers) misbehaves: the own-only list and the channel audit (RP-3) cover the known ones; the equivalence test catches world drift.
- **Determinism of the client world**: client-side randomness (particles, the client mob ticks, `Remote.random`) differs on playback; the
  equivalence test compares state the server drives, not particles.
- **Protocol churn**: every COMPAT bump makes older replays unreadable (D6). Packets whose layout changes without a COMPAT bump would
  misparse silently: the reader checks every record parses to its exact length and stops with a message at the first one that does not.
- **Disk and CPU while recording**: one copy of each packet and deflate on a thread; chunk-heavy exploring is the worst case (1-4 MB/min).
- **Seek time on long recordings** (restart + fast-forward); RP-9 fixes it.
- **The two halves of the tick drifting apart**: the extracted world half is shared by live play and playback, never copied.
- **Privacy**: recordings hold other players' chat and names; files stay local. Voice is not recorded (D3).
- **Export needs complete frames**: rendering must wait for meshes and textures (custom art downloads); a timeout writes the frame anyway
  and logs it.

## 7. Open user decisions (recommendation first)

- **D1 Recording default**: (a) **off; one switch "Record Games" with off / single player / servers / always** (recommended: no disk use
  nobody asked for) / (b) always on, like ReplayMod's default.
- **D2 Marker key**: (a) **unbound** (recommended; viewer has M) / (b) bound to a free key.
- **D3 Voice chat in recordings**: (a) **not recorded** (recommended: privacy, size) / (b) opt-in, own mic only / (c) everyone in range.
- **D4 Distant terrain (LOD) in replays**: (a) **not recorded; LOD off in the viewer** (recommended: large data, LOD is off by default) /
  (b) recorded.
- **D5 Video export format**: (a) **PNG sequence built in, MP4 when an `ffmpeg.exe` is found** (tools folder or PATH; we do not ship it)
  (recommended) / (b) ship an LGPL ffmpeg build in the suite / (c) PNG only.
- **D6 Old replays after a protocol change**: (a) **refuse with a message** (recommended: no converter upkeep) / (b) keep converters.
- **D7 Sound at other speeds**: (a) **normal pitch at any speed, muted when paused / seeking** (recommended) / (b) muted outside 1x /
  (c) pitch follows speed.
- **D8 Servers forbidding recording**: (a) **no** (recommended: our own servers and friends; a client can record anyway) / (b) a server
  setting the client honours.
- **D9 Editor app**: (a) **in game** (the viewer's editor; recommended: it needs the game's renderer and world) / (b) a separate app
  (World Studio tab) for list / trim / join only, with the camera editor still in game.
- **D10 Mid-session start**: (a) **after RP-9** (recommended: needs the snapshot synthesis) / (b) never (record from the join only).

## 8. User decisions (2026-11-10)

- D1 Recording: **off by default, one switch "Record Games"** (off / single player / servers / always). Other decisions: the
  recommendations unless the user changes them.
