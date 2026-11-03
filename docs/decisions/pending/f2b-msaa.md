# F2b MSAA quality (2026-11-02)

State found: the terrain shader (`terrain.wgsl`), the emulator (`emu.wgsl`, `emu_bindless`) and `particle.wgsl` already had centroid-qualified
varyings (F2/AA-1), and the terrain cutout pass already runs the alpha test per sample (`fs_ms`, sample mask), which is better than alpha-to-coverage
(no dithering, no blur, no sharpening constant). So the terrain needed nothing; guard test `msaa_never_reads_past_the_sprite_at_a_partly_covered_edge`.

Gap closed here: emulated draws (held / dropped items, entity cutouts, panes drawn by the emulator, rain) used a per-pixel `discard`, so their texel
edges stayed hard under MSAA. New entry points `fs_main_ms` / `fs_inst_b_ms` do the same per-sample test (alpha test GREATER / GEQUAL only), chosen when the
pipeline's sample count is above 1. The sample count reaches the shader in bits 27..30 of the push flag word (`FrameState::bind_push`).
`build.rs::fix_sample_mask` now handles several mask outputs per module.

Decisions
- Per-sample sample-mask instead of alpha-to-coverage with a sharpened alpha (A2C cannot soften nearest-filtered, binary-alpha texels: the alpha
  gradient is 0 inside a texel). Same technique as the terrain; no new setting.
- The early-alpha discard (PERF-RAIN) is not used in the MSAA entry points (it would sit before the gradients); costs one lightmap read per fragment.
- Blended draws with the alpha test also get the per-sample mask (only their texel edges soften; the blend is unchanged).
- Off / FXAA / SMAA / TAAU use `fs_main` / `fs_inst_b` unchanged (single-sample pipelines), so AA-off frames run the same shader as before.
- Not verified: how it looks on the user's GPU (lavapipe only); the bindless entry point compiles and validates but has no pixel test.
