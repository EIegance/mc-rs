# sound-fix-1122 (audit `U:/mcwt/reports/sound-audit-1122.md`, S2-S9)

No setting: these are robustness fixes with the vanilla sound path unchanged (same selection, same gains, same timing).

- **S1 NOT changed** (28-channel cap, which sound is dropped; `sound.rs` `sfx_voices() >= 28`). The audit says paulscode evicts the oldest
  non-priority source instead of dropping the newest; that is a possible vanilla-parity mismatch and goes through `docs/ref/PARITY.md`
  (confirm in the jar first). `sfx_voices()` now also counts sounds still waiting for their file, so the cap behaves as before.
- **S2** `SoundEngine::update`: the listener is set at Sound 0 too; `records_frame` still skipped there.
- **S3** audio thread polls the default output device name every 2 s; a different name drops the stream and opens the new default at once
  (the name of the opened device is kept; an unknown name never triggers).
- **S4** `MixerOutput::open` no longer fails without a device: the `Mixer` (48 kHz until a device opens) exists from the start and the thread
  retries with the existing backoff (1-15 s). A late-answering driver is no longer orphaned. The audio thread now ends when the output is dropped.
- **S5** `init` builds the engine over an empty (missing) assets dir when the Mojang sounds are not found; voice chat, Custom Discs and the
  Lathe preview work, no Mojang sound plays.
- **S6** the play log is kept under `cfg(test)` only (`mem_counts` reports 0 for it in release).
- **S7** SFX and loop files are read + decoded on a worker thread; the sound starts when ready (first play of a file is a few ms late, later
  plays are immediate). A loop waiting for its file counts as playing and takes gain/pitch/position calls; a stop cancels it. Failed files are
  cached as failed until `reload`. Records/music were already async.
- **S8** `villager_sound::split` strips any `vox:<tag>|` prefix; an unknown tag gives `(None, plain)` (plain category by name).
- **S9** `reload` fades voices out (no clear), bumps the stream generations (a music/record decode in flight is dropped), drops pending loops;
  `SoundEngine::reload` calls `custom_refresh` so a Custom Disc keeps playing from its position (decision: restart-in-place rather than forget it).
