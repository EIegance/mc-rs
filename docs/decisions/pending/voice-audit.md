# Voice chat privacy / robustness audit (2026-11-11, read-only)

Scope: `crates/mc-voice`, `crates/client/src/voice`, `crates/mc-server/src/voice_net.rs`, packet 248, flight recorder. Not repeated: session +
microphone staying live after Quit (separate builder fix). Confidence: H = read the full code path, M = path read but runtime-dependent, L = inferred.

## Findings (most severe first)

1. **Mic Test sends to the server** (H). `client/src/voice/engine.rs:366-371`: with `s.mic_test` the frame is played locally *and* still goes
   to `l.send_mic` when a session exists. The hint says "Plays your microphone back through the game" (`mc-settings/src/registry.rs:720`). A player
   testing their mic on the in-game Voice screen is heard by everyone in range. Also `voice/mod.rs:288` (`usable = no_screen || s.mic_test`) makes
   V open the mic while the player types a group name or password on that screen. Fix: no `send_mic` while `mic_test`; while a text field has
   focus, treat the key as up.
2. **Push-to-talk can stay latched while minimized** (M). `Focused(false)` clears `ctx.keys_down` (`client/src/main.rs:4982`), but the engine's
   `key_down` changes only in `voice::frame` (`voice/mod.rs:297`), and that runs only in a drawn frame (`main.rs:2832`). The hidden pace returns
   before it (`main.rs:2810-2820`, with a Background FPS cap), and a minimized window may get no redraws at all (`main.rs:5028`). Holding V while
   alt-tabbing out of fullscreen leaves the microphone sending until the window is restored. Fix: `voice::release_keys()` sets `key_down` /
   `whisper_down` to false on `Focused(false)` and in the hidden path.
3. **Flight recorder saves group passwords and the session key** (H). The recorder is on by default (`registry.rs:1308`) and logs a dump of every
   packet 250 in both directions (`net_client/conn.rs:205` out, `conn.rs:653` + `flight.rs:639` in). `CustomPayload::dump` includes `data` as bytes
   (`mc-net/src/packets.rs:1729`, `mc-net/src/lib.rs:327,357`). `GroupCreate` / `GroupJoin` carry the password (`mc-voice/src/control.rs:281-291`).
   The Hello carries the 32-byte key at bytes 8..40 (`control.rs:61-65`), which fits in a 192-char packet line. F3+R or any panic writes them to
   `flight-recorder/*.txt`, the files users attach to bug reports. Chat (id 3) is already redacted. Fix: for channel `MCRS|Voice`, log only the
   channel and size, in both directions.
4. **Group password guessing by reconnecting** (H). The lockout is per connection (`mc-voice/src/group.rs:41,104-116`) and is cleared on disconnect
   (`group.rs:178`). With offline accounts anyone can rejoin, under any name, for 5 more tries. Passwords are 0-16 chars with no minimum. The
   refusals `NoSuchGroup` and `WrongPassword` also tell which group names exist (`group.rs:144-155`). Fix: a failure count per group (growing
   delay) plus a per-IP lock that survives reconnects; one notice for both refusals.
5. **Spectators are routed like players** (H, needs a user decision). `Place` has no spectator flag (`mc-voice/src/route.rs:14-27`), and the
   server samples only `alive` (`mc-server/src/voice_net.rs:264`). A game-mode-3 player is heard where they stand, which shows living players
   where the invisible spectator is and lets dead players coach. Spectators also hear everyone through walls. Fix: add `spectator` to
   `Sample` / `Place`; recommended: spectators hear everyone but are heard only by other spectators.
6. **One client can starve the TCP-fallback voice of everyone** (H). `tcp_in` is one global queue of 4096 frames (`mc-voice/src/relay.rs:42,214-219`).
   Packet 248 goes in without a per-connection limit (`mc-server/src/netio.rs:470-474`, `voice_net.rs:219-224`), and the 150 frames/s limit is
   applied only after dequeue (`relay.rs:343-355`). A client that floods 248 fills the queue, and the frames of the other fallback players are
   dropped. Fix: a per-connection rate or queue cap at `voice_tcp_frame`.
7. **A hostile server can make the client allocate decoders without limit** (H, needs a malicious server). Each new speaker id creates an Opus
   decoder, a jitter buffer and a mixer stream (`client/src/voice/engine.rs:397-403`), before any check that the game knows the entity: names and
   places are checked only at playback (`engine.rs:438-440`). Idle speakers go only after 3 s (`engine.rs:30`). `expect("a decoder")` panics if
   creating one fails. Fix: create a speaker only for an id in `names` or `places`, cap at about 64, drop the rest.
8. **Activation mode has no mute and ignores menus** (H, design). The gate ignores the key in activation mode (`mc-voice/src/gate.rs:119`). Only
   PTT checks `usable` (`voice/mod.rs:288-291`), so the mic keeps sending with the pause menu, chat, inventory or death screen open, and while
   unfocused. `capture.next_frame(key, false)` never mutes (`engine.rs:348`), and there is no mute-mic key. The mod behaves the same way. Option
   for the user: a "Mute Microphone" toggle key and/or "mute while paused / unfocused".
9. **About one tick of stale routing after a dimension change** (H, low). When the player is not in the world, `voice_sample` returns without
   touching `places` (`voice_net.rs:257-260`), so up to 50 ms of frames are routed at the old dimension and position. Fix: `v.places.remove(&conn)`
   in that branch.
10. **Password field is plain text** (H, low). It is drawn unmasked (`client/src/voice/screen.rs:242,373`) and shows on streams and screenshots.
    Fix: mask it. The comparison is not constant-time (`group.rs:152`), which does not matter over the network.
11. **Offline handshake has no server authentication** (info). The game connection is encrypted, but the RSA key is not verified
    (`netio.rs:508-520`). A MITM proxy reads the Hello key and the passwords. This follows from hard rule 1; document it, don't fix it.

## What is solid
- Routing is decided on the server only (`route.rs:59-86`): range and shout tail, whisper 8 blocks (a client flag can only narrow it), one
  dimension unless the group allows more, isolated groups closed both ways. Clients cannot set `FLAG_GROUP` (`relay.rs:369`).
- Dead speakers are not relayed (`route.rs:61`). Players with voice off neither speak nor listen (`voice_net.rs:296-299`). Frames from
  connections without a session are dropped (`voice_net.rs:221`, `relay.rs:334`). Listeners get audio only after `Ready` (`relay.rs:374`).
- Datagrams: ChaCha20-Poly1305 per session with nonces split by direction, a 64-entry replay window that moves only after the tag checks
  (`wire.rs:84-187`). The address is rebound only by an authenticated datagram (`relay.rs:303-311`). A pong is the size of its ping, so it cannot
  amplify (`relay.rs:315`).
- Size limits: datagram 1200 B, Opus 1000 B (`wire.rs:21-23,206-235`, `voice_packet.rs:68`), bitrate cap (`relay.rs:34-36,356`), 150 frames/s per
  speaker. The relay runs on its own thread, and the tick thread only publishes a snapshot.
- Client: UDP goes only to the game server's IP (the Hello gives just the port). Reads are capped at 512 per poll (`link.rs:148`), the bridge
  queue at 512 (`net.rs:115`), the jitter queue at 150 frames ahead (`jitter.rs:38,145`), the output rings too (`engine.rs:431,440`). Opus errors
  are not fatal (`codec.rs:179-195`).
- There is no recording or replay path. The server never decodes or logs audio, and the packet 248 dump logs only the length
  (`voice_packet.rs:88-90`). Mic Test switches off when the screen closes and at every start (`screen.rs:765-771`, `voice/mod.rs:244-250`).
- Groups: names and passwords are cleaned (`group.rs:45-51`), at most 256 groups, and members are told who joined, so nobody listens in a group
  unseen. Op mute and the allowed list are V5, not built yet (`route.rs:8`).

## Suggested order
Findings 1, 3 and 2 first (small client fixes, direct privacy). Then 6 and 7 (caps). Ask the user about 5 and 8. 4 with V5 (server ops).

## Status (agent-statereset, 2026-11-11)
Fixed with tests: 1 (Mic Test local only, and the push-to-talk key is not a key while a Voice-screen text field has focus), 2 (`voice::release_keys()` on
`Focused(false)` and in the hidden path), 3 (`flight::redact_packet`: MCRS|Voice packets log no payload), 6 (256 queued frames per connection), 7 (a speaker
stream only for a known entity or a group voice, at most 64), 9 (place dropped on a dimension change), 10 (the password field draws stars).
Left: 4 (per-group / per-IP lockout: with V5, server ops), 11 (documented only).
**User decisions, not made:** 5 (spectators: heard where they stand today; recommended: they hear everyone and are heard only by other spectators) and
8 (voice-activation mode has no mute and ignores menus / focus loss; option: a Mute Microphone key and/or mute while paused or unfocused). Finding 2's
release covers push-to-talk and whisper only, so an activation-mode mic still sends while the window is unfocused.
