# cli-cpu-pkg3 (client CPU audit 1123, findings 6-9)

Micro-bench on a VM (release, 20k-5k iterations; no PC game run: low-power-only rule tonight, and the gains are microseconds):
- #6 `lod_cfg::params()` memo on a settings edit generation: 2681 ns -> 1.2 ns per call (2 calls per tick -> 1 hoisted + memo).
- #7 entity draw order, 400 entities: 3835 ns -> 705 ns per frame (reused seq order, validated each frame).
- #8 layer-1 block sprite mask, 4000 particles: 2545 ns -> 8 ns per frame (distilled at tick / add).
- #9 LOD uniform mask 8 KB: 1175 ns -> 98 ns per pass; 5000 uploaded quads: 5889 ns -> 855 ns.
- #10 (waiting set / draw-list pool in render-vk renderer) DROPPED: no measured win, under 10 us by the audit's own estimate.

Decisions: the memo of #6 is per thread, keyed by a global store edit generation (every `Store::set`, re-read, take-over, new or installed store bumps it); env vars are read at the first call (process constants).
#9 does the bulk copy only (not the separate mask buffer of the audit): the uniform block layout is unchanged.
