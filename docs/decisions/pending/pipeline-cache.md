# PIPELINE-CACHE (`vk_pipeline_cache`, default on, Optimisations page of Advanced Performance, Live)

- One `VkPipelineCache` per `Device`; all `vkCreate*Pipelines` of the renderer (emulator, terrain, LOD, particles, post, studio, GPU culling) pass it. Left on the null cache: `headless.rs` (own test device) and the micro-bench pipelines (one-off timing run).
- File `<cache dir>/vk-pipeline-<vendor>-<device>-<driver>.bin` (hex ids). The cache dir is `cache` in the game dir (cwd of the client); `MC_VK_PIPELINE_CACHE_DIR` overrides it (benches).
- Format: 28-byte own header (magic, build tag = crate version + FNV of all compiled SPIR-V from `build.rs`, blob length, FNV of blob) + the driver blob. Load validates ours and the Vulkan header (vendor, device, `pipelineCacheUUID`); any mismatch, short or corrupt file starts empty.
- Save: atomically (temp + rename), once after 60 s of device life (writer on a helper thread), and at device drop (clean exit). A save of an unchanged size is skipped.
- Live semantic: the cache object always exists (in memory); the setting only gates reading and writing the file. Turning it off stops saves; turning it on writes at the next save point; a load needs a restart.
- Decision: no pre-warm worker for the emulator's lazy pipelines. With a warm cache the lazy create on the render thread is a cache lookup; recording keys + a worker would need a second owner for `PipelineCache` (emu `gpu.rs`) for little gain. Left for a follow-up if a hitch remains.
- Decision: Optimisations page (the Vulkan Optimisations page was at its 12-control limit).
- COMPAT not bumped: no packet, id or world format change.
