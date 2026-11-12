# Live-apply audit of the settings rows (2026-11-11, read-only)

Scope: the 232 rows of `crates/mc-settings/src/registry.rs` (Live / NextWorld / Restart), followed into the client
(`gfx_options.rs`, `ext_options.rs`, `settings_store.rs`, `settings_screens.rs`, `vk_backend.rs`, `game.rs`, `net_client`),
the integrated server (`integrated_start.rs`), the dedicated server / Server Manager and the launcher store. No code changed.

## Findings, most severe first

1. **Renderer (Restart) changes live defaults in the running session.** `gfx_options::resolve` takes the defaults of
   `rod_fix` and `lazy_animation` from the *file's* renderer word (`gfx_options.rs:481`, `:489`); an edit runs
   `refresh` -> `effective(false)` (`:704`, `:1791-1799`), so picking OpenGL on a Vulkan session turns the Fishing Line Fix
   off and lazy sprite uploads off at once (`anim_lazy::set_enabled`, `:1797`), and picking Vulkan on GL turns the
   fishing-line fix and lazy animation on inside the vanilla-exact GL renderer, before the restart the row promises.
   Player sees: the fishing line changes look mid-session; GL may get the lazy-animation path it never runs by default.
   Fix: in `effective()` resolve the renderer-dependent defaults with the *running* renderer (as `resolve_gl` does for the
   fallback), keep `o.renderer` = the file word only for `restart_keys`. Confidence: high.
2. **Deep View off only half applies.** The row's switch reaches the server request (`net_client/mod.rs:898`), but the
   hole view in the sky (`game.rs:4698`, `deep_void`) and the fog-edge easing (`game.rs:3861`) read
   `depth_fog::deep_view()`, an env-only `OnceLock` (`depth_fog.rs:36-39`, `MC_DEEP_VIEW`). Player sees: with Deep View off
   the server stops sending the exposed Deep sections but the sky still draws the void through the hole instead of the
   "dark floor" the hint promises. Fix: `deep_void` takes `env && gfx_options::deep_view()`; decide whether the fog edge
   belongs to the same switch (keep the dust/fog per the user's rule). Confidence: medium (visual not checked).
3. **Far Chunks (NextWorld) read live against a join-time REGISTER.** The channel is listed only at join
   (`net_client/mod.rs:820`), but `far_tick` reads `ext_options::current().far_chunks` every tick (`:763`). Turning it off
   mid-session stops the client's distance updates and the 20-tick pruning while the server keeps sending far chunks:
   chunks beyond the render distance pile up until rejoin. Fix: latch the value on `Remote` when REGISTER is sent and use
   the latch in `far_tick`. Confidence: medium-high.
4. **Voice Chat (`voice_enabled`, Live) needs a rejoin to turn on.** The voice channel is in REGISTER only if on at join
   (`net_client/mod.rs:816`); later the engine waits for a session that never comes (`voice/mod.rs:275`). Player sees:
   voice enabled in-game, nobody hears them, no hint. Fix: send a late REGISTER for `mc_voice::control::CHANNEL` when the
   switch goes on in Play (servers already take REGISTER in the tick: `art_net.rs:853`, `biome_net.rs:63`), or show
   "rejoin to apply". Same pattern, lower impact: `command_suggestions` (structured channel at login only,
   `ext_options.rs:147`; falls back to the plain list). Confidence: medium-high.
5. **Illumination is never mirrored from a remote server.** `Remote::new` resets the backports and Custom Art process
   switches (`net_client/mod.rs:469-473`) but not `mc_core::illum` (set only by `integrated_start.rs:88`). The creative
   tabs list Illumination books by `illum::active()` (`backport.rs:290`) = the last single-player world's value; the
   helmet cones follow the client's own NextWorld row live (`game.rs:3577`). Fix: reset `illum` at join, have the server
   announce it (MCRS|Ext or the ench Config) and draw cones by `illum::active()`. Confidence: medium.
6. **Single player: a larger render distance mid-world gets no more chunks with Far Chunks off.** The integrated host's
   view distance is fixed when the world opens (`integrated_start.rs:95-105`); only the far ring (on by default) follows
   later. Fix: push the new radius to the host's player view, or say "next world" for that part. Confidence: medium.
7. **Game save can drop a launcher edit.** `Store::save` writes without comparing the disk stamp
   (`settings_store.rs:147-156`); `reload_if_changed` is skipped while dirty (`:163`) and `poll` runs once a second. A
   launcher edit made while an options screen holds unsaved graphics edits is overwritten. The launcher side re-reads
   before each set (`launcher/src/ext_store.rs:170`). Fix: in `save`, if the stamp moved, re-read and re-apply the
   `edited` keys before writing. Confidence: medium.
8. **Apply labels that do not match the code (wrong "restart / next world" notices, no stale state):**
   `ca-*` rows are Restart but `art reload` re-reads them and re-sends every Hello (`art_net.rs:273-280`; Server
   Manager "Apply settings now", `ui_art.rs:376`) -> Live for the dedicated server. `chunk_prep_thread` (NextWorld) is
   read per bulk packet (`chunk_decode.rs:185`); `fill_order` (`fast_fill`, NextWorld) per frame (`game.rs:2450`);
   `stats_survival_only` (NextWorld) hits the client counters at once (`main.rs:2099-2104`) while the integrated server
   keeps the open-time value. Fix: relabel or latch. Confidence: high (code), low impact.
9. **Latent:** `ext_options::reapply` fills a removed key with the GL default (`ext_options.rs:929`,
   `default_value(false, ..)`); harmless today (no ext key is `ByRenderer`), wrong if one becomes so. Confidence: high.

## Checked and fine
Graphics rows read through `current()` / atomics and `epoch()`; mesh-affecting rows bump a generation and re-mesh
(`game.rs:1580-1641`: relight, slab, leaf cull, face cull, biome blend, vertex palette, solid split; CTM / clear glass /
translucent sort restitch via `ctm_generation`, `main.rs:2776`); mip / anisotropy refeed (`game.rs:1693`); Vulkan
paths, culling, emu thread, entity / sky / cloud switches in `VkState::apply_options` (`vk_backend.rs:764-891`); AA,
render scale, fps cap, frame limiter, uncapped / background fps (`main.rs:2085-2105`, `:3224`); LOD rows polled every
20 ticks (`game/remote.rs:1410`); voice settings per frame with mic reopen on a device change (`voice/engine.rs:313`);
the launcher and the game use the same `mc_settings::file::text_of` defaults. Restart rows `renderer`, `perf_layer`,
`gl_no_error_context`, `vk_tier` and the other dedicated rows are justified as Restart.
