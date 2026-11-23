# GP-6 - iGPU memory path: terrain arenas written in place (branch gp-6)

Spec: GPU-PLAN GP-6, IGPU-VULKAN-AUDIT I-4, STAGE-DIRECT-DESIGN section 9. No setting (same bytes, same picture: lossless perf, on by default
where it applies). Switches for A/B and kill: `MC_CP3_OFF=gp6` (the staged path everywhere), `MC_GP6_FORCE_UMA=1` (the in-place path on any device
with a DEVICE_LOCAL | HOST_VISIBLE | HOST_COHERENT type: the RTX's ReBAR window, for tests).

## What it does
- `caps.memory.uma` (new): integrated or software (lavapipe) device whose DL | HV | HC heap is at least as big as the largest device-local heap.
  A discrete GPU, or an APU whose mappable window is a smaller second heap, is not UMA: the code path is byte for byte the old one.
- On UMA the terrain vertex arenas and the palette buffer are `CpuToGpu` (device-local host-visible) instead of `GpuOnly`; the rt writes a
  section's vertex bytes and palette words straight into its range (`Inner::direct_flags`), no staging copy, no `vkCmdCopyBuffer`.
  The slot staging only holds what is left (atlas, lightmap, index buffer, staged uploads) and is sized after the growth step.
- A direct write is refused (the upload is staged as before) when: the layer is a translucent re-sort in place (its range is the one frames in
  flight draw from; the GPU copy waits for their reads, a host write would not); the arena or palette buffer was grown in this frame or in a frame
  not yet complete (the growth copy of the old contents would land over the new bytes: P8-4 again, `copy_frame <= done_upto`); the buffer is
  not mapped. Every other range was handed out by the book after the frames that read it were done, so no frame in flight reads it.
- `TerrainStats::direct_bytes` / `total_direct_bytes` (`uploaded_bytes` still counts every byte).

## Decisions
- Entity meshes (one-time uploads of static models) and the index buffer (grows rarely) stay staged: little data, no streaming effect.
- LOD quad arenas already are written in place on non-discrete devices (`ArenaMode::Host`); nothing to do there.
- Animated sprite strips copied GPU-side (GP-6's second half) not done: needs C2's cached chains, separate slice.
- No `VK_EXT_memory_budget` yet (I-4 mentions it): not part of this slice.
- `MC_CP3_OFF` is read by render-vk directly from the environment (the client's `cp3_switch` cannot be reached from the crate).
