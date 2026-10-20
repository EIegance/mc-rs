# P8-4: distant terrain garbage (live repro, before / after)

PC, RTX 4060 Ti, Khronos validation 1.4.357 with synchronization validation, bench world 4242, integrated server, `tools/scripts/check_vk_terrain_live.py`
(out-and-back flight, `MC_VK_TERRAIN_CHECK=1`). Note `docs/decisions/pending/p8-4-5.md`.

| folder | build | what | result |
|---|---|---|---|
| `before/` | growth barrier off | render distance 24, 1.5 blocks / tick | 9 sections differ from their meshes, 10 validation errors (WRITE_AFTER_WRITE) |
| `after/` | fixed | the same | 0 violations, validation 0 / 0 |
| `after-rd32-gpu/` | fixed | render distance 32, 2 blocks / tick, GPU culling on | 0 violations, validation 0 / 0 |
| `vk-clean/`, `gl-preset/` | fixed / GL | no check, no validation | the same terrain at tick 1384 (the holes in `before/` and `after/` at that tick are the checked runs' lower frame rate: fewer chunk compiles per second) |

`summary.txt` and `client.log` (screenshot lines removed) are in each folder; `shot-<tick>.png` are samples.
