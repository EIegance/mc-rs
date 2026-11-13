# Flight recorder notes

Short notes for whoever reads a flight recorder capture or the frame log (`MC_FRAME_LOG`). The recorder itself is the `flight_recorder` setting
(`docs/ref/SETTINGS.md`).

## `g_*` / `#gp_*` columns on integrated GPUs are sampled, not per frame (IGPU-3)

The GPU pass columns (`g_terrain`, `g_lod`, `g_water`, `g_ent`, `g_part`, `g_pose`, `g_xfer`; frame log `#gp_*`) come from timestamp queries around each
pass. On an integrated GPU the marks are written one frame in 16 (frame serial % 16 == 0); `gpass::take` returns the times of the LAST SAMPLED frame, so
in between the same numbers repeat, up to 16 frames old. Do not read them per frame there: use them as a slow-moving estimate of the pass shares, and
average over more than 16 frames. The whole-frame pair (`#gpu_us`) is still written every frame. `#gp_stamps` counts the marks written in the frame (0 on a
frame that was not sampled). Discrete GPUs and `MC_GPU_TIMER=1` (the benchmark gates) write every mark every frame.
Source: `crates/render-vk/src/emu/gpass.rs`, `docs/decisions/pending/igpu-vulkan-wins.md` (I-3).
