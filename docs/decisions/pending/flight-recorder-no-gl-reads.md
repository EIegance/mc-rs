## D-pending: flight recorder: no GL state reads in the always-on path

**What.** The entity draw record (`flight::entity_draw`) is a compact `Copy` tuple (`EntityDraw`: ids, kind label in a fixed enum, position,
relative position, yaws, packed light level) pushed into a preallocated ring; the line text is formatted at capture time only. The GL state of
each draw (lighting, lights, colour material, rescale/normalize, texture, blend, cull, alpha, colour, unit, bound texture) is read back
(`glIsEnabled` / `glGet`) only in the capture frame: `flight::frame_begin` marks a frame a `detail_frame` when F3 + R is pending, and
`take_capture_request` fires only at the end of such a frame (a key that arrives mid-frame waits for the next frame; at most one frame later).
The capture file has the same lines; the `| gl ...` part is present for the capture frame's draws and absent for the ~2 s of history (the section
header says so). A panic dump has no GL state either (no frame to read it in).

**Why.** Measured: occl_open GL 2.6 ms vs 0.81 ms CPU/frame with `MC_FLIGHT_RECORDER=0` (13 GL queries x up to 64 entities per frame, each a
driver sync; on the Vulkan emulator each was a sync wait on its thread).

**Alternatives.** A shadow copy of the GL state in the client (hundreds of `gl::Enable` call sites; rejected); recording the requested values at
the few setters (would miss every other toggle, i.e. exactly what the recorder is for).

**Evidence.** Interleaved medians, CPU ms/frame (`cpu_total` of the frame log), recorder off / old / new: occl_open GL (9 rounds) 0.906 / 2.587 /
0.909; occl_open Vulkan (5 rounds) 0.936 / 2.621 / 0.906; n1_mobs GL 0.796 / 2.527 / 0.808, Vulkan 0.803 / 2.601 / 0.796. Unit test
`flight::tests::entity_draws_are_kept_compact_and_the_gl_state_only_in_the_capture_frame`.
