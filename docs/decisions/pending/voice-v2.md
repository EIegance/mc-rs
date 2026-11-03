# VOICE V2 - decisions (2026-11-03)

Spec: `docs/extensions/voice/PLAN.md` + the user's answers. Where V2 chose, closest to the spec:

1. **Keys.** V is push-to-talk only. Orbit camera default F4 (62; no hotkey of ours uses it; note the OS closes the window on Alt+F4), Deposit key G (34).
   `options.txt`: a stored `key_key.orbitcam` / `key_key.sortdeposit` equal to 47 is read as the new default (`options::migrate_key`); custom keys stay. A
   user who deliberately binds orbit to V again is moved at the next load (V is the voice key, nobody should). `orbit_cam::share_a_key` is gone; the
   Controls screen marks any two equal codes; a test pins that the defaults share none.
2. **Crypto.** `chacha20poly1305` 0.10 (RustCrypto), per-connection 32-byte key + u32 session from the server's RNG, sent in the Hello over the encrypted
   game connection. The relay opens each Mic datagram once and seals the Voice copy per listener (each connection has its own key, so no frame can be
   forwarded undecrypted; the audio is never decoded). Cost (`voice_relay_bench --quick`, Azure D16 under a load of 70, so pessimistic): seal 1.9 us, open 2.0 us
   per 101-byte datagram (a client: 0.02 % of a core per talking neighbour); the relay thread, everyone talking at 50 frames/s: 2 players 0.12 % of one core,
   10 players (4500 forwarded/s) 3.7 %, 40 players (78000/s) 60 %; about 8 us per forwarded copy, mostly the `sendto`. 1-2 talkers among 10 is well under 1 %.
   Off the tick thread by design (the tick only builds a snapshot of the players once a tick).
3. **Transport.** UDP on the game port's number (`voice-port` 0) in a thread of its own; fallback = packet 248 `VoiceFrame` on the game connection, chosen by
   the client (no pong in 3 s, > 50 % of the pings of 10 s lost, or no pong for 5 s), told to the server with the `Transport` message; UDP is retried every
   60 s. Frames of fallback listeners wait in a queue the socket layer writes between ticks (not tied to the 50 ms tick). The owner of an integrated
   LAN world talks UDP to 127.0.0.1 and falls back the same way over the memory pipe (the integrated server hands its packet 248 to the relay).
4. **COMPAT 10 -> 11**: packet 248 and the `MCRS|Voice` channel.
5. **Server settings.** Dedicated rows on a new Server Manager page "Voice Chat": `voice-enabled` (a file that lacks the key is OFF, so an existing server opens no
   UDP socket after an update, and is never given the key; the Server Manager writes `voice-enabled=true` into a NEW profile: create empty and import world), `voice-port` (0), `voice-range` (48, 8..64), `voice-shout-range` (112, 96..128), `voice-max-bitrate`
   (48 kbit/s; the client clamps its Opus bitrate to it, the relay drops frames over twice the matching size). Everyone may use voice (no allow list, user
   answer 7). LAN worlds: the client row `voice_lan` (off, NextWorld) starts the relay when the world is opened to LAN.
6. **Rate limits.** 150 frames per second per speaker (a talker sends 50); more is dropped and counted. Datagrams that fail the tag are dropped without a reply;
   a pong only answers an authenticated 8-byte ping.
7. **Positional playback.** One mixer stream per speaker (key = the speaker's entity id), placed at the entity's feet + 1.62 each 5 ms from the game thread's
   table of players; a voice of an entity the client does not track is dropped (it cannot be placed). Range and tail from the Hello.
8. **PTT in the world** works only with no screen open (typing a V into the chat does not talk); the mic test keeps working with the settings screen open.
9. **Speaking indicator** (minimal): top-left green `))` + name per player heard, `You` while transmitting, a grey line "Voice: TCP fallback" on the fallback.
   Hidden by F3. The head icons, the Tab icons and the Voice screen are V3.
10. **Noise suppression and Auto Gain are off by default** (user 2026-11-03, "it's not needed"): the capture chain builds RNNoise / AGC state only while the
    toggle is on and drops it when it goes off (no allocation, no CPU while off).
11. Not in V2: whisper key (flag reserved), groups, op mute, allowed list, the "told once" bitrate notice, UPnP, the live transport view in the Manager.
