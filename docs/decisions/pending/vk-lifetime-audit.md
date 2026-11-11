# Vulkan lifetime / sync audit (read-only, 2026-11-11)

Scope: `crates/render-vk/src` (frame, emu, terrain, lod, particles, post, entities/pose) and `crates/client/src/vk_backend.rs`, plus the
MAP-TEX diff on `worktree-agent-a013d31eb96196155`. No cargo, no captures: every item is from reading code. Ranked by severity x likelihood.

## Suspected bugs

1. **Any Vulkan error ends the process at once, the integrated world unsaved** (high confidence, high severity).
   `client/src/vk_backend.rs:978-981, 986-990, 1008-1011` call `std::process::exit(1)`; the SP server is an in-process thread
   (`integrated_start.rs:279`), so no drops run and the world/player since the last autosave is lost. Neither `frame.rs:684-688` (acquire) nor
   `frame.rs:744-751` (present) handles `ERROR_SURFACE_LOST_KHR`; nothing handles `ERROR_DEVICE_LOST`. Scenario: Windows TDR (a long LOD/cull
   dispatch on a weak iGPU), driver update, monitor unplug / RDP / sleep resume -> exit(1). Fix: SURFACE_LOST -> recreate surface + swapchain
   (like OUT_OF_DATE); DEVICE_LOST and the rest -> stop rendering, ask the integrated server to save and stop (`Handle`), show a message, exit.
2. **Retire queues never drain while frames are skipped (minimised / acquire timeout)** (medium confidence, medium-low severity).
   `frame.rs:652-654` runs the world pass' `begin_frame` before the acquire; on a skipped frame `end_frame` never runs, so terrain stays
   `in_frame` and every free gets `tag = submitted + 1` (`terrain/renderer.rs:525-527, 1305`) above the frozen threshold
   (`renderer.rs:1749`); emu `Gpu::collect` only runs from a begun frame (`emu/mod.rs:251`). Minimised SP game with remeshing (farms, water,
   redstone) or texture re-specs -> held arena ranges / retired buffers / `dead` grow until restore (new arenas = more VRAM). Fix: on the skip
   path all submitted work can be waited (the slot fences): release with `threshold = submitted` and run `collect(serial + F)`.
3. **Latent: "device_wait_idle then destroy" mid-frame does not cover the command buffer being recorded** (high confidence it is unsafe,
   low likelihood today). `particles/mod.rs:251-259, 264-277` (`wait_if_held` + `free_entry` frees the set/sampler), `post/taau.rs:474-480`
   (sharpen pipeline), `emu/world_target.rs:336-346` (`resize` frees every slot's world images), `:591-596` (MSAA targets dropped),
   `post/smaa.rs:204-212`, `lod/mod.rs:859-874` (shared set updated without UPDATE_AFTER_BIND). Safe only while each object is first used at
   that point of the frame. A second world scope / particle layer in one frame with changed params (anaglyph, `MC_GFX_DIFF`, a future
   2-pass feature) records a destroyed object or an updated bound set -> invalid command buffer, device lost. Fix: route through the existing
   serial graveyards (`Gpu::retire`, terrain `retire`) instead of wait-idle + destroy; it also removes the stalls.
4. **Emu descriptor pools leak** (high confidence, low severity). `emu/gpu.rs:498-531` only allocates from `pools.last()`; sets freed by
   `free_sets` (`:647-661`) in older pools are never reused and empty pools never destroyed. Every texture re-spec/delete (MAP-TEX evictions past
   256 maps, skins, resource reloads) burns slots: +1 pool per ~512. Fix: keep a live count per pool; try pools with room, or reset empty ones.
5. **Occlusion readback read without invalidate** (high confidence, low severity). `terrain/occlude.rs:353-366` reads a `GpuToCpu` buffer and
   `fill(0)`s it with no `Buf::invalidate` (`terrain/gpu.rs:55`, used elsewhere at `renderer.rs:2389`) or flush. On HOST_CACHED non-coherent
   memory the host sees stale zeros -> "did not get as far as the copy" forever, Auto mode starves. Picture unaffected. Fix: invalidate before
   reading, flush after the fill.
6. **Present semaphores destroyed after a wait-idle** (low confidence, low severity). `frame.rs:505-518, 573-576`: `vkDeviceWaitIdle` does not
   cover the presentation engine's wait on `finished[i]` (known spec gap). Resize / fullscreen spam -> rare validation error or driver fault.
   Fix: keep the old semaphores for F+1 frames, or use `VK_EXT_swapchain_maintenance1` present fences where present.
7. **GPU hang without DEVICE_LOST freezes the client silently** (medium confidence, low severity). `frame.rs:649` waits `u64::MAX` on the worker
   while holding the renderer lock; the GL thread parks in `queue_end_frame` (`emu/mod.rs:923`). Fix: finite timeout (e.g. 5 s) -> item 1's path.
8. **LOD tables rewritten in place** (high confidence, cosmetic). `lod/mod.rs:654-665` writes the single host-visible faces/tiles/tints
   buffers while up to 2 frames read them: one frame of wrong distant colours after a resource reload. Fix: double-buffer or write at a fence.
9. **World image WAR inside one frame** (medium confidence, cosmetic, latent). `emu/world_target.rs:559-576`: UNDEFINED -> COLOR with src
   `TOP_OF_PIPE` does not wait for the same frame's earlier upscale sampling of that slot's image (second world scope only, see item 3).
   Fix: src `FRAGMENT_SHADER` / `SHADER_READ`.
10. **Pose set pool fixed at 256, no FREE flag** (high confidence, harmless). `entities/pose.rs:416-475`: sets keyed by ring-chunk pairs; past
   256 pairs every frame falls back to the CPU and logs via `unsup.error`. Rings never shrink, so pairs stay bounded in practice.

## Handled well (no action)
- Frame loop: per-swapchain-image present semaphores, per-slot acquire semaphores remade on rebuild, wait-idle before swapchain/depth rebuild,
  zero-extent minimise path, OUT_OF_DATE / suboptimal from both acquire and present -> rebuild (`frame.rs:520-627, 662-692, 737-753`).
- Emu lifetimes: `retire(last_serial)` + `collect` after the slot fence (`emu/gpu.rs:624-640`, `emu/rec.rs:906-923`); ring chunks are never
  freed, so the handle-keyed UBO / instance / pose set caches cannot go stale; per-slot rings reset after the fence.
- Texture uploads: a texture already used this frame breaks the pass and copies in order (`emu/rec.rs:851-860`); barriers
  FRAGMENT|TRANSFER -> TRANSFER -> FRAGMENT (`emu/gpu.rs:336-386`). MAP-TEX deletes go through `glDeleteTextures` -> `retire_image`: safe.
- Bindless: per-slot tables restart empty each frame, UPDATE_AFTER_BIND + PARTIALLY_BOUND, (name, generation) keys (`bindless.rs`).
- Terrain: P8-4 `retire_tag` with `in_frame`, `release_threshold`, held book ranges; option setters only flip flags; `apply_filter` waits idle
  at frame begin before anything of the terrain is recorded.
- LOD: every mutation goes in-stream (`client/src/lod_draw.rs:55-85`), arena frees held 4 frames; table building is CPU-only on its thread.
- E-2 pose: dispatch into `upload_cmd` with a COMPUTE -> VERTEX_SHADER barrier, sets made before recording, CPU fallback, run before every
  submit including the mid-frame readback (`entities/pose.rs:580-638`, `emu/rec.rs:931`).
- Threads: with `emu_thread` only the worker submits and presents; native passes are sync points; particle uploads / one-time submits run
  in-stream on the worker. Readbacks use HOST barriers and invalidate (`frame.rs:1126-1141, 1253-1257`, `particles/tex.rs:65-73`).
