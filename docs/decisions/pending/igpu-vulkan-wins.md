# igpu-vulkan-wins (IGPU-VULKAN-AUDIT I-1, I-2, I-3, I-5)

Branch worktree-agent-a37d9e0c0780f2212. All four are same-picture; nothing is vanilla-visible.

- **I-1 `vk_solid_split` = auto** (registry choice auto/on/off, default auto, Performance > Advanced > Vulkan Optimisations). Auto = on when
  `PhysicalDeviceType::INTEGRATED_GPU` (`Caps::integrated`), off otherwise (RTX measured slower with it on, sod10-solid-split.md). Old files with
  `vk_solid_split=on|off` / launcher.json booleans keep their meaning. `MC_VK_IGPU=0|1` overrides the device test (stand-in runs, the RTX behaving as an iGPU).
  Not measurable on the RTX (NVIDIA keeps early-Z with discard): shipped as the audit's user decision, no number.
- **I-3 sampled timestamps** on integrated GPUs only: the per-pass / per-entity-flush marks are written one frame in 16 (serial % 16 == 0), the frame
  pair stays; `take()` returns the last sampled frame's times so the flight recorder's `g_*` columns hold a (16 frames old) estimate instead of zeros.
  `MC_GPU_TIMER` (the gates) keeps every mark. Not done: one pair round all entity flushes of a sampled frame (the sampling already cuts the cost 16x).
- **I-5 batched upload barriers**: the texture uploads that go to `upload_cmd` (textures not yet sampled this frame, and the between-frame queue) are
  queued in `FrameState::upload_queue` and recorded at end of frame (or before a read-back submit) with one to-dst barrier and one to-read barrier for all
  images. Overlapping writes to the same image keep their order through a transfer-to-transfer barrier between them. Mid-frame uploads (texture already
  used) keep their own pair and scope break.
- **I-2 folded first clear**: the frame's first scope opens lazily. When the first command is a whole-target `glClear(COLOR|DEPTH)` (depth mask on, no
  MSAA, no Render Scale bracket) its colour / depth become the scope's `CLEAR` load ops and no `vkCmdClearAttachments` is recorded; any other first command
  opens the scope with the black / far clear the frame always began with (`end_rendering` settles a never-opened scope the same way). The two mid-frame depth
  clears (hand, GUI) are unchanged (a scope break to turn them into load ops would cost more).
- No packet / world / id change, so `mc_update::COMPAT` is not bumped.
