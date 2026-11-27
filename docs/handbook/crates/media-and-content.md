# Media and Content: voice chat, custom art, content packs, backports, fallbacks

Part of the project handbook (`docs/handbook/README.md`). Verified against the code at commit ed83f181a on 2026-11-27.

This file covers six pieces that all add player-visible "stuff" through extensions and all travel over the game
connection as `MCRS|*` plugin channels (packet 250). Read [../EXTENSIONS.md](../EXTENSIONS.md) for the settings model
and [../ARCHITECTURE.md](../ARCHITECTURE.md) for the whole picture. Sibling files: [./server-and-net.md](./server-and-net.md),
[./client-and-render.md](./client-and-render.md), [./worldgen-and-studio.md](./worldgen-and-studio.md).

| Piece | Crate(s) | Channel | Setting (default) |
|---|---|---|---|
| VOICE, proximity voice chat | `crates/mc-voice` | `MCRS\|Voice` + UDP + packet 248 | `voice_enabled` (on), server `voice-enabled` (off unless the profile says so) |
| CUSTOM-ART, Easel paintings and Disc Lathe discs | `crates/art-image`, `crates/disc-audio` (+ code in mc-core, mc-net, mc-server, client) | `MCRS\|Art` | `ca_enabled` (on) |
| Content packs `.mcsp` | `crates/mc-content` | `MCRS\|Content` | `content_packs` (on) |
| Backports (modern features) | `crates/mc-backports` (+ `mc-core/src/bp_ext/`) | `MCRS\|Ext` v2 flags | `backports` master + 45 `bp_*` rows (all on) |
| Fallbacks (stand-ins for unknown ids) | `mc-core/src/fallback.rs`, `mc-server/src/fallback_sub.rs` | `MCRS\|Ids` | none, always on |
| Sound categories (small) | `crates/client/src/sound_category.rs` | none | `sound_*` rows (100 %) |

Cargo package names differ from the folder names: `crates/art-image` is package `mc-art-image`, `crates/disc-audio` is
`mc-disc-audio`. The other three keep their folder name.


# 1. VOICE: `crates/mc-voice`
## 1.1 Purpose
Proximity voice chat for our own client and server (not vanilla; plan `docs/extensions/voice/PLAN.md`, user answers of
2026-11-03). Each client captures its microphone, cleans and encodes 20 ms Opus frames and sends them encrypted over UDP
to the game server. The server never decodes audio: a relay thread decides who may hear the speaker and forwards the
frame, re-sealed per listener. Each listener decodes per speaker and plays the voice as a positional stream of the client's
software mixer, under the Voice volume category.

`mc-voice` is the pure part: **no devices and no sockets except `relay` and `link`**. Plain data in, data out, so everything
is unit-tested and the CPU cost per 20 ms frame is measured by a harness. Nothing in the crate records or stores audio
(user answer 9: "never, no code path"). Binaries (both in `crates/mc-voice/src/bin/`):

| Binary | What it does |
|---|---|
| `voice_loopback` (needs feature `audio`) | Whole pipeline without devices or server: a speech-like synthetic signal (or a 16 bit PCM WAV via `--wav`) -> capture chain -> seeded network simulator -> receive chain. Prints a table per loss rate (concealed frames, FEC recoveries, late drops, buffer, mouth-to-ear latency) and the CPU cost of one frame. Flags: `--seconds --loss 0,5,15,30 --seed --wav --out --denoise --agc --bitrate`. |
| `voice_relay_bench [--quick]` | Cost of the transport: ChaCha20-Poly1305 seal/open of a 70-byte payload, then the real relay thread over 127.0.0.1 with P players all talking at 50 frames/s; reports the voice thread's share of one core. |

## 1.2 Where it sits
```
client (crates/client/src/voice/*)                      server (crates/mc-server/src/voice_net.rs)
  cpal mic ring -> Capture -> Link (UDP | TCP fallback) ==UDP==> VoiceHost (thread "voice-relay")
  Link <- Voice frames -> SpeakerStream -> mixer stream <==UDP== route::listeners over a Snapshot
  MCRS|Voice control + packet 248 (TCP) ============ game connection ============ Net::voice_message / voice_tcp_frame
```

Dependencies (`crates/mc-voice/Cargo.toml`): `unsafe-libopus` 0.2 (libopus 1.3.1 transpiled to Rust, no C toolchain),
`nnnoiseless` 0.5 (RNNoise in Rust), `chacha20poly1305` 0.10. Cargo feature `audio` (default) gates the chain: the Opus
codec, RNNoise, `capture`, `stream`, the two crates above. The server depends on it with `default-features = false`
(`crates/mc-server/Cargo.toml`), so the server build has no Opus and no RNNoise. The client uses the full crate. Used by: `crates/client` (engine, mixer, screens), `crates/mc-server` (`voice_net.rs`), `crates/mc-net/src/voice_packet.rs`
(packet 248; mc-net itself does not link mc-voice).

## 1.3 Module map (`crates/mc-voice/src/`)
| File | Holds |
|---|---|
| `lib.rs` | Constants `SAMPLE_RATE` 48000, `FRAME_SAMPLES` 960, `FRAME_MS` 20; `to_db`, `from_db`, `rms_db`. |
| `codec.rs` (audio) | `VoiceEncoder` / `VoiceDecoder` over `unsafe-libopus`: 48 kHz mono, 20 ms, VOIP mode, in-band FEC on, DTX off. `MAX_PACKET` 400. |
| `resample.rs` | Streaming mono resampler (windowed sinc, 128 phases, 16 taps); passes through at 48 kHz. |
| `denoise.rs` (audio) | `Denoiser` (RNNoise, two 480-sample blocks per frame); also gives a speech probability. |
| `agc.rs` | AGC: target -18 dBFS, attack 10 ms, release 500 ms, max +20 dB, holds below -55 dB. |
| `gate.rs` | Push-to-talk (with a release tail) and voice activation (energy VAD with hangover); `Mode::{PushToTalk, Activation}`. |
| `capture.rs` (audio) | `Capture`: the whole transmit chain, one Opus packet per 20 ms while the gate is open. |
| `jitter.rs` | `JitterBuffer` of ONE speaker: ordered by extended seq, adaptive target 40-120 ms (p95 of arrival delay + 1 frame), FEC for a one-frame gap, concealment, resync above 300 ms, `FLAG_END` ends a talk spurt. Driven by the caller's clock. |
| `stream.rs` (audio) | `SpeakerStream` = jitter buffer + decoder; one frame of PCM per 20 ms tick, `FrameKind` (Voice, Recovered, Concealed, ...). |
| `distance.rs` | The distance model (`RangeParams`): conversational range, shout tail, whisper. |
| `filter.rs`, `reverb.rs` | One-pole low-pass per voice; ONE shared small Freeverb-style reverb for the whole mixer. |
| `ring.rs` | Lock-free SPSC ring of f32 (samples stored as `AtomicU32`), mic callback -> voice thread -> mixer callback. |
| `wire.rs` | The AEAD datagram (`Session`, `ReplayWindow`, `Kind`, flags). |
| `control.rs` | `MCRS|Voice` messages (`Hello`, `Ready`, `Transport`, `State`, `Group*`, `PlayerStates`, `Notice`). |
| `route.rs` | `Place`, `Snapshot`, `Ranges`, `listeners()`: who hears whom. Pure data. |
| `group.rs` | `Groups`: the server's group table (normal / isolated, password, rate-limited wrong tries). |
| `relay.rs` (+ `relay/tests.rs`) | `VoiceHost`: the server's relay thread and its UDP socket. |
| `link.rs` | `Link`: the client's UDP socket, pings, and the automatic TCP fallback state machine. Time is passed in (`now_ms`). |
| `netsim.rs` | Seeded network simulator: delay, jitter, loss, Gilbert-Elliott bursts, reorder, duplicates, bandwidth cap. |
| `synth.rs` | Speech-like test signal. |

Outside the crate: packet 248 `crates/mc-net/src/voice_packet.rs`; server `crates/mc-server/src/voice_net.rs` (893 lines);
client `crates/client/src/voice/` (`mod.rs` API and keys, `engine.rs` voice thread, `mic.rs` cpal input, `net.rs` bridge to
the connection, `screen.rs` the Voice Chat screen, `players.rs` per-player volume/mute file, `icons.rs` head and HUD icons);
mixer streaming sources in `crates/client/src/sound_mixer.rs` (`StreamParams { gain, pos, range }`); settings rows in
`crates/mc-settings/src/registry.rs` (grep `voice`).

## 1.4 Main types and data flow
**Transmit (client).** cpal input callback pushes mono f32 into a `Ring` -> the voice thread every 20 ms drains it into
`Capture::next_frame` (resample to 48 kHz, input gain, level, optional RNNoise, gate, optional AGC, Opus) -> `Link::send_mic`
seals a `Mic` datagram (`[seq u32][flags u8][opus]`) -> UDP, or, on the fallback, `Link::take_tcp_out` queues a
packet-248 body that the connection writes. In push-to-talk mode the mic stream stays open but frames are dropped before
encoding unless the key is held; RNNoise sleeps until the key goes down.

**Route (server).** The relay thread authenticates every datagram by its tag, learns the client's address (first valid
datagram binds, a later one from a new address rebinds), answers pings, then forwards each `Mic` frame as a `Voice`
frame (`[speaker eid i32][seq u32][flags][opus]`) to `route::listeners(&Snapshot, speaker, whisper, ranges)`. One AEAD open
plus one seal per forwarded frame (about 1 us each; measured by `voice_relay_bench`). Rules (`route.rs`, `group.rs`):
listener != speaker; speaker alive; same dimension and the listener's head within `max_distance` (the end of the shout
tail); whisper uses the whisper range (8, no tail). Group members hear each other at any distance (any dimension only with
`voice-group-cross-dimension`); an out-of-range group listener gets the frame flagged `FLAG_GROUP` (played centred). An
isolated group hears and is heard by its members only. Whispers never reach the group. Spectators and op mutes are not
routed specially (audit item 5 in `docs/decisions/pending/voice-audit.md`; `/voice` op commands are not in the code, see 1.9).

**Receive (client).** `Link` yields `VoiceIn` frames -> one `SpeakerStream` per speaker entity id (jitter buffer + Opus
decoder) -> 20 ms PCM into a streaming voice of the mixer, positioned each frame at the speaker's interpolated entity
position. Gain = Master x Voice category x per-player volume (0-200 %) x distance model. Far voices get a low-pass
(cutoff 12 kHz -> 900 Hz, log scale) and a reverb send; the distance model:

- conversational range (default 48, tunable 8-64): linear fall from 1 to edge gain 0.2 (-14 dB), clean;
- shout tail (default end 112, tunable 96-128; capped to the entity tracking range `view*16-16` when the relay starts): gain
  `edge * (1 - t)^2` to 0, low-pass and reverb growing;
- whisper: 8 blocks, linear to 0, no tail.

**Control channel `MCRS|Voice`** (`control.rs`, `VERSION` 1, big endian, at most 1024 bytes). Types: 1 `Hello`
S2C (`udp port u16, session u32, key 32 B, range, shout range, whisper range, max bitrate`, plus groups flag), 2 `Ready` C2S,
3 `Transport` C2S (1 = audio over TCP), 4 `State` C2S (voice off), 5/6/7 `GroupCreate/Join/Leave` C2S, 8 `PlayerStates`
S2C (up to 40 per message), 9 `Group` S2C, 10 `Notice` S2C (a new code 8 `TooFast` was added without a COMPAT bump:
old clients ignore unknown codes).

**Transport fallback** (`link.rs`): connecting pings every 250 ms; no authenticated pong within 3 s -> TCP; on UDP a ping
per second, fallback when over half of the last 10 s of pings are unanswered or 5 s of silence; on TCP it retries UDP every
60 s. Every change queues a `Transport` message so the server routes this client's audio the same way.

## 1.5 Threading and timing
- **Client**: the cpal input callback only pushes into a ring (`mic.rs`, its own thread because the stream is not `Send`).
  One **voice thread** (`engine.rs`, name `"voice"`, wrapped in `supervise`: panic caught, state cleared, restarted up to
  3 times with 1 s waits, then voice stays off) runs every ~20 ms. Microphone opens and device probes run on one-job
  helper threads (`voice-bg`), never two opens at once, with backoff; closing happens on `voice-close`. The game thread
  only hands over settings, key state, volumes and speaker places once a frame (`voice::frame`). **Nothing audio-related
  runs on the render thread.** The only shared state is `net::BRIDGE` (one `Mutex`: Hello, outgoing control/TCP frames,
  incoming packet-248 frames, group/roster state); TCP frames are taken out before parsing.
- **Server**: the relay is a thread of its own (`"voice-relay"`) that owns the UDP socket and never runs game code. The
  tick thread publishes a `Snapshot` (players: conn, entity id, dim, head position = feet + 1.62, alive, group, isolated)
  once per tick via `VoiceHost::publish` (an `Arc` swap, `Net::voice_publish`, called from `crates/mc-server/src/lib.rs`
  around line 2600). Server perf is judged by tick-thread instructions, so keep this off the tick thread.
- Time in `link`, `jitter`, `group` is always passed in as a millisecond value so tests need no sleeping.
- No determinism requirement against the oracle: voice is an extension, outside the vanilla parity lane.

## 1.6 Files, formats, versions
- **Datagram** (`wire.rs`, `VERSION` 1): `[0x56 'V'][ver][type][session u32][counter u64][ChaCha20-Poly1305(payload)+16 B tag]`.
  Types `Ping 1, Pong 2, Mic 3, Voice 4`. Nonce = direction bit (0 client->server, 1 server->client) + 3 zero bytes + counter; the
  header is the AAD. 64-entry replay window per direction that moves only after the tag verified. Max datagram 1200,
  max Opus payload 1000. Flags: bit 0 `FLAG_END`, bit 1 `FLAG_WHISPER` (set by the speaker's client), bit 2 `FLAG_GROUP`
  (set by the server only; a client's bit 2 is cleared by the relay).
- **Keys**: a random 32-byte key and u32 session id are made per connection on the voice REGISTER and sent only in the
  `Hello` over the already encrypted game connection. They die with the connection. Identity is the game connection
  (offline accounts, hard rule 1): whoever holds the TCP session of player X speaks as X. Relay encryption, not end to end.
- **Packet 248 `VoiceFrame`** (`mc-net/src/voice_packet.rs`): `[speaker i32][seq u32][flags u8][len u16][opus]`, not sealed
  again; used only after negotiation. Client->server the speaker field is ignored.
- **`voice-players.json`** in the game directory (`client/src/voice/players.rs`): per-player volume and mute by name; a
  listener's own choices never leave the client.
- **COMPAT**: V2 added packet 248 and bumped `mc_update::COMPAT` (now 56 in `crates/mc-update/src/lib.rs`); V4 (groups) bumped it to
  14. The channel itself is opt-in and versioned by its first byte. A vanilla client never lists `MCRS|Voice`, so it gets nothing.

## 1.7 Settings
Client rows (`crates/mc-settings/src/registry.rs`, page "Voice Chat"; all `Live` apply, all `.needs("voice_enabled")`):
`voice_enabled` (on), `voice_mode` (`ptt`), `voice_mic_device`, `voice_activation_db` (-50), `voice_mic_gain` (100), `voice_denoise`
(**off**, user: "not needed"), `voice_agc` (off), `voice_bitrate` (24), `voice_mic_test`, `voice_icons` (on), `voice_hud` (on),
`voice_lan` (off, NextWorld: start the relay when the world is opened to LAN), `sound_voice` (Voice Volume, on the Sounds
page). `voice_editor` is the button that opens the screen. Keys in `GameOptions::keys` (`client/src/voice/mod.rs`):
`key.voice` index 17 (default V; the orbit camera moved to F4 and Inventory Sorting's Deposit to G), `key.voicewhisper`
index 18 and `key.voicescreen` index 19 (both **no default**, shown as "None", Escape unbinds). Server rows (dedicated: `server.properties`, parsed in `crates/mc-server/src/settings.rs` around line 291; the Server Manager page
"Voice Chat"): `voice-enabled` (false when absent: an existing server opens no UDP socket after an update; the Manager writes
`true` into a NEW profile), `voice-port` (0 = the game port's number), `voice-range` 48 (8-64), `voice-shout-range` 112
(96-128), `voice-max-bitrate` 48 kbit/s, `voice-groups` true, `voice-group-cross-dimension` false. The integrated server
(single player opened to LAN) reads the client mirrors `voice_range`, `voice_shout_range`, `voice_max_bitrate`, `voice_groups`,
`voice_group_cross_dimension` through each row's `.integrated("voice-...")` link.

**Vanilla path**: every server entry point in `voice_net.rs` starts with `if self.voice.is_none() { return }`; with voice
off no byte of the game changes, no socket opens. On the client, with `voice_enabled` off or no session and no mic test, the
module opens no microphone, starts no thread and costs one settings lookup per frame.

## 1.8 Entry points
- Server: `Net::start_voice(ip, tcp_port, &VoiceConfig)` (`voice_net.rs`) is called from `crates/mc-server/src/bin/mc_serve.rs`
  (around line 383) and from the integrated server's Open to LAN; REGISTER hook `Net::voice_register`, channel hook
  `Net::voice_message` (called from `handler.rs`), TCP fallback frames `voice_tcp_frame`, per tick `voice_sample` and `voice_publish`.
- Client: `voice::frame(ctx, view, no_screen)` once per drawn frame and `voice::key_event`; `net::on_control` /
  `net::on_tcp_voice` from `net_client`; `voice::end_session`, `voice::release_keys` (on focus loss).
- Library: `mc_voice::relay::VoiceHost::start(bind, RelayConfig)`; `mc_voice::link::Link`; `mc_voice::capture::Capture`.

## 1.9 Invariants and gotchas
- **The server must not decode audio**; the voice relay builds with `default-features = false`. Do not add Opus to the server.
- **Never touch audio from the tick or render thread.** Add work to the voice thread or the relay.
- **No kick for a voice mismatch** (user 2026-11-11). A server with voice off sends nothing; the client shows "not available".
- The Voice slice status in `docs/extensions/voice/PLAN.md`: V1 (pipeline), V2 (transport, relay, first playable), V3 (screen,
  icons, per-player volume), V4 (groups, whisper) are done. **V5 is partly done** (server rows, Manager page, LAN switch); the
  `/voice` op commands and the allowed list from the plan are not in the code (a grep for them in `crates/mc-server` finds nothing;
  treat as open). V6 (underwater low-pass, occlusion, ducking, echo cancellation) is not started (unverified).
- Audit fixes you must not undo: group password tries are keyed by (remote IP, lower-case group name), lock 30 s after 5, doubling
  per further wrong try up to 64 min, kept across reconnects, table capped at 4096 (`group.rs`); packet 250 on `MCRS|Voice` must not be
  logged with its payload (the flight recorder once saved the session key and group passwords); a client creates a speaker stream only
  for a known entity or a group frame and caps open speakers (`engine.rs` `may_open_speaker`); range caps follow the view distance at relay
  start (a later live view-distance change does not move them). Details: `docs/decisions/pending/voice-audit.md`, `voice-fix-1122.md`,
  `voice-manager-fixes.md`.
- A mic that delivers no samples for 2 s is treated as dead and reopened with backoff. The "Default" device is followed (probe every
  5 s); named devices never follow.
- Windows shows the mic-in-use indicator while connected to a voice server (PTT keeps the stream open to avoid clipping).

## 1.10 Tests, how to add, further reading
- **Tests**: Unit tests are inline in every `mc-voice` module (about 140 in all, relay tests included), plus `relay/tests.rs` (relay over real UDP on 127.0.0.1). Server side: 22 tests in `crates/mc-server/src/voice_net.rs` and three integrated-server tests in `integrated.rs` (voice fallback, LAN host, off). Client: `voice/*` unit tests and `net_client/tests/live_apply_tests.rs`. No golden files. Run: `cargo test -p mc-voice --release` (add `--no-default-features` to check the server build), or on a VM `python -I tools/scripts/remote.py test -- --profile release -p mc-voice`. Harnesses: `cargo run --release -p mc-voice --bin voice_loopback`.
- **How to add**: *A new voice control message*: add a `Message` variant and encode/decode in `control.rs` (keep the 1024-byte limit, add a round trip test), handle it server-side in `Net::voice_message` (`voice_net.rs`), client-side in `voice/net.rs` `on_control`, and bump `mc_update::COMPAT` only if an older client would misbehave (unknown messages are ignored by design, so usually not). *A new routing rule*: extend `Place` / `Snapshot` in `route.rs`, fill the field in `voice_sample`, test on synthetic snapshots. *A new voice setting*: registry row in `mc-settings` (`needs("voice_enabled")`), read it in `voice::frame` into `Settings` (`client/src/voice/mod.rs`), pass to the engine; for a server key add the parse in `mc-server/src/settings.rs` and the mirror row.
- **Further reading**: `docs/extensions/voice/PLAN.md` (design, user answers, status), `docs/decisions/archive/2026-11.md` (sections `## voice-v1.md` .. `voice-v4.md`), `docs/decisions/pending/voice-audit.md`, `voice-fix-1122.md`, `voice-manager-fixes.md`.

# 2. CUSTOM-ART: `crates/art-image`, `crates/disc-audio` and the game integration
## 2.1 Purpose
User request 2026-11-03: custom paintings and music discs uploaded to the server and managed in game with placeholder blocks.
Two craftable blocks: the **Easel** (turns a picture into a Custom Painting) and the **Disc Lathe** (turns a sound or video file
into a Custom Disc). The two crates are the **client-side pipelines** that run on the uploader's PC; neither has devices or
network. The server and other clients never see the original file, only the canonical result:

| Crate (package) | Input | Canonical output |
|---|---|---|
| `crates/art-image` (`mc-art-image`) | PNG, JPEG, WebP, GIF (first frame), BMP, up to 8192 x 8192 and 64 MiB | 8-bit RGBA PNG of exactly `w*px` x `h*px` pixels |
| `crates/disc-audio` (`mc-disc-audio`) | Ogg Vorbis, MP3, FLAC, WAV, AAC/M4A, and the first audio track of MP4/M4V/MOV/MKV/WebM (Opus through `unsafe-libopus`), up to 200 MiB audio / 16 GiB video | Ogg Vorbis, 44.1 kHz, mono or stereo, at most the server's longest disc and byte limit |

## 2.2 Where it sits
`mc-art-image` depends on `image` (decoders only) and `png`. `mc-disc-audio` depends on `symphonia`, `ebur128`, `vorbis_rs`
(libvorbis, built by `cc`: needs a C compiler, MSVC on Windows, gcc on the VMs; no CMake), `lewton` and `unsafe-libopus`. Both
are used only by `crates/client` (`custom_painting.rs`, `custom_disc.rs`, `container_screens/easel.rs`, `disc_lathe.rs`,
`sound_mixer.rs`, `sound_stream.rs`). The rest of CUSTOM-ART is spread over four crates:

| Where | What |
|---|---|
| `crates/mc-core/src/custom_art/` (`mod.rs`, `tag.rs`, `strip.rs`) | Ids, the two blocks, three items, recipes, sizes, NBT (`CustomArt` compound), comparator signal, strip routine for vanilla export. |
| `crates/mc-net/src/art_channel.rs` (1340 lines) | The `MCRS|Art` wire format, `VERSION` 3. |
| `crates/mc-net/src/art_client.rs` | `ArtCache`, `ArtClient`: on-disk cache, resumable downloader/uploader state machines over payloads. |
| `crates/mc-server/src/art_*.rs`, `easel_net.rs`, `disc_net.rs` | Store, limits, validation, admin commands, scan, prune, fallbacks, the two windows. |
| `crates/client/src/custom_painting.rs`, `custom_disc.rs`, `my_art*.rs`, `disc_texture.rs`, `custom_art_blocks.rs` | Screens' logic, wall textures, disc playback, "My Art". |

## 2.3 Module map
`crates/art-image/src/lib.rs` (571 lines) and `tests.rs`: `decode`, `load_file`, `render(src, (w, h) blocks, &Options)`, `encode_png`,
`decode_canonical`, `map_palette`. Options: `Fit` (Fill crop with pan/zoom `View`, Letterbox, Stretch), `Filter` (Box area average default,
Nearest), `Palette` (Off, Map, MapDither: Floyd-Steinberg), `Background` (flatten colour or `Clear` cutout at alpha 127.5), `px`
(16 default; 16/32/64 offered). Deterministic: IEEE f64 `+ - * /` only, no libm, integer dither, so the server's sha256 dedup works.

`crates/disc-audio/src/`: `lib.rs` (`process`, `process_range`, `process_file_range`, `analyse_file` -> `Waveform` for the lathe's
display, `decode`, `downmix`, `resample`, `normalise`, `encode_vorbis`, `decode_ogg`, trim helpers `move_start/end/window`),
`demux.rs` (video containers, `Hooks` for progress and cancel), `fit.rs` (`ladder`, `fit_to_size`: re-encode at lower quality, then mono, when
over the byte limit), `tests.rs`, `video_tests.rs`, `tests/data/*.hex` (tiny FLAC and MP3 fixtures as hex).

## 2.4 Main types and data flow
1. **Easel** (block 232, window type 13, `MenuKind::Easel`): the player puts a vanilla Painting (the canvas) and dye in the slots,
   chooses a size from `custom_art::SIZES` (11 shapes from 1x1 to 4x4), picks a file (native picker via `rfd` on a worker thread). The
   client renders (`mc_art_image::render`), `Hello` limits (`ca-max-px`) apply, then `ArtClient::start_upload` sends `Begin` + `UploadChunk`s
   (30 000 B chunks). When the server answers `Result Ok`, the client sends `WritePainting`; `easel_net.rs` `Net::easel_write` checks the open window,
   that the hash is a stored live painting of exactly that size, uses up one Painting and dye, and puts the Custom Painting in the output slot.
2. **Disc Lathe** (block 233, window 14, `MenuKind::DiscLathe`): same shape; the player drags start/end handles over the waveform, "Write" cuts
   that range on the PC (`process_file_range`), uploads, then `WriteDisc` (signal, pattern, two colours, title). `disc_net.rs` writes the Custom Disc.
3. **Download**: a Custom Painting spawns (`AddCustomPainting`), or a disc plays (`PlayDisc`): the client `want`s the hash. The client checks its
   shared cache first (`<game dir>/cache/custom_art/<sha256>.<png|ogg>`, content addressed so two servers share files, 512 MB LRU, every file
   verified on read); on a miss it asks the server (`Want` -> `Chunk`, at most `ca-rate-kbps` per client, a few chunks per tick behind game packets). The wall
   shows the vanilla back (blank canvas) until the picture is decoded; texture name `ca:<hash>` (`Ctx::bind`).
4. **Playback**: `PlayDisc` carries x y z, hash, seconds, `at ms` (a player arriving mid-song joins at the position) and title; the client plays a record stream
   (`sound.rs` `play_custom_record`, windowed streamed decode in `sound_stream.rs`) with the jukebox falloff and the Jukebox slider; `StopDisc` ends it.
5. **Moderation** (ART-MANAGE M1-M5): console `art ...` commands (`art_admin.rs`), per-player limits and bans (`art_limits.rs`), trash with 30-day purge,
   fallbacks (`art_fallback.rs`), uses scan (`art_scan.rs`, `uses.json`), prune (`art_prune.rs`), in-game "My Art" screen (`ListMine` / `MyList` / `DeleteMine`),
   `Revoked` / `Restored` pushes so clients drop cached copies.

**Wire** (`MCRS|Art`, every message `[VERSION u8][kind u8][body]`, big endian, hashes are 32 raw bytes, `MAX_PAYLOAD` 32 000): S2C `Hello` 1, `Result` 2,
`Chunk` 3, `Missing` 4, `Removed` 5, `PlayDisc` 6, `StopDisc` 7, `AddCustomPainting` 8, `Revoked` 9, `Restored` 10, `MyList` 11, `MineResult` 12, `OpenMine` 13;
C2S `Begin` 16, `UploadChunk` 17, `Want` 18 (up to 16 hashes), `WriteDisc` 19, `WritePainting` 20, `ListMine` 21, `DeleteMine` 22, `RestoreMine` 23.
The negotiation is the usual one: the client lists `MCRS|Art` in `REGISTER`; a server with `ca-enabled=false` still answers a `Hello` saying "off"; the painting spawn
no longer rides the channel to unregistered players (`chan_gate.rs`).

**Ids** (`custom_art/mod.rs`): blocks 232 (easel, meta = facing) and 233 (lathe), reserved 232..=239; items 2400 custom painting, 2401 blank disc, 2402 custom disc,
reserved 2400..=2419; window types 13 and 14. These sit beside the backports' 200..=231 / 2300..=2399. The mod/content id allocator must skip them.
**NBT** (`custom_art/tag.rs`): compound `CustomArt` in the stack tag (and on the painting entity): painting `Hash, W, H, Title, Author, Clear`; disc
`Hash, Title, Author, Seconds, Signal (1..=15, the comparator output), LookV (2), Pattern (0..12, the label of one of the twelve vanilla records), ColorA, ColorB`.
All text is cleaned (no control or section-sign characters, 32 chars); a bad tag reads as `None`, never a panic. Pitfall: 1.6.4 writes a slot's NBT only for
damageable items or `getShareTag()`, so all three items share their tag.

## 2.5 Threading
Decoding, downsampling, trimming, normalising and Vorbis encoding run on worker threads of the client (file picker, `load_path`, `request_write`); the game
thread polls `pump`. **The server never decodes the original file**; it validates only the canonical formats on a worker thread (`art_validate.rs`: PNG
size and `IEND` end must be canonical; Ogg decoded with lewton under a sample cap and a 30 s budget; a duration differing from the declared one by over 1 s is
refused). Nothing is validated on the tick thread; results come back through a channel. The store (`art_store.rs`) is owned by the server thread.

## 2.6 Files, formats and versions
- **Server store** per world: `<world>/custom_art/blobs/<hh>/<sha256>.{png,ogg}`, `index.json` (**version 2**: files have `owners`, an older v1 index
  migrates on open), `players.json` (limit overrides, upload bans), `fallbacks.json`, `uses.json` (scan result), `trash/<hh>/`. All JSON is written to a temp
  file and renamed; a file that does not parse is an error and is never overwritten. The sha256 name is the only thing taken from the network and is never joined
  to a path unless it is exactly 64 lowercase hex digits.
- **Client cache**: `<game dir>/cache/custom_art/`; `.part` files survive a lost connection (resume by offset), deleted after 3 days idle.
- `MCRS|Art` `VERSION` is 3; COMPAT bumps came with A2 (13), the lathe (15), the look (18), easel shapes (19), ART-MANAGE (21). Current `mc_update::COMPAT` is 56.
- The block ids 232/233 and the three items have rows in `mc-core/src/fallback.rs` (see section 5): easel -> crafting table, lathe -> jukebox, painting -> vanilla
  painting, discs -> record 13; the Custom Painting entity is a `Marker` (not sent) to a client that lacks it.

## 2.7 Settings (`crates/mc-settings/src/registry.rs`; each also `.integrated("ca-...")` for single player)
`ca_enabled` (WorldRules page, on, NextWorld): off stops recipes, creative entries and serving; blocks and items already in a world stay and keep their properties
(like the backports, no vanilla code path reads the switch). Page CustomArtServer: `ca_uploads` (everyone / ops / nobody), `ca_max_paintings` 100, `ca_paintings_mb` 32,
`ca_max_discs` 20, `ca_discs_mb` 128, `ca_total_mb` 2048, `ca_ops_unlimited` on, `ca_trash_days` 30, `ca_rate_kbps` 512, `ca_max_px` 64, `ca_max_disc_secs` 360.
Page CustomArtFallbacks: `ca_fetch_timeout` 20 s, `ca_fallback_painting` (canvas, placeholder "?", vanilla, image), `ca_fallback_disc` (silent, a vanilla record, sound).
The server parses them in `crates/mc-server/src/settings.rs` (`ca-enabled` is on unless the file says false and is never added to the file). The plan's client
rows `ca_show` and `ca_cache_mb` are **not in the registry**: the cache limit is the constant `DEFAULT_CACHE_BYTES` (512 MB) in `crates/mc-net/src/art_client.rs`, passed to `ArtCache::new` in `net_client/mod.rs`.

## 2.8 Entry points
Server: `Net::open_easel`, `easel_write`, `open_disc_lathe`, `disc_lathe_write`; console command `art` (`art_admin.rs`); `mc_serve --art-scan` (the uses scan, per
the plan). Client: `custom_painting::{pick_file, request_write, pump, wanted, on_ready}`, `custom_disc::{pick_file, load_path, request_write, pump, on_event}`,
`net_client::set_art_cache_dir(&game_dir)` (`main.rs`). Library: `mc_art_image::render`, `mc_disc_audio::process_file_range`.

## 2.9 Invariants and gotchas
- Removal never touches entities or items: a removed hash serves a fallback, so nothing in a chest or far chunk breaks. Nothing is garbage collected automatically
  (items hide in unloaded chunks); "prune" works only from the uses scan and spares anything uploaded less than a grace period ago (default 7 days, never below 1).
- A client that already has a file cached keeps showing it after removal unless the server pushes `Revoked` (it does, at `Hello` and on each removal).
- Dedup upload of the same bytes by a second player makes them a co-owner and charges them (store v2); `WritePainting` / `WriteDisc` accept only the writer's own
  or an op's files (ART-MANAGE).
- Untrusted bytes: only PNG (`png`) and Ogg Vorbis (`lewton`) are decoded outside the uploader's PC, with size/sample/time caps after the sha256 check.
- Discs look like vanilla records: only the label's coloured middle pixels are recoloured (`client/src/disc_texture.rs`), user 2026-11-06.
- The Easel/Lathe screens draw their panels from vanilla's `generic_54.png` (`container_screens/art_panel.rs`), 240 tall.
- Output must be deterministic (same input, same bytes); do not use libm or random state in `art-image`.

## 2.10 Tests, how to add, further reading
- **Tests**: `art-image`: 18 tests in `src/tests.rs` (filters, palette, crop/fit geometry, canonical PNG, hostile headers). `disc-audio`: `src/tests.rs`, `src/video_tests.rs` (generated sine WAV -> pipeline -> lewton: length, rate, peak, loudness). Server live tests (127.0.0.1) in `crates/mc-server/tests/`: `art_live.rs`, `art_commands.rs`, `art_scan.rs`, `ca_easel_net.rs`, `ca_disc_net.rs`; unit tests in `art_net/tests.rs`; client `custom_painting/tests.rs`; channel round trips in `art_channel.rs`. `cargo test -p mc-art-image -p mc-disc-audio --release`; `vorbis_rs` needs a C toolchain (use the Linux VM or MSVC).
- **How to add**: *A new painting size*: add to `SIZES` in `mc-core/src/custom_art/mod.rs`, check `size_allowed` users (placement, `WritePainting`), the Easel size picker, and the hanging-entity centring. *A new art-channel message*: `art_channel.rs` (encode/decode + round trip + truncation tests), server `art_net.rs`, client `art_client.rs`; bump `VERSION` only if an old peer would misparse, and COMPAT when clients must update. *A new limit*: registry row (`CustomArtServer`) with `.integrated(..)`, parse in `settings.rs`, enforce in `art_limits.rs`, show in `Hello` (`art_channel.rs`).
- **Further reading**: `docs/extensions/custom-art/PLAN.md` (design, 10 user answers, slices A1-A8, DISC-LOOK-VANILLA, ART-UI-VANILLA), `MANAGE-PLAN.md` (limits, trash, co-owners, fallbacks, scan), `docs/decisions/pending/art-fix-1122.md`, and in `docs/decisions/archive/2026-11.md` (sections `## custom-art-a1.md`, `custom-art-a2.md`, `lathe-video.md`, `disc-look-vanilla.md`).

# 3. Content packs: `crates/mc-content`
## 3.1 Purpose
A **content pack** is one `.mcsp` file holding what the World Studio makes: world generation (the whole config and custom biomes), entity variants, spawn rules, loot
tables, structures (schematics), entity textures, and biome atmosphere (custom particles and fog volumes). Packs are **data only**; nothing in a pack is ever run.
The crate has **no game dependencies**: the server, the client, the World Studio and the Server Manager all link it. Old `.mcwg` world-gen packs are read as pack format 1.
It builds no binaries.

## 3.2 Where it sits
Depends on `mc-worldgen-config` (canonical JSON, sha256, world gen config/biome registry), `serde`, `serde_json` (float_roundtrip), `zip` (deflate only). Used by `mc-core`
(`worldgen_ext.rs`, `variants.rs`, `loot.rs`, `structure/custom.rs`, `atmos_world.rs`, `world/spawner.rs` ...), `mc-server` (`host.rs`, `content_net.rs`, `worldgen_admin.rs`),
`client` (`content_screen.rs`, `content_import.rs`, `content_entities.rs`, `atmos_client.rs`, `net_client/mod.rs`, `world_load.rs`), `server-manager` (`ui_content*.rs`) and `world-studio`.

## 3.3 Module map (`crates/mc-content/src/`)
| File | Holds |
|---|---|
| `pack.rs` | `.mcsp` format: `ContentPack`, `Manifest`, `Meta`, `Section`, `classify`, `read`, `write_file`, `merge_over`, deterministic zip. `PACK_FORMAT` 2. |
| `world.rs` | The world's `content/` folder: `open`, `open_and_sync`, `add_pack`, `add_pack_merging`, `remove_pack`, `set_enabled`, `move_pack`, `backup`, `restore_latest`, `plan_worldgen`, `WorldContent`. |
| `lock.rs` | `<world>/content/lock.json`: packs in order and the numeric ids per kind (`entity`, `structure`, `loot`), counted up from 1, never reused. `LOCK_FORMAT` 1. |
| `library.rs` | `<game dir>/packs/` (and the old `worldgen-packs/`). |
| `wire.rs` | `MCRS|Content`: `Message`, `ServerOffer`, `ServerSession`, client download state, cache eviction, `OfferLimiter`. |
| `entities.rs`, `loot.rs`, `structures.rs`, `item_names.rs` (+ `item_names_table.rs`), `atmos/` | Typed sections: variants and spawns, loot tables (1231 lines, modern-style pools/conditions/functions; the roll itself is `mc_core::loot`), structure placement JSON, item names, particles/atmosphere (`def`, `blend`, `fog`, `sim`, `presets`, `rng`). |
| `b64.rs` | base64 for pack publish over the remote admin protocol. |
| `tests/` | `content.rs`, `pack_merge.rs`, `atmos.rs`. |

## 3.4 Main types and data flow
**Reading**: `pack::read(bytes)` checks limits (pack 64 MiB, 1024 entries, per-entry caps by `classify`), refuses `../` and absolute names, never extracts to disk,
and keeps unknown sections verbatim with a warning (a newer pack passes unchanged through an older game). Writing is deterministic (sorted entries, fixed timestamps), so
read-then-write gives the same bytes. `manifest.json`: `pack_format` (2 for `.mcsp`; `.mcwg` uses 1), `id` (`a-z 0-9 _`, the content namespace, e.g. `villages_plus:tower`), `name`, `author`, `version`,
`needs`, `content_hash`, `worldgen {config_format, config_hash}`. A pack format newer than 2 is refused with a message.

**Server start**: `host.rs` `load_content` calls `world::open_and_sync(dir)` (reads `content/packs/*.mcsp`, updates `lock.json`), then derives per-feature tables:
`custom_structures_of`, `variants_of`, `loot_of`, `apply_content_worldgen` (the pack's world gen becomes a new world gen config version; chunks already generated keep their
terrain; if several packs carry world gen, the last wins). A world without a `content/` folder gives `None` and no code looks at packs: the vanilla path.

**Join sync** (`wire.rs`, `crates/mc-server/src/content_net.rs`): a Rust client lists `MCRS|Content`; the server sends `Offer` (count, then per pack sha256, size, name);
the client asks `Need` (indices) for the packs its cache lacks; `Chunk` (index, offset, up to 30 000 bytes) arrives 2 per tick per player (about 1.2 MB/s); `Ready` ends it.
A new offer is also sent live when packs change (World Studio publish, ATM-6). Limits: at most 32 MiB of packs offered (a bigger set is not sent; the server logs it),
64 items, 6 offers per 60 s per client (`OfferLimiter`). The client caches by hash under `<game dir>/cache/content/` (256 MiB cap, `evict_cache`), checks each pack against
its hash and reads it before caching. Result: `NetClient::content_packs`, fed into `content_entities::set_packs` and `atmos_client::set_packs`.

## 3.5 Threading and determinism
No threads of its own. The server reads packs at world open and on admin publish (`worldgen_admin.rs`, `ContentPublish`); the sync runs on the connection's tick. Everything is
deterministic by design (hashes cover canonical bytes; the atmosphere simulation in `atmos/sim.rs` is shared by the game and the Studio preview and seeded by `atmos/rng.rs`).

## 3.6 Files, formats, versions
```
<game dir>/packs/                 library       <game dir>/cache/content/   packs a server sent, by hash
<world>/content/packs/10-name.mcsp   applied in file-name order (later wins on the same id)
<world>/content/lock.json            name, id, sha256, version, enabled, pending_restart; the id maps
<world>/content/backups/0001-<reason>/   previous packs + lock; newest 10 kept (MAX_BACKUPS); "Restore previous"
```
At most 64 packs per world (`MAX_PACKS`). Entry layout: `manifest.json`, `worldgen/config.json`, `worldgen/biomes.json`, `worldgen/stamps/<name>.stamp`, `entities/<name>.json`,
`spawns.json`, `loot/<name>.json`, `structures/<name>.json` + `.schematic`, `textures/entity/<name>.png` (at most 256x256), `particles/`, `atmosphere/`, `textures/particle/`, `preview.png`.
The `<name>.mcpart` share format (a biome, structure or loot table exported on its own) lives in `crates/world-studio/src/parts.rs`, not here.

## 3.7 Settings
`content_packs` (registry, "Structures" page, on, NextWorld, `.integrated("content-packs")`). Off: the game ignores every `content` folder and sends nothing. It does nothing
for a world without packs. Variants save `McsVariant` in the mob's NBT; the server tells our clients in synced data slot 30; removing a pack loads such a mob as the plain
base mob (tag kept, so adding the pack back restores the variant).

## 3.8 Entry points
Library: `mc_content::world::open_and_sync(&world_dir)`, `add_pack`, `pack::read`, `wire::ServerOffer::from_content`. Server: `host.rs` (`publish_content_merging`,
`remove_content`), `content_net.rs`. Client: `content_screen.rs` (Create World / Edit World "Content Packs..." screen), `content_import.rs` ("Import from folder...").
Manager: `crates/server-manager/src/ui_content.rs`. Studio: sidebar "Pack" ([./worldgen-and-studio.md](./worldgen-and-studio.md)).

## 3.9 Invariants and gotchas
- **Removing a pack is always safe**: packs only use 1.6.4 blocks and items; what the world built stays; ids in `lock.json` are never reused, so a re-added pack gets its ids back.
- Never extract pack entries to disk by name; the name checks live in `pack.rs`. A newer game's unknown section must be kept, not dropped.
- A pack that changes something a client draws sets `pending_restart` (shows after a restart/rejoin) except where ATM-6 live apply covers it.
- Chests in a schematic keep their items unless the structure JSON names a `loot_table`. Village houses only join the weighted piece pick with their own weight; a world without custom
  houses draws exactly what vanilla draws (parity must not move).
- Total pack bytes offered are capped; do not raise `MAX_TOTAL` without checking the 30 KB chunk pace.

## 3.10 Tests, how to add, further reading
- **Tests**: `crates/mc-content/tests/{content,pack_merge,atmos}.rs` plus inline tests (entities, loot, structures, item names). Server integration: `crates/mc-server/tests/content_host.rs`, `content_live.rs`, `content_existing_world.rs`, `atm6_scene.rs`, `atmos_scene.rs`, `atmos_fog_scene.rs`; `crates/mc-core/tests/loot_tables_exact.rs`, `worldgen_ext.rs`. `cargo test -p mc-content --release`. No golden files.
- **How to add**: 1. Add a `Section` variant and a `classify` rule with a size limit in `pack.rs` (and `from_key`, `label`, `client_facing`). 2. Add a module with parsing and validation (`from_content(&WorldContent)` returning a table plus problems, like `entities.rs`). 3. If it needs an id, allocate through `lock.rs` `id_for(kind, key)`. 4. Consume it in mc-core / the server in `host.rs` next to `variants_of` / `loot_of`; if the client needs it, extend `net_client` handling and `content_entities`-style registry. 5. Add a Studio page and tests (`tests/content.rs`). Update `docs/extensions/studio/CONTENT.md`.
- **Further reading**: `docs/extensions/studio/CONTENT.md` (the user-facing format and every JSON key), `docs/extensions/studio/PLAN.md` (ST-3 to ST-6), `LOOT.md`, `BIOME-ATMOSPHERE-PLAN.md`, `ATM-IMPL.md`, `docs/decisions/archive/2026-11.md` (section `## studio-parts.md`).

# 4. Backports: `crates/mc-backports`
## 4.1 Purpose
User request 2026-10-28: about 29 modern Minecraft features in our 1.6.4, each behind its own setting, **all on by default**. `mc-backports` is **data only** (no game logic, no
binaries) read by the game, the server, the launcher and the tools. The logic lives in `crates/mc-core/src/bp_ext/` (one file per feature: `stonecutter.rs`, `boats.rs`, `fishing.rs`,
`leads.rs`, `blocks.rs`, `vox_blocks.rs`, ...) and `crates/client/src/backport*.rs`. Dependencies: `serde`, `serde_json`; dev: `mc-settings`, `tempfile`.
Used by `mc-core`, `mc-server`, `client`, `launcher` (`extensions_tab.rs`).

## 4.2 Module map (`crates/mc-backports/src/`)
| File | Holds |
|---|---|
| `features.rs` | `Feature` enum (45 variants, the plan's order, never reordered), the `TABLE` of `(Feature, "bp_key", Option<flag bit>)`, `Backports` (a 64-bit set), `MASTER_KEY` `"backports"`, `MASTER_SERVER_KEY` `"bp-master"`, `EXT_VERSION` 2, `MOUNTS_USED_BIT` 26. |
| `ids.rs` | Fixed ids: `BLOCK_RANGE` 200..=231, `ITEM_RANGE` 2300..=2399, per-block constants (`STONECUTTER` 200 ... `PACKED_ICE` 219), `BLOCKS` table (19 defs), enchantments 61 (luck of the sea) and 62 (lure), `WINDOW_STONECUTTER` 12, `STAT_BASE` `0x0B00_0000`, sub-ids of vanilla blocks (sponge 19:1, huge mushrooms 99/100 damage 14/15, coarse dirt 3:1). |
| `stamp.rs` | `<world>/mcrs/backports.json`: the ids a world has used, by name (`{"format":1,"blocks":{"stonecutter":200},"enchantments":{...},"mounts":true}`). `Stamp::record`, `record_mounts`, `check`. `FORMAT` 1, a newer one is refused. |
| `assets.rs` + `assets.tsv` | The manifest of Mojang files the backports need (157 lines) and the status of `vendor-private/backports/`. |

Block ids in use: 200 stonecutter, 201 stained glass, 202 stained glass pane, 203 observer, 204 wither rose, 205 inverted daylight detector, 206-218 VOX workstations and village blocks
(213 unused, 216 bell has no block placed yet), 219 packed ice. Window 12 is the stonecutter. The ids are built-in content: one table, not per world. Custom Art takes 232/233 and the
Sonar 240; see their files.

## 4.3 Features and the client flag bits
`Backports::default()` is **none**: the core, the oracle tests and any code that did not read settings see vanilla 1.6.4. Settings (all on) switch features on;
`Backports::all()` is what a launched game has unless the player switched some off. Each feature is a registry row `bp_<name>` (launcher-only mostly, Apply = NextWorld;
`bp_modern_f3` and `modern_stats_screen` are in game and live). A dedicated server reads the dashed form (`Feature::server_key`, e.g. `bp-ghast-aim`), shown by the Manager's Extensions
tab; the single-player server reads the client file through `.integrated(..)`. Client-only features (`bp_witch_sounds`, `bp_modern_f3`, `bp_beacon_tint`, `bp_jukebox_multi`,
`bp_beacon_tall_beam`) have no bit and `Side::Client`.

A **flag bit** is given to features a client predicts or draws (dig prediction, collision shape, crafting grid result, creative entries). The server announces them in `MCRS|Ext` v2
(`[2][u32 flags]`, `crates/mc-net/src/ext_channel.rs`, `crates/mc-server/src/ext_net.rs`). **A client predicts vanilla for every bit its server did not set**, so a vanilla or older server stays safe.
Bits (never renumbered): 0 mushroom silk, 1 hoe speed, 2 axe ladder, 3 floor buttons, 4 post mounts, 5 pane post, 6 cart stacking, 7 pick NBT, 8 more stats, 9 sponge, 10 fishing, 11 leads,
12 boats, 13 inverted detector, 14 stained glass, 15 wither rose, 16 observer, 17 stonecutter, 18 dye wool, 19 fishing enchants, 20 dust dots, 21 air refill, 22 bed wood, 23 VOX blocks,
24 packed ice, 25 coarse dirt, 26 `MOUNTS_USED_BIT` (not a feature: the world has had a floor/ceiling button or post-mounted lever placed, so those stay flat plates on a client whatever
the switch says). The set type is 64 bits wide; the wire flags are u32, so new bits must stay below 32 or the version must change (`mc_backports::EXT_VERSION` 2, sent as `mc_net::ext_channel::VERSION_2`).
Server-only features (ghast aim, pet death, explosion drops, baby zombies, dispenser jukebox, witch spawn, jukebox automation, dupe guards, hopper bowl...) have no bit.

## 4.4 Threading, files, versions
No threads or I/O beyond `stamp.rs` (retries a transiently locked file up to 4 times, writes atomically). **The world stamp** is the safety net for a later renumbering: the first time
a world stores a backport id it records the names. A new feature that adds ids must call `Stamp::record` where it first stores one. `mc_update::COMPAT` is bumped whenever a new block id or wire
change appears (e.g. packed ice was BP-15, COMPAT 39).

## 4.5 Assets: modern files that are never committed
Backport textures and sounds are Mojang's, so **nothing from a Mojang jar is ever committed**. `crates/mc-backports/assets.tsv` (committed) lists every file with seven tab-separated columns
`dest source version path sha1 fallback setting`. `source` is `jar` (inside a version's client jar), `index` (a sound of the version's asset index), `bedrock` (a file of Mojang's
bedrock-samples repository at the tag in `version`) or `user` (the user's own textures under `vendor-private/textures/`, never pinned, re-copied when changed). `fallback` is what the
game uses when the file is absent: `tint:<colour>:<sprite>`, `sprite:<name>`, `sound:<1.6.4 key>` or `none`.

`python -I tools/scripts/backport_assets.py` (stdlib only; flags `--dry-run`, `--check`, `--pin`, `--find <version> <word>`, `--no-local`) obtains the version jars (1.12.2, 1.13.2, 1.21.7; it reuses a jar the official
launcher left in `%APPDATA%\.minecraft` when the sha1 matches, otherwise downloads from Mojang's own hosts only, sha1-checked) into `vendor-private/mc-jars/`, and copies **only the manifest's files** into
`vendor-private/backports/<dest>` (1.6.4 layout, e.g. `textures/blocks/bp_glass_red.png`, `sound/mob/witch/idle1.ogg`) plus `extracted.json`. The plan's wording was "extracted from the user's own jars";
the tool as built can also fetch them. Packaging: `tools/scripts/package_personal.py` ships exactly the files `extracted.json` lists (each sha1-checked) under `MC-RS/vendor-private/backports/`;
`package_friend.py` never ships them (a test asserts it). In game, `vendor-private/backports/` is a resource root below resource packs; sprites join the atlas only while their setting is on
(keeps the vanilla atlas identical with backports off). The launcher's Backports page shows "Backport assets: N of M found" (`assets::status`). The client finds the folder in `client/src/backport.rs`
(`MC_BACKPORTS`, the jar's `vendor-private/backports`, the game directory, the working directory) and reads `<root>/sound/**.ogg` as a second sound pool.

## 4.6 Invariants and gotchas
- With a switch off, blocks and items a world already has stay and work as far as they do anything; the switch stops only new ones (recipes, creative entries). Vanilla tables are untouched.
- Never reorder `Feature` or reuse a flag bit. Adding a feature means: enum variant, `TABLE` row, bump the two `45`s (the `TABLE` length and `Feature::ALL`), registry row, and (if a client predicts it) a bit.
- A new block id needs its fallback row in the same commit (section 5), or the completeness tests fail.
- The mod / content id allocator must skip 200..=231, 232..=239, 2300..=2419.
- Tests of the formulas cite a reference line from the decompiled modern client kept under `reference/modern/` (never open or commit that folder).

## 4.7 Tests, how to add, further reading
- **Tests**: Inline in each file (`features.rs` 5, `ids.rs` 4, `stamp.rs` 5, `assets.rs` 6); `mc-settings` dev-dependency checks that every `Feature` key has a registry row. Per-feature tests are in `crates/mc-core/src/bp_ext/` and `crates/mc-server/tests/` (`bp10_blocks.rs`, `bp14_keep_placed.rs`, `bp3_pick_nbt.rs`, `bp4_stats.rs`, `bp_stonecutter_net.rs`). `cargo test -p mc-backports --release`; `python -I tools/scripts/test_backport_assets.py`.
- **How to add**: 1. `features.rs`: new `Feature` variant at the end, a `TABLE` row (`"bp_name"`, `Some(bit)` if a client predicts or draws it), update both array lengths. 2. If it adds a block: constant and `BlockDef` in `ids.rs`; in `mc-core` a row in `bp_ext/blocks.rs`; the fallback row in `mc-core/src/fallback.rs` (`BLOCKS` and `ITEMS`); the render row in the client; `Stamp::record` on first store. 3. Registry row `bp_name` in `crates/mc-settings/src/registry.rs` (`.needs("backports")`, `.integrated("bp-name")`, default on). 4. Logic in `crates/mc-core/src/bp_ext/<name>.rs` gated on `Backports`; the client gate reads the announced flags. 5. Assets: add rows to `assets.tsv`, run `backport_assets.py --dry-run`, `--pin` in its own commit. 6. Tests, then bump `mc_update::COMPAT` if the id or wire changed.
- **Further reading**: `docs/extensions/backports/PLAN.md` (design, per-feature tables: 1.6.4 now / modern / design / assets / setting), `ASSETS.md` (fetching and packaging), `bp3-creative-info.md`, `docs/decisions/pending/backports-audit-fixes.md`.

# 5. Block-id fallbacks: stand-ins for ids an older client lacks
Not a crate: `crates/mc-core/src/fallback.rs` (593 lines; `fallback/tests.rs`, `fallback/world_file.rs`), `crates/mc-server/src/fallback_sub.rs` (1101 lines) and `ids_net.rs`,
`crates/mc-net/src/ids_channel.rs`, `crates/client/src/fallback_look.rs`. Spec: `docs/extensions/fallbacks/SPEC.md`; user note: `USER-NOTE.md`.

## 5.1 Purpose
User request 2026-11-13: every new block, item and entity gets a vanilla stand-in so a rolled-back world or an older / vanilla client does not crash. It is **always on, no setting**
(recorded exception to hard rule 3: with vanilla data nothing it does is observable). Three jobs:

1. **Network**: a client that does not know an id is sent the stand-in instead (a stonecutter as stone bricks, an observer as a dispenser). Never a kick (user 2026-11-11).
2. **Simulation**: an id this build lacks (a newer world on an older build) becomes the placeholder `UNKNOWN_BLOCK` / `UNKNOWN_ITEM`: solid, hardness -1, immovable, no drops, ticks, use or block entity, so
   the raw id survives until the newer build returns instead of panicking (`block::by_id(..).expect(..)` used to panic at 61 sites).
3. **Storage**: unknown items, block entities, pending ticks, villager `Vox` records with a newer version are kept verbatim and written back. `<world>/mcrs/fallbacks.json` records this build's rows so an older
   build can show the declared stand-in.

## 5.2 The table (`mc-core/src/fallback.rs`)
`BLOCKS` (22 rows), `ITEMS` (25), `WINDOWS` (12, 13, 14 at `LEGACY_LEVEL`), `entity_fallback` / `mob_fallback` / `be_fallback` (**exhaustive matches, no `_` arm**: a new `Entity`, `MobKind`, `HangingKind` or `BlockEntity`
variant stops compiling until it gets a row). Each row is `(id, key, since, to, meta)`; `Meta` is `Zero`, `Keep`, `Map(fn)` or a 16-value `Table` (from a newer build's world file). **`since` is the
`mc_update::COMPAT` that introduced the id**; a client whose *level* is below `since` is sent `to`. Levels: `VANILLA_LEVEL` 0, `LEGACY_LEVEL` 30 (a Rust client that has the 200-233 ids), `SONAR_LEVEL` 31,
`FLOOR_LEVEL` 32 (the rollback floor). Packed ice (219) has `since` 39. Current stand-ins: 200 -> 98, 201 -> 20, 202 -> 102, 203 -> 23 (dispenser, facing mapped), 204 -> 38, 205 -> 151, 206 and 208 -> 118,
207 -> 54 (chest, same `Chest` block entity), 209 -> 5, 210/211/212/215 -> 58, 214 -> 145, 216 -> 41, 217 -> 85, 218 -> 47, 219 -> 79, 232 -> 58, 233 -> 84, 240 -> 25 (note block). Items follow their block; 2400 -> 321 (painting), 2401 and 2402 -> 2256 (record 13).

Ids with no row: `is_placeholder_block` covers 174..=4095 that `block::by_id` lacks; items 174..=255 and >= 2300 that `item::by_id` lacks. Vanilla gaps (422..2255, 2268..2299) keep vanilla behaviour. `/give` refuses placeholder ids.
A client below the floor is sent a placeholder as bedrock (`PLACEHOLDER_STAND_IN` 7); the client draws a placeholder as a cube with the code-drawn `mcrs_unknown` sprite (dark grey, magenta "?", no asset file;
`fallback_look.rs`, `unknown_sprite()`).

## 5.3 Announcing the level and rewriting (`MCRS|Ids`, `fallback_sub.rs`)
A Rust client sends `MCRS|Ids` `[1 u8][level u32 = its COMPAT]` right after `REGISTER` (`mc-net/src/ids_channel.rs`, `ids_net.rs`). Without it the level is inferred (`client_level`): `MCRS|Ext` and `MCRS|Vox` registered
-> 30; `MCRS|Sonar` -> 31; nothing -> 0 (vanilla). `Net::send_encoded` rewrites the encoded packet for every player whose level is below `sub_ceiling()` (the max of the highest `since` and the floor): block changes (53, 52, 242, 243),
chunks (51, 56, 240: inflate, rewrite id bytes and `Add` nibbles, deflate), block event 54, effect 61, window and slot contents (103, 104), trade list (`MC|TrList`), equipment 5, entity metadata 40, held item 20, falling blocks 23, mob
spawns 24 (stand-in type, or `Marker`: not sent and none of its later packets either), tile updates 132 (kinds with no vanilla packet are not sent), window opening 100 (refused for a window the client lacks). A client at or
above the ceiling gets every byte unchanged, decided by one comparison before any of this runs. The chunks go out before the client's `REGISTER` arrives, so when the level rises the stand-in blocks of held chunks are re-sent
(rate limited: `IDS_RESEND_GAP` 10 ticks, `MAX_IDS_RISES` 8).

## 5.4 Gotchas
- **A new block id, item id, entity kind or block entity adds its row in the same commit.** The guards: `fallback/tests.rs` (every id 174..=4095 that `by_id` knows has a `BLOCKS` row; items likewise; each `to` is vanilla;
  `since <= COMPAT`, checked in `mc-net`) and the exhaustive matches. The row also feeds the strip routines (`stand_in_block` / `stand_in_item`) of Custom Art and the Sonar.
- **Parity hooks**: `fallback::set_oracle_vanilla(true)` is set only by the oracle parity tests (`oracle_chunk`, `oracle_nbtfuzz`) so unknown ids are erased as the original does; `set_older_build(true)` is set only by
  `mc-server/tests/rollback_unknown_ids.rs`. Never set them in game code.
- **The rollback floor**: builds before this code panic on new ids and drop items. The first build with F1-F6 (COMPAT 33, `FLOOR_LEVEL` 32) is the floor; mark it in `docs/BUILDS.md` and the Server Manager warns below it.
- Known limit: a rolled-back server simulates a stand-in as an immovable unknown cube; breaking is refused. Foreign entities are kept but not ticked or shown. LOD messages are not rewritten (a hole in distant terrain, never a crash).
- Vanilla sub-ids (19:1 wet sponge, 99/100:14-15, dirt 3:1), enchantments and statistics have no rows (harmless metadata values).
- Do not rewrite `backports.json` and `fallbacks.json` as one file: older builds refuse a newer `backports.json` format, which must not disable the fallback file.

## 5.5 Tests, how to add, further reading
- **Tests**: `crates/mc-core/src/fallback/tests.rs` and `fallback/world_file/tests.rs`; `crates/mc-server/tests/fallback_f3_net.rs` (per-packet rewrites at levels 0/30/31), `fallback_audit_1115.rs`, and **`rollback_unknown_ids.rs`** (a world with every new id, chests, a Custom Painting, a `Vox` record, unknown entity and tile entity and unknown block ids; an "older build" loads it, ticks 400 times with water and TNT, saves; the new build reloads it byte-equal). Client: `block_renderer::unknown_tests`. `cargo test -p mc-core --release fallback`; `cargo test -p mc-server --release --test rollback_unknown_ids`.
- **How to add**: New block: add the `BlockFallback` row and the `ItemFallback` row (`since` = the COMPAT you are bumping to), the client render row, run `cargo test -p mc-core fallback`. New entity kind: the `entity_fallback` / `mob_fallback` match will not compile until you choose `Vanilla`, `As { kind, mob_type }` or `Marker`. New block entity: `be_fallback`: `Vanilla`, `Keep` or `Drop`. New window type: add it to `WINDOWS`.
- **Further reading**: `docs/extensions/fallbacks/SPEC.md` (survey of what crashed before, contract, F1-F6 as built), `USER-NOTE.md` (the user-facing description).

# 6. Sound categories (briefly)
`crates/client/src/sound_category.rs` (455 lines, EXT-SND) adds the modern game's volume sliders under Options > "Music & Sounds..." (`sound_screen.rs`, 207 lines) on top of vanilla's two (`music`, `sound` in
`options.txt`, unchanged). Registry rows (page `Sounds`): `sound_master`, `sound_music`, `sound_jukebox`, `sound_weather`, `sound_blocks`, `sound_hostile`, `sound_friendly`, `sound_players`, `sound_ambient`, `sound_voice`
(all percent, default 100; env `MC_GFX_SOUND_*`), plus `sound_villager_*` sliders on a Villager Sounds page. Gain = vanilla gain x category level x Master; at 100 % every factor is exactly `1.0f32`, so the gain is vanilla bit for
bit. Levels live in `rust-graphics.txt` (`sound_<category>`), not `options.txt`. `category_of(sound name)` is the table: where 1.6.4 reuses a name for several sources the commoner modern source decides.
Vanilla's Sound slider is **not** Master (it scales effects and jukebox but not music). Engine files: `sound.rs` (2271 lines), `sound_mixer.rs` (software mixer, streaming voices for voice chat), `sound_stream.rs`
(windowed streamed Ogg decode for records). Details: `docs/decisions/` grep `EXT-SND`.

