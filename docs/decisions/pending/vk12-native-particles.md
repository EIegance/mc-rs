## D-pending: native Vulkan particles and the particle sink (VK12)

**What.**
- `crates/client/src/particles/sink.rs`: `trait ParticleSink` (`begin_layer` / `draw_layer` / `end_layer` per layer 0-2, `draw_lit` per lit particle, `flush` at the end of
  `render`) and `GlParticleSink`, today's drawing: the layer state, one `Tesselator` batch, the vertex-array draw. `ParticleManager` owns `Box<dyn ParticleSink>` and decides
  what is drawn (VK1 culling, VK-P amounts, `prepare`, lights, order) as `ParticleInstance`s (camera-relative interpolated position, half size, uv `[uA, uB, vA, vB]`, colour
  bytes, lightmap coordinate, shape billboard / ground). `kinds::instance` replaces `draw` / `render` / `footstep_render` / `large_explosion_render` (same f32 maths);
  `collect_layer` is the loop of `render`, testable without a GL context. `vk_sink.rs` (feature `vulkan`): `VkParticleSink` fills a shared `Queue` (one `Batch`, runs per texture);
  `dump.rs`: `MC_PART_DUMP=<dir>` writes the frame's pictures, state and instances (the look gate's input); `MC_PART_SINK=export` is the bench's export-only sink.
- `crates/render-vk/src/particles/` + `shaders/particle.wgsl`: `ParticlePass` (pipeline, per-frame-slot instance buffers, a dynamic uniform block with the matrices, fog,
  billboard vectors and the 16x16 lightmap, one sampler + image per texture slot), 44-byte `Instance` (vanilla builds 4 x 32 bytes per particle on the CPU every frame), one
  instanced draw (6 vertices) per texture run. The vertex shader builds vanilla's corners and does the bilinear lightmap lookup once per particle; the fragment shader is
  the pass' fixed function (texture x colour x lightmap, alpha test GREATER 1/255, linear / exp / exp2 / radial fog, SRC_ALPHA blending). `Replay` + `part_replay` = the harness.
- Per-tick light cache (pc): the cell light of a particle depends on its tick position only, so `Particle::light_cache` holds it for the tick (`light_epoch` counts ticks; only
  when the sink asks, the GL path looks it up each frame as before). Exact except for a light change between two frames of a tick.

**Depth / state.** Reverse-Z D32 as D3: `reverse_z(clip) = (w - z) / 2`, depth cleared 0, `GREATER_OR_EQUAL`, no depth write (GL's `glDepthMask(false)`); y by the viewport's negative
height; face culling BACK / CCW as GL had it on (a footprint seen from below is culled). The lit layer (explosions, footprints) uses the same blend as layers 0-2 (the GL dump
matches it in the scenes); the footprint's lightmap coordinate is the frame's `current_light` (GL's unit-1 current texture coordinate, read when dumping).

**Hook (not wired).** VK6 / VK7 have not landed: nothing consumes the queue. Integration = at `render_particles` (after the entities, before the block entities) the emulator
calls `ParticlePass::record(cmd, slot, extent, &FrameState, &Batch)` inside its rendering scope (formats as the pass was made with, LOAD ops) with its tracked matrices,
fog and lightmap, and gives the pass the atlas / sheet views (`set_external_texture`) or pixels (`upload_texture`); the client sets `manager.sink` to `VkParticleSink`.

**Evidence.** `GLTRACE OK 40/40` (GCP, base ab6958a0 vs this, both `gl-trace`: 33 scenes in the full recording, the 7 timing-flaky ones re-recorded: 3 independent base / new pairs,
all identical; base vs base and new vs new differ in the same scenes under load). `screens` part_* x14 on the PC GPU 0.000 % (vulkan build, GL selected). Look gate, bench,
unit tests: `docs/reports/vk-choices/vk12-particles/results.txt`: native vs GL 0.000 to 0.030 % of the pixels over 15 scenes (edge pixels), validation 0 / 0 on lavapipe and
the RTX 4060 Ti; part_storm CPU 0.157 ms (GL) vs 0.109 ms (export + record), uncull 0.249 vs 0.112.
Mutants (`tests/mutants/vk12.py`, 34, Oracle VM, lavapipe): 30 killed, 2 compile errors, 2 survive: `cmd_draw(.., 6, ..)` -> 7 (the 7th vertex reads a clamped corner: equivalent) and the
`|| default` closure mutant (a compile error the harness misreads as a survivor, the render-vk lib tests that ran first printed `ok`). GL-state calls of the sink and the Vulkan sink are not mutated (trace gate / feature).
Tests: client + render-vk + render-gl + launcher + mc-server + mc-core release 1670 passed; `--features client/vulkan,render-vk/gl-stub` 856 passed; clippy OK (default, perf, `vulkan` features on Linux).

**Alternatives.** Per-vertex dynamic buffers (the emulator's way): 128 B per particle and the draw order kept, no gain. Culling on the GPU: the CPU test (VK1) is cheap and shrinks
the upload. Compute simulation: out of scope (Randoms must stay vanilla's). `NOT_PORTED` row: VK12 frame integration (Vulkan particle pass drawn by the frame) waits for VK6 / VK7.
