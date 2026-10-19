## D-pending: VK-D, the "Details" toggles (client-side drawing switches, GL renderer)

**What.** Nine graphics keys in `gfx_options.rs` (a separate "Details" block at the end; `MC_GFX_<KEY>` overrides the file) with a launcher group
"Details (Rust client)" (a slider and eight checkboxes, `launcher/src/game.rs::DetailSettings`, written to `rust-graphics.txt`):
`fog_scale` (0.25..4, default 1: multiplies the render-distance fog's start and end; the liquid and Blindness fogs are the game's and untouched),
`sky` (sky planes, the horizon's dark disc and the void box, the sunrise glow), `stars`, `sun_moon`, `clouds`, `animated_textures` (off: no tick of the
block atlas's animated sprites and none of the compass / clock, so water / lava / fire / portal keep the frame the atlas was uploaded with),
`name_tags`, `beacon_beam`, `fps_overlay` (Rust-only, off by default: `N fps` at the top left in the GUI font, hidden while F3 is open).
Defaults = vanilla, so every existing scene is unchanged (`screens.py all`).

**How it skips work.** Each switch guards the call, not the colour: `sky_render.rs` (the CallLists, the fan, the sun / moon quads and their texture
binds, the star list, the void box; the GL state round them stays vanilla's), `game.rs::render_clouds` (before the fog set-up),
`setup_fog` (`scaled_fog`, an exact no-op at 1.0), `Game::tick_block_atlas` / `AtlasAnimator::tick(.., enabled)` and the items-atlas tick in `main.rs`,
`entity_render.rs` (before `render_name_tag`), `block_entity_render.rs` (before `render_beacon`, so the beam angle step is skipped too: draw state only).
No `Random`, tick, or game state depends on any of them. A scene with `animated_textures` off pins the atlas to the stitcher's first frames
(`RenderWorld::pin_first_frames`), not to `anim % frames` (fire_layer_0 starts at strip frame 16 in its list, but is uploaded at frame 0).

**Scenes.** Rust-only look scenes `tools/screens/scenes/vkd_*.txt` render saved worlds of existing captures (a rust-only scene takes the TIME of its
`golden` world, so the sun look uses `sunset`). `vkd_beacon` (world `beacon` in `build_world.py`) is captured from the original: it is the first
scene with a beacon, and needed the scene loader to attach `Beacon` block entities (`world_load.rs`, active when the saved `Levels` > 0, as the
capture's client had ticked it); the beam's turn and scroll follow `World.getTime()`, which a viewed world lacks, so its column is `mask=`ed.
`MC_GFX_BENCH` accepts `clouds` and `animated_textures` (the latter ticks the atlas once per bench frame); `MC_GFX_DIFF` refuses keys that change the picture.

**Alternatives.** `sky` also covering sun / moon / stars (Sodium Extra keeps them separate: followed). Fog scale on the Blindness / liquid fogs (those
are gameplay feedback: left alone). A float in the launcher (a percent integer keeps `Eq` and the file text exact).

**Evidence.** Unit tests: gfx_options (defaults, file, env wins, bad values, clamp, live switching, fog arithmetic), `atlas::animated_textures_off_keeps_frame_zero`,
`debug_info` counter text, launcher (defaults, round trip, file lines). Screens, bench numbers and the pictures: `docs/reports/vk-choices/details.md`.
