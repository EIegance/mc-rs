# State-reset and ext-off audit fixes (agent-statereset, 2026-11-11)

Fixes for `state-reset-audit.md` and `ext-off-audit.md`. Decisions made where the audits left a choice:

- **Voice**: `voice::end_session()` (net reset + engine dropped at once) is called by the shared `App::end_world_session()` used by `leave_world` and
  `QuitWorld`. The Voice screen's mic test keeps its engine (the player asked for it).
- **Portal**: `Event::Respawn` into another dimension now runs `sound::world_changed()` and `ParticleManager::clear()` (vanilla `setWorld`); a same-dimension
  respawn does neither (vanilla too).
- **Skins**: `Ctx::clear_remote_skins()` on leave and before a join; the per-name key stays interned so a name re-used leaks nothing more.
- **Lower leaks**: `Remote::new` (network join only) resets Illumination and the backports' keep/stamp-on-load flags; `Remote::start` (every connection, not in
  unit tests, which share the tables) clears the band biomes and content-pack variants; leaving frees the relight overlay.
  Not done: an `MCRS|Ext` bit for the server's Illumination value (a server WITH Illumination still shows no Illumination books in creative on a Rust client
  that joined it over the network). It would be a new channel bit; queue it.
- **Controls screen**: a key row is listed only while its extension is on (zoom_key, orbit_cam, voice_enabled, inv_sort). The Light Overlay key stays always
  (it is the switch that turns the overlay on). options.txt still writes every key (the binding is kept); only the screen hides them.
- **Grid shift-click**: new server row `craft-shift-into-grid` = the existing client row `craft_shift_into_grid` (`.integrated(...)`, default on = today's
  behaviour, the single-player server reads the client's row). Off: the server ignores button 2 (vanilla) and does not announce the bit. The gate is
  `World::craft_shift_grid` (default false); a menu without a world (the client's) always allows it.
- **modern_trapdoors**: the dedicated server now defaults to ON when the key is absent (as the registry, game and Server Manager); the start-up notice line
  is gone (it would print at every start). An existing server file without the key now runs modern trapdoors.
- **Process-wide flags shared by client and integrated server** (ext-off finding 5): NOT made per-instance (the mushroom/sponge/fishing/mesher atomics and
  `custom_art`, `illum`, `render::current()` are read all over mc-core without a world at hand). Safe while the client never joins a server during
  an integrated stop; `Remote::new` / `integrated_start` overwrite each other. Documented here; a per-world plumbing is a larger slice.
- `mc_update::COMPAT` not bumped: no packet or id changed (the announcement bit is unchanged; a server may now omit it).
