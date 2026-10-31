# stutter-0625: periodic frame spike in v0.6.25 (user playtest 2026-10-31)

Symptom: regular single-frame spikes (long frame, then a short one), also standing still, every render distance, capped or not.

Culprit: the RENDER-AUDIT whole-book scan (`Inner::audit_frame`, render-vk terrain, 2b8c521a5) ran over every live section in ONE frame every
`BOOK_EVERY` = 64 frames (about once a second at 60 fps). Measured on the v0.6.25 client (view 12, 854x480, uncapped, standing still): 911 of the 988
frames over 2 ms were exactly 64 frames apart, about 5 ms each against a 0.4 ms median (p99 4.8 ms). It grows with the section count (render distance).
The keep-alive answer and the FPS slider are not the cause (no spike at their cadence).

Fix: the same scan, cut into steps of one frame (`audit::step_of`): a step covers `slots / 64` table slots (at least 64), so a pass over the book still
takes 64 frames and checks the same things (ranges in the arena, table entry, cull entry rewritten when it differs). `Summary::scans/scanned` count
whole passes. No setting: the audit stays always on, its cost is spread.

After (same scene, fix build): 988 -> 47 frames over 2 ms, none periodic; p99 1.3 ms.

Not changed: the graph audit (client, every third frame, two sections) and the per-frame descriptor write / table flush (not visible in the measurement).
