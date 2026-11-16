# Media audit 1115 fixes: decisions

Branch `worktree-agent-ac3028104944337c4`. All nine findings of `U:/mcwt/reports/media-audit-1115.md`; vanilla sound with every extension off is untouched
(records still go through the same mixer, only the source of the samples differs).

- **#4 microphone by name.** The registry setting stays a Choice (`default`, `1`..`16`, was `1`..`8`): the settings model has no free-text control. The Voice
  screen saves the chosen device's name next to the word in `voice-mic.txt` (game folder); the engine resolves by that name while the word still matches
  (a word edited by hand or the launcher means the position it says). A missing named device opens the default and is looked for again every 5 s.
- **#2 output recovery.** The same `Mixer` plays on after the default device is opened again (`set_rate` for a new sample rate), so the voice engine need not
  re-fetch it. While there is no device the audio thread runs the mixer into nothing at clock speed (songs end, voices finish). No device at launch is
  still the silent output (the game is silent for the session); only a loss mid-session recovers.
- **#5 records stream.** Kind::Record voices (vanilla discs and Custom Discs, single and Several Jukeboxes) keep a 4 s window instead of the whole decode;
  music and sound effects stay decoded whole. One worker thread per playing record (also the muted ones, they keep their place in the song).
- **#6 upload hash on the check thread.** A mismatch is answered with the finished checks (`Finished`) instead of the last chunk; a file the server got
  meanwhile is claimed only after the thread has seen the right hash (no co-ownership by claiming a hash with other bytes).
- **#7 verified once per session.** `ArtCache::check` trusts a file verified in this session while it still exists; `get` still always hashes.
- **#8 dimension change** clears pending / fb_wait / current / cuts of the disc player (not the fallback mode).
- **#9 / #1** a changed device, a dead stream or a changed device list ends the open backoff (stream death: first retry after 2 s).
