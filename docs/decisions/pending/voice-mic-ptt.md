# VOICE-MIC-PTT (F6 + F7 of voice-sound-audit-1127)

- Pure state machine `voice/mic_hold.rs::MicHold` (mode, mic_test, key, now -> open / pressed). Hang time 1.5 s (`HANG`) after the key is released; a focus loss,
  a hidden window or a screen opening clear the key already, so they are releases like any other.
- Decision: the mic test keeps the microphone open in PTT mode too (its screen shows the level meter and is short-lived); open mic always open.
- Decision: a fresh engine in PTT starts with the microphone closed, so a missing / blocked microphone is found at the first press (red HUD mic, Voice screen
  hint via VOICE-FIX's `open_problem`), not when the game joins. Open errors print and set the state exactly as before (`cannot open the microphone: ..`).
- A new key press and every idle close call `MicWatch::retry_now`, so a reopen is immediate and a failed open's backoff does not delay a new press.
- While the microphone is closed on purpose: no device-list polling, no reopen, mic state is "not tried" (grey HUD mic, not red).
- Not done: pre-buffering audio from before the open (the first syllable after the profile switch can be clipped; Bluetooth switching takes up to ~1 s).
- F6: no code change needed (open mic ignores keys, focus and screens); tests added.
- No packet or format change: no COMPAT bump.
