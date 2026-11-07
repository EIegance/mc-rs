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

## FPS-GNULLVM-GAP (2026-11-07): the gap is ~1 %, not 10 %; no flag change kept

Re-measured on the PC (same harness, interleaved, 3-10 runs a row, median work ms of each 400-tick run, farm yaw 63, all on the
0.6.33 code 5a4b6369 so the 0.6.33 MSVC exe is a fair reference). The earlier 12.6 vs 11.6 was machine state: the very same
gnullvm exe now gives 11.4.

| build (0.6.33 code)                         | work  | entities | w_blockent | terrain |
|---------------------------------------------|-------|----------|------------|---------|
| MSVC (shipped 0.6.33 zip), 7 runs           | 11.30 | 2.14     | 6.03       | 0.96    |
| gnullvm baseline (dist), 10 runs            | 11.44 | 2.23     | 6.15       | 0.94    |
| gnullvm + fat LTO, 3 runs                   | 11.48 | 2.19     | 6.15       | 0.97    |
| gnullvm + -fomit-frame-pointer for C code (mimalloc, zlib), 3 runs | 11.58 | 2.21 | 6.19 | 0.94 |
| gnullvm + target-cpu=x86-64-v2, 6 runs      | 11.02 | 2.17     | 6.04       | 0.71    |

Away from the farm (yaw 243, 3 runs each): MSVC 4.09, gnullvm 4.16 ms.
Current main (cheap culling; gnullvm; no MSVC build of this code exists): farm work 3.38 ms (6 runs); with x86-64-v2 3.77
(3 runs, no win: the section-graph walk that v2 sped up is gone from the farm scene).
Server (mc_serve.exe, process CPU of the 1100-tick farm run, 3 runs): gnullvm 12.5 s, v2 10.0 s (0.6.33 code); current code 11.2 vs 11.6 s.

Checked and already equal to MSVC (nothing to fix): every libm call (sinf, cosf, powf, floorf, sqrtf ...) and memcpy / memmove /
memset of mc-client.exe is a `jmp *__imp_` thunk into the UCRT, as in the MSVC build (llvm-objdump); the game's sin/cos are the
Rust 65536-entry table anyway. TLS is native (`%gs:0x58` + _tls_index, also in mimalloc), no emutls; `___chkstk_ms` is a short
inline loop; the target features of gnullvm and MSVC are identical (+sse3, cx16, lahf; no SSE4.1, so floor/ceil/round are UCRT
calls in both). The allocator is mimalloc in both (the shipped features), so no crate swap. Only difference left: the C code
(mimalloc, zlib) is built by clang with frame pointers; omitting them is no win (table). panic=abort is not possible: the client
uses catch_unwind (pick-block, remote packets, client_light).

Decisions: dist flags unchanged. fat LTO: no win (30 % slower build). x86-64-v2: a 3 % win only on the old farm code, none on
current main: NOT switched, no question for the user (Windows 11 24H2 itself needs SSE4.2 + POPCNT, so it would be safe if ever
wanted). `cross_build.py` got `--only`, `--env K=V` and `--tag` for experiment builds (client + mc_serve only: ~10 min).
