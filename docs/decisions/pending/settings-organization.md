## D-pending: SET-ORG - one registry, one tree, one file for every non-vanilla setting (design, no code yet)

User 2026-10-24: "we need a whole new system to organize our additional settings trees and folders, its super unorganized
and really bad right now". Rules that bind the design (user-set): every extension option is an in-game setting AND a launcher
setting; graphics options apply live; extension UI reads like vanilla (vanilla buttons / sliders / screens, short labels, no
extra hint text - hints are an off-by-default option); the vanilla Options screen and its vanilla sub-screens stay vanilla,
our additions hang off Options > Extensions...; the launcher is ultra lightweight, 2011-2014 minecraft.net look, punctual
labels, no slogans. EXT-UI (QUEUE, user 2026-10-21) already asked for "one shared settings file".

Status: design only. Sources read: `crates/client/src/{gfx_options,gfx_rows,gfx_screens,ext_options,ext_rows,ext_screens,
options_screens,options}.rs`, `crates/launcher/src/{game,extensions_tab,ext_file,main}.rs`, `crates/mc-server/src/settings.rs`,
`crates/server-manager/src/props.rs`, `tools/screens/scenes/{gui,xui,vkui}_*.txt`.

---

### 1. Inventory (as of c20cc6be)

Abbreviations. Game paths: **RG** = Options > Video Settings > Rust Graphics... (also reachable as Options > Extensions... >
Graphics... > Rust Graphics...); **EX** = Options > Extensions.... Launcher: everything is on the **Extensions** tab, one long
scrolling page; `A > b` = section A, collapsible b. Files (all in the Rust client's game folder `run/client-rust/` unless
said): **G** = `rust-graphics.txt`, **E** = `rust-extensions.txt`, **L** = `run/launcher.json`, **O** = `options.txt`,
**SP** = a server's `server.properties`. Apply: live / world (next world or server) / restart. Rend.: both / GL / VK.

#### 1a. Client graphics keys (`gfx_options.rs`, rows in `gfx_rows.rs`, file G, launcher struct `GraphicsSettings` in L)

| Key | Game label | Game path | Launcher place and label | Default | Apply | Rend. |
|---|---|---|---|---|---|---|
| `renderer` | Renderer | RG > Renderer | Graphics "Renderer" | gl | restart | both |
| `vk_tier` | Vulkan Tier | RG > Renderer | Graphics > Advanced (Vulkan) "Tier" | auto | restart | VK |
| `terrain_path` `particle_path` `entity_path` `gui_path` `sky_path` `item_path` | Terrain / Particles / Entities / GUI and Text / Sky / Items | RG > Renderer | Graphics > Advanced (Vulkan) "Draw paths" | native | live | VK |
| `gpu_culling` | GPU Culling | RG > Renderer | Graphics > Advanced (Vulkan) "GPU-driven terrain culling" | on | live | VK |
| `section_graph` | Graph Culling | RG > Renderer | Performance "Graph culling of the terrain (Vulkan)" | on | live | VK |
| `vk_watertight_seams` | Watertight Seams | RG > Renderer | Performance "Watertight terrain seams (Vulkan)" | on (look change) | live | VK |
| `emu_thread` | Emulator Thread | RG > Renderer | Graphics > Advanced (Vulkan) "GL emulator on a worker thread" | on | live | VK |
| `lazy_animation` | Lazy Animated Textures | RG > Performance | Graphics "Lazy animated textures" | gl off / vk on | live | both |
| `particle_culling` | Particle Culling | RG > Performance | Performance "Particle frustum culling" | on | live | both |
| `section_graph_gl` | Graph Culling (OpenGL) | RG > Performance | Performance "Graph culling with OpenGL" | off | live | GL |
| `vk_gpu_translucent` | GPU Translucent | RG > Performance | Graphics > Advanced (Vulkan) "GPU-driven translucent pass" | on | live | VK |
| `fps_limit` | Max FPS | RG > Performance **and** Video Settings (slider in Advanced OpenGL's place) | Performance "Max FPS from the game" + slider | absent = Game Setting | live | both |
| `frame_limiter` | Frame Limiter | RG > Performance | Performance > Advanced "Frame limiter" | smooth | live | both |
| `limiter_point` | Limiter Point | RG > Performance | Performance > Advanced "waits" | before_present | live | both |
| `vk_vertex_palette` | Compact Vertices | RG > Performance | Performance "Compact terrain vertices (Vulkan)" | on | live (remesh) | VK |
| `entity_indirect` | Indirect Entity Draws | RG > Performance | Graphics > Advanced (Vulkan) "Indirect entity draws" | on | live | VK |
| `particle_amount_{block_break,explosion,smoke,water,potion,crit,portal,redstone,flame,other}` | Block Break ... Other | RG > Performance > Particle Amounts | Graphics > Particles | 100 | live | both |
| `potion_particles` | Potion Swirls | RG > Performance > Particle Amounts | Graphics > Particles "Potion swirls of mobs and witches" | on | live | both |
| `far_block_particles` | Far Block Chips | RG > Performance > Particle Amounts | Graphics > Particles "Block-break particles beyond 8 blocks" | on | live | both |
| `sky` `stars` `sun_moon` `clouds` `animated_textures` `name_tags` `beacon_beam` | Sky ... Beacon Beams | RG > Details | Graphics > Sky, clouds and details | on | live | both |
| `fps_overlay` | FPS Counter | RG > Details | Graphics > Sky, clouds and details "FPS counter" | off | live | both |
| `fog_scale` | Fog Scale | RG > Details | Graphics > Fog "Fog distance" | 1 | live | both |
| `rod_fix` | Fishing Line Fix | RG > Details | Graphics "Fishing line from the rod's tip" | gl off / vk on | live | both |
| `mipmap_levels` | Mipmaps | RG > Details | Graphics > Texture filtering (Vulkan) | 0 (Off) | live | VK |
| `anisotropic` | Anisotropic Filter | RG > Details | Graphics > Texture filtering (Vulkan) | off | live | VK |
| `slab_shading_fix` | Slab Shading Fix | RG > Lighting (a one-row page) | Graphics "Slab shading fix" | off | live (module doc still says "read at start-up") | both |
| `fog_mode` | Fog Mode | RG > Fog | Graphics > Fog "Fog mode" (other choice labels: "Preset (OptiFine's Fog Start)") | vanilla | live | both (curve VK) |
| `fog_start` | Fog Start | RG > Fog | Graphics > Fog "Fog start" (labels "0.8 (thin)" ...) | 0.8 | live | both |
| `fog_curve` | (editor) | RG > Fog > Edit Fog Curve... | Graphics > Fog "Fog curve" (text field) | `0.25:0,1:1` | live | VK |
| `weather_opacity` | Rain and Snow | RG > Fog | Graphics > Weather and zoom "Rain and snow" | 100 | live | both |
| `sound_master` `sound_music` `sound_jukebox` `sound_weather` `sound_blocks` `sound_hostile` `sound_friendly` `sound_players` `sound_ambient` | Master Volume ... Ambient/Environment | **Options > Music & Sounds...** (a `gfx_screens` page) | **Graphics** > Sound volumes | 100 | live | both |
| `zoom_key` | none in game | (binding only: Options > Controls, 15th key, `key_key.zoom` in O) | **Graphics** > Weather and zoom "Zoom key (hold C)" | on | live | both |
| `render_distance` | Render Distance | Video Settings (vanilla button turned into a 2..32 slider) | Graphics "Render distance (Vulkan)" | client: absent (presets); launcher writes 12 | live | VK |
| `render_distance_gl` | Render Distance | Video Settings (same slider, 2..16) | Graphics "OpenGL render distance: the game's option" + slider | absent | live | GL |
| `client_relight` | none | none (SRL-4 removed both checkboxes) | none | off | start | both |

#### 1b. Client extension keys (`ext_options.rs`, rows in `ext_rows.rs`, file E, launcher fields of `Settings` in L, also passed as flags + env vars)

| Key | Game label | Game path | Launcher place and label | Default | Apply | Side |
|---|---|---|---|---|---|---|
| `ctrl_sprint` | Ctrl to Sprint | EX > Gameplay | Gameplay "Ctrl to sprint" | off | live | client |
| `instant_travel` | Instant Travel | EX > Gameplay | Gameplay "Instant dimension travel" (field `instant_dimension_travel`) | on | live | client |
| `stats_per_world` | Stats per World | EX > Gameplay | Gameplay "Stats and achievements per world / server" | **client off, launcher on** | world | client |
| `modern_stats_screen` | Modern Stats Screen | EX > Gameplay | Gameplay "Modern statistics screen" | off | live | client |
| `enchanting_hints` | Enchanting Hints | EX > **Gameplay** | **Single-player world** "Enchanting hints" | off | live | client |
| `share_skin` | Share My Skin | EX > Gameplay | Gameplay "Share my skin with other Rust players" | on | world | client |
| `entity_distance` | Entity Distance | EX > Graphics | Graphics "Entity render distance" (field `entity_distance_percent`) | 100 | live | client |
| `skin_transparency` | Skin Transparency | EX > Graphics | Graphics "Skin transparency" | off | live | client |
| `cull_leaves` | Cull Leaves | EX > Graphics | Graphics "Cull leaves" | off | live | client |
| `perf_layer` | Performance Layer | EX > Performance | Performance "Performance layer" | on | restart | client |
| `fill_order` | Chunk Fill | EX > Performance | Performance "Chunk fill order" (field `fast_chunk_fill`) | vanilla | world | client |
| `occlusion_culling` | Occlusion Culling | EX > Performance | Performance "Occlusion culling" | **client cfg(perf-layer), launcher on** | live | client |
| `background_fps` | Background FPS | EX > Performance | Performance "Background FPS cap" | 0 (off) | live | client |
| `uncapped_fps` | Uncapped FPS | EX > Performance | Performance > Advanced "Uncapped frame rate (perf testing)" | off | live | client |
| `simulation_distance` | Simulation | EX > Single-Player World | Single-player world "Simulation distance" | 7 | world | integrated server |
| `server_view_distance` | Server View | EX > Single-Player World | Single-player world "Server view distance" | 10 | world | integrated server |
| `announce_achievements` | Announce Achievements | EX > Single-Player World | Single-player world "Announce achievements" | off | world | integrated server |
| `enchanting_rework` | Enchanting Rework | EX > Single-Player World | Single-player world "Enchanting rework" | off | world | integrated server |
| `flight_recorder` | Flight Recorder | EX > Flight Recorder | Flight recorder | on | live | client |
| `flight_seconds` | Seconds Kept | EX > Flight Recorder | Flight recorder "Seconds kept" | 30 | live | client |
| `flight_key` | Capture Key | EX > Flight Recorder | Flight recorder "Capture key: F3 +" | R | live | client |

#### 1c. Server-side extension keys (dedicated server, `mc-server/src/settings.rs`; edited in the Server Manager, `server-manager/src/props.rs`)

`extended-view-distance` (false), `max-lod-render-distance` (0, stored, unused), `simulation-distance` (7),
`monster-spawn-max-light` (7), `server-relight` (false), `share-skins` (true), `enchanting-rework` (false),
`announce-achievements` (false). Plus `enchanting-rework.properties` next to `server.properties` (the rework's numbers,
`mc-core/src/ench_ext/config.rs`; the client game folder has its own copy for single player, written on first use).

#### 1d. Environment-only knobs a player could want

`MC_VK_DEVICE` (which graphics card - laptops with two GPUs), `MC_SOUND=off|null`, `MC_VK_FOG_RADIAL=0` (planar fog),
`MC_PERF_WORKERS` (mesh-ahead threads), `MC_VANILLA_MENUS=1` (the screens' parity mode). About 100 more `MC_*` variables are
debug / bench / trace switches and stay environment-only.

#### 1e. Launcher-only settings (stay in `launcher.json`)

`username`, `build`, `memory_mb`, `server_port`, `join_local_server`, `profile`, `texture_pack`, `launcher_dark`.

#### 1f. Files and folders written today

| Path | Writer | What |
|---|---|---|
| `run/launcher.json` | launcher | launcher-only settings **and a full copy of every extension value** (`Settings` + nested `GraphicsSettings`, `DetailSettings`, `FogSettings`, `MipSettings`) |
| `run/client-rust/rust-graphics.txt` | launcher at every launch (all keys); game on screen close (`# written by the game` header) | 1a |
| `run/client-rust/rust-extensions.txt` | launcher at every launch; game on every edit (same header) | 1b |
| `run/client-rust/options.txt` | game (vanilla format); launcher `set_option` | vanilla options + `key_key.zoom`; `viewDistance` is kept in step with `render_distance*` |
| `run/client-rust/enchanting-rework.properties` | game, first use | the rework's numbers (single player) |
| `run/profiles.json`, `run/profiles/<p>/stats/` | launcher, game | profiles, per-world stats (data, not settings) |
| `<server>/server.properties`, `<server>/enchanting-rework.properties` | Server Manager, server | 1c |
| `<manager dir>/manager.json` | Server Manager | its own settings |
| `run/client-rust/flight-recorder/` | game | captures (output, not settings) |

### 2. Where the mess is

1. **Two trees, two entry points, one mental category.** "Graphics" settings live in two trees: Rust Graphics (under Video
   Settings) and Extensions > Graphics (Entity Distance, Skin Transparency, Cull Leaves), which links back into Rust Graphics.
   Both trees have a page called **Performance**: Particle Culling, Lazy Animation, GPU Translucent, Compact Vertices, Indirect
   Entity Draws and Max FPS on one; Performance Layer, Occlusion Culling, Background FPS and Uncapped FPS on the other. The frame
   rate is split over three places (Video Settings slider, RG > Performance, EX > Performance).
2. **Vanilla screens are modified**, against the rule: Options has "Music & Sounds..." in the free slot; Video Settings has VSync
   moved, 3D Anaglyph and Advanced OpenGL removed, a Max FPS slider, "Rust Graphics..." and a 2..32 render distance slider instead
   of the Far / Normal / Short / Tiny button; Controls lists a 15th key (Zoom) at a 22 px pitch instead of 24. Only the
   Extensions... / Done split on Options is the agreed hook. (The parity mode `MC_VANILLA_MENUS` hides all of it for the oracle
   scenes, which is why nobody noticed in tests.)
3. **Rows on the wrong page.** Sound volumes and the zoom key are under the launcher's *Graphics* section and in
   `rust-graphics.txt`. Particle Amounts (a look change) sit under Performance. Watertight Seams (a look change) is under the
   launcher's Performance. Mipmaps / Anisotropic and Fishing Line Fix are on Details. Slab Shading Fix has a one-row Lighting
   page. Enchanting Hints is on Gameplay in game and on Single-player world in the launcher. Vulkan rows are spread over RG >
   Renderer, RG > Performance, launcher Performance and launcher Graphics > Advanced (Vulkan).
4. **Settings in one place only.** No in-game toggle for `zoom_key`; `client_relight` is file-only; `render_distance_gl`'s "follow
   the game" checkbox exists only in the launcher; single player has no `server-relight` / `monster-spawn-max-light` though the
   dedicated server has them; `MC_VK_DEVICE`, `MC_SOUND`, `MC_VK_FOG_RADIAL` are environment-only.
5. **Duplicated rows.** Max FPS is a row twice in game (Video Settings and RG > Performance). Every option is defined three times
   - the game's row table (`gfx_rows.rs` / `ext_rows.rs`), the launcher's widget code (`extensions_tab.rs`) and the launcher's
   own constants, ranges, labels and defaults (`game.rs`: `GPU_CULLING_DEFAULT`, `PARTICLE_AMOUNTS`, `SOUND_LEVELS`,
   `FOG_MODES`, ...) - plus two `Row` types, two `Control` enums, two `Page` enums, two screen implementations, two stores, two
   "game wrote this file" adoption paths (`adopt_game_graphics`, `adopt_game_extensions`).
6. **Inconsistent names.** Nearly every label differs between game and launcher ("Ctrl to Sprint" / "Ctrl to sprint", "Instant
   Travel" / "Instant dimension travel", "GPU Culling" / "GPU-driven terrain culling", "Uncapped FPS" / "Uncapped frame rate (perf
   testing)", "Fog Scale" / "Fog distance" ...). Field names differ from file keys (`instant_dimension_travel`,
   `entity_distance_percent`, `fast_chunk_fill`). The client sends `share_skin`, the server reads `share-skins`. Environment names
   follow two schemes: generic `MC_GFX_<KEY>` and bespoke `MC_CTRL_SPRINT`, `MC_INTEGRATED_VIEW` (= `server_view_distance`),
   `MC_INSTANT_TRAVEL` (whose flag is the inverted `--vanilla-dimension-screen`), `MC_LAZY_ANIMATION` next to
   `MC_GFX_LAZY_ANIMATION`.
7. **Diverging defaults.** `stats_per_world`: client off, launcher on. `occlusion_culling`: client follows the build, launcher on.
   `render_distance`: client absent (presets), launcher 12. Because the launcher writes every key at each launch, a default
   changed in a new version never reaches a player who used the launcher once.
8. **Three ways in for the same value.** For 1b the launcher passes a flag, an environment variable and the file; the variable
   wins over the file in game, so the game's own edit only survives because the launcher adopts the file before it writes the
   variables again. Fragile, and impossible to explain on a screen.
9. **Hint text everywhere.** Every in-game row has a paragraph tooltip that always shows; pages have footer notes ("These settings
   belong to the Rust client..."); every launcher checkbox has a description line under it and a hover naming file keys and
   environment variables; launcher hovers say "takes effect at the next start" for options the game applies live.

### 3. Proposal

#### 3a. One registry (new crate `crates/mc-settings`, no dependencies)

The launcher depends on `mc-core` but not on the client, the Server Manager on neither; a tiny data-only crate both (and the
client) depend on is the one place an option is added.

```rust
pub struct Setting {
    pub key: &'static str,          // file key, snake_case, never renamed (the file and the env override use it)
    pub page: PageId,               // the one page that shows it
    pub label: &'static str,        // vanilla-style short label, the SAME text in game and launcher
    pub control: Control,           // Toggle | Choice(&[(value, label)]) | Slider { min, max, step, unit, low: Option<End>, high: Option<End> }
                                    //  | PerRenderer { gl: &'static str, vk: &'static str } (one row, two keys) | KeyBinding | FogCurve
    pub default: Default,           // Fixed(&str) | ByRenderer { gl, vk } | ByBuild { perf_layer, faithful }
    pub apply: Apply,               // Live | NextWorld | Restart
    pub renderer: Renderer,         // Both | Gl | Vulkan
    pub side: Side,                 // Client | Integrated { server_key } | Dedicated { server_key }
    pub needs: Option<&'static str>,// a toggle that must be on (greyed otherwise)
    pub hint: &'static str,         // ONE short sentence; shown only with Option Hints ON
    pub env_aliases: &'static [&'static str], // old variable names still honoured (MC_CTRL_SPRINT, MC_GFX_X, ...)
    pub shown: Shown,               // Everywhere | FileOnly (client_relight)
}
pub struct Page { id: PageId, title: &'static str, parent: Option<PageId>, nav: &'static str /* "Frame Rate..." */ }
pub static PAGES: &[Page]; pub static SETTINGS: &[Setting];
```

`End` is a slider end that means something else: `Game Setting` (no key: the vanilla option decides; Max FPS, Render
Distance), `Off` (Background FPS), `Unlimited`. Values are kept as strings in the file's words; the client keeps its typed
views (`GfxOptions`, `ExtOptions`) built from the one store so the ~40 reading modules do not change.

`PerRenderer` makes one row out of today's key pairs: **Render Distance** (`render_distance_gl` / `render_distance`) and
**Graph Culling** (`section_graph_gl` / `section_graph`); the row edits the running renderer's key in game and the selected
renderer's key in the launcher. Both values are kept.

#### 3b. The tree (both in game and in the launcher)

Rule for categories: **Video** = changes the look by taste; **Performance** = speed with the identical picture; **Low-End** =
speed that changes the picture (all vanilla by default); **Gameplay** = what the (integrated) server does. At most **12 controls
+ navs per page** (6 rows of vanilla's 2-column grid); overflow becomes a "..." sub-page, never a scroll bar.

```
Extensions
  Video...              Render Distance [PerRenderer, Game Setting notch]  Entity Distance  Rain and Snow
                        Skin Transparency  Mipmaps(VK)  Anisotropic Filter(VK)  Slab Shading Fix  Fishing Line Fix
                        Watertight Seams(VK)  Fog...
    Fog...              Fog Mode  Fog Start  Fog Scale  Edit Fog Curve...(VK)
  Performance...        Renderer  Performance Layer  Chunk Fill  Occlusion Culling  Particle Culling
                        Lazy Animation  Graph Culling [PerRenderer]  Frame Rate...  Vulkan...
    Frame Rate...       Max FPS [Game Setting notch]  Frame Limiter  Limiter Point  Background FPS  Uncapped FPS
    Vulkan...           Vulkan Tier  GPU Culling  GPU Translucent  Compact Vertices  Indirect Entities  Emulator Thread
  Low-End...            Cull Leaves  Far Block Chips  Potion Swirls  Particles...  Details...   (+ LOWEND: Render Scale ...)
    Particles...        the 10 particle amount sliders
    Details...          Sky  Stars  Sun and Moon  Clouds  Animated Textures  Name Tags  Beacon Beams
  Music & Sounds...     the 9 volume sliders
  Quality of Life...    Ctrl to Sprint  Zoom Key  Zoom: C [KeyBinding]  Instant Travel  Modern Stats Screen
                        Stats per World  Share My Skin  FPS Counter  Option Hints
  Gameplay...           Simulation  Server View  Announce Achievements  Enchanting Rework  Enchanting Hints
                        (later, user call: Server Relight, Monster Spawn Light for single player)
  Advanced...           Terrain  Particles  Entities  GUI and Text  Sky  Items (the VK draw paths)  Flight Recorder...
    Flight Recorder...  Flight Recorder  Seconds Kept  Capture Key
  (FileOnly: client_relight)
```

Added by INTEG-1 (2026-10-24, keys that landed after this design): Vulkan page also holds `vk_opaque_front_to_back`, `vk_solid_split`, `vk_cached_clouds` (11 controls); Fog holds `depth_fog` (5); Quality of Life gets two sub-pages, Zoom... (`zoom_key` moved there with `zoom_amount`, `zoom_easing`, `zoom_easing_speed`, `zoom_scroll`, `zoom_hide`) and Light Overlay... (the six `light_overlay*` keys). Labels: "Connected Tex." (values Off, Pack, Glass, Glass+Panes) and "Render Dist." ("Render Distance: Game Setting" is 150 px, over the 148 px limit).

Page sizes: Video 10, Fog 4, Performance 9, Frame Rate 5, Vulkan 6, Low-End 5, Particles 10, Details 7, Music & Sounds 9,
Quality of Life 9, Gameplay 5, Advanced 7, Flight 3 - all within 12. Label renames to fit `Label: Value` in a 150 px button:
"Lazy Animated Textures" -> "Lazy Animation", "Indirect Entity Draws" -> "Indirect Entities", "Graph Culling (OpenGL)" merged.

**Vanilla screens go back to vanilla** in normal mode too: Options loses Music & Sounds... (keeps the Extensions... / Done split),
Video Settings gets back Anaglyph, Advanced OpenGL, VSync in its place and the Far / Normal / Short / Tiny button, Controls
lists 14 keys at 24 px. When a vanilla control an extension overrides is touched (Render Distance, Max Framerate) the override
is released (the row goes back to its Game Setting notch), so the vanilla button never looks dead.

**Renderer-specific rows**: greyed (vanilla's inactive button) when this build has Vulkan but the other renderer runs; hidden
when the build has no Vulkan at all (a page whose rows are all hidden loses its nav button too). One status line under the rows
while any row is greyed: `Needs the Vulkan renderer.` - status, not a hint.

**Reset**: every page has a **Defaults** button (left of Done, the same split as Options' Extensions... / Done). It sets the
rows of that page (not its sub-pages) to their defaults - for the running renderer where the default depends on it - and
shows the vanilla-style confirm screen ("Reset Performance to the defaults?" Yes / Cancel, like 1.6.4's delete-world screen).

**Hints**: one key `option_hints` (default off, Quality of Life page). Off: no tooltips, no footer notes, launcher shows the
bare controls. On: the registry's one-sentence hint as the vanilla-style tooltip / launcher hover. Status lines stay always:
`Restart to apply: Renderer`, `Applies to the next world: Simulation`.

#### 3c. Files

- **One file**: `<game dir>/rust-extensions.txt`, format 2: header `# Rust client extensions (format 2)`, `# [Video]` comment
  lines per page, keys in registry order, **only keys that differ from the default** (so a changed default reaches players),
  unknown keys kept at the end. Game and launcher both read and write it; it is the truth. The game re-reads it when its mtime
  changes (checked once a second) and applies live keys, so a launcher edit during play applies at once; the launcher re-reads
  it the same way. No `# written by the game` adoption, no flags, no environment variables for options.
- `launcher.json` keeps only 1e. `options.txt` goes back to vanilla content plus what vanilla writes (the zoom binding moves to
  `zoom_key_binding=<lwjgl code>`). `enchanting-rework.properties` stays a separate data file (it is a tuning table shared with
  servers, not a UI setting); its row links to it. `server.properties` keeps the dedicated server's extension keys; the Server
  Manager's extension rows come from the registry's `Dedicated` / `Integrated` entries (labels match the game's Gameplay page).
- Environment: one test / bench override `MC_OPT_<KEY>` (wins over the file, never written back); the old names are registry
  `env_aliases`, so no bench script breaks. The launcher passes only `--extensions <path>`.

#### 3d. Migration (no user value lost)

Run once by whichever starts first (launcher or game), when `rust-extensions.txt` has no format-2 header:
1. The launcher first does what it does today: adopt game-written G and E into its `Settings` (the newest values).
2. Values, highest first: game-written E / G, then the launcher's `launcher.json` copy, then launcher-written E / G (a game
   started by hand without the launcher only has steps 3-5's files).
3. `key_key.zoom` from `options.txt` -> `zoom_key_binding` (the options.txt line is left alone).
4. Write format 2 with every value that differs from its default. A value equal to today's default is dropped: the same picture
   today, and it follows a future default change (the launcher wrote every key, so a "chosen" default cannot be told apart).
5. Rename `rust-graphics.txt` to `rust-graphics.txt.old` (never delete); `launcher.json` loses the extension fields at its next
   save (serde still reads them for step 2 for one version).
Known asymmetries resolved: `stats_per_world` takes the launcher's value when the launcher ever ran (it passed it at every
launch, so that is what the player had); `render_distance` 12 from the launcher stays 12 (not the default, kept).

### 4. In-game navigation: two alternatives (mockups at 854x480, GUI scale 2 = 427x240 GUI pixels; 1 char ~ 5 px, 1 line ~ 12 px)

#### Alternative A - hub of category buttons (recommended)

Vanilla's own idiom (Options > Video Settings..., Controls...): a hub in Options' grid, each button opens a page, a page's
"..." buttons open its sub-pages, Done goes up one level. Uses the existing `ext_screens.rs` layout code; works down to
vanilla's 320 px minimum width.

```
+-------------------------------------------------------------------------------------+
|                                     Extensions                                      |  y 15
|           [          Video...          ]  [       Performance...       ]           |  y 28
|           [         Low-End...         ]  [     Music & Sounds...      ]           |  y 52
|           [     Quality of Life...     ]  [        Gameplay...         ]           |  y 76
|           [        Advanced...         ]                                            |  y 100
|                                                                                     |
|                                                                                     |
|                                                                                     |
|                      [                 Done                 ]                      |  y 208
+-------------------------------------------------------------------------------------+

+-------------------------------------------------------------------------------------+
|                                     Performance                                     |
|           [      Renderer: Vulkan      ]  [   Performance Layer: ON    ]           |
|           [    Chunk Fill: Vanilla     ]  [   Occlusion Culling: ON    ]           |
|           [    Particle Culling: ON    ]  [    Lazy Animation: ON      ]           |
|           [     Graph Culling: ON      ]  [       Frame Rate...        ]           |
|           [         Vulkan...          ]                                            |
|                                                                                     |
|                             Restart to apply: Renderer                              |  only when pending
|           [          Defaults          ]  [            Done            ]           |
+-------------------------------------------------------------------------------------+

+-------------------------------------------------------------------------------------+   OpenGL running:
|                                       Vulkan                                        |   every row greyed
|           [::::: Vulkan Tier: Auto ::::]  [:::: GPU Culling: ON :::::::]           |
|           [:: GPU Translucent: ON :::::]  [:: Compact Vertices: ON ::::]           |
|           [:: Indirect Entities: ON :::]  [:: Emulator Thread: ON :::::]           |
|                                                                                     |
|                              Needs the Vulkan renderer.                             |
|           [          Defaults          ]  [            Done            ]           |
+-------------------------------------------------------------------------------------+
```

#### Alternative B - one screen with a tab column

One Extensions screen; a column of category buttons on the left, the selected one drawn inactive (how 1.6.4's Statistics
screen marks its General / Blocks / Items tab); the page's rows on the right; sub-pages open in the right pane, Done there goes
back to the parent pane. Faster to hop between categories, but it needs ~412 GUI px of width: at GUI scale 3 on a 1024x768
window (341 px) it must fall back to a single 200 px column with Previous / Next paging, and every label must fit 145 px.

```
+-------------------------------------------------------------------------------------+
|                                     Performance                                     |
| [      Video       ]  [     Renderer: Vulkan     ] [  Performance Layer: ON   ]    |
| [:: Performance :::]  [   Chunk Fill: Vanilla    ] [  Occlusion Culling: ON   ]    |
| [     Low-End      ]  [   Particle Culling: ON   ] [    Lazy Animation: ON   ]    |
| [  Music & Sounds  ]  [    Graph Culling: ON     ] [      Frame Rate...      ]    |
| [ Quality of Life  ]  [        Vulkan...         ]                                 |
| [     Gameplay     ]                                                               |
| [     Advanced     ]          Restart to apply: Renderer                           |
|                       [        Defaults          ] [          Done           ]    |
+-------------------------------------------------------------------------------------+
  tabs x 4..104 (pitch 24 from y 28), columns x 110..255 and 263..408 (145 wide), Done row y 208
```

#### Launcher (both alternatives)

The Extensions tab becomes a two-pane page in the existing theme: a plain category list on the left (sub-pages indented, so
every page is one click), the page's controls on the right with the **same labels in the same order** (checkbox = Toggle,
drop-down = Choice, slider with unit = Slider, key box = KeyBinding), a **Defaults** button by the page title, no description
lines, hover text only with Option Hints on. Rows for the renderer not selected are greyed; Vulkan rows are hidden when the
launcher's build list has no Vulkan client.

```
 [ Play ][ Profiles ][ Worlds ][ Extensions ][ NBT viewer ]
 +--------------------+-----------------------------------------------------------+
 | Video              |  PERFORMANCE                                  [Defaults]  |
 |   Fog              |  Renderer           [ Vulkan        v ]                   |
 | > Performance      |  [x] Performance Layer                                    |
 |   Frame Rate       |  Chunk Fill         [ Vanilla       v ]                   |
 |   Vulkan           |  [x] Occlusion Culling                                    |
 | Low-End            |  [x] Particle Culling                                     |
 |   Particles        |  [x] Lazy Animation                                       |
 |   Details          |  [x] Graph Culling                                        |
 | Music & Sounds     |                                                           |
 | Quality of Life    |                                                           |
 | Gameplay           |                                                           |
 | Advanced           |                                                           |
 |   Flight Recorder  |                                                           |
 +--------------------+-----------------------------------------------------------+
```

### 5. Decisions the user should confirm

1. Alternative A (recommended) or B.
2. Music & Sounds..., the Max FPS slider, Rust Graphics... and the 2..32 render distance slider leave the vanilla screens (the
   rule says so; Render Distance becomes Extensions > Video with a Game Setting notch).
3. The zoom binding leaves Controls for Quality of Life.
4. Details (sky, stars, clouds, name tags ...) under Low-End rather than Video.
5. The file stores only non-default values (defaults changed later reach the player).

### 5b. Decided (user, 2026-10-24)

1. **Alternative A** (category hub).
2. The 2..32 **Render Distance slider stays on Video Settings** and **Music & Sounds... stays on Options** (user: raising the render distance must need no extra step; Music & Sounds sits in Options as in modern Minecraft). Everything else non-vanilla leaves the vanilla screens. SET-4 keeps these two.
3. Coordinator call: the **zoom key stays in Controls** (where players look for key bindings; OptiFine does the same).
4. **Details (sky, stars, sun and moon, clouds, animated textures, name tags, beacon beams) go under Video**, not Low-End.
5. Coordinator call: the file stores only non-default values.
6. (user, 2026-10-24 evening) Video Settings KEEPS a "Rust Graphics..." button in the slot it had: a second way into the same registry pages (opens Extensions > Video, Done returns to Video Settings). SET-4 restores it; it is the one deliberate extra on a vanilla screen besides 5b.2.

### 6. Implementation slices (Sonnet; in order)

| Id | Size | What | Files | Tests |
|---|---|---|---|---|
| SET-1 | M | Crate `mc-settings`: `Setting`, `Page`, enums, the full table of 3b (every key of 1a / 1b / 1c, labels, one-sentence hints, defaults, apply, renderer, side, env aliases). No behaviour change. | `crates/mc-settings/{Cargo.toml,src/lib.rs,src/registry.rs}`, workspace `Cargo.toml` | unique keys and labels per page; every page <= 12 controls + navs and reachable from the hub; defaults are valid values; every key of `gfx_options::file_order()` and `ext_options::KEYS` is in the registry (test in the client); `Label: widest value` fits 150 px (148 inner) with the client's `font.rs` widths (test in the client) |
| SET-2 | M | One client store `settings_store.rs`: reads `rust-extensions.txt` format 2, migration 3d (game side), `MC_OPT_<KEY>` + aliases, writes non-defaults, typed views `GfxOptions` / `ExtOptions` from it, live / next-world / restart lists from the registry, mtime re-read. Old `gfx_options::Store` / `ext_options` store removed. | `crates/client/src/{settings_store,gfx_options,ext_options,main}.rs` | migration cases (only G, only E, both game-written, launcher-written, options.txt zoom line, unknown keys survive, `.old` rename, no delete); precedence; default-dropping; re-read applies live keys only; existing `gfx_options` / `ext_options` tests keep passing through the views |
| SET-3 | M | Generic in-game screens from the registry (Alternative A or B per decision): hub, pages, sub-pages, Defaults + confirm, greyed / hidden rule, `option_hints` gating tooltips, status lines, KeyBinding and PerRenderer controls; fog curve editor kept. Delete `gfx_screens.rs`, `gfx_rows.rs`, `ext_rows.rs`. | `crates/client/src/{ext_screens,fog_curve_screen,main}.rs`, `tools/screens/scenes/xui_ext_*.txt`, `vkui_*.txt` | layout fit per page at 320 and 427 px width; ids do not clash; Defaults resets only its page; screens-tool scenes: every `gui_*` / `menu_*` (parity) scene byte-identical; new `xui_ext_<page>` Rust-only scenes replace `vkui_*` and old `xui_ext_*` |
| SET-4 | S | Vanilla screens back to vanilla in normal mode (Options without Music & Sounds..., Video Settings = `VANILLA_SLOTS`, Controls 14 keys at 24 px; Extensions... / Done split stays); touching Render Distance / Max Framerate releases the override. | `crates/client/src/options_screens.rs`, scenes `xui_options*.txt`, `xui_video.txt`, `xui_controls.txt`, `vkui_video*.txt` | Video Settings and Controls button lists equal the parity mode's; Options equals parity except the split row; release-override unit test; `gui_*` scenes unchanged |
| SET-5 | M | Launcher Extensions tab from the registry (left list + page panel, Defaults, hints-gated hover), reads / writes only `rust-extensions.txt`, launches with `--extensions <path>` only; launcher-side migration 3d (steps 1, 2, 5); `GraphicsSettings` and the extension fields of `Settings`, `ext_file.rs` adoption and duplicated constants removed. | `crates/launcher/src/{extensions_tab,game,ext_file,main}.rs`, `Cargo.toml` (+ `mc-settings`) | rewrite `game_graphics_tests.rs`: the launch command carries no `MC_*` option variables or option flags; old `launcher.json` + G + E migrate without loss; every registry page has a panel with its rows in order |
| SET-6 | S | Server Manager extension rows from the registry (`Dedicated` / `Integrated` entries; labels match the game's Gameplay page); `share-skins` documented as the server permission next to the client's `share_skin`. | `crates/server-manager/src/{props,ui_props}.rs` | props table equals the registry's server rows; existing props tests pass |
| SET-7 | S | Docs: one generated settings reference (`docs/ref/SETTINGS.md` from a `#[test] #[ignore]` printer), env var names in `docs/ref/COMMANDS.md`, QUEUE rows EXT-UI / LIVE-GFX / LOWEND point at the registry ("add a row to `mc-settings`"). | `docs/ref/*` | printer output equals the committed file |

Later, user call: single-player rows for `server-relight` and `monster-spawn-max-light`; registry rows for `MC_VK_DEVICE`
(Advanced > Graphics Card) and `MC_SOUND`.
