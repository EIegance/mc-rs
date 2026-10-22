## D-pending: LIVE-GFX - graphics options that apply while the game runs

**What.** The in-game Rust Graphics screen (`gfx_rows.rs`) marked 16 rows "Takes effect after the next start". Audit of why each needed it, and
what was done (status column is filled in as the slices land; all of it Rust-only, no vanilla behaviour involved).

| Option | Why it was restart-only | Now |
|---|---|---|
| `renderer` (GL / Vulkan) | window, GL context or Vulkan device and swapchain are made once | restart (a device re-create), unchanged |
| `vk_tier` | decides the device features at device creation (descriptor indexing) and the emulator's pipeline / descriptor layouts | restart |
| `terrain_path` | `Terrain` made at `vk_backend::init`; `WorldRenderer` got its sink at `Game::new` | LIVE |
| `particle_path` | `ParticlePass` made at init, the manager picked its sink at `new` | LIVE |
| `entity_path`, `gui_path`, `item_path` | sinks installed once at init (`OnceLock`); entity parts cache sink handles | LIVE |
| `sky_path` | merged display lists decided when the sky lists are compiled, `set_native_clouds` read at init | LIVE |
| `gpu_culling` | set once at init (the setter already existed) | LIVE |
| `emu_thread` | the emulator's worker thread and the pipelined frame begin/end are chosen when the emulator is made | see status below |
| `slab_shading_fix` | mesher reads it per section, but nothing re-meshed after an edit | LIVE |
| `client_relight` (no row; file key) | overlay is built while chunks arrive | LIVE through `edit()` |
| `mipmap_levels`, `anisotropic` | the atlas sampler is an immutable sampler in the terrain's descriptor set layout; the atlas image is made with its chain at the feed | LIVE |
| `frame_limiter`, `limiter_point` | copied into `App` at start | LIVE (read per frame, epoch-checked) |

Everything else on the screens (details, particles, fog, `fps_limit`, render distance, `particle_culling`, `rod_fix`) was live already.

**How (mechanism).**
- `gfx_options::edit_many` already publishes `current()` and bumps `epoch()`. New: `relight_generation()` / `slab_generation()` counters.
- `Game::reload_renderers` (per tick, vanilla's `WorldRenderer.reload` hook) now also: remeshes all sections when a generation moved (the relight
  overlay is first rebuilt from the loaded chunks, `client_light::restart`), follows `terrain_path` / `sky_path` (`follow_backend_paths`) and applies the mip
  options (`apply_mip_options`).
- `VkState::apply_options` runs at the start of every frame (before the ticks) and diffs `current()` against what it applied: `gpu_culling`, merged
  draws, the gui / item / entity sinks, the particle pass and the native terrain (both made on first use).
- Mip filter: `Terrain::set_filter` records the wish at once (`wanted_mip_levels`); the sampler, set layout, pipeline layout, pipelines and the
  per-slot sets are made again at the next `begin_frame`, after `vkDeviceWaitIdle`. The game then uploads the atlas again with/without the chain.
- Sinks: installed always, `set_native(bool)` selects. Entity parts key their cached handle by `(scale, entity_sink::kind())`, so GL display lists and
  native meshes coexist and nothing is invalidated.

**Why.** User 2026-10-21: "a lot of the graphical settings like mipmap don't need a restart". Equal-picture claim: after a live change the picture must
equal a fresh start with that setting (scene tests `live_gfx_*`, GPU runs left for the coordinator).

**Alternatives.** Watching the options file for the launcher's rewrites: not done, nothing watches the file today (the launcher edits it before start).
Recreating the whole `Emu` / renderer for the restart-only rows: rejected, it would drop every texture, display list and GL state the game holds.
