# PERF-OPPORTUNITIES (2026-11-13): big, lossless techniques not yet used - audit (read-only, no code)

Scope: what is left after PERF rounds 1-10, ROADMAP C1-C12 / S1-S8, CLIENT-PLAN-2/3, GPU-PLAN, SERVER-PLAN-3 and CLIENT-PERF-4/5.
Baseline: CLIENT-PERF-4, RD 32, RTX 4060 Ti 1080p, main-thread bound: ~0.97 ms CPU of a 1.18 ms frame; world 0.90 = terrain pass 0.29,
water 0.23, cull 0.22. "Lossless" = same picture, same behaviour, same packets (wire-format changes are allowed by rule 3 but none is needed
below). Gains are estimates with the reasoning given; nothing here was measured in this audit.

## 1. Inventory: present / partial / absent

### Build level
| technique | state | where | notes |
|---|---|---|---|
| LTO | present (thin) | `Cargo.toml` `[profile.dist]` `lto = "thin"` | fat LTO measured: no win, +30 % build (`fps-regression-0634.md`) |
| codegen-units = 1 | present | `[profile.dist]` | tests / preland / screens use release (16 CGU): bench numbers from release builds understate dist slightly |
| panic = abort | not possible | - | the client uses `catch_unwind` (pick-block, remote packets, client_light); documented in `fps-regression-0634.md` |
| allocator | present | mimalloc in both shipped exes: `tools/scripts/cross_build.py` `FEATURES` (`client/mimalloc`, `mc-server/mimalloc`) | nothing left |
| toolchain | present | gnullvm + llvm-mingw (UCRT libm), ~1 % behind MSVC | `fps-regression-0634.md` |
| target-cpu | absent (measured) | - | x86-64-v2: 3 % on old farm code, none on current main; v3 never measured |
| **PGO** | **absent** | no `profile-generate` / `profile-use` / `llvm-profdata` anywhere in `tools/`, `.cargo/`, `Cargo.toml` | see O1 |
| BOLT | absent, n/a | - | llvm-bolt rewrites ELF only; the shipped exes are PE (gnullvm). Only a Linux `mc_serve` could use it |
| cross-language LTO | absent | zlib + mimalloc are C (clang of llvm-mingw), not in the LTO unit | small: malloc/free fast paths inlined |

### GPU-driven terrain
| technique | state | where |
|---|---|---|
| multi-draw indirect (count) | present | `render-vk/src/terrain/gpucull.rs` (VK11: compute frustum + facing buckets, `vkCmdDrawIndexedIndirectCount` per region) |
| ordered GPU compaction for the blended pass | present | `terrain/gpuorder.rs` (SOD-7) |
| GPU occlusion of sections | present | `terrain/occlude.rs` (SOD-19 / `vk_gpu_occlusion`) |
| persistent mapped buffers | present | mapped rings (N2/N3), `terrain/alloc.rs` arena |
| fewer descriptor updates | present | `render-vk/src/bindless.rs` |
| **CPU-built pass lists every frame** | **partial** | the GPU culls, but the game's list is still walked and filtered on the CPU per pass per frame (`render_world.rs::render_pass` ~1775-1830, the sink handle stream `terrain_sink.rs`): this is the terrain 0.29 + most of water 0.23. See O2 |
| CPU frustum flags | partial | `game.rs::cull_chunks` 2174: hierarchical (`region_cull`, SOD-19) + SSE2 (`frustum.rs` 140); runs every frame even when nothing moved. See O3 |
| cluster / meshlet cull | rejected | `terrain-cluster-cull.md`: <= 0.02 ms on the RTX |

### Threading
| technique | state | where |
|---|---|---|
| chunk packet decode / decompress off the main thread | present | PERF-STREAM, C5 net-decode thread |
| window re-sort off thread | present | PERF-STREAM-2 (`render_world.rs` `async_sort`) |
| meshing pool with priorities | present | `mesh_ahead.rs` (below normal), POOL-YIELD / THREAD-BUDGET |
| frame + render thread above normal | present | `main_priority.rs` |
| render thread (emulator worker) | present | EMU-RT |
| client light updates | vanilla on the main thread (packet handling); the VK-L relight overlay is an extension | moving vanilla's light work changes when values become visible relative to meshing: not lossless without a proof; left out |
| integrated server contention | present (priorities) | the server thread is normal, main above normal; no shared hot lock found (`shared_chunks.rs` is server-side only) |
| per-frame fork/join inside the world stage | absent | cull / pass-list builds are serial; see O3 |

### Entities / particles / GUI
| technique | state | where |
|---|---|---|
| entity instancing / indirect batches | present | SOD-16, `vs_inst` (`shaders/emu.wgsl`) |
| parallel entity prepare | present | C8 `entity_par/` |
| GPU part matrices | planned | `E2-GPU-POSE-PLAN.md` (render thread, not the main thread) |
| particle batching | present (GPU draw) | `render-vk/src/particles`; C12 SoA store still open (fire fields only) |
| HUD / text command cache | present | C10 `hud_cache` |
| dense client entity table (tick frames) | partial | C5 landed the decode thread; "dense entity table = next lever" (QUEUE PERF-ROADMAP row) |

### Server
| technique | state | where |
|---|---|---|
| async region IO | present | `mc-core/src/world/storage.rs` 467 (File IO Thread) |
| chunk compression on a pool + shared memo | present | `deferred.rs`, `mc-server/src/shared_chunks.rs` |
| generation on a pool | present | `mc-core/src/perf/pool.rs` (keyed, mutex queue). Work-stealing: no gain - jobs are ms-sized chunk gens, the lock is taken twice a job |
| tracker / packet encoding off the tick thread | partial | SP3-TRACK / SP3-SEND landed (encode once); SP3-WRITER (per-connection writer thread + AES-NI CFB8) and SP3-TRACKPAR are SERVER-PLAN-3 #3 / #13 |
| PGO of `mc_serve` | absent | see O1 |

## 2. Opportunities (absent or partial, big enough to matter)

### O1 - PGO of the dist build (client, integrated server, `mc_serve`) - M, lossless
- **Gain.** Rust PGO typically buys 8-15 % on branchy code (rustc itself ~10-15 %); the hot paths here are exactly that: the emulator command
  decode (big `match` loops), block-type dispatch in meshing / ticking, entity model walks, the server tick. Estimate: main thread -8..12 %
  (RD 32: 0.97 -> ~0.87 ms; farm frames ~3.4 -> ~3.05 ms), render thread -10 %, server tick -8..15 %, mesh / gen workers -5..10 %. It is the
  only lever that lowers every stage at once, including the tick frames and streaming spikes.
- **Lossless.** PGO changes layout, inlining and branch weights only; Rust never contracts or reassociates floats under any optimisation,
  so every value is bit-identical. Risk = a miscompile, as with any flag: gate the PGO binary with the screenshot gate + a soak on the cross build.
- **How.** (1) `cross_build.py --pgo-gen`: `RUSTFLAGS=-Cprofile-generate=<dir>` (profiler runtime: rust-std's `profiler_builtins` for gnullvm
  if shipped, else llvm-mingw's `libclang_rt.profile-x86_64.a` - verify first, step 0). (2) A scripted training run on the PC, background window,
  ~5 min, a GPU task like the gates: `gpu_gate.py` bench world at RD 12 + 32 with an orbit, `farm_repro.py` (entities, block entities, tick
  frames), a `load_hitch_bench.py` fly (streaming, integrated-server gen, meshing). (3) `llvm-profdata merge` on the VM - the `llvm-tools`
  component of the same rustc (LLVM majors must match). (4) dist build with `-Cprofile-use=merged.profdata -Cllvm-args=-pgo-warn-mismatch=false`.
  The integrated server's run trains the mc-core / mc-server functions, which carry the same symbols in `mc_serve.exe` (same crates and
  features), so one profile serves both exes; a Linux `perf_probe` busy/tnt/crowd run can be merged in for the server's own phases.
- **Upkeep.** Regenerate the profile at each build gate (+~25 min on the VM + 5 min on the PC); a stale profile only loses gain (LLVM drops
  functions whose CFG hash changed).
- **Deps.** None. Measure with the existing A/B rigs (instructions for the server, flight `work` for the client).

### O2 - Resident pass lists on the GPU, per-frame bitmaps instead of per-frame lists - M-L, lossless
- **What.** `listed.by_layer` already changes only on a re-sort / remesh. Upload it (ids in game order, with the region segments `gpuorder`
  already cuts) when it changes; per frame upload only the vanilla frustum bitmap (`vis.bits`, 67 600 slots = 8.5 KB at RD 32) and the graph-drawn
  bitmap; the cull / order shaders read the two bits, the ring and fog tests are uniform tests on the section origin. The per-entry CPU loop
  of `render_pass`, the ghost filter and the handle stream to the render thread disappear for the native terrain (the GL path keeps vanilla's lists).
- **Gain.** terrain 0.29 -> ~0.05, water 0.23 -> ~0.06 (the near translucent re-sort stays): **-0.35..0.4 ms at RD 32 (~35-40 % of the
  frame)**, ~-0.1 ms at RD 12; the render thread's `rt_terrain` falls too (no per-id judge of the stream).
- **Lossless.** Same set (bit tests equal the CPU predicates), same order (the list's order, compacted as `gpuorder` does). Proof: a CPU
  reference of the bit filter compared with the GPU commands, as `gpucull` / `gpuorder` tests do today, plus `MC_GFX_DIFF`.
- **Step 0 (S, no code).** Read the CLIENT-PERF-4 spans `t_vis`, `t_render`, `t_sink`, `t_handles`, `t_wsort` from an RD 32 record to confirm
  the loop + stream is the 0.29 / 0.23 before building. The `chunk_audit` Light sample stays on the CPU (it reads ids, not draws).

### O3 - Cull flags: reuse when nothing changed, two-way fork/join otherwise - S-M, lossless
- `cull_chunks` (0.22 ms) is a pure function of (frustum planes, camera, column keys, window span). Skip it when all are bit-identical to the
  last frame (standing, building, AFK at a farm: -0.22 ms on those frames); otherwise split the columns over the frame thread + one pool
  worker (flags are per slot, no shared writes): ~0.22 -> ~0.12 ms in motion. The flags feed vanilla's compile order unchanged.

### O4 - Tick frames: the dense client entity table (C5's next lever) - M, lossless
- One frame in ~12 at 240 fps carries the client tick (+1.4-2.4 ms in farm records, `net_tick` ~1 ms). The decode thread landed; the entity
  table is still a hash map + per-tick vectors. -0.3..0.5 ms per tick frame (~-0.03..0.04 ms averaged, but it is the p99 the player feels).

### O5 - libdeflate (or zlib-ng) for inflate on the client and region reads - S, lossless
- Inflate output is defined by the stream, so any correct decoder gives the same bytes; libdeflate inflates 2-3x faster than zlib. Not a
  main-thread gain (decode is off-thread) but -50 % of decode-worker CPU while streaming, which matters on 4-core laptops where workers
  compete with the frame thread. Keep zlib for deflate (the wire / region bytes and the parity goldens stay identical).

Lower: x86-64-v3 with runtime dispatch for worker kernels (noise, mesher, relight; 0-3 %, v2 already showed no frame-thread win);
cross-language LTO of zlib + mimalloc (0-2 %); BOLT for a Linux `mc_serve` only (+5-10 % on top of PGO, ELF only); SP3-WRITER and the
rest of SERVER-PLAN-3 are already planned.

## 3. Ranking for a CPU-bound player (gain / effort)

| # | item | expected gain | effort | risk |
|---|---|---|---|---|
| 1 | O1 PGO (client + servers) | -8..12 % main + render thread; server tick -8..15 % | M | low (miscompile only; gate) |
| 2 | O2 resident GPU pass lists | -0.35..0.4 ms at RD 32 (~35 %), -0.1 at RD 12 | M-L | low-med (proof by reference test) |
| 3 | O3 cull reuse + fork/join | -0.1 ms moving, -0.22 ms still | S-M | low |
| 4 | O4 dense client entity table | -0.3..0.5 ms per tick frame (p99) | M | low |
| 5 | O5 libdeflate inflate | -50 % decode-worker CPU while streaming | S | none |

O1 and O2 are independent (disjoint files: build scripts vs `render-vk/terrain` + `render_world.rs`); O3 touches `game.rs::cull_chunks` only.
