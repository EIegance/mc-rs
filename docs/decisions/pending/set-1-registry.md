## D-pending: SET-1 - crate `mc-settings`, the registry table (no behaviour change)

What: `crates/mc-settings` (no dependencies) holds `Setting`, `Page`, the enums and the table: 14 pages, every key of `gfx_options::file_order()`
and `ext_options::KEYS`, the new `option_hints` switch, and the dedicated server's extension keys. Nothing reads it yet (SET-2 onwards).
The client (`settings_registry_tests.rs`) and the Server Manager (`props.rs` test) have it as a dev-dependency only.

Tree as built (design 3b adjusted by 5b): Video (Draw Distance x2 keys, Entity Distance, Rain and Snow, Skin Transparency, Connected (EXT-CTM), Mipmaps, Anisotropic
Filter, Slab Shading Fix, Fishing Line Fix, Watertight Seams + Fog... + Details...), Fog 4, Details 7 (sky ... beacon beam; the FPS Counter
moved to Quality of Life as 3b has it), Performance 7 + Frame Rate... + Vulkan..., Frame Rate 5, Vulkan 8 (incl. SOD-18 `vk_native_model_walk`),
Low-End 3 + Particles..., Particles 10, Music & Sounds 9, Quality of Life 8, Gameplay 5, Advanced 6 + Flight Recorder..., Flight Recorder 3,
Server (Server Manager only) 5. `client_relight` is `Shown::FileOnly`. Every page <= 12 controls + navs.

Adjustments to design 3a, and why:
- **Two keys of one row** (Render Distance, Graph Culling) are two table rows, the OpenGL one `Shown::With(<vulkan key>)`, instead of a
  `PerRenderer` control: every key keeps its own default (`section_graph` on, `section_graph_gl` off), range (2..32 / 2..16) and renderer, and the
  "each key exactly once" tests stay trivial.
- **No `KeyBinding` control**: the zoom key stays in Controls (5b.3); the registry has only the `zoom_key` switch.
- **`Default`** is `DefaultValue` (the prelude trait's name); `Absent` = the key is absent and the vanilla option decides (Max FPS, Draw Distance).
- Sliders carry `low` / `high` extra notches (`End::GameSetting | Off | Unlimited`) and `file_div` (Fog Scale shows 25..400 %, the file holds 0.25..4).
- **Label "Draw Distance"** instead of "Render Distance": "Render Distance: Game Setting" is 150 px, the button text has 148. The vanilla slider on
  Video Settings (5b.2) keeps its own text. Say if another word is wanted ("Render Dist."); the test pins the fit.
- The dedicated server's keys keep `server.properties`' hyphens (`extended-view-distance`); the integrated ones carry `Side::Integrated { server_key }`.
- **Label "Connected"** for `connected_textures`: "Connected Textures: Glass + Panes" is 179 px. Video is now exactly 12 (10 controls + Fog... + Details...).
- `client_relight` is **live** (LIVE-GFX re-meshes on a change), not "start" as the inventory table says.

Defaults are the game's (`GfxOptions::default()`, `ExtOptions::default()`; a client test compares every key). Game and launcher disagree on
(`mc_settings::LAUNCHER_DIFFERENCES`, for SET-5's migration): `stats_per_world` (game off, launcher on), `occlusion_culling` (game on only with
the performance layer, launcher always on), `render_distance` (game no key, launcher 12).

Tests: `mc-settings` (unique keys, labels per page, <= 12 controls + navs, tree reachable from the hub, defaults valid for their control, every
`Label: value` fits 148 px with the vanilla ASCII width table measured from the jar's `font/ascii.png`, one-sentence hints, env alias scheme);
client (`every_key_of_the_code_is_in_the_registry_once`: a new key in `file_order()` / `KEYS` without a row fails; defaults, ranges, choices, apply
times and old env names equal the code's); Server Manager (every `extension` key of `props::KEYS` is a registry server key, same default).
Alternative for the font test: the client's `TextRenderer` needs a GL texture, so the width table is carried in the test instead.
