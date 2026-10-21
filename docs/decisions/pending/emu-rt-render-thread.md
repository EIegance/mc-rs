## D-pending: emu_thread's render thread (EMU-RT): the worker begins, submits and presents the frames; option still off by default

**What.** With `emu_thread=on` the emulator's worker is also the render thread (`MC_EMU_PIPELINE=0` gives EP2's plain worker, a bench knob).
`VkState::begin_frame` / `end_frame` queue `Emu::queue_begin_frame` / `queue_end_frame` into the same command stream instead of calling the
renderer: the worker runs `Renderer::begin_frame_detached` (fence wait, acquire, swapchain rebuild, command buffers begun) and gives the
`FrameCtx` to `Inner::begin_frame` itself; at the end `Inner::end_frame`, then `Renderer::end_frame_detached` (submit, present). The main
thread hands the block over and goes on to the next frame's input, ticks and culling; it waits only until the frame *before* the one it just
ended has been presented (1-frame pipeline; input is never read more than one frame ahead of its picture; with `before_present` the limiter's
wait is still right before the frame's end is queued, so the present comes when it did). Lock order: the worker holds the emulator, then the
renderer (as `glReadPixels` always did); the main thread never holds the renderer while it waits for the worker (the GPU timer is an atomic,
`Renderer::gpu_us_counter`; `VkState::drop` drains first). Vulkan errors of the worker's begin / end are reported by the main thread
(`mc-client: Vulkan: ...`, exit 1). Two sync points became queued commands: `glTexSubImage2D` copies its pixels into the queue (the length
from a GL-thread shadow of `GL_UNPACK_ALIGNMENT` / `ROW_LENGTH`, the same arithmetic as the upload), and the GUI 3D item's
`glGetFloatv(GL_CURRENT_NORMAL)` .. `glNormal3f` pair is a worker-side push / pop (`vk_backend::push_current_normal`).
Terrain safety: the main thread's section uploads / removes in the window before the worker's `end_frame` keep `retire_tag` right
(`submitted + in_frame` is the frame being finished); the terrain's passes are pushed only inside `native_pass` (after the drain).
**Evidence (PC, RTX 4060 Ti).** Look gate `n2_look.py --off MC_EMU_THREAD=0 --on MC_EMU_THREAD=1`: 283 / 284 golden scenes and 37 / 39
rust-only scenes byte-identical; `book_gui_tip`, `alloc_f3`, `part_storm` differ off-vs-off too (alloc_f3 off-vs-off 15.6 % in 2 of 5 runs).
Window path (`MC_VK_WINDOW=1`, FIFO, a swapchain rebuilt on the worker): occl_open, inv_creative_tab identical. Tests (aws): render-vk 480
passed (new `the_render_thread_draws_what_the_frames_of_the_gl_thread_draw`: 6 frames pipelined vs GL-thread frames, same bytes,
validation clean), client + launcher + render-gl (vulkan) 1005 passed; clippy OK.
Main-thread CPU ms/frame (`emu_thread_bench.py`, 5 interleaved rounds, 120 fps; worker in brackets) off / EP2 on / render thread:
occl_open 2.102 / 1.642 / 1.656 (1.157); n1_mobs 1.969 / 1.743 / 1.679 (0.690); occl_chests 0.610 / 0.599 / 0.567 (0.164); alloc_f3 (F3)
0.693 / 0.394 / 0.178 (0.192); inv_creative_tab 0.667 / 0.751 / 0.558 (0.214). Syncs/frame 8 -> 6 (F3 2 -> 0).
Uncapped bench path (`perf_ab.py`, median fps, 1 % low): 5 rounds off / EP2 on / rt: spin 1120 (231) / 1071 (215) / 1131 (220), fly 954
(195) / 919 (190) / 1013 (201); 7 rounds off / rt: spin 1073 (216) / 1285 (237), fly 960 (198) / 993 (201); 3 rounds: spin 799 / 754 / 936,
fly 754 / 722 / 860. Per-round spread is +-15 % (shared GPU), so the fps gain is real against EP2 (+5..10 %) but not separable from noise
against off in 2 of 3 runs.
**Default: off.** Every median moves the right way (main CPU -7 .. -74 %, fps +1 .. +20 %, 1 % lows mostly up), but the fps win over
`off` is not clear of the noise and both threads together spend more CPU in world scenes (+0.12 .. +0.73 ms); a live resize / minimise
playtest has not been done. Candidate for on after a playtest or after (1) below.
**Next steps.** (1) The terrain pass is the remaining per-frame sync (plus `set_terrain_view`'s two `glGetFloatv` right before it): queuing
it needs the terrain sink's uploads / removes / atlas writes in the same stream (handles allocated on the main thread) so the worker records
each pass against the sections of its own frame; then the frame becomes max(main, worker) instead of two serial halves. (2) The particle
pass likewise (its `GL_CURRENT_TEXTURE_COORDS` read can be a worker-side read). (3) Denser region ops (EP2 note). (4) The main thread spins
at sync points (counted as its CPU time); a short spin then a park would save power at capped rates.
**Alternatives.** A separate render thread fed by a second queue (the emulator worker already owns the frame's command buffers: one thread
avoids handing them across); unbounded run-ahead (more latency, no gain while a mid-frame sync remains).

## Default on (user, 2026-10-21)
The user decided emu_thread (with the render thread) is on by default: the picture is byte-identical and the PC fps A/B noise (playtest + other apps + agent tests on the same PC) should not hold back a change with no visual difference. MC_EMU_THREAD=0 / emu_thread=off switch it off.
