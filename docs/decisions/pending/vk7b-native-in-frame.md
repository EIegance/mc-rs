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

**Found by the live run (windowed, validation on) and fixed.** (1) 10 validation errors `vkDestroyBuffer ... in use by VkCommandBuffer`: a buffer the terrain retires while a frame
records (arena growth, index buffer) is read by that frame too, but VK9 freed it as for a free between two frames, one frame early (offscreen runs read back every frame and never
showed it): `retire_tag` adds one while `record_transfers` runs. (2) `view_water` 90 % of pixels off: `GL_FOG_DISTANCE_MODE_NV` is context state that only the non-liquid branches of
`setupFog` set; a world that starts under water has the driver's default (plain depth), the sink had reported radial from the first frame. Now a process-wide flag set by the first
non-liquid `setupFog` (and `MC_VK_FOG_RADIAL=0` still forces planar).

**Evidence.**
- GLTRACE (GCP, Xvfb + llvmpipe, base main 40adecee `gl-trace` vs this `gl-trace,vulkan` with GL selected, 40 scenes): first pass 34 identical, 6 differ (ents_end, forest, plains, rain, sunset,
  water: the known wall-clock frame-count flakes; base vs base differs in 8 of 40, the same kind). Re-recorded on the quiet VM, 3 rounds, those scenes plus explore / occl_zoo / occl_open:
  `GLTRACE OK 9/9` in all 3 base-vs-new rounds and in all 3 base-vs-base pairs. (Recorded at bc0a8443; the later edits touch no GL call: an atomic flag in `setup_fog`, render-vk.)
- Look gate: `docs/reports/vk-choices/vk7b-look/README.md`: 276 scenes, validation 0 errors / 0 warnings in all; terrain scenes 0.4-0.6 % of pixels (mean 0.03), water 4.5 % (one level), the
  entity classes as VK7 (one level of per-vertex light). Against the GL renderer on the 64 scenes above 2.5 %: the same except the entity scenes (GL 0.000 %, Vulkan 3-28 %, mean <= 0.3).
- Live (PC, bench world, window 854 x 480, view 10, 59 s scripted: walk, jump, look round, dig, inventory, F3 on / off): 14061 frames, validation 0 / 0 (10 errors before the fix above).
- FPS (`perf_ab.py`, spin / fly, view 10, 3 interleaved rounds, medians; the PC swings 570-1170 between rounds): GL 764 / 636, Vulkan native 1294 / 967, Vulkan emulated paths 812 / 688.
  1 % low: 198 / 167 (GL), 298 / 257 (native), 269 / 236 (emulated); main-thread CPU 0.94 / 1.19, 0.76 / 1.02, 1.22 / 1.44 ms.
- `MC_EMU_PROFILE`: fly 0.21 ms / frame in the emulator (VK7: 0.78; terrain 0.47 is gone): sky + clouds 0.15 (1726 calls for 300 draws), other 0.04, the rest < 0.02; the native passes cost
  0.09 ms CPU (3 / frame). `occl_zoo2`: 1.80 ms, entities 1.51 (84 %, 3621 draws); `part_storm`: 0.21 ms, sky 0.13, particles 0.003 (+ 0.04 native).
- Tests: `render-vk/tests/native_frame.rs` 6 (lavapipe, validation 0 / 0 incl. leaks), `renderer::tests` 2, `emu::profile` 1; `-p render-vk -p client --features client/vulkan,render-vk/gl-stub`
  1082 passed; default features `-p client -p render-gl -p launcher -p render-vk` 1088 passed. Clippy: `remote.py clippy --vm gcp` CLIPPY OK; the `--features client/vulkan,render-vk/gl-stub
  --all-targets` pass clean (-D warnings).
- Mutants (`tests/mutants/vk7b.py`, 12, Oracle VM, lavapipe): 11 killed. Survivor: `self.recording = true` -> `false` (the retire tag only differs by one frame; observable by GPU timing only, which is
  how the live run found it; `retire_tag` / `release_threshold` themselves are covered by the unit tests, and the mutant of `retire_tag` is killed). The client glue (`vk_sink.rs`, `vk_backend.rs`,
  `set_view`) has no unit seam without a device and a GL context; the look gate over the particle / terrain scenes covers it.

**Open.** The items atlas of the particle pass is the first frames (compass / clock sprites do not animate in item-break particles); the footprint's lightmap coordinate is read from the emulator at
`flush`; `terrain_path=emulated` is not in the launcher (env / options file only); the three native passes are at most `MAX_PASSES` (32) per frame.
