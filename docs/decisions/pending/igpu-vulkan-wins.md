# igpu-vulkan-wins (IGPU-VULKAN-AUDIT I-1, I-2, I-3, I-5)

Branch worktree-agent-a37d9e0c0780f2212. All four are same-picture; nothing is vanilla-visible.

- **I-1 `vk_solid_split` = auto word, DEFAULT AUTO (user 2026-11-12)** (registry choice auto/on/off, Performance > Advanced > Vulkan Optimisations).
  Auto = the graphics card test's pick (`gpu_bench::word("vk_solid_split", "auto")`, the tier rule in `mc-settings/src/gpu_tiers.rs`: off on a discrete card
  with fill >= 10 Gpix/s, on otherwise; no-bench fallbacks off for discrete, on for integrated; OpenGL word off, and GL never reads the option). An explicit
  `on` / `off` (file, env `MC_GFX_VK_SOLID_SPLIT`, launcher booleans) wins. The pick is read when the terrain starts and on a change of the option (a Test
  Again changes it at the next start). Reason for the rule (review: the first default `auto = integrated` had no number): A/B measured 2026-11-11 on the
  RTX 4060 Ti (no other game client running, `solid_split_bench.py`, scenes explore + forest, 3 interleaved rounds, medians, GPU ms):
  | scene | size | terrain pass off -> on | frame GPU off -> on |
  | explore | 1080p | 0.129 -> 0.139 (+7.8 %) | 0.172 -> 0.181 (+5.3 %) |
  | explore | 4K | 0.322 -> 0.405 (+25.7 %) | 0.574 -> 0.606 (+5.7 %) |
  | forest | 1080p | 0.109 -> 0.121 (+11.1 %) | 0.173 -> 0.185 (+6.9 %) |
  | forest | 4K | 0.390 -> 0.470 (+20.4 %) | 0.587 -> 0.667 (+13.5 %) |
  On is slower everywhere on the discrete card, also at the pixel-bound 4K, which is what the tier rule's "off" word encodes. The iGPU case (AMD discard
  shader without early-Z) is still unmeasured: an iGPU run of `solid_split_bench.py` should confirm the "on" word.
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
