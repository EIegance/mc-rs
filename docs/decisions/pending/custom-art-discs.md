# CUSTOM-ART discs A5+A6 (branch worktree-agent-a158fa5976331bb82): decisions

Slices A5 (Disc Lathe) + A6 (playback) in one go (user 2026-11-04: discs before paintings). Easel / painting slices untouched.

- **Name**: "Disc Lathe" everywhere (user 2026-11-04): constants `DISC_LATHE` / `WINDOW_DISC_LATHE`, block key `ca.discLathe`, class `DiscLatheBlock`; ids 233 / window 14 kept.
- **Audio pipeline** in a new crate `mc-disc-audio` (client only): symphonia 0.5.5 (pure Rust; Ogg Vorbis, MP3, FLAC, WAV, AAC/M4A), our own tabulated windowed-sinc
  resampler (no rubato: one dependency less, deterministic), ebur128 0.1 (-16 LUFS, <= +12 dB, peak <= -1 dBFS), vorbis_rs 0.5.6 (libvorbis aoTuV, C built by `cc`
  on MSVC and gcc; no CMake/bindgen) q 0.4, retried at q 0 when over the byte limit. Fixed Ogg serial: the same file gives the same bytes (dedup works).
  Output always 44.1 kHz mono/stereo (>2 channels down-mixed). Vorbis, not Opus (plan: every client already decodes Vorbis with lewton).
- **Length cap**: decoding stops at the server's `ca-max-disc-secs` (new server row, default 360 = user's 6 min, 60..900); a longer file is cut there with a 2 s
  fade-out (shown as "(cut)"), not refused. No trim UI (start/end) and no preview playback yet; the status line shows the file and its length.
- **Server validation budget** raised from 2 s to 30 s (`art_validate::OGG_BUDGET`): 2 s refused 6-minute discs on a slow server; it runs on a worker thread.
- **Write flow**: upload over A2 (`Begin.window` = 14), then a new C->S `WriteDisc{window, hash, signal, title}`; the server checks the open window, the stored row
  (live disc; seconds from the store), input/output, writes `DiscTag` (author = player). Empty title -> the upload's title. Refusals answer `Result` with a code; the
  client also times out after 8 s. Comparator signal: always the default 1 (no UI yet).
- **Lathe input**: Blank Disc, Custom Disc (rewrite) or any vanilla record (user answer 7), one at a time; output is take-only; both given back on close.
- **Jukebox**: `World::jukebox_insert(x, y, z, &stack) -> bool` (from the dispenser slice, merged) is the single insert path for players and dispensers; it
  raises event 1005 with the disc id, which `disc_net` watches, so both start custom discs the same way. Server `disc_net` watches every world event 1005: a Custom Disc's (data 2402) starts tracking (start tick) and sends `PlayDisc{pos, hash,
  seconds, at_ms, title}` to registered players within 64; any other 1005 there sends `StopDisc` to everyone told. Every 10 ticks a player who comes within 64
  (walks up, joins, returns from another dimension) gets `PlayDisc` with the elapsed time (user answer 9). Entries end at the song's end + 2 s, or when a loaded
  jukebox no longer holds that disc.
- **Client**: event 1005 with data 2402 is ignored (PlayDisc drives it); a missing file is downloaded (A2 `want`) and starts at `at_ms` + the time it took.
  Whole-file decode before playing (as vanilla records), no progressive streaming. One record stream as vanilla: a vanilla record replaces a custom one.
- **Mixer**: a stream stopped while it still decodes no longer starts afterwards (a stop counter per kind). This also applies to vanilla records/music (a Rust-port
  race, not 1.6.4 behaviour; sound has no oracle).
- **COMPAT**: new messages on `MCRS|Art` -> next free value at merge (14 -> 15 here).
- **Not done**: Easel/paintings (A3/A4), `/art` commands (A7), trim/preview/signal UI, `ca_show`, real textures (placeholders: the lathe screen is the anvil panel).
