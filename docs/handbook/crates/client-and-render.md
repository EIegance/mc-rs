# Client and Renderers (client, render-vk, render-gl, mc-model)

Part of the project handbook (`docs/handbook/README.md`). Verified against the code at commit ed83f181a on 2026-11-27.

## 1. Purpose

Four crates make the game window:

| crate | what it is | builds |
|---|---|---|
| `crates/client` (package `client`) | The Rust client: window, main loop, GUI screens, input, sound, the network client, the start of the integrated (single-player) server, resource loading from the user's own `client.jar`, chunk meshing and its queues/threads, entity/particle/sky/weather rendering code, the settings screens and the settings store, the flight recorder, screenshot/scene modes, the GPU micro-bench, HDR, Shine, CTM, dynamic lights, inventory sorting and mouse tweaks screens. | exe `mc-client` (`crates/client/src/main.rs`) |
| `crates/render-vk` | The Vulkan backend: instance/device/caps, frame loop and swapchain, a fixed-function **GL emulator** (`emu`), the **native passes** that replace parts of it (terrain, particles, entities, LOD, post effects), shaders (WGSL compiled to SPIR-V at build time), the World Studio's own renderer (`studio`). | library only (examples: `crates/render-vk/examples/*.rs`) |
| `crates/render-gl` | The original-style OpenGL 2.1 compatibility backend: generated GL bindings, `Tesselator` (vanilla's vertex buffering), `gluPerspective`, texture upload as `TextureUtil` does it. It is also the **dispatch layer** that lets the Vulkan emulator receive `gl::X(..)` calls (feature `vulkan`). | library |
| `crates/mc-model` | Pure data of the entity models: `CuboidBox`/`Quad`, the part tree, the neutral-pose models of the common mobs (`defs.rs`, `pose.rs`) and the flattening of a posed model to triangles (`mesh.rs`). No GL, no game code. | library |

Key fact for everything below: the client's drawing code is written against **GL calls** (`render_gl::gl::X`), exactly as
vanilla 1.6.4 calls LWJGL. With `renderer=gl` they go to the driver. With `renderer=vulkan` (the default in a build that has
Vulkan) the same calls go to the **emulator** in `render-vk`, which keeps GL state on the CPU and turns it into Vulkan draws.
Subsystems that matter for speed or looks then have **native** Vulkan paths behind a "sink" trait (terrain, particles,
entities, GUI glyphs, items, sky, LOD). The vanilla-exact GL path is the parity reference (gated at 0.000 % pixel
difference by the scene screenshots); every new graphics feature is Vulkan-only.

## 2. Where it sits

```
                      mc-core  mc-net  mc-content  mc-lod  mc-settings  mc-update  mc-jvm  mc-backports  mc-voice  disc-audio  art-image
                         \       |        |          |         |           |         |
   mc-model ----------->  client (exe mc-client) <-- mc-server (integrated server runs IN this process, own "Server thread")
                           |   \
                           |    `-- render-gl  (GL bindings, Tesselator; optional dispatch layer)   [always linked]
                           `------ render-vk  (feature `client/vulkan`; ash, naga at build time)     [optional]
                                     `-- render-gl (feature `gl-stub`: the GlApi backend the client registers)
   world-studio -> render-vk (module `studio`), mc-model
```

- `crates/client/Cargo.toml`: depends on `render-gl`, `render-vk` (optional), `mc-core`, `mc-server` (the integrated server),
  `mc-net`, `mc-content`, `mc-lod`, `mc-model`, `mc-settings`, `mc-update`, `mc-voice`, `mc-jvm`, `mc-backports`, `disc-audio`,
  `art-image`; windowing `winit` 0.30 + `glutin`/`glutin-winit` (GL path only), `raw-window-handle`; audio `cpal` + `lewton`;
  `rsa`/`aes` for the (offline-mode) key exchange; `zip`, `png`, `rfd` (file picker), `zstd`.
- `crates/render-vk/Cargo.toml`: `ash` 0.38 (loader opened at run time: no Vulkan runtime means an `Err`, not a crash),
  `ash-window`, `gpu-allocator`, `mc-lod` (the LOD quad format), build-dep `naga` (WGSL -> SPIR-V). Feature `gl-stub` = `dep:render-gl`
  (the `gl_stub`/`emu::api` module that implements `render_gl::gl::GlApi`).
- `crates/render-gl/Cargo.toml`: `png`; build-dep `gl_generator`. Features `gl-trace` and `vulkan` (below).
- Users: only `client` and `world-studio` use `render-vk`; `client`, `render-vk` and `world-studio` use `mc-model`.
- Client cargo features (`crates/client/Cargo.toml`): `vulkan` (= `render-gl/vulkan` + `dep:render-vk` + `render-vk/gl-stub`; **off by
  default**), `perf-layer` (mc-core/mc-server perf layer + mimalloc), `mimalloc`, `gl-trace`, `perf-probe`, `memstat`, `alloc-count`.
  The shipped player build uses `mc-server/perf-layer, client/perf-layer, client/vulkan, mc-server/mimalloc, client/mimalloc`
  (`tools/scripts/cross_build.py` `FEATURES`). A plain `cargo build -p client` has no Vulkan: `default_renderer()` then says `gl`.

## 3. Module map

### 3.1 `crates/client/src` (about 218k lines; the `mod` list is at the top of `main.rs`)

| file / dir | holds |
|---|---|
| `main.rs` (6000 lines) | `main`, `App` (winit `ApplicationHandler`), `Ctx` (the shared client context), `frame()`, `tick()`, scripted runs (`--do`, `--scene`, `--menu`), screenshot/diff/bench modes (`gfx_diff`, `gfx_bench`, `palette_diff`), `create_vk`/`create_gl`. |
| `game.rs` + `game/` | `Game`: the in-world game (camera, HUD, F3, `render_world`, loading screen, pause menu). `game/remote.rs` is the server game (chunks/entities from packets), `scene_sim.rs` the `--scene` viewed world, `play*.rs` input in play, `third_person.rs`, `hand.rs`, `orbit.rs`, `sign.rs`, `sleep.rs`. |
| `screen.rs`, `gui.rs`, `widgets.rs`, `font*.rs` | The `Screen` trait and `Action` enum (below), buttons/sliders, the text renderer (+ bidi). |
| `options.rs`, `options_screens.rs`, `keys.rs`, `hotkeys.rs` | vanilla `options.txt` (`GameOptions`) and the vanilla option screens; key codes (LWJGL numbering). |
| `settings_store.rs`, `gfx_options.rs`, `ext_options.rs`, `settings_model.rs`, `settings_layout.rs`, `settings_screens.rs`, `*_tests.rs` | The settings system (section 7). |
| `vk_backend.rs` (1600 lines), `vk_terrain.rs`, `vk_entity_sink.rs`, `vk_gui_sink.rs`, `vk_item_sink.rs`, `particles/vk_sink.rs` | The Vulkan side of the client: `vk_backend::init`/`VkState` (window + `Renderer` + emulator + native terrain/particles), `apply_options` (live options), the sinks. Stubbed without feature `vulkan`. |
| `terrain_sink.rs`, `entity_sink.rs`, `gui_sink.rs`, `item_sink.rs`, `particles/sink.rs` | The **sink traits** (GL implementation = vanilla calls; Vulkan implementation = native path). See 4.2. |
| `render_world.rs` (5700), `mesh_queue.rs` (3900), `mesh_ahead.rs`, `mesh_defer.rs`, `mesh_rev.rs`, `block_renderer.rs` + `block_renderer/`, `block_render_table.rs`, `atlas*.rs`, `biome_blend.rs`, `face_cull.rs`, `leaf_cull.rs`, `ctm*.rs` | Terrain: `WorldRenderer` (section window, visibility, passes), the dirty queue (`compileChunks`), meshing (`compile_chunk*`), the block mesher, atlas stitching, CTM, workers. |
| `section_graph.rs`, `occlusion*.rs`, `cull_*.rs`, `region_cull.rs`, `frustum.rs`, `fog_cull.rs`, `entity_cull.rs`, `twin_skip.rs`, `fork_join.rs` | Culling that changes no pixel (visibility graph, occlusion of entities, async proofs). |
| `entity_render.rs` (4600), `entity_model.rs`, `mob_models.rs`, `animal_models.rs`, `equipment_render.rs`, `vehicle_*.rs`, `block_entity_render.rs`, `item_render.rs`, `map_render.rs`, `entity_par.rs` + `entity_par/` | Entities, models (built from `mc-model`), items, block entities, parallel entity prepare. |
| `particles/` | `ParticleManager`, events, displays, `sink.rs` (trait) and `vk_sink.rs`. |
| `sky.rs`, `sky_render.rs`, `smooth_sky.rs`, `weather.rs`, `clouds_far.rs`, `depth_fog.rs`, `fog_options.rs`, `fog_curve*.rs`, `atmos_client.rs` | Sky state and drawing, clouds, fog options (preset/curve), biome atmosphere. |
| `shine.rs`, `hdr.rs`, `hdr_screen.rs`, `dyn_lights.rs`, `chunk_fade.rs`, `aa_options.rs`, `render_scale.rs`, `taau.rs`, `mip_options.rs`, `shafts.rs` | Look features (all off by default): see 7.3. |
| `lod_*.rs` (12 files) | The client side of Distant Terrain (LOD). See [lod.md](./lod.md). |
| `net_client/` (`mod.rs` 4800 lines, `conn.rs`, `chunk_decode.rs`, `entities.rs`, `predict.rs`, ...) | `Remote`: the connection to a server (TCP or the in-process `MemoryPipe`), packet handling, client prediction. `connect.rs`, `multiplayer.rs`, `server_ping.rs`, `lan_screen.rs`, `server_update.rs` (client update download). |
| `integrated_start.rs`, `world_load.rs`, `worlds.rs`, `exit_save.rs` | Single-player: world list/create/edit screens, starting `mc_server::integrated::IntegratedServer`, save on exit. |
| `resources.rs`, `resource_packs.rs`, `resource_pack_screen.rs`, `pack_meta.rs`, `skins.rs`, `lang.rs`, `tex_store.rs` | Resource stack (jar + launcher pack + chosen pack), skins/capes, language files, GPU texture map. |
| `sound*.rs`, `audio_stats.rs`, `voice/` | cpal software mixer + Ogg decode (`sound_mixer.rs`), sound categories, proximity voice chat client. |
| `container_screens/`, `container.rs`, `inventory_screen.rs`, `creative.rs`, `inv_sort/`, `inv_sort_screen.rs`, `inv_sort_pickers.rs`, `mouse_tweaks*.rs` | Container GUIs; Inventory Sorting (planner in `mc_core::inv_sort`, client executor in `inv_sort/`) and Mouse Tweaks (`mouse_tweaks.rs`: plans made with the ported `Menu::click`; sent as ordinary window-click packets). |
| `flight.rs`, `frame_log.rs`, `phase_log.rs`, `stall_stack.rs`, `gpu_marks.rs`, `gpu_timer.rs`, `client_stats.rs`, `debug_info.rs`, `modern_f3.rs`, `bench.rs`, `mesh_bench*`, `profile.rs`, `alloc_count.rs` | Diagnostics (section 5.3, 8). |
| `gpu_bench.rs`, `gpu_bench_vk.rs`, `gpu_bench_screen.rs` | The one-time GPU micro-bench and its screen. |
| `frame_limiter.rs`, `bg_fps.rs`, `uncapped.rs`, `fps_slider.rs`, `main_priority.rs` | Frame pacing. |
| `hires_shot.rs`, `menu_scene.rs`, `hud_scene.rs`, `lod_shots.rs` | Screenshot helpers (high-res key, `--menu` scenes). |
| `vox_*.rs`, `villager_screen.rs`, `custom_painting*`, `my_art*`, `custom_disc.rs`, `content_*.rs`, `backport*.rs`, `ragdoll/`, `fallback_look.rs`, `light_overlay.rs`, `zoom.rs`, `orbit_cam.rs`, `modern_stats.rs`, `stats_screens.rs` | Extension clients (villagers, Custom Art, backports, ragdoll, fallbacks, QoL). Their server halves are in other crates (see [server-and-net.md](./server-and-net.md), [media-and-content.md](./media-and-content.md)). |

Tests: unit tests live in the modules and in `*_tests.rs` files and `tests.rs` subfiles; there is **no** `crates/client/tests/`
directory. `crates/client/testdata/` holds sample settings files and a CTM pack.

### 3.2 `crates/render-vk`

| path | holds |
|---|---|
| `src/lib.rs` | Module list; `debug_no_fog()`. Re-exports `Renderer`, `RendererOptions`, `Device`, `Caps`, `Tier`, `FrameClient`, `WorldPass`. |
| `instance.rs`, `caps.rs`, `device.rs`, `error.rs`, `headless.rs` | Instance with validation counters, device pick (`MC_VK_DEVICE=<index>`), `Caps` probe and `Tier` (Baseline / Modern), logical device with one graphics queue + `gpu-allocator`, `VkError`, a headless target for tests. |
| `frame.rs`, `present.rs`, `frame_times.rs`, `uma.rs`, `pipeline_cache.rs` | `Renderer`: swapchain or offscreen target, frames in flight, present modes, readback, GPU timestamps; pure present decisions; unified-memory path for iGPUs (GP-6); on-disk pipeline cache. |
| `emu/` (17.5k lines) | The **GL emulator**. `state.rs` (GL state, pure), `matrix.rs`, `lighting.rs`, `pipeline.rs` (state -> pipeline key), `draw.rs`, `list.rs` (display lists), `texture.rs`, `gpu.rs` (Vulkan objects), `rec.rs` (recording into the frame), `calls.rs` (what each GL command means), `api.rs` (the `GlApi` impl, feature `gl-stub`), `thread.rs` (the **emulator/render thread**), `dry.rs` (dry sink), `merge.rs`, `cloud.rs`, `world_target.rs` (render scale, MSAA, TAAU bracket), `taau.rs`, `fsr.rs`, `gpass.rs` (per-pass GPU marks), `rt_stats.rs`, `profile.rs` (`MC_EMU_PROFILE=1`). |
| `terrain/` | Native terrain (VK9-VK11, SOD-*): region arenas (`alloc.rs`, `book.rs`), 28-byte section-relative vertices (`vertex.rs`; 16-byte palette form with `vk_vertex_palette`), octree + draw lists (`octree.rs`, `draw.rs`), GPU culling (`gpucull.rs`), GPU-ordered translucent pass (`gpuorder.rs`), occlusion (`occlude.rs`), dynamic lights (`dynlight.rs`), always-on audit (`audit.rs`), `renderer.rs` (`Terrain`, a `WorldPass`). |
| `entities/` | Native entity parts: meshes, 128-byte instances, batches, `walk.rs` (model-walk buffer), `pose.rs` + `shaders/entity_pose.wgsl` (GPU pose, E2), `tape.rs`. `src/bindless.rs` (top level, not in `entities/`) is the modern tier's texture table. |
| `particles/` | Native instanced billboard particles (`ParticlePass`, 44-byte `Instance`). |
| `post/` | FXAA, SMAA (area/search tables `smaa_*.bin`, license `SMAA_LICENSE.txt`), TAAU resolve/sharpen, light shafts. |
| `lod/` | The distant-terrain pass (`LodRenderer`, GPU culling, Hi-Z). See [lod.md](./lod.md). |
| `hdr.rs`, `atmos.rs`, `fog_curve.rs`, `depth.rs` | HDR encode pass (RGBA16F frame -> HDR10 / scRGB swapchain), biome-atmosphere fog block, fog curve, reverse-Z helper. |
| `microbench/` | The GPU micro-bench passes (`passes.rs`, `timing.rs`) the client calls once. |
| `studio/` | The World Studio's renderer (egui painter, terrain view, far clipmap, x-ray). Used by `world-studio`, not by the game. See [worldgen-and-studio.md](./worldgen-and-studio.md). |
| `shaders/*.wgsl`, `shaders/parts/*.wgsl` | All shader sources (section 6.2). |
| `tests/*.rs`, `examples/*.rs` | Integration tests and examples (section 10). |

### 3.3 `crates/render-gl/src`

| file | holds |
|---|---|
| `lib.rs` | `pub mod gl` (generated bindings), `load()`, the `Tesselator` (32-byte interleaved vertex: pos 3f, uv 2f, colour 4ub, normal 3b, lightmap 2s), `TessBuffer`, `Texture`, `glu_perspective`, texture upload helpers, `trace_frame`/`trace_flush`. |
| `lens.rs` | The pointer-argument lengths of GL commands (used by the trace and by a backend behind the dispatch layer). |
| `emu_tag.rs` | Subsystem tags the caller sets so the emulator's profile says what is being drawn. |
| `trace.rs` | The GL call trace (feature `gl-trace`, `MC_GL_TRACE=<file>`, `tools/scripts/gltrace.py`). |
| `build.rs`, `gen/emit.rs` | Generates GL 2.1 compatibility bindings (+ `GL_EXT_framebuffer_object`, `GL_ARB_timer_query`). It scans `crates/render-gl/src` and `crates/client/src` for `gl::Name(` and writes the used-command list `gl_used.txt`. With feature `vulkan` each used command becomes `if vk_active() { api().X(..) } else { raw::X(..) }`, and `GlApi` is the trait of exactly those commands. |

### 3.4 `crates/mc-model/src`

`lib.rs` (`Quad`, `CuboidBox::new(..)`, `ModelPart`), `defs.rs` (builders of every model: boxes, UV offsets, pivots),
`pose.rs` (`model_for_base`, `SUPPORTED`: neutral pose of common mobs), `mesh.rs` (part tree -> triangles). The client's
`entity_model.rs` adds display lists/animation on top; World Studio flattens the same definitions for its entity turntable.
Rule: one definition of every box. A new mob model goes in `defs.rs` first.

## 4. Main types and data flow

### 4.1 Choosing Vulkan or GL (the user's rule: graphics work is Vulkan only; GL is legacy/parity)

1. Build time: feature `client/vulkan` decides whether Vulkan code exists. `gfx_options::default_renderer()` (`crates/client/src/gfx_options.rs`)
   returns `"vulkan"` if `cfg!(feature = "vulkan")` else `"gl"`. The registry default of key `renderer` is `vulkan`
   (`crates/mc-settings/src/registry.rs`, `Apply::Restart`).
2. Start: `App::resumed` (`main.rs`) calls `create_vk` first. `create_vk` returns `None` if `gfx_options::get().renderer != "vulkan"`;
   otherwise `vk_backend::init(..)` creates the window, `Renderer::new_windowed` (or `new_offscreen` for `--screenshot`/`MC_SCENE_FBO`
   runs unless `MC_VK_WINDOW=1`), runs the one-time GPU bench, makes the native terrain (`terrain_path=native`), registers the
   emulator as the `GlApi` backend (`render_vk::emu::register`) and sets up the sinks.
3. Fallback: any error from `init` (no loader, device below the baseline: Vulkan 1.2 + dynamic rendering + extended dynamic state + D32 depth) is
   logged, `gfx_options::fall_back_to_gl(reason)` re-resolves the options with `renderer=gl` forced, and `create_gl` makes the
   glutin OpenGL 2.1 compatibility window. The title screen shows `gfx_options::fallback_note()`.
4. An explicit `renderer=gl` in the file (or `MC_GFX_RENDERER=gl` / `MC_OPT_RENDERER=gl`) keeps GL. Values that differ by renderer follow
   it: `rod_fix`, `lazy_animation` default on with Vulkan, off with GL (`DefaultValue::ByRenderer`).
5. Vulkan-only settings (`Renderer::Vulkan` in the registry, `.vk()` in the builder) are **hidden** in a build without Vulkan and **greyed**
   while GL runs (`settings_model.rs`). A feature does not need a GL port: when GL runs it is simply off.
6. The GL renderer is untouched by Vulkan work: the oracle scenes (`tools/scripts/screens.py`) compare it pixel for pixel with the original
   client. Do not change what `renderer=gl` draws without the parity lane (`docs/ref/PARITY.md`).

### 4.2 The sink pattern (decide what vs how)

The game code decides **what** is drawn; a trait object decides **how**:

| trait (file) | GL implementation | Vulkan implementation |
|---|---|---|
| `TerrainSink` (`terrain_sink.rs`) | `GlTerrainSink`: one display list per section and layer | `VkTerrainSink` (`vk_terrain.rs`) -> `render_vk::terrain::Terrain` |
| `ParticleSink` (`particles/sink.rs`) | vanilla immediate mode | `NativeParticleSink` (`particles/vk_sink.rs`) -> `render_vk::particles::ParticlePass` |
| `EntitySink` (`entity_sink.rs`) | display lists per part | `vk_entity_sink.rs` -> `render_vk::entities` (mesh in an arena, instance per draw) |
| GUI glyph sink (`gui_sink.rs`) | the vanilla `glBegin/glEnd` per glyph | `vk_gui_sink.rs` |
| item sink (`item_sink.rs`) | six tesselator batches per extruded item | `vk_item_sink.rs` |

The `*_path` keys (`terrain_path`, `particle_path`, `entity_path`, `gui_path`, `sky_path`, `item_path` = `native|emulated`) choose, with
Vulkan running, between the native path and "the GL calls through the emulator" (debug/comparison). Native is the default. These
are applied between frames by `VkState::apply_options` (LIVE-GFX).

### 4.3 Central types

- `App` (`main.rs`): winit handler; owns `gl: Option<Gl>` or `vk: Option<VkState>`, `ctx: Option<Ctx>`, the screen `stack: Vec<Box<dyn Screen>>`,
  `game: Option<Game>`, the frame limiter, scripted-run state (`script`, `scene`, `menu`, `screenshot`).
- `Ctx` (`main.rs`): everything screens and the game share: `Resources` (`res`), `Tesselator`, fonts, `Lang`, texture map, `TickTimer`,
  window size, `GameOptions` (vanilla `options.txt`), resource packs, local profile/skins, chat, stats, `debug_info::Perf`, `pending: Option<Action>`.
- `Screen` trait and `Action` enum (`screen.rs`): `init/tick/render/mouse_clicked/key_pressed/...` return an `Action` (`Open`, `Back`, `Close`,
  `Title`, `StartWorld`, `QuitWorld`, `JoinRemote`, `Connect`, ...). `App::handle(action)` applies it to the stack. Screens carry a
  scripted-run hook (`script_screen`, `script_click`, `script_sort`) used by `--do`.
- `Game` (`game.rs`): in-world state, either a server game (`game/remote.rs`, driven by `net_client::Remote`) or a viewed scene
  (`game/scene_sim.rs`). There is no client-side simulated world any more (docs/SANDBOX.md: the sandbox is gone): single-player is the
  **integrated server** in the same process, connected through `mc_server::integrated::MemoryPipe` (`net_client/conn.rs` `LocalConnection`).
- `WorldRenderer` (`render_world.rs`): the window of sections, per-section visibility/dirty state, the passes (`render_pass`), talks to a `TerrainSink`.
  `MeshQueue` (`mesh_queue.rs`): vanilla's `markDirty`/`cullChunks`/`compileChunks` bookkeeping, same sections in the same order.
- `GfxOptions` / `ExtOptions` (`gfx_options.rs` / `ext_options.rs`): typed views of the settings store. `Store` (`settings_store.rs`).
- `VkState` (`vk_backend.rs`): window + `Arc<Mutex<Renderer>>` + `Arc<Emu>` + applied-options snapshot.
- In `render-vk`: `Renderer` (`frame.rs`), `FrameClient` (the emulator is one), `WorldPass` (the terrain is one), `Emu` (`emu/mod.rs`),
  `Terrain` (`terrain/renderer.rs`), `Caps`/`Tier` (`caps.rs`).

### 4.4 Frame flow (`App::frame`, `main.rs` ~3150)

1. `flight::heartbeat/frame_begin`; with Vulkan, `VkState::apply_options()` (live option changes); CTM generation check (re-stitch atlas).
2. `ctx.timer.advance()` (vanilla `Timer`: 20 ticks/s, at most 10 per frame; the partial tick is frozen while paused). For each tick `App::tick`
   (network `Remote` poll, game tick, screen tick, sound). `pump_remote_chunks` moves decoded chunks into the world within the frame's time budget.
3. Minimised with a background cap (`bg_fps::Pace::Hidden`): ticks ran, no frame is drawn.
4. `gpu_timer::begin`, `VkState::begin_frame` (acquire; skip the frame if no image), `gl::Clear`.
5. `Game::render_world(ctx, partial)` (`game.rs` ~3525), in order (the `frame_log` span names): camera/FOV, lightmap, clear colour, sky, `cull_chunks`,
   `update_chunks` (mesh integrate/upload, `compileChunks`), clouds, terrain pass 0 (opaque/cut-out), sky-after-opaque (option), terrain pass,
   `render_entities`, block entities, `render_particles`, water/translucent terrain pass, block outline, weather, clouds again, the hand.
   With render scale/AA/TAAU the world is bracketed by `world_begin/world_end` (`emu/world_target.rs`); the GUI is never anti-aliased.
6. GUI: `render_hud` (HUD cache replays a recorded command stream while its inputs are unchanged, `hud_cache.rs`, default on) then the top
   `Screen::render`, toast.
7. Frame limiter wait (`frame_limiter.rs`), then `VkState::end_frame` (queue end, present) or `swap_buffers` on GL; flight recorder stages.

### 4.5 Terrain data flow

`MeshQueue::take_next` picks sections (vanilla order) -> `render_world::compile_chunk_in` meshes into `TessBuffer`s (batches of 66-quads
style tesselator data) -> `TerrainSink::upload_section` -> (Vulkan) `VkTerrainSink` converts to compact vertices (on the mesh worker via
`SectionPreparer::prepare` when the perf layer is on) and copies into region arenas -> `Terrain` records draws in the frame (octree
culling, facing buckets, optional GPU culling with `vkCmdDrawIndexedIndirectCount`) at the points where the game's terrain passes happen,
**inside the emulator's frame** (the native pass hook in `vk_terrain.rs`).

## 5. Threading and timing

### 5.1 Threads in the client process

| thread | where | role |
|---|---|---|
| main / "frame" thread | `main.rs` | winit event loop, ticks, game logic of the client, issuing GL calls (the emulator's queue), input, GUI. Everything on `Ctx`/`Game` is `!Send` (uses `Rc`/`RefCell`/`Cell`). |
| Server thread | `mc_server::integrated::IntegratedServer::spawn` (`integrated_start.rs`) | the integrated server, talks to the client through `MemoryPipe` (whole packets, no encryption). |
| emulator / **render thread** | `render-vk/src/emu/thread.rs` (`emu_thread`, default on) | the main thread writes each GL command as a closure into a block queue; the worker runs them in order on the emulator state, records Vulkan command buffers, submits and presents (EMU-RT). `Emu::pipelined()` says whether it is a render thread. Sync points (glGet*, glGen*, client vertex arrays, texture uploads, readback, native passes, frame begin/end) wait for the worker. |
| mesh workers | `mc_core::perf::pool::Pool` named `mesh-ahead` (`mesh_ahead.rs`, `mesh_defer.rs`) | only with the `perf-layer` build and `perf_layer` setting: mesh sections ahead from a copy (`MeshInput`: 3x3 columns, sections `sy-1..=sy+1`); the main thread uses a result only if the copy still equals the world (`mesh_rev.rs` revision check) and the settings match. Uploads stay on the main thread in pick order. Worker count `MC_PERF_WORKERS` (default half the logical CPUs, 1..8). |
| `chunk-decode`, `net-decode` | `net_client/chunk_decode.rs`, `net_client/conn.rs` | inflate and build `Chunk`s / parse packets off the main thread; packets are still applied in order by the main thread. |
| `sort-worker`, `translucent-sort`, `section-graph`, `cull-async`, `cull-join`, `entity-par-N` | `render_world.rs`, `translucent_sort.rs`, `section_graph.rs`, `cull_async.rs`, `fork_join.rs`, `entity_par/pool.rs` | async sorting of translucent geometry, the visibility graph, occlusion proofs (the main thread only looks verdicts up and draws if no verdict is ready: proofs are sufficient-only), parallel entity prepare (recording into `Emu::side_begin` buffers, replayed in draw order). |
| `lod-*` | `lod_client.rs`, `lod_tint.rs`, `lod_mesh_cache.rs`, ... | LOD seed/cache/mesh threads: see [lod.md](./lod.md). |
| `audio` | `sound_mixer.rs` | cpal stream, software mixer. |
| `connect`, ping/update threads | `connect.rs`, `server_ping.rs`, `server_update.rs` | one-shot network jobs. |
| `flight-watchdog`, `flight-save`, `hires-shot-png`, `stop-signal` | `flight.rs`, `hires_shot.rs`, `exit_save.rs` | diagnostics, PNG writing, Ctrl+C save. |

### 5.2 Determinism and "same picture" rules

- Parallel/async work must give **the same bytes** as the serial path or be provably skipped: meshes made ahead are checked against the world
  at use time; occlusion verdicts are dropped when the sections they read changed; the emulator thread sees the same command stream in the same order.
- The game tick is clock-driven (20 Hz) and independent of frames; the frame limiter only changes when a frame starts (`frame_limiter.rs`).
- Vanilla unseeded `Random`s used by rendering (particles, name tags, enderman) are modelled with their own `JavaRandom`s so scene runs can pin them.
- Main-thread CPU ms (not only fps) is the performance metric on the user's machine (CPU-bound); judge GPU-side changes by GPU ms
  (`g_*` columns / `gpu_gate.py`). On integrated GPUs the per-pass GPU marks are sampled one frame in 16 (`docs/ref/FLIGHT_RECORDER.md`).

### 5.3 Diagnostics available at run time

- `MC_FRAME_LOG=<file>`: main-thread CPU time per frame by span (`frame_log.rs`); `#gp_*`, `#rt_*` counters for GPU/render-thread figures.
- Flight recorder (`flight.rs`; settings `flight_recorder` default on, `flight_seconds` 30, `flight_key` R): rings of tick lines, packets, events,
  frame stage times and entity draws; saved by F3+R or on a panic/stall (watchdog) to `<game dir>/flight-recorder/flight-<date>.txt`. Notes: `docs/ref/FLIGHT_RECORDER.md`.
- `MC_EMU_PROFILE=1` (emulator share per subsystem), `MC_GPU_TIMER=1` (every GPU mark every frame), `MC_VK_VALIDATION=1` (Khronos layer, totals at exit),
  `MC_MEMSTAT=1` (feature `memstat`), `MC_ALLOC_COUNT=1` (feature `alloc-count`), `MC_PROFILE=<dir>` (feature `perf-probe`), `MC_GL_TRACE` (feature `gl-trace`).

## 6. Files, formats and versioning

### 6.1 Files the client reads and writes (all under `--gameDir`, default cwd)

| file | notes |
|---|---|
| `options.txt` | vanilla options (`options.rs`, `GameOptions`), same format as the original. |
| `rust-extensions.txt` | **the one settings store**, format 2 (`mc_settings::file::FORMAT_HEADER = "# Rust client extensions (format 2)"`). Only keys that differ from the default are written (so a later default change reaches players who never touched the key), registry order, `# [Page]` comment lines, unknown keys last. Atomic write. Written by the game and by the launcher (marker `# written by the game`). Migrated from the old `rust-graphics.txt` and the old extensions file on first start (`.old` copies; nothing deleted). |
| `servers.dat`, `saves/`, `resourcepacks/`, `screenshots/` | vanilla layout. A saved world is a vanilla-format save plus our additions (versioned by their owning crates, see [mc-core.md](./mc-core.md)). |
| `gpu-profile.txt` | result of the GPU micro-bench (`mc_settings::gpu_profile`; `MC_GPU_BENCH=0` skips, `=force` re-runs; `MC_GPU_PROFILE=<file>` loads another profile). |
| `cache/vk-pipeline-<vendor>-<device>-<driver>.bin` | Vulkan pipeline cache: 28-byte header (magic `MCRSPC01`, build tag = crate version + shader fingerprint, blob length, FNV-1a) + driver blob; any mismatch = start empty; saved via temp file + rename (`pipeline_cache.rs`). `MC_VK_PIPELINE_CACHE_DIR` overrides the dir. |
| `lodcache/`, `chunks.txt`, `clientlight.nbt` | LOD cache ([lod.md](./lod.md)); scene-run inputs (`--scene`). |
| `flight-recorder/`, `crash-*.txt` | flight captures; crash reports (`mc_server::crash`, `crash_watch`: a session marker turns an unclean exit into `crash-DATE-client-aborted.txt`). |
| `content-import-folders.txt`, `<world>/content/packs` | content-pack import (see media-and-content). |

Version constants: the start-up log prints `MC_VERSION` (from the repo-root `VERSION` file, set in `crates/client/build.rs`, scheme in `docs/BUILDS.md`).
The wire/compat version (`COMPAT`) is in `crates/mc-update/src/lib.rs`, not here; the client never kicks on a mismatch (it only fails on features it cannot handle).
`render-vk` has no persistent format other than the pipeline cache; its shader fingerprint (`OUT_DIR/shader_hash.txt`) invalidates that cache.

### 6.2 Shaders: where they live and how they are compiled

- Sources: `crates/render-vk/shaders/*.wgsl` (about 30: `emu.wgsl` the uber shader for emulated draws, `terrain.wgsl`, `terrain_cull/occlude/order.wgsl`,
  `particle.wgsl`, `lod*.wgsl`, `entity_pose.wgsl`, `hdr.wgsl`, `fxaa/smaa/taau_*/fsr_easu/upscale/shafts.wgsl`, `studio_*.wgsl`, `microbench_*.wgsl`, `tri.wgsl`),
  shared snippets in `shaders/parts/` (`depth.wgsl`, `atmos.wgsl`, `emu_bindless.wgsl`, ...).
- `crates/render-vk/build.rs` compiles each file to `OUT_DIR/<name>.spv` with **naga** (pure Rust, no Vulkan SDK or glslang): a line
  `//#include "parts/NAME.wgsl"` is expanded (one level); `parts/depth.wgsl` (GL clip -> reverse-Z depth) is prepended to `emu`, `terrain`, `lod`, `particle`;
  `terrain.wgsl` is compiled twice (full and `terrain_lean`, "GPUCOST2": no fade-in/seam ramp/glow/mip levels); `emu_bindless.spv` = `emu.wgsl` + `parts/emu_bindless.wgsl`
  (declares descriptor-indexing capabilities, so only given to a device with `Device::has_bindless`); `terrain` and `entity_pose` are compiled with no fused multiply-add
  (they replay the original's matrix rounding). A shader error fails the build.
- `src/shaders.rs` pulls each `.spv` in with `include_bytes!` (`emu_spirv()`, `terrain_spirv()`, ...). No runtime shader compilation; no GLSL.
- Depth is **reverse-Z** `D32_SFLOAT`, cleared to 0, tested `GREATER_OR_EQUAL`; `depth.wgsl`/`render_vk::particles::data::reverse_z` are the one mapping.
  Colour format `B8G8R8A8_UNORM` offscreen; with `hdr` on, an RGBA16F per-slot frame and a final encode pass.
- Capability tiers (`caps.rs`): `Baseline` (Vulkan 1.2 + dynamic rendering + EDS) and `Modern` (1.3, sync2, maintenance4, descriptor indexing, buffer device
  address, timeline semaphores). `vk_tier=auto|baseline|modern` (Restart; `MC_VK_TIER` wins) forces one. `drawIndirectCount` gates GPU culling/translucent ordering.

## 7. Settings and extensions read in this crate

### 7.1 The settings system in one picture

```
 crates/mc-settings/src/registry.rs   (SETTINGS: one row per key; shared by game, launcher, Server Manager)
        |  key, page/UiPage+category, label, Control, default, Apply (Live/NextWorld/Restart), Renderer, Side, needs, hint, env aliases, View, Cost
        v
 settings_store.rs  Store: map of rust-extensions.txt  (priority: MC_OPT_<KEY> > old env alias (MC_GFX_<KEY>...) / launcher flag > file > default)
        |  poll(): file re-read when its mtime changes (once a second): launcher edits apply during play
        v
 typed views: gfx_options.rs GfxOptions (View::Gfx)   ext_options.rs ExtOptions (View::Ext)   or the word stays in the Store (View::Store)
        |  edit_many(..) -> store.set -> refresh -> apply_live(..) + epoch++
        v
 module-level atomics/globals (dyn_lights::set_mode, biome_blend::set_radius, occlusion::set_enabled ...)
 and VkState::apply_options() (every frame compares gfx_options::current() with the applied snapshot; Arc pointer check first)
```

- Screens: `settings_screens.rs` (`SettingsScreen::hub()/page(UiPage)`) draws the six big pages (Graphics, Performance, Gameplay, Interface, Backports, World)
  plus Music & Sounds; `settings_model.rs` decides what a page shows (hidden/greyed rows, sliders with end notches, search, Defaults) as pure data
  (`Env { vulkan_built, vulkan_running, perf_layer_build }`, `Values`, `Edit`), `settings_layout.rs` the geometry. `Performance > Advanced` is `UiPage::PerfAdvanced`.
- A reference table of every key is generated: `docs/ref/SETTINGS.md` (`python -I tools/scripts/gen_settings_doc.py`; do not edit by hand).
- `Setting.apply`: `Live` (at once), `NextWorld` (when a world/server opens), `Restart` (next start: `renderer`, `gl_no_error_context`, `vk_tier`, `perf_layer`, `hdr`).
  The hint of a non-live row must say so (a registry test enforces it).
- Command-line/launcher flags of the client map onto the same keys (`--render-scale`, `--upscaler`, `--ctrl-sprint`, `--entity-distance`, `--occlusion-culling`,
  `--cull-leaves`, `--skin-transparency`, `--uncapped-fps`, `--bg-fps`, `--vanilla-dimension-screen`, `--stats-per-world`, ...).

### 7.2 Memory rules that shape every option

1. **Every graphics option applies live, without a restart**, and is also an in-game setting (registry row + screen). Only options the renderer cannot change
   after device creation are `Restart` (the `renderer` itself, `vk_tier`, `hdr`, `gl_no_error_context`; plus the build-level `perf_layer`).
2. **Look features are OFF by default; lossless performance features are ON by default.** Anything that changes the look (Shine, HDR, atmosphere, light shafts,
   dynamic lights, far clouds, AA/upscalers, chunk fade, LOD) starts off and keeps the vanilla picture when off. Same-picture performance options default on and
   live under Performance > Advanced (`UiPage::PerfAdvanced`); a registry test (`the_same_picture_rows_are_on_the_advanced_page_and_the_trade_offs_on_the_performance_page`) keeps the
   two lists sorted. An experiment that measures slower stays off (e.g. `entity_parallel` default off).
3. **Vulkan only**: no GL ports of new features; with GL a feature is off. The GL renderer is vanilla parity.
4. Extension UI reads like vanilla; hint text is an Option Hints setting, not always on. Each row has a `Cost` tag (what a weak iGPU pays).
5. The `gpu_bench` never turns a graphics feature on; it only picks the quality tier of an option the player already turned on (`auto` words) and the first LOD distance.
6. Weak-iGPU target: judge by GPU ms and vertices/bytes, not by the PC's fps.

### 7.3 Where the main switches are read

| key(s) | read in | notes |
|---|---|---|
| `renderer`, `gl_no_error_context` | `main.rs` `create_vk`/`create_gl`, `gl_no_error.rs` | restart |
| `terrain_path`, `particle_path`, `entity_path`, `gui_path`, `sky_path`, `item_path` | `vk_backend.rs` (`init`, `apply_options`) | native vs emulated |
| `gpu_culling`, `vk_gpu_translucent`, `vk_opaque_front_to_back`, `vk_solid_split`, `vk_watertight_seams`, `vk_vertex_palette`, `vk_gpu_occlusion` | `vk_backend::apply_options` -> `render_vk::terrain::Terrain::set_*` through the emulator stream (`in_stream_or_now`) | `vk_vertex_palette` meshes the world again (`vertex_palette_generation`) |
| `emu_thread`, `entity_indirect`, `vk_dry_entities_sink`, `vk_native_model_walk`, `vk_gpu_pose`, `vk_cached_clouds`, `vk_sky_after_opaque`, `vk_early_alpha`, `vk_pipeline_cache`, `chunk_audit` | `vk_backend.rs` | same-picture performance |
| `section_graph`, `section_graph_gl`, `region_cull`, `cull_faces`, `entity_graph_cull`, `be_cheap_culling`, `draw_lists`, `particle_culling`, `occlusion_culling`, `cull_leaves` | `gfx_options::apply_live`, `occlusion.rs`, `section_graph.rs`, `leaf_cull.rs` | culling that changes no pixel (leaf culling does: off by default) |
| `render_distance` (Vulkan), `render_distance_gl` | `gfx_options.rs` (`RD_LIVE`), `rd_state.rs` | 2..80 chunks; absent = vanilla's presets |
| `render_scale`, `upscaler` (`nearest/bilinear/sharp/fsr/taau`), `non_native_rendering`, `antialiasing` (`fxaa/smaa/msaa2/4/8`) | `render_scale.rs`, `taau.rs`, `aa_options.rs`; `render_vk::emu::world_target`, `post/` | world only, not GUI |
| `mipmap_levels`, `anisotropic` | `mip_options.rs` -> `Terrain::with_filter` / `set_terrain_filter` | |
| `dynamic_lights`, `dynamic_lights_strength` | `dyn_lights.rs` (sources: held/dropped light items, burning entities) -> `render_vk::terrain::dynlight` | native Vulkan terrain only |
| `shine_emissive`, `shine_glow` (+ unbuilt `shine_tint`, `shine_bloom`) | `shine.rs` (per-texel emissive mask of the blocks atlas) -> terrain shader | `docs/extensions/shine/` |
| `hdr`, `hdr_paper_white`, `hdr_max_nits`, `hdr_gamma` | `hdr.rs`, `render_vk::hdr` | `hdr` restart; others live |
| `connected_textures` (default on), `clear_glass_water` | `ctm.rs`, `ctm_pack*.rs`, `gfx_options::ctm_generation` | one switch, atlas re-stitch + remesh |
| `fog_mode` (`vanilla/preset/curve`), `fog_start`, `fog_scale`, `fog_curve`, `depth_fog`, `fog_cull` | `fog_options.rs`, `depth_fog.rs`, `fog_curve_edit.rs`; `render_vk::fog_curve` | curve is Vulkan only |
| `sky`, `stars`, `sun_moon`, `clouds_far*`, `cloud_height`, `biome_atmosphere`, `atmos_particles`, `atmos_fog`, `light_shafts` | `sky_render.rs`, `clouds_far.rs`, `atmos_client.rs`, `shafts.rs` | |
| `lod`, `lod_*` | `lod_cfg.rs`, `lod_client.rs` | [lod.md](./lod.md) |
| `chunk_fade_in`, `chunk_fade_time` | `chunk_fade.rs` | `FileOnly`, no job left: nothing fades in since 2026-11-25 (user decision) |
| `fps_limit`, `frame_limiter` (`vanilla/smooth`), `limiter_point`, `background_fps`, `uncapped_fps` | `frame_limiter.rs`, `bg_fps.rs`, `uncapped.rs` | |
| `flight_recorder`, `flight_seconds`, `flight_key` | `flight.rs` | on by default |
| `entity_distance`, `skin_transparency`, `ctrl_sprint`, `instant_travel`, `item_model_fix`, `rod_fix` | `ext_options.rs` `apply_live` / `Live` enum (`rod_fix` is read in `gfx_options.rs`) | `rod_fix` default by renderer |
| `inv_sort_*`, mouse tweaks keys, `modern_stats_screen`, zoom/orbit/light-overlay keys, HUD opacity keys | the module of the same name | Interface page |

How the vanilla path is kept when off: each module's own `parse`/`set_*` returns to the vanilla value; Vulkan-only paths are not entered under GL;
look features add nothing to the frame (no pass, no uniform change, no GL call difference) when off, and the GL scenes gate proves it.

## 8. Entry points

- `crates/client/src/main.rs::main` (`mc-client`): reads `--jar <client.jar>` (required: the user's own jar; resources are never shipped), `--gameDir`, `--username`,
  `--width/--height` (default 854x480), `--skin/--cape/--resourcepack`, `--user` (a client started for a human: takes focus and cursor grab; without it the test window is a
  **background** window; `MC_NO_FOCUS=0/1` overrides), `--connect HOST:PORT`, `--integrated [DIR]`, `--graphics` / `MC_GRAPHICS` (old graphics file path, read by `settings_store.rs`, not `main.rs`). Then
  `ext_options::init` -> `gfx_options::init_from_args` -> flight recorder + crash hooks -> `event_loop.run_app(&mut app)`.
- Scripted / test modes (all in `main.rs`): `--screenshot out.png --frames N` (render N frames, save, exit; offscreen target with Vulkan), `--scene FILE`
  (key=value scene over a saved world: `x y z yaw pitch time weather wait anim opt.<key>=<v>`; format and the visual oracle: `tools/scripts/screens.py`,
  `tools/screens/scenes/`), `--menu FILE` (`menu_scene.rs`: a screen with scripted clicks), `--do "step|step"` or `--do @file` (`run_script`), `--open`, `--gui`, `--say`, `--walk`,
  `--mouse x,y`. Env: `MC_SCENE_FBO`, `MC_VK_WINDOW=1`, `MC_GFX_DIFF`/`MC_GFX_BENCH`/`MC_PALETTE_DIFF_*` (A/B of one option on the same scene), `MC_BENCH_SPEC=<file>` (scripted camera path, `bench.rs`),
  `MC_ANIM_RUN`, `MC_SCENE_PAN/MOVE`, `MC_HIRES_AGES`, `MC_SHOT_AGES`, `MC_STDIN_CHAT`, `MC_MENU_DO`, `MC_FLIGHT_SAVE_AT_EXIT`.
- High-res screenshot: Shift+F2 (`key.hiresshot`), `screenshot_scale` 1x-4x (`hires_shot.rs`, `Renderer::begin_hires`).
- Vulkan environment switches (diagnostics, not settings): `MC_VK_VALIDATION`, `MC_VK_DEVICE`, `MC_VK_FOG_RADIAL=0`, `MC_VK_CLEAR=rrggbb`, `MC_VK_IGPU=0/1`, `MC_VK_TIER`, `MC_GL_FORWARD=1`
  (render-gl test backend that forwards every dispatched call to raw GL), `MC_CP3_OFF=<list>`, `MC_EMU_THREAD`, `MC_DEBUG_NO_FOG=1`.
- Library entry points: `render_vk::Renderer::{new_windowed,new_offscreen}`, `render_vk::emu::register` (needs feature `gl-stub`), `render_vk::terrain::Terrain::with_filter`;
  `render_gl::load(loader)`, `render_gl::Tesselator`.
- Examples: `crates/render-vk/examples/{vk_info,vk_window,terrain_bench,microbench,part_replay}.rs`.

## 9. Invariants and gotchas

- **Never call GL directly outside the sink/GL-call layer for new features**; all `gl::X` calls are generated wrappers. The build script scans `crates/client/src` and `crates/render-gl/src`
  for `gl::Name(` to know which commands the emulator must implement (`GlApi`). A GL command the emulator does not implement is counted `unsupported` and logged once (framebuffer objects,
  queries, stencil, mipmap levels, lights 2-7, spot lights, sphere-map texgen are still unsupported by the emulator).
- **Native passes record into the emulator's frame, in game order.** A batch ends at the first part under another state and before anything else the emulator records.
  Moving a native pass relative to emulated draws changes the picture (translucent order, depth).
- **The emulator thread's sync points**: reading GL state from the main thread (glGet*) stalls until the worker drains. Do not add per-frame `glGet*` calls (the always-on flight record
  copies a compact tuple and never queries GL: that once cost 1.7 ms/frame).
- Reverse-Z everywhere (`D32_SFLOAT`, clear 0, `GREATER_OR_EQUAL`). A new pass must use the shared mapping.
- Fog: the original asks for `GL_EYE_RADIAL_NV` where available, and the oracle was captured on NVIDIA; the Vulkan emulator uses radial fog by default (`MC_VK_FOG_RADIAL=0` = planar).
- The terrain shader keeps the original's matrix rounding (no fused multiply-add): changing it brings back/removes sparkle seams (`vk_watertight_seams` is the user-visible fix, on by default).
- Mesh-ahead results must be identical to inline compile output; the revision check (`mesh_rev.rs`; `MC_MESH_REV=0` and `MC_MESH_REV_CHECK=1` for audits) is the safety net. A mesh that read outside its 3x3 copy is flagged and discarded.
- Occlusion and the section graph are **sufficient-only** proofs: a wrong "hidden" would be a visible bug, a missing proof only costs time. Keep them conservative.
- Always-on render audit (`chunk_audit=off|light|full`, `terrain/audit.rs`): a section the game draws but the terrain cannot is healed by a new mesh.
- Test and agent windows must **never take focus, keyboard or mouse** (background window is the default unless `--user`). Heavy jobs run on VMs, not on the user's PC.
- The Deep's void dust and fog particles are wanted; culling audits must not remove or thin them.
- A bug seen only in the Rust client with static tests green is still real (intermittent bugs): use the flight recorder, fuzzers, GL-state audit.
- The client never kicks or refuses on a version mismatch; a missing feature simply does not work.
- Offline accounts only: the key exchange is answered locally (`net_client/conn.rs`), the session server is never contacted.
- GL screens/scenes are the vanilla parity gate; an extension that changes what the GL renderer draws with the switch off is a parity bug.

## 10. Tests

- `crates/client`: unit tests in `src/**` (many `*_tests.rs`). Heavy; run on a VM: `python -I tools/scripts/remote.py test -- --profile release -p client`
  (use `--features client/vulkan,client/perf-layer` style flags as `preland.py --quick` does: `verify.PERF_FEATURES`). Local: `cargo test -p client --release`.
  Notable: `settings_registry_tests.rs` (every key of `gfx_options::file_order()`/`ext_options::KEYS` is in the registry exactly once; defaults, ranges, apply times agree with the code),
  `settings_model_tests.rs`, `settings_screens_tests.rs`, `settings_store_tests.rs`, `gfx_options_tests.rs`, `particles/*_tests.rs`, `net_client/*_tests.rs`, `inv_sort/*tests*.rs`.
  `mc-golden` (dev-dependency) is used by `game/remote.rs` for golden-backed tests; goldens live outside git (`oracle/golden/`), generated on the VM.
- `crates/mc-settings/src/tests.rs`: registry invariants (unique keys and labels, pages <= 12 controls, labels fit a button, defaults valid, hints one sentence, cost tags only on graphics/performance rows, the Advanced split).
- `crates/render-vk/tests/*.rs` (`emu`, `frame`, `native_frame`, `terrain*`, `entities`, `particles`, `lod`, `aa`, `taau`, `fsr`, `shafts`, `world_scale`, `studio`, `microbench`, `merge`, `headless`):
  need a Vulkan device and `--features gl-stub` for those marked `#![cfg(feature = "gl-stub")]`. They run offscreen with the validation layer on and require 0 errors, 0 warnings, no leaks.
  On the Linux VMs that is Mesa **lavapipe**; a machine with no Vulkan skips with a `SKIPPED` line unless `MC_VK_REQUIRE=1` or a lavapipe ICD file exists. `MC_EMU_THREAD=1` runs them with the threaded emulator.
  Example: `cargo test -p render-vk --release --features gl-stub`.
- `crates/render-gl`: unit tests in `lib.rs`; `gen/emit.rs` is unit-tested from `lib.rs`. The GL call trace tests: `tools/scripts/test_gltrace.py`.
- Visual gates (no cargo): `tools/scripts/screens.py oracle|rust|diff|all` (original client vs Rust GL, goldens in `oracle/golden/screens/`, gitignored), `live_gfx_check.py` (live option changes), `gpu_gate.py` (GPU ms),
  `perf_bench.py`, `stress.py`, `vk_ui_shots.py` and many `*_shots.py` per feature. They need the PC's GPU, run alone, and are part of `land.py --full`, not the fast lane.
- Fast lane for extension work: `python -I tools/scripts/preland.py --quick --vm civo`; landing: `land.py` (see `docs/ref/WORKFLOW.md`, `docs/ref/COMMANDS.md`).

## 11. How to add something

### 11.1 A new graphics option (end to end, applies live)

1. **Registry row**: add to `SETTINGS` in `crates/mc-settings/src/registry.rs` with the builder helpers (`tog`/`choice`/`slider`): page (`PageId`), label (<= 148 px
   with every value, a registry test checks it), default (off for look features, on for same-picture perf), `Live`, `.vk()` if Vulkan-only, `.env(&["MC_GFX_<KEY>"])`,
   `.hint("one short sentence")`, `.at(UiPage::Graphics, "<category from UiPage::categories()>")`, `.cost(Cost::..)`, `.needs("<parent toggle>")` if it depends on another. Same-picture perf goes on
   `UiPage::PerfAdvanced` and into the test list in `crates/mc-settings/src/tests.rs`. A page holds at most 12 controls/navs (`PageId` tree) - add a page if full.
2. **Typed view**: in `crates/client/src/gfx_options.rs` add the field to `GfxOptions`, its default in `Default`, the parse in `resolve(..)` (warn on a bad word, keep default),
   the key in `file_order()` and its text in `entries()`/`entry()`. (Non-graphics client keys go in `ext_options.rs` `KEYS` + `ExtOptions` instead; a key only a module reads can be `View::Store`.)
3. **Apply live**: for a plain module switch, call its setter in `gfx_options::apply_live` (like `dyn_lights::set_mode`). For a renderer-side change compare old/new in
   `VkState::apply_options` (`vk_backend.rs`) and call the `render_vk` setter through `in_stream_or_now` (so the render thread applies it at the right frame boundary). If it
   changes meshes, bump a generation counter and let `Game::reload_renderers` remesh (see `vertex_palette_generation`, `ctm_generation`).
4. **Read it where it matters** (client module or `render-vk` pass); keep the vanilla path byte-identical when off.
5. **Tests**: the registry tests (`settings_registry_tests.rs`) fail until steps 1 and 2 agree; add a test of your option's parse/default/live change in `gfx_options_tests.rs` and, for the behaviour, a unit test in your module
   or a `render-vk/tests/*.rs` offscreen test. For a look change add a scene/`*_shots.py` under `tools/scripts/` (not needed for the fast lane).
6. Document the user's decision in the extension's design doc (`docs/extensions/<name>/`), anything non-obvious in `docs/decisions/pending/<slug>.md`, regenerate `docs/ref/SETTINGS.md`.

### 11.2 A new shader or native pass

Add `crates/render-vk/shaders/<name>.wgsl` (build.rs picks it up automatically; add `//#include "parts/..."` for shared code, add the name to `DEPTH_USERS` if it needs the reverse-Z helper),
add `pub fn <name>_spirv()` in `src/shaders.rs`, build the pipeline in your pass (use `pipeline_cache`), record it from the emulator at the game's point in the frame (`terrain/`, `particles/`
are templates), expose a setter and wire it as in 11.1. Make the pass cost zero (no pass, no uniform change) when off. If it needs a device feature, gate on `Caps`.

### 11.3 A new GUI screen

Implement `Screen` (`screen.rs`) in a new `crates/client/src/<name>.rs`, add `mod <name>;` in `main.rs`, open it by returning `Action::Open(Box::new(..))` from a button handler,
draw with `gui::` helpers/`ctx.font`. For a settings-type screen prefer a registry row (a `Control::Editor("name")` row opens a custom screen, see `settings_screens::editor`). Add a
`script_screen` step if scripted runs/screenshots need to drive it, and a `--menu` scene for a screenshot.

### 11.4 A new entity model

Define boxes/parts in `crates/mc-model/src/defs.rs` (+ neutral pose in `pose.rs` if World Studio should show it), build the animated model in `crates/client/src/entity_model.rs`/`mob_models.rs`,
render it from `entity_render.rs`. Keep the sink path (`entity_sink.rs`) in mind: a part is compiled once per (geometry, scale).

## 11b. Changes after this file was written (2026-11-27, commit `b2b1c6d3b`)

- **Mouse-button bindings** (`client/src/mouse_bind.rs`, `main.rs` `App::game_key`): every binding may be a mouse button (code = button - 100); with
  no screen the button is held in `ctx.keys_down` and dispatched as a key press; attack / use / pick follow `options.keys[0]` / `[1]`
  (`keybind-mouse.md`).
- **GPU loss and init**: a lost Vulkan device saves the world and relaunches the client into the same world or server (`relaunch_after_gpu_reset`,
  `MC_VK_LOST=<n>;<first unix s>`; 3 losses in 10 minutes = OpenGL for that run); `vk_init_guard.rs` writes `vk-init.guard` before
  `vk_backend::init` and removes it after; a leftover marker with the same key (version, exe mtime, `vulkan-1.dll` mtime) makes the start use the
  GL fallback. render-vk: swapchain retry from a null old swapchain, surface loss retried forever (250 ms to 2 s backoff), `SuboptimalGate`,
  baseline-first device pick, idle `Ring::trim`, `VK_EXT_memory_budget` with LOD arena growth refused past 90 % of the budget and a `VRAM:` line
  in the modern F3 (`render-fix-acf.md`, `render-fix-bd.md`, `render-fix-e.md`, `install-fix-c.md`).
- **Dimension change**: `Game::drop_mesh_jobs()` clears the mesh-ahead jobs and column cache; `ColumnCache::column` reuses a copy only when its
  revision equals the live column's; `block_renderer::sky_of` reads a section without a sky array in a sky world as dark (`dims-panic.md`).

## 12. Further reading

- `docs/CLIENT_PERF_VULKAN.md` - the Vulkan track's source of truth: spirit, hard rules, design decisions D1-D6, slice plan (VK0-VK12).
- `docs/ref/SETTINGS.md` - generated table of every setting; `docs/extensions/settings-ui/PLAN.md` - the settings UI plan; `docs/decisions/pending/settings-organization.md` - the registry design.
- `docs/ref/FLIGHT_RECORDER.md` - reading flight captures and the `g_*` columns; `docs/extensions/perf/` (`CLIENT-PLAN-2/3.md`, `E2-GPU-POSE-PLAN.md`, `GPU-MICROBENCH-PLAN.md`, `IGPU-VULKAN-AUDIT.md`, `ROADMAP.md`) - client performance plans.
- `docs/extensions/hdr/PLAN.md`, `docs/extensions/shine/PLAN.md` (+ `IMPL.md`), `docs/extensions/mousetweaks/PLAN.md`, `docs/extensions/inventory-sorting-design.md`, `docs/extensions/lod/` - feature designs.
- `docs/PERF.md`, `docs/research/SODIUM_PLAN.md` (the SOD-* slices), `docs/decisions/pending/vk0-research.md`, `docs/decisions/pending/item2-renderer-seam.md`, `docs/decisions/pending/lod-render-thread.md` (what the render thread's time buckets mean). (Some `Cargo.toml`/doc comments cite `vk3-...`/`vk4-...` decision files that are no longer in `docs/decisions/pending/`; grep `docs/DECISIONS.md` for them.)
- `docs/ref/PARITY.md` and `docs/ref/ORACLE.md` - the vanilla parity lane (screens oracle); `docs/ref/WORKFLOW.md`, `docs/ref/COMMANDS.md` - landing and VM commands.
- [lod.md](./lod.md) (distant terrain), [server-and-net.md](./server-and-net.md) (integrated server, packets), [mc-core.md](./mc-core.md) (world/blocks the client meshes), [media-and-content.md](./media-and-content.md), [worldgen-and-studio.md](./worldgen-and-studio.md) (the Studio's use of `render-vk::studio` and `mc-model`).
