## D-pending: SOD-16 - `entity_indirect`: bindless entity batches as one indirect draw, default on

**What.** `entity_indirect=on|off` (file key / `MC_GFX_ENTITY_INDIRECT`, default on) is a real graphics key. A bindless entity batch (modern tier) is drawn by one
`vkCmdDrawIndexedIndirect` per arena chunk instead of one `vkCmdDrawIndexed` per run of one mesh. The path was N1c's (`MC_EMU_ENTITY_INDIRECT=1`, which still wins
over the key, `=0` too). Wiring, like `emu_thread`: `gfx_options.rs` (field, `ENTITY_INDIRECT_DEFAULT`, known key, `file_order` after `emu_thread`, `entries`, tests),
in-game row "Indirect Entity Draws" (`gfx_rows.rs`), launcher checkbox under "Advanced (Vulkan)" and `GRAPHICS_KEYS` (24), `rust-graphics-sample.txt`.
`render_vk::emu::set_entity_indirect_request` at start, `Emu::set_entity_indirect` live (queued in the command stream, applies from the next batch;
`VkState::apply_options`). Baseline tier / no bindless / no multi-draw: the flag is read only by a bindless batch, so it does nothing there.

**Why exact.** The indirect commands are `indirect_command` = the direct call's parameters, in run order, from one buffer: the same draws in the same order.
Nothing else changes (the instance data, the pipelines, the barriers).

**Evidence.**
- `MC_GFX_DIFF=entity_indirect:2000:7` (`tools/scripts/entity_indirect_diff.py`; the switch goes to the emulator at once, the counts are entity batches / of them
  indirect), 12 scenes, 2000 random cameras each, frames byte-identical: n1_mobs, occl_open, ep_shadows, ents_items, n3_items, frames_partial, occl_zoo, occl_zoo2,
  n1_zoo2, ents_villagers, ents_passive, ents_hostile (e.g. occl_open: 2000 identical, 33 533 of 67 065 batches indirect).
- Look gate (`vk_look.py`, 12 entity scenes): the table with the key off and on is the same, to the digit (0.000 % in ten scenes; ep_shadows 30.587 % and n3_items 17.048 %
  against vanilla, as before the change).
- Validation: `live_gfx_check.py --cases entity_indirect --validation` (Khronos layer on the PC's NVIDIA driver; new case, both directions, 4 scenes) 8 runs, 0 pixels differ,
  0 errors / 0 warnings. lavapipe + validation on the AWS VM: `entities` tests incl. the new `four_thousand_runs_in_one_batch...` (4 000 runs = 80 000 bytes of commands, more than the
  64 KiB first chunk of the indirect ring: the ring grows inside the frame; the picture equals the baseline's bit for bit).
- Bench (`entity_indirect_bench.py`, 5 interleaved rounds, offscreen 1280x720 and 3840x2160, **noisy: the user's game and another client were running**). Vulkan draw commands per frame
  (`MC_EMU_PROFILE`, new counter): n1_mobs 1171 -> 95, occl_open 3316 -> 108, occl_zoo2 637 -> 77. Batch recording CPU (emulator, per frame) occl_open 0.239 -> 0.139 ms (720p),
  0.224 -> 0.131 ms (4K); n1_mobs 0.128 -> 0.121; occl_zoo2 0.094 -> 0.087. Whole-frame GPU ms on the RTX 4060 Ti does not move (0.014 ms at 720p, 0.096-0.103 ms at 4K, both
  variants): this card is not draw-bound, so the GPU gain on an iGPU cannot be measured here. Estimate there: draws saved x 2-5 us = 2-5 ms (n1_mobs), 6-16 ms (occl_open). Wall and render-thread
  ms differences (+-0.1 ms at 0.3-0.8 ms frames) are inside the noise.

**Alternatives.** Default on only where `Caps::bindless_ready` (the brief): not needed, the batch is bindless exactly there. A per-vendor default: no data. Keeping it off (EP, N1c: no
CPU gain on the desktop driver): the CPU cost is now lower or equal, and the draw count is what a weak driver pays for.

**Open.** A real iGPU measurement (no integrated adapter on the dev PC). `multiDrawIndirect` with `maxDrawIndirectCount` below a batch's runs is split by `MAX_CALL_COMMANDS` (65535) only.
