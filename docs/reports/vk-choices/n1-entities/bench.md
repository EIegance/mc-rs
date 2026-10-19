# N1 bench: GL vs Vulkan emulated entity parts vs Vulkan native entity parts

PC (RTX 4060 Ti, shared), `tools/scripts/n1_bench.py --rounds 3 --profile`: the scenes `n1_zoo2` (occl_zoo2's 95 entities) and `n1_mobs` (272 mobs of 16 kinds in front of the camera) drawn for 700 frames
(854 x 480), medians of 3 interleaved rounds, main-thread CPU ms per frame from `MC_FRAME_LOG`, GPU ms from `MC_GPU_TIMER`. The game's 120 fps limiter holds all three (`fps` 118-120), so the
CPU columns are the comparison (`cpu-bound fps` = 1000 / CPU ms). The `entities` column is the CPU time of the whole entity pass (the model code, its GL calls, the emulator).

```
n1_zoo2: medians of 3 interleaved rounds
variant     fps cpu-bound fps  wall ms   cpu ms entities ms blk ent ms  gpu ms
gl          120          1248    8.343    0.801       0.227      0.000   0.231
vk-emu      118           321    8.490    3.114       2.370      0.000   0.085
vk-nat      118           798    8.479    1.253       0.609      0.000   0.066
n1_mobs: medians of 3 interleaved rounds
variant     fps cpu-bound fps  wall ms   cpu ms entities ms blk ent ms  gpu ms
gl          120          1033    8.367    0.968       0.394      0.000   1.161
vk-emu      118           167    8.441    5.987       5.317      0.000   0.183
vk-nat      118           557    8.504    1.794       1.142      0.000   0.069
```

`MC_EMU_PROFILE=100` (the last window; the profile's clock reads make these runs slower than the table):

```
n1_zoo2 vk-emu MC_EMU_PROFILE:
[emu-profile] 87 frames: 2.858 ms/frame in the emulator, 10152 calls, 6121 draws, 2 pipeline binds, 183 texture binds, 866 uniform binds, 0 uploads (0.0 KiB/frame), 0.0 pass breaks/frame, 0 pipelines built, 0 unsupported calls, 1 pipelines, 9.0 MiB rings, 0 mesh uploads, 34328 replayed list commands/frame
[emu-profile]   native passes outside the emulator: 2.0/frame, 0.023 ms/frame
[emu-profile]   subsystem        ms/frame   calls/frame  draws/frame  vertices/frame
[emu-profile]   other              0.098           225            0               0
[emu-profile]   sky                0.216          1746          303           12251
[emu-profile]   entities           2.416          7632         5526           24187
[emu-profile]   block_entities     0.127           534          291            1165
[emu-profile]   hand               0.002            16            0               0
n1_zoo2 vk-nat MC_EMU_PROFILE:
[emu-profile] 87 frames: 1.016 ms/frame in the emulator, 10152 calls, 1189 draws, 79 pipeline binds, 183 texture binds, 100 uniform binds, 0 uploads (0.0 KiB/frame), 0.0 pass breaks/frame, 0 pipelines built, 0 unsupported calls, 2 pipelines, 9.0 MiB rings, 0 mesh uploads, 172 replayed list commands/frame
[emu-profile]   native entities: 108.2 batches/frame, 883 model parts, 761 instanced draws
[emu-profile]   native passes outside the emulator: 2.0/frame, 0.022 ms/frame
[emu-profile]   subsystem        ms/frame   calls/frame  draws/frame  vertices/frame
[emu-profile]   other              0.100           225            0               0
[emu-profile]   sky                0.210          1746          303           12251
[emu-profile]   entities           0.673          7632          837           24187
[emu-profile]   block_entities     0.032           534           49            1165
[emu-profile]   hand               0.002            16            0               0
n1_mobs vk-emu MC_EMU_PROFILE:
[emu-profile] 87 frames: 6.091 ms/frame in the emulator, 20403 calls, 16606 draws, 2 pipeline binds, 362 texture binds, 2300 uniform binds, 0 uploads (0.0 KiB/frame), 0.0 pass breaks/frame, 0 pipelines built, 0 unsupported calls, 1 pipelines, 10.0 MiB rings, 0 mesh uploads, 97761 replayed list commands/frame
[emu-profile]   native passes outside the emulator: 2.0/frame, 0.024 ms/frame
[emu-profile]   subsystem        ms/frame   calls/frame  draws/frame  vertices/frame
[emu-profile]   other              0.092           225            0               0
[emu-profile]   sky                0.187          1746          303           12251
[emu-profile]   entities           5.701         17882        16011           64432
[emu-profile]   block_entities     0.109           534          291            1165
[emu-profile]   hand               0.002            16            0               0
n1_mobs vk-nat MC_EMU_PROFILE:
[emu-profile] 88 frames: 1.708 ms/frame in the emulator, 20400 calls, 2297 draws, 77 pipeline binds, 362 texture binds, 80 uniform binds, 0 uploads (0.0 KiB/frame), 0.0 pass breaks/frame, 0 pipelines built, 0 unsupported calls, 2 pipelines, 9.0 MiB rings, 0 mesh uploads, 172 replayed list commands/frame
[emu-profile]   native entities: 334.8 batches/frame, 2459 model parts, 1956 instanced draws
[emu-profile]   native passes outside the emulator: 2.0/frame, 0.021 ms/frame
[emu-profile]   subsystem        ms/frame   calls/frame  draws/frame  vertices/frame
[emu-profile]   other              0.089           225            0               0
[emu-profile]   sky                0.213          1746          303           12250
[emu-profile]   entities           1.373         17880         1945           64424
[emu-profile]   block_entities     0.031           534           49            1165
[emu-profile]   hand               0.002            16            0               0
```
