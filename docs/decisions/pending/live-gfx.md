## D-pending: LIVE-GFX - graphics options that apply while the game runs

**What.** The in-game Rust Graphics screen (`gfx_rows.rs`) marked 16 rows "Takes effect after the next start". Audit of why each needed it, and what was
done. All Rust-only (no vanilla behaviour involved); the picture after a live change must equal a fresh start with the setting.

| Option | Why it was restart-only | Now |
|---|---|---|
| `renderer` (GL / Vulkan) | the window's GL context, or the Vulkan instance / device / swapchain, are made once | restart (a new device), unchanged |
| `vk_tier` | decides the device features at device creation (descriptor indexing, update-after-bind) and the emulator's descriptor / pipeline layouts and shader module (`Gpu::new`) | restart: Baseline-to-Modern would rebuild every emulator pipeline and the bindless tables under live textures |
| `terrain_path` | `Terrain` made at `vk_backend::init`, `WorldRenderer` got its sink at `Game::new` | LIVE (terrain made on first use; sink swapped, all sections meshed again) |
| `particle_path` | `ParticlePass` made at init, the manager picked its sink at `new` | LIVE (pass made on first use; the manager picks its sink again) |
| `entity_path`, `gui_path`, `item_path` | sinks installed once into `OnceLock`s at init; entity parts cached sink handles | LIVE (sinks always installed, a flag selects; part handles keyed by `entity_sink::kind()`) |
| `sky_path` | merged display lists are decided when the sky lists are compiled; clouds flag read at init | LIVE (merge flag set, sky lists compiled again) |
| `gpu_culling` | set once at init (the setter existed) | LIVE |
| `emu_thread` | `Emu.thread` (the worker) and the pipelined frame begin / end were chosen when the emulator was made | LIVE (`Emu::set_thread`, between frames) |
| `slab_shading_fix`, `client_relight` (no row, file key) | the mesher reads them per section but nothing meshed again after an edit; the overlay was built as chunks arrived | LIVE (generation counters; `Game::reload_renderers` remeshes) |
| `mipmap_levels`, `anisotropic` | the atlas sampler is an immutable sampler of the terrain's descriptor set layout | LIVE (`Terrain::set_filter`) |
| `frame_limiter`, `limiter_point` | copied into `App` at start | LIVE (re-read per frame when the options epoch moved) |

Rows still restart-only: `renderer`, `vk_tier` (test `only_the_rows_that_need_a_new_device_wait_for_a_restart`). Everything else on the screens
(details, particles, fog, `fps_limit`, render distance, `particle_culling`, `rod_fix`) was live already.

**How.**
- `gfx_options::edit_many` already publishes `current()` and bumps `epoch()`. New: `relight_generation()` / `slab_generation()`, and `apply_live`
  now stores `client_relight` / `slab_shading_fix` too.
- `VkState::apply_options` runs at the start of every frame (before the ticks, so between two frames) and diffs `current()` against what it applied:
  `gpu_culling`, merged draws (`Emu::set_merge`), the gui / item / entity sinks, the particle pass and the native terrain (both made on first use;
  the terrain pass is installed in the command stream, `Emu::set_world_pass`), `emu_thread`.
- `Game::reload_renderers` (per tick; vanilla's `WorldRenderer.reload` hook) follows: remeshes everything when a generation moved (the relight
  overlay is rebuilt from the loaded chunks first, `client_light::restart`), swaps the terrain sink (`WorldRenderer::replace_sink`), recompiles the sky
  lists, applies the mip options. The particle manager picks its sink when `(particles_native, terrain_active)` moved.
- Mip filter: `Terrain::set_filter` records the wish at once (`wanted_mip_levels`); at the next `begin_frame` the sampler, set layout, pipeline
  layout, pipelines and per-slot sets are made again after `vkDeviceWaitIdle`. The game then uploads the atlas again with / without the chain
  and puts the animation's current frames back on top (`AtlasAnimator::shown`), so animations keep their phase.
- `emu_thread`: `Emu.thread` is an `AtomicPtr` (one relaxed-cost load on the GL-call path instead of a field read). Turning it on starts the worker
  (and the render thread unless `MC_EMU_PIPELINE=0`); off drops it, which drains the queue and joins the worker. Nothing but the GL thread calls the
  emulator while it changes (nothing in the client calls GL from another thread), which keeps the dereference sound.
- Env variables that already won at start (`MC_EMU_THREAD`, `MC_EMU_MERGE_*`, `MC_VK_TERRAIN_GPU`) still win over a live edit.

**Evidence.** `render-vk/tests/terrain_mip.rs::a_filter_switched_while_the_terrain_runs_draws_what_a_fresh_start_with_it_draws` (lavapipe, validation
0 errors / 0 warnings; off to chain, chain to off, anisotropy only, fewer / more levels: the frame after the switch is the fresh start's pixel for pixel);
`emu::thread::tests::the_worker_can_be_started_and_stopped_between_commands`; unit tests for the generations, the rows, `client_light::restart`,
`AtlasAnimator::shown`. Whole-scene pictures: `tools/scripts/live_gfx_check.py` (needs the PC GPU; `MC_SCENE_LIVE_GFX` makes a scene run edit the options
once it is ready, `--do gfx:key=value` does it in a scripted run).

**Alternatives.** Watching the options file for the launcher's rewrites: not done, nothing watches the file today (the launcher edits it before start).
Recreating the whole `Emu` / renderer for `vk_tier` / `renderer`: rejected, it drops every texture, display list and GL state the game holds.
Keeping the old native terrain alive as an idle world pass when `terrain_path` goes to emulated: yes (it draws nothing); destroying it would need a
frame-boundary hand-off to the render thread for no gain.
