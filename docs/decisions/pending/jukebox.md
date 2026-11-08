## D-pending: Jukebox automation and several jukeboxes (`bp_jukebox_automation`, `bp_jukebox_multi`)

- Settings (Backports > Gameplay, default on, need the `backports` master switch): `bp_jukebox_automation` (server; SP switch `bp-jukebox-automation`
  in server.properties) and `bp_jukebox_multi` (client only, live, like `bp_beacon_tint`). No packet, item or format change, so no `COMPAT` bump.
- Automation (modern 1.19.4 rules): the world keeps the running songs (`World.jukebox_play`, end = start + track seconds * 20 + 20 ticks, modern's
  `RECORD_EXTRA`); playing gives weak signal 15 to the six neighbours (a solid block otherwise passes only direct power: `get_signal` special-cases 84);
  start / stop / end tell the neighbours (a hopper beside a powered block is locked, which is how a hopper below waits). Observers see the metadata change
  (0 -> 1 on insert, 1 -> 0 on eject), not the song's end. Hoppers and droppers: one slot, a disc only into an empty jukebox, a disc out only when not playing
  (a hopper that is full leaves it).
- Vanilla track lengths are modern's `JukeboxSong` seconds (13: 178, cat: 185, blocks: 345, chirp: 185, far: 174, mall: 197, mellohi: 96, stal: 150,
  strad: 188, ward: 251, 11: 71, wait: 238); the 1.6.4 oggs may differ by a second or two. A Custom Disc uses its stored `Seconds`.
- Not saved: a reloaded world has finished songs (the disc stays; a hopper below takes it at once). A dust beside a jukebox does not draw a line to it
  (modern does; the arm shape is client-predicted and has no flag bit). Comparator output is unchanged (modern's equals 1.6.4's id + 1 - 2256).
- Multi: each jukebox cell has its own positional stream (range 64, same gain and falloff as the one stream; panned only with Directional Music on, as
  before: off = distance gain only, vanilla's behaviour). The nearest 12 sound, the rest are muted but keep their place in the song (not paused, so they are in
  step when you come near). An eject / break / `StopDisc` / song end / chunk unload stops that jukebox's stream only. "Now playing" is the newest record's.
- Choices to confirm: (1) each jukebox stream follows the same sliders as the one stream did (Music slider quirk for vanilla records, half the Sound slider for Custom Discs, Jukebox and Master levels, live); a level of 0 keeps the song running silently instead of stopping it.
  (2) Chunk unload stops the stream, so with a render distance under 4 chunks a
  record stops before 64 blocks and does not come back (the server only re-sends a Custom Disc after the player left 80 blocks). (3) Switching the setting
  mid-song stops the records that play. (4) The Disc Lathe preview has its own key and no longer stops the jukeboxes in this mode.
