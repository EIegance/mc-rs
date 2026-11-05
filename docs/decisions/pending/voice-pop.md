# voice-pop: click at the start/end of a talk spurt (user 2026-11-04, 0.6.31)

Causes found and fixed (all voice-only; vanilla sounds untouched):
- Mixer stream (`sound_mixer.rs`): a persistent stream (the mic test, a speaker until idle) played a new spurt at full gain from a
  non-zero first sample and was cut dead when its ring ran dry. Now each stream has an envelope: 8 ms fade-in when it plays/resumes, 6 ms
  fade-out (last sample held, filter reset) on an underrun / end. No extra buffering; priming (20 ms) is unchanged.
- Capture (`mc-voice/capture.rs`): DC-blocking high-pass (R=0.995, ~38 Hz, runs on every frame so it is settled), 5 ms fade-in on the
  Start frame and 5 ms fade-out on the End frame, and the Opus encoder is recreated at Start (its overlap with the previous spurt made a
  discontinuity).
- Receive (`mc-voice/stream.rs`): the Opus decoder is recreated when the jitter buffer starts a new spurt (it still held the old tail).
- "Yourself" = the mic test (`voice_mic_test`) plays through the same mixer stream, so it is covered by the mixer fix.
- Panning (e): streams open at gain 0 and ramp (20 ms) before the first `update_stream`, so no first-frame pan jump was found; left as is.

Decisions: fade lengths 8 / 6 / 5 ms and the 38 Hz corner are my picks (the brief said 5-10 ms). The DC blocker costs about 0.9 dB at 80 Hz.
Not changed: `open_stream` with an existing key still replaces a fading-out stream abruptly (only within the 20 ms close fade; rare).

## Round 2 (user 2026-11-05, 0.6.32): "pops with no audio input, just by pressing push to talk"
ROOT CAUSE (found headless, `mc-voice` tests): Opus DTX. A silent microphone (key held with nothing said, or only room noise) makes the
encoder send 1-byte keep-alives after 200 ms, and `unsafe-libopus` decodes a 1-byte packet - like any packet loss concealment (`Decode::Conceal`,
`Fec` of a packet without FEC data) - to a FULL-SCALE CONSTANT (every sample 1.0): a loud step and a buzz, 200 ms after the press. It is not in the
mic samples, not a device event; the earlier fades/DC blocker could not touch it. The old tests passed it by accident (`rms > -60 dB`).
Fixes: (1) encoder DTX off (silence = ordinary 8-45 byte packets, about 3 kbit/s while the key is held; no wire format change, no COMPAT bump);
(2) `VoiceDecoder::decode` never calls libopus' concealment: a DTX keep-alive (old senders) and a lost frame are silence, the first real packet
after them starts a fresh decoder, any decoded frame that is all full scale is zeroed; (3) a concealed frame is not pushed to the mixer
(`engine::pushes`): the stream runs dry and the mixer fades it (6 ms out, 8 ms in) instead of a step to zero; a "recovered" frame that came out silent
counts as concealed. FEC recovery itself works (correlation 0.92 with the lost frame).
Ruled out in code (mic is opened once per engine, the output stream once per run, no ducking/limiter, no sound played on a key press): the new
counters prove it in a record. Not changed: the stream's start margin (sim test: 1-3 underruns in 3 s of jittered speech, then it settles).
Instrumentation: `audio_stats.rs`; F3+R writes an "audio" section (devices opened/closed, engine starts, callbacks late/slow, mixer lock waits,
stream opens/replaced/closed, underrun callbacks, largest step of the voice signal, key presses/gate opens) and "voice"/"audio" events (key down/up,
gate opened/closed, a counter that moved). `MC_VOICE_NULL_MIC=silence|offset` runs the engine without a microphone (headless tests).
Decision: DTX off costs bandwidth only while the key is held in silence; the decoder still handles older clients' DTX packets.

