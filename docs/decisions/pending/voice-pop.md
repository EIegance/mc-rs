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
