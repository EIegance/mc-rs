# Vulkan lifetime fixes (renderer side), 2026-11-11

Follows `vk-lifetime-audit.md`. Item 1's "save the SP world on a Vulkan error" is another builder's (client `vk_backend.rs` untouched here).

Decisions:
- **Device lost is not recovered by recreating the device.** The emulator, terrain, LOD and particle passes keep process-wide statics
  (`NORMAL_EMU`, `TERRAIN`, ...) and GL textures that exist only on the GPU; a second `Device` would need all of them rebuilt from CPU copies
  that do not exist. Instead: the renderer latches `lost` (`Renderer::device_lost()`), submits nothing more, every `begin_frame` returns
  `VkError` with `is_device_lost()` and a plain message ("the graphics device was lost (a driver reset or crash, a GPU timeout ...)"). The
  caller (the other builder's save-and-exit path) decides. `VkError::is_fatal_for_device()` also covers a fence wait that timed out.
- **Surface lost is recovered inside the renderer**: swapchain and surface are destroyed, the surface is made again from the stored window
  handles (retry every 250 ms, frames skipped meanwhile, error only after 30 s). `MC_VK_FAKE_SURFACE_LOST=N` makes the present of frame N
  report the loss (test of the path on a real window).
- **Fence waits are 10 s** (was forever): a hung GPU becomes an error, not a frozen client.
- **Deferred frees**: `Device::retire` / `retire_target` / `Graveyard<T>`, counted in begun frames, swept at each frame begin and by a skipped
  frame (`Renderer::release_idle`, which waits all slot fences). Used for: present / acquire semaphores of a rebuilt swapchain, TAAU sharpen
  pipeline, SMAA edge/blend images, particle textures. Terrain (`WorldPass::idle`) and emu (`FrameClient::idle`) release on skipped frames too.
- Left as wait-idle (descriptor sets are rewritten with them, so they need per-slot sets or UPDATE_AFTER_BIND, a bigger change): TAAU history,
  FSR images, MSAA drop, LOD atlas bind, terrain `apply_filter`. They are safe in the one-world-scope-per-frame flow; a second scope in a frame
  now skips the target change instead (`FrameState::world_used`).
- Not done: LOD table double buffering (audit 8, cosmetic), pose set pool (10, harmless).
