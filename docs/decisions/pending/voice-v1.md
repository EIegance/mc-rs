# VOICE V1 - decisions (2026-11-03, branch worktree-agent-a18cbbc4fc4e5e907)

Spec: `docs/extensions/voice/PLAN.md` (+ the user's answers). Where V1 chose, closest to the spec:

1. **Crates.** Opus = `unsafe-libopus` 0.2 (libopus 1.3.1 transpiled to Rust; the plan's fallback, picked as the first choice: no CMake / C toolchain on
   Windows or Linux, nothing to vendor or static-link; ~20 % slower than C libopus). RNNoise = `nnnoiseless` 0.5 with default features off. Not used:
   `rubato` (own 60-line windowed-sinc resampler: fixed ratio, no API risk) and `ringbuf` (own lock-free SPSC ring in safe code). `chacha20poly1305` comes with V2.
2. **New crate `mc-voice`** (pure logic, no cpal, no network): shared by the client now and the server relay later (`distance::RangeParams::max_distance`).
3. **Distance model constants** (all in `RangeParams`, tunable): conversational linear 1.0 -> 0.2 (-14 dB) at the range (default 48, server 8..64); shout tail to
   `shout_range` (default 112, server 96..128) as `0.2 * (1-t)^2`; one-pole low-pass 12 kHz -> 900 Hz (log scale) over the tail; reverb send up to 0.35 of the
   attenuated signal (smoothstep), ONE shared reverb in the mixer (Freeverb-style, ~0.5 s). Whisper: linear to 0 at 8 blocks, no tail.
4. **Push-to-talk key V** is the 18th key binding `key.voice` (Controls label "Voice Chat"); the orbit camera and Deposit keys are V too. In V1 nothing in the
   world reacts to the voice key, so the Controls screen treats the three as sharing (`orbit_cam::share_a_key`). **V2 must resolve the real clash** (orbit toggles on
   V press): suggestion - orbit ignores V while a voice session with PTT is connected, or its default moves to another key (user's call). The sort / deposit keys
   shifted to indices 19 / 20 (`inv_sort::KEY_INDEX` 18, `DEPOSIT_KEY_INDEX` 19); options.txt names are unchanged.
5. **Settings.** `sound_voice` (Music & Sounds slider, Voice category 10, Master scales it) is typed (rust-graphics via `sound_category::KEYS`). The nine `voice_*`
   keys are registry rows on the new launcher page "Voice Chat" (child of Music & Sounds) and in the game's Gameplay tab under "Voice Chat" until V3 builds the
   Voice screen; the client reads them as store words (`voice::Settings`). The microphone is chosen by position (`voice_mic_device` default / 1..8), the button shows the
   device name. `voice_mic_test` is a toggle that is **cleared at every start** (a microphone must not open by itself). The PTT key counts while a screen is open
   during the mic test (the settings screen is open then).
6. **Mic test** = the whole pipeline looped back (capture -> Opus -> jitter buffer of our own -> decoder -> mixer stream 'centred, full distance gain'); it
   plays at Master x Voice volume. In PTT mode nothing is heard until V is held.
7. Activation mode has no pre-roll (the first 20 ms of a word may be cut by the 300 ms-hangover VAD's attack); add one frame of pre-roll in V6 if it is heard.
8. The denoiser sleeps while PTT is up and is warmed with the previous frame on the key press (CPU for weak machines).
