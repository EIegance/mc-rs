## D-pending: native terrain and particles in the Vulkan frame (VK7b)

**What.** With `renderer=vulkan` the frame is the emulator's (sky, entities, GUI ...) plus two native passes recorded where the game draws them:
- `render_vk::emu::native_pass` / `Emu::native_pass(f)`: at that point of the GL stream the rendering scope is open (begun with `LOAD` if an upload ended it), `f` gets a
  `NativeFrame { cmd, upload_cmd, target: PassTarget, serial }`, and afterwards the emulator `reset_bound()`s (pipeline, sets, viewport, dynamic state: its next draw sets all
  again). `None` without a frame (minimised, shut down). A process-wide `emu::native_pass` uses the emulator `register` made. `MC_EMU_PROFILE` lists the native passes and their
  CPU time apart from the emulator's share.
- Terrain: `Terrain::draw_pass_in_frame(nf, params, handles)` queues the pass, records the frame's transfers **once** (first pass of the frame, into `upload_cmd`, which runs
  before `cmd`), then draws only the passes queued since the last call (`record_range(from)`; the plain `WorldPass::record_draws` is `record_range(0)`). The sink
  (`VkTerrainSink::draw_pass`) calls it, so each layer / depth-only pass is where `render_world` draws it, in the same reverse-Z depth buffer. A section uploaded after the
  frame's transfers is skipped by the passes of that frame (its vertices are not in the arena) and drawn next frame; `begin_frame` / `end_frame` reset the cursors. The
  renderer's `world_pass` stays set for `begin_frame` / `end_frame` (deferred frees), but `submit_client` still does not call its `record_*`.
- Particles: `NativeParticleSink` (client, `particles/vk_sink.rs`) collects the manager's batch as before and at `flush` (end of `render`: after the entities, before the block
  entities) records `ParticlePass::record` through `native_pass` with the camera / fog / lightmap the game hands over (`ParticleSink::wants_view` / `set_view`, the terrain's
  `ViewState`; the footprint's current light is read from the emulator's unit-1 texcoord). Textures: sheet / explosion / footprint decoded from the packs once, items atlas
  first frames once, blocks = the terrain's own atlas image (`Terrain::atlas_view`, follows the animated sprites) or a first-frames copy when the terrain is emulated.
  A resource reload (`Ctx::reload_resources` -> `vk_backend::resources_reloaded`) makes them again; replacing a held texture waits for the device first.
- Options (not vanilla; `gfx_options`): `terrain_path=native|emulated` (default native) and `particle_path=native|emulated`, env `MC_GFX_TERRAIN_PATH` / `MC_GFX_PARTICLE_PATH`.
  `emulated` terrain = the display lists through the emulator (what VK7 shipped), kept for comparison.

**Why.** D2 / 6.1a: native paths retire the emulator's biggest shares (terrain was 60 % of its frame), and the shared reverse-Z depth buffer keeps the vanilla pass order.

**Alternatives.** Drawing all queued passes at the frame's end (wrong order: the water pass would be over the entities and the particles); a second transfers record per pass with
chunked staging (rejected: uploads between two passes of one frame do not happen in `render_world`; the skip costs one frame at most); calling `WorldPass` from `submit_client`
(the emulator owns the scope, see `vk-merge-four-branches`).

**Evidence.** See the report of the slice: GLTRACE, look table, live run, FPS, profile, device tests `render-vk/tests/native_frame.rs` (5, lavapipe, validation 0 / 0).
