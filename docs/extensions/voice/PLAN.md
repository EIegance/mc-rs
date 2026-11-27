# Proximity voice chat (VOICE) - plan

User roadmap, 2026-11-03: "Full Proximity Voicechat system" for our client + server (no vanilla compatibility). The
reference point is the modern "Simple Voice Chat" mod: UDP voice beside the game connection, Opus, push-to-talk or
voice activation, 3D audio with distance falloff, groups, whisper, server relay, per-player volume/mute, mic test,
denoise, AGC. We take ideas only, no code. Status: **plan, waiting on the user's answers** (end of this file).

## 1. Shape in one paragraph
Each client captures its microphone, cleans and encodes 20 ms Opus frames, and sends them (encrypted, UDP) to the game
server it is connected to. The server never decodes audio: a relay thread looks up who may hear the speaker (same
dimension, within range, group, mutes) and forwards the frame to each listener with the speaker's entity id. Each
listener decodes per speaker, smooths network jitter, and plays the voice as a positional stream of our existing
software mixer at the speaker's interpolated entity position, under a new **Voice** volume category. Control (keys,
groups, states) rides the existing game connection on a plugin channel; when UDP cannot get through, the audio frames
fall back to that TCP connection automatically.

## 2. Transport
| Option | For | Against |
|---|---|---|
| **UDP on the game port's number** (25565/udp beside 25565/tcp) - recommended | Low latency, loss is cheap (Opus conceals it), no head-of-line blocking; one port number to remember; TCP and UDP ports are separate, so no clash | Router needs one more forward rule (UDP 25565); some networks block UDP |
| Tunnel over the TCP game connection | Works through any NAT/firewall that lets you play; no setup | One lost TCP segment stalls all voice (and game) traffic behind it for an RTT+; voice competes with chunk bursts |
| P2P between clients | No server bandwidth | NAT traversal (STUN/TURN) is a project of its own, exposes every player's IP to every other; rejected |

**Decision proposed: UDP primary + automatic TCP fallback, server relay.** The client sends UDP pings after the voice
hello; no authenticated pong within 3 s (or >50 % loss over 10 s) switches that client to the tunnel and the HUD/Voice
screen says "Voice: TCP fallback". It retries UDP every 60 s. The voice port is configurable (`voice-port`, 0 = same
number as `server-port`).

**minecraft.boak.website / Server Manager.** Today the Manager adds a Windows Firewall *program* rule for `mc_serve.exe`
(`crates/server-manager/src/firewall.rs`); a program rule covers every protocol, so UDP needs no new firewall work. The
router is the user's job: forward **UDP 25565** as well as TCP. There is no port-forwarding UI yet; V5 adds to the
profile's Server page: the voice port, a line "Router: forward TCP <p> and UDP <v> to this PC", the live transport of
each voice user (UDP / TCP fallback - the honest reachability test, because the Manager cannot probe its own public
address from inside), and an optional **UPnP "Open ports on router"** button (`igd-next` crate, off by default, the
router may refuse). A dedicated server behind CGNAT simply runs on the fallback.

**Negotiation.** A Rust client lists `MCRS|Voice` in its `REGISTER` (same convention as `MCRS|Ext`, `MCRS|Proto2`).
A server with voice on answers with the hello; a server with voice off sends nothing and the client shows "voice not
available on this server". No `mc_update::COMPAT` bump is needed (the channel is opt-in and versioned by its first
byte); old clients simply never register.

### 2.1 Auth and encryption (offline accounts)
Offline accounts have no identity provider, so voice identity is **bound to the game connection**, not to the
account: whoever holds the TCP session of player X speaks as X (the same trust the game itself has). The 1.6.4
handshake already encrypts that connection with AES/CFB8 (`mc-net/src/cfb8.rs`, `mc-server/src/netio.rs`), so:
1. On the voice hello the server generates per connection a random **32-byte key** and a random **u32 session id**
   and sends both over the encrypted TCP channel: `[ver][udp port u16][session u32][key 32][config...]`.
2. Every UDP datagram: `[0x56 'V'][ver u8][type u8][session u32][counter u64][ChaCha20-Poly1305(payload) + 16 B tag]`,
   nonce = direction bit + counter, AAD = the header. Crate: `chacha20poly1305` (RustCrypto, pure Rust).
3. The server accepts a datagram only if the tag verifies under that session's key and the counter is new (64-entry
   replay window); the first valid datagram binds the client's UDP address, a later valid one from a new address
   rebinds it (NAT rebinding, Wi-Fi roaming). Unauthenticated datagrams are dropped without reply (no amplification).
4. Keys die with the TCP connection; a reconnect gets new ones.
This is relay encryption, not end-to-end: the server can read audio by design (it is the user's server). No account
passwords, no Mojang anything (hard rule 1).

### 2.2 Messages
Control, on `MCRS|Voice` (packet 250, TCP): S2C `Hello` (above + range, whisper range, bitrate cap, groups allowed,
frame ms), C2S `HelloAck` (capabilities), S2C `PlayerStates` (entity id, name, voice connected, disabled, group),
C2S `State` (mic muted, voice disabled - so others' icons show it), C2S `GroupCreate/Join/Leave`, S2C `Groups`,
S2C `Notice` (kicked from group, voice muted by an op).
Audio, UDP: C2S `Mic` (`seq u32`, flags: whisper, `opus bytes`), S2C `Voice` (`speaker entity i32`, `seq u32`, flags:
positional / whisper / group, `opus bytes`), both ways `Ping/Pong` every 1 s (also keeps the NAT mapping open).
Fallback: the same `Mic`/`Voice` bodies in a dedicated packet id (**248**, S2C and C2S, only after negotiation, next to
proto2's 240-247) instead of packet 250, to avoid the 20-byte channel string on 50 packets/s.

### 2.3 Server relay
A **voice thread** per server (never the tick thread: server perf is judged by tick-thread instructions) owns the UDP
socket. Each tick, the tick thread publishes a small snapshot (`Arc` swap): per voice player: entity id, dimension,
eye position, alive, group, op-muted. Routing per incoming frame: listener != speaker, listener voice-connected,
speaker alive and not op-muted, then **either** same group (any distance; cross-dimension only if
`voice-group-cross-dimension`) **or** same dimension and distance <= range (whisper: whisper range). The listener's own
mute list is applied client-side (cheaper, and a mute must not be visible to the muted). Bitrate cap: frames over
`voice-max-bitrate`'s size are dropped and the speaker is told once. Integrated server (singleplayer opened to LAN):
same code, the integrated server runs the voice thread.

## 3. Audio stack (Rust)
| Stage | Choice | Notes |
|---|---|---|
| Capture / playback | **`cpal` 0.15** (already the output of `sound_mixer.rs`, D177) | input stream on the chosen mic; output stays the one mixer stream |
| Resampling | **`rubato`** (sinc, fixed ratio) | device rate (44.1/48 kHz, stereo) -> 48 kHz mono; most devices are 48 kHz = passthrough |
| Denoise | **`nnnoiseless`** (pure-Rust RNNoise port) | 48 kHz, 480-sample frames: two per Opus frame; also gives a voice probability for VAD |
| AGC | own, ~60 lines: RMS target -18 dBFS, attack 10 ms, release 500 ms, max +20 dB | testable, no dependency |
| VAD | energy threshold (dBFS, user slider) + 300 ms hangover, optionally AND the RNNoise voice probability | |
| Codec | **Opus**, 48 kHz mono, 20 ms (960 samples), `VOIP` mode, 24 kbit/s default, in-band FEC on, DTX on | crate: `opus` (libopus via `audiopus_sys`, static; needs CMake on Windows - V1 verifies the build on PC + VMs); fallback `unsafe-libopus` (transpiled, no C toolchain) |
| Jitter buffer | own: per speaker, ordered by `seq`, adaptive target 40-120 ms (tracks the 95th percentile of arrival jitter), Opus PLC for one gap, FEC from the next packet, resync when > 300 ms behind | the core of quality; heavily unit-tested |
| Echo cancellation | **none in V1-V5** (headphones assumed, the mod's experience is the same); V6 evaluates `webrtc-audio-processing` (C++ build) | |

Client threads: the cpal input callback only pushes samples into an SPSC ring (`ringbuf`); a **voice thread** runs every
20 ms: resample, denoise, AGC, PTT/VAD gate, encode, encrypt, send; receive, decrypt, jitter-buffer, decode, push 20 ms
of PCM into the speaker's playback ring. Nothing audio-related runs on the render thread.

## 4. Mixer integration
`sound_mixer.rs` plays `Voice`s that hold a whole decoded `Arc<Decoded>`; voice chat needs **streaming sources**: a new
voice kind `Stream { ring }` that the output callback pulls from (silence on underrun, no glitch). Spatial gain reuses
`attenuation(distance, range)` (linear falloff, as 1.6.4's OpenAL sources) with the voice range as `range`, and
`pan_gains` for stereo panning; the game thread updates each stream's position every frame from the speaker entity's
interpolated position (the client knows players far beyond 48 blocks via the entity tracker). Unknown entity (not
tracked) -> frame dropped unless it is a group frame. Group and non-positional frames play centred at full gain.
Gain = `Master x Voice category x per-player volume (0-200 %) x distance`. `sound_category.rs` gets a 10th category
**Voice** (`sound_voice`, slider on Music & Sounds after Ambient); Master scales it; vanilla's Sound slider does not
(it is not a 1.6.4 sound). Option: "Lower game sounds while someone talks" (ducking, off by default).

## 5. World rules
- **Dimension**: proximity only within one dimension; group voice crosses dimensions only if the server allows it.
- **Underwater**: when the listener's or the speaker's head is in water, a one-pole low-pass (~800 Hz) and -6 dB
  (client option, on). Lava the same.
- **Occlusion**: off by default (vanilla sounds have none, voice would feel inconsistent); option: client raycast
  speaker->listener every 4 ticks, each solid block -4 dB + low-pass, max -16 dB.
- **Dead players** cannot speak (server drops their frames) but still hear; respawn restores. Sleeping is normal.
- **Invisible** (potion) players are still heard positionally (the mod does the same); a question if the user minds.

## 6. Settings (registry rows, `crates/mc-settings`)
Client page **Voice Chat** (child of Music & Sounds; also a button of the in-game Voice screen). Defaults proposed:
| Key | Control | Default | Apply |
|---|---|---|---|
| `voice_enabled` | toggle | on | Live |
| `voice_mode` | ptt / activation | ptt (Q1) | Live |
| `voice_ptt_key` | key | V | Live |
| `voice_whisper_key` | key | none (Q4) | Live |
| `voice_mic_device` / `voice_output_device` | list | system default | Live (reopens device) |
| `voice_activation_db` | slider -80..0 dBFS | -50 | Live |
| `voice_mic_gain` | % 0-400 | 100 | Live |
| `voice_denoise` | toggle | **off** (user 2026-11-03: "it's not needed"; optional, no RNNoise state or CPU while off) | Live |
| `voice_agc` | toggle | off (optional, same: nothing allocated while off) | Live |
| `voice_bitrate` | 16 / 24 / 32 / 48 kbit/s | 24 | Live (server cap wins) |
| `voice_stereo` (3D panning) | toggle | on | Live |
| `voice_underwater` | toggle | on | Live |
| `voice_occlusion` | toggle | off | Live |
| `voice_icons` / `voice_hud` | toggles | on / on | Live |
| `sound_voice` | % (Music & Sounds) | 100 | Live |
Per-player volume and mutes live in `voice-players.json` (by player name, per server address), not in the registry.
Server keys (dedicated: Server Manager page "Voice"; integrated: world setting, off by default for LAN worlds):
`voice-enabled` (Q8), `voice-port` 0, `voice-range` 48, `voice-whisper-range` 8, `voice-max-bitrate` 48 kbit/s,
`voice-groups` true, `voice-group-cross-dimension` false, `voice-allowed` everyone / ops / list (Q7).
Hard rule 3: everything sits behind `voice_enabled` / `voice-enabled`; with both off nothing of the game changes and
no microphone is ever opened.

## 7. UI
- **Keys**: hold PTT to talk (V, rebindable in Controls); whisper key (hold, smaller range); "Voice Chat" key (none by
  default) opens the Voice screen, also reachable from Music & Sounds and the pause menu.
- **Voice screen**: mode, PTT key, level meter with a draggable activation-threshold marker, mic and output device
  lists, gain, denoise/AGC, **mic test** (plays your processed voice back to you through the mixer), transport line
  (UDP 34 ms / TCP fallback / not available), **player list** with per-player volume slider + mute, groups tab (V4).
- **Above heads**: a speaker icon left of the name tag while the player talks (green), muted-by-you (red slash),
  voice off (grey). Drawn with the name tag pass, same depth rules; own 9x9 sprite generated in code (no asset).
- **HUD**: bottom-left mic icon (talking / mic muted / voice off / disconnected, `voice_hud`); group member list in
  the top-left while in a group; the Tab player list gets the same speaker icons.
- Text follows vanilla style (extension UI reads like vanilla; hints off by default).

## 8. Recording and privacy
No recording feature on client or server (Q9 recommends keeping it so). The server never decodes, stores or logs
audio; it logs only counts (frames, bytes per player per minute) at debug level. The client opens the microphone only
while connected to a server whose voice is on and `voice_enabled` is on; in PTT mode the stream stays open (no clipped
first syllable) but frames are discarded before encoding unless the key is held - Windows' mic-in-use indicator will
show while connected; a "release the mic between pushes" option (100 ms start delay) can come later. An op can mute a
player (`/voice mute <name>`), which the muted player sees. IPs are never shown to other players (relay).

## 9. Cost
Per speaking player: Opus 24 kbit/s = 60 B per 20 ms + 31 B voice header/tag + 28 B IP/UDP = ~119 B x 50/s
= **~48 kbit/s up**; DTX cuts silence to ~1 packet / 400 ms. Server egress = sum over listeners of the speakers in
range: 10 players together, everyone talking at once = 10 x 9 x 48 = 4.3 Mbit/s (worst case); realistic (1-2 talking)
**~0.5-1 Mbit/s** - fine for a home upload. CPU, client: Opus encode ~1 %, RNNoise ~1-2 %, decode ~0.2 % per active
speaker of one core; server: relay + 2 AEAD ops per forwarded frame, ~5 k packets/s for 10 players = well under 1 % of a
core, off the tick thread. Memory: ~50 KB per speaker (jitter buffer + decoder state).

## 10. Testing
Extension lane (no oracle): unit tests + harnesses, `preland --quick` per slice; voice off = byte-identical game.
- **Unit**: datagram codec + AEAD + replay window + rebinding; control messages round-trip; routing table (range,
  dimension, groups, whisper, dead, op-mute, allowed list) on synthetic snapshots; jitter buffer (reorder, duplicate,
  loss, bursts, clock drift, resync); VAD/AGC on generated signals; mixer stream voice (underrun = silence, gain/pan).
- **Loopback harness** `voice_loopback` (bin, CI-able without devices): WAV in -> capture pipeline -> **network
  simulator** (seeded: loss %, Gilbert-Elliott bursts, jitter, reorder, duplicates, bandwidth cap) -> receive pipeline
  -> WAV out + report (mouth-to-ear latency, concealed-frame %, late drops, buffer size over time). Sweeps 0/5/15/30 %
  loss as a regression table.
- **Fake clients**: extend `mc_bot` with `--voice <wav>`: N bots join a 127.0.0.1 server, stream distinct tones from set
  positions; a listener bot asserts by frequency who it hears (in range, out of range, other dimension, group, whisper)
  and measures relay latency; `--no-udp` forces the TCP fallback path. Runs on the VMs for load (50 bots).
- **Real**: the user on two PCs via minecraft.boak.website (UDP forward on/off) with the mic test and transport line.

## 11. Slices
| Slice | Content | Size |
|---|---|---|
| V1 (**done 2026-11-03**, see `docs/decisions/pending/voice-v1.md`) | Audio pipeline without network: cpal capture, resample, nnnoiseless, VAD/AGC, Opus enc/dec (crate + Windows build verified), jitter buffer, mixer stream voices + `Voice` category, `voice_loopback` + net simulator; dev mic-test command | L |
| V2 | Transport + relay: `MCRS|Voice` hello, keys, UDP socket on server (voice thread, tick snapshot), AEAD datagrams, ping/pong, TCP fallback (packet 248), proximity routing, positional playback, PTT key; `mc_bot --voice` tests. **First playable** | L |
| V3 | Settings + UI: registry rows, Voice Chat page, Voice screen (meter, threshold, devices, mic test, transport), per-player volume/mute file, head icons, HUD icon, Tab icons, voice activation mode | M |
| V4 | Groups (create / join with optional password / leave, normal + isolated types, group HUD) and whisper | M |
| V5 | Server ops: server.properties keys + Server Manager Voice page (port, router hint, live voice users and transport, optional UPnP), integrated/LAN world switch, `/voice` op commands, allowed list | M |
| V6 | Polish: underwater + occlusion, ducking, adaptive bitrate under loss, echo cancellation evaluation, mic release between pushes | M |

## Questions for the user
1. **Default talk mode**: (a) push-to-talk on V [recommended] (b) voice activation (c) PTT on Caps Lock like the mod.
2. **Proximity range**: (a) 48 blocks, linear falloff [recommended, the mod's default] (b) 32 (c) 64 (d) server-set only, no default.
3. **Groups**: (a) yes, normal + isolated, optional password, in V4 [recommended] (b) also "open" groups (outsiders hear you nearby) (c) no groups.
4. **Whisper**: (a) yes, hold-key, 8 blocks, no default key [recommended] (b) yes with a default key (B) (c) no.
5. **Transport**: (a) UDP on the game port number + automatic TCP fallback [recommended] (b) TCP tunnel only (no router change) (c) UDP only.
6. **Encryption**: (a) ChaCha20-Poly1305 with a per-connection key handed over the encrypted game connection [recommended] (b) authentication only, audio in the clear (c) none.
7. **Who can use voice**: (a) everyone on the server [recommended] (b) ops only (c) an allow list in the Server Manager.
8. **Server default**: (a) voice on for new dedicated profiles, off for LAN worlds [recommended] (b) on everywhere (c) off everywhere until enabled.
9. **Recording**: (a) never, no code path [recommended] (b) client-side local recording of what you hear, with an on-screen indicator (c) server-side recording for the admin.
10. **Router help in the Server Manager**: (a) hint text + live transport per player, UPnP button optional [recommended] (b) automatic UPnP on start (c) hint text only.

## User answers (2026-11-03)
1. Push-to-talk on V.
2. Range: conversational 48-64 blocks (default 48, server-tunable to 64), PLUS a far "shout" tail (user: "a pound player can be sorta heard from a far distance ... lightweight audio effects like a reverb and low pass, when past 48 blocks, so someone can shout that they are there but you're certainly not having a conversation"): past the conversational range the volume keeps falling on a steeper curve to ~96-128 blocks with a low-pass filter (cutoff falling with distance) and a light reverb send; cheap one-pole filters / a small shared reverb, no per-voice heavy DSP.
3. Groups: normal + isolated, optional password (V4).
4. Whisper: yes, hold-key, 8 blocks, no default key.
5. Transport: UDP on the game port number + automatic TCP fallback.
6. Encryption: ChaCha20-Poly1305 per connection - "as long as it's not heavy on the server or weak client machines": measure the per-packet cost on the server relay and a weak client in V2 (expected ~1 us per 20 ms frame); the relay forwards without decrypting where the design allows (per-recipient re-encryption only if needed - document the choice).
7. Everyone on the server.
8. On for new dedicated profiles, off for LAN worlds.
9. Recording: never, no code path.
10. Server Manager: hint text + live transport per player + optional UPnP button.

## User answers (2026-11-27, voice-sound-audit-1127 F6 / F7)
- F7 Bluetooth: with push-to-talk the microphone (capture device and stream) is open only while the key is held, plus a 1.5 s hang time so quick repeated presses
  do not reopen it; headsets stay in their high-quality profile between talks. A small delay on the first press is accepted. Open mic (voice activation) keeps the
  microphone open as before. (Built as VOICE-MIC-PTT: `client/src/voice/mic_hold.rs`; the mic test keeps the microphone open in both modes.)
- F6 Open mic keeps sending while a menu is open or the window is unfocused ("If you're on open mic then keep sending audio"). Push-to-talk cannot be used while
  another app is focused ("if on push to talk then you can't ptt when on another app"): the keys come from this window only, a focus loss releases them
  (`voice::release_keys`), and there is no global hotkey.

## Status
- **V1 done (2026-11-03)**: crate `mc-voice` (codec, resampler, RNNoise, AGC, gate / PTT, capture chain, jitter buffer, speaker stream, distance model, one-pole low-pass,
  shared reverb, SPSC ring, network simulator, `voice_loopback` harness), streaming sources and the Voice category (`sound_voice`) in the client mixer, the PTT key `key.voice` (V),
  nine `voice_*` registry rows, mic select and mic test (loopback through the mixer). Deviations from section 3: `unsafe-libopus` instead of `opus`/`audiopus_sys`, own resampler
  instead of `rubato`, own ring instead of `ringbuf`. No packet: no COMPAT bump. Next: V2 (must settle the V clash with the orbit camera key).
- **V2 done (2026-11-03, first playable; decisions: `docs/decisions/pending/voice-v2.md`)**: `mc_voice::{wire, control, route, relay, link}` (ChaCha20-Poly1305 datagrams with a
  replay window, the `MCRS|Voice` Hello / Ready / Transport messages, range / dimension routing, the relay thread, the client link with the automatic TCP fallback), packet 248
  `VoiceFrame`, the server's `voice_net` (REGISTER -> Hello with a per-connection key, a tick snapshot of the players, the fallback queue), server rows `voice-enabled|port|range|
  shout-range|max-bitrate` (Server Manager page "Voice Chat"; LAN worlds: client row `voice_lan`), the client's session bridge, per-speaker mixer streams at the speakers' places, a
  minimal speaking indicator, `mc_update::COMPAT` 11. V is push-to-talk only: the orbit camera moved to F4, Deposit to G (stored V binds migrate). Noise suppression and Auto Gain are
  optional and off by default. `voice_relay_bench` measures the transport cost. Next: V3 (Voice screen, head icons, per-player volume).
- **V3 done (2026-11-04; decisions: `docs/decisions/pending/voice-v3.md`)**: the Voice Chat screen (Microphone tab: switch, talk mode, device select, mic volume, activation level, mic test with a level meter and a draggable activation line, transport line, processing switches; Players tab: volume 0-200 % and Mute per player in `voice-players.json`, applied in the mixer), opened from Music & Sounds and the Gameplay tab (the nine rows left that tab), `voice_icons` / `voice_hud` rows, speaker icons beside name tags and in the Tab list (red slashed for a muted player), a microphone HUD icon and a strip per player heard replacing V2's text. No wire change. Next: V4 (groups, whisper, `PlayerStates`).
- **V4 done (2026-11-04; decisions: `docs/decisions/pending/voice-v4.md`)**: groups (normal: members hear each other anywhere and nearby players still hear them; isolated: closed both ways; optional password, 5 wrong tries lock a connection 30 s; `mc_voice::group`), the Groups tab and a top-right HUD member list, whisper (hold-key `key.voicewhisper`, no default, 8 blocks, frames flagged, never to the group), the server-announced voice state (`PlayerStates`; grey slashed icon for players without voice / with it turned off; a client that turns voice off sends `State` and leaves the relay), a "Voice Chat" key (no default) that opens the screen (the push-to-talk key is labelled "Push to Talk" in Controls; unbound keys show "None", Escape unbinds). Server rows `voice-groups`, `voice-group-cross-dimension`. No pause-menu button (no slot in the vanilla layout). `mc_update::COMPAT` 14. Next: V5 (server ops, `/voice`, allowed list, Manager live view).

