# FPS regression 0.6.34 (2026-11-07)

Cause: the toolchain of the first cross-built build. `x86_64-pc-windows-gnu` (mingw-w64 gcc, msvcrt.dll) was 30-35 % slower than
the MSVC build in the entity / block-entity renderers (sinf / cosf / powf, memcpy come from msvcrt / libmingwex, not the UCRT).
Measured on the PC (GPU, background window, a copy of the user's world at the farm spot, yaw 63, matching server per row,
scratch harness, 400 ticks measured, flight-record stage averages, ms):

| build                                | work  | world | entities | w_blockent | terrain |
|--------------------------------------|-------|-------|----------|------------|---------|
| 0.6.33 MSVC (shipped zip)            | 11.56 |  9.73 | 2.30     | 6.17       | 0.96    |
| 0.6.33 code, gnu (mingw-w64)         | 15.68 | 13.81 | 3.04     | 8.69       | 1.69    |
| 0.6.34 code, gnu (shipped zip)       | 15.36 | 13.52 | 4.48     | 8.58       | 0.14    |
| 0.6.33 code, gnullvm (llvm-mingw)    | 12.70 | 10.58 | 2.73     | 6.37       | 1.15    |
| 0.6.34 code, gnullvm (the fix)       | 12.62 | 10.59 | 3.67     | 6.35       | 0.16    |

The 0.6.34 code is not slower than 0.6.33's: the section-graph walk moved from the terrain stage into the first asker
(entities); terrain + entities is 3.88 vs 3.83 ms. Away from the farm (yaw 243): 0.6.33 MSVC 5.06, 0.6.34 gnu 3.87,
0.6.34 gnullvm 3.40 ms work.

Decision: cross builds use `x86_64-pc-windows-gnullvm` with llvm-mingw 20241119 (UCRT; Apache-2.0 with LLVM exception,
the mingw-w64 runtime is permissive; nothing to accept), libunwind linked statically, and `cross_build.py` refuses a
program that imports msvcrt.dll. The programs import api-ms-win-crt-* like the MSVC build; libm is the UCRT's again.
Left: gnullvm is about 10 % behind MSVC on the farm scene (12.6 vs 11.6 ms); not chased (codegen / allocator flags).
No oracle run on the cross binaries (as before).
