# Perf research 2026-11-13: lossless techniques not yet used (Fable, read-only)

Scope: what is left after ROADMAP, CLIENT-PLAN-2/3, GPU-PLAN, SERVER-PLAN-3, IGPU-VULKAN-AUDIT and `perf-opportunities.md`
(52deba3ab: PGO, resident pass lists, cull reuse, dense entity table, libdeflate). Those are not repeated. Every gain below is
an **estimate from reading the code**; nothing was built or measured. Outside techniques (Sodium, Lithium, C2ME, binary-mask
meshers, FerriteCore, zstd, Vulkan vendor guides) are cited from memory: no web page was fetched in this review.
`tools/scripts/stress.py` is not in this worktree yet (branch a6226093a): the "measure" column names it plus a bench that exists.

## Ranked table

| # | technique | tier | expected gain; how to measure | lossless? | effort | files (evidence) |
|---|---|---|---|---|---|---|
| 1 | **MESH-BITMASK**: per section, one opacity bitset (18^3 with the neighbours' walls); buried plain cubes are skipped with bit tests instead of a call each; a section with no exposed cell is skipped whole | a (client workers; biggest at RD 32-80 fill and on 4-core laptops) | buried cells cost a `backport_blocks::render` + `info` + `update_shape` + 6 `get_block` each today; stone sections est. 3-5x faster, whole fill mesh CPU -20..35 %. `mesh_bench`, stress.py fill (sections/s, fill time) | yes: same quads, same order; mesh bytes equal | M | `client/src/render_world.rs:292-320` (per-cell loop, only all-air rows skipped), `block_renderer.rs:1873-1890, 1942-1953` (SOD-23 is per cell) |
| 2 | **AUTOSAVE-DIRTY**: a per-chunk modified flag; the 900-tick autosave builds NBT only for changed chunks (and chunks with entities) | a (server + single player) | today every loaded chunk is serialised on the tick thread: `PERF.md:300` 0.78 s for 866 chunks (before zlib left the thread, so an upper bound) -> a tick stall that grows with view distance (4 225 chunks at 32, 25 921 at 80). Expect the stall / 10-50. perfbench `save` phase, stress.py max tick ms across tick 900 | yes (it is what vanilla does: `Chunk.needsSaving`, verify in `reference/`); untouched chunks keep their old `LastUpdate` | M | `mc-core/src/world/storage.rs:913-927` (`queue_all_chunks`: all keys, no test); no `modified` / `needs_saving` anywhere in `mc-core/src` (grep: 0 hits; `dirty` at :59 is per region file) |
| 3 | **SECTION-UNIFORM**: nibble arrays that hold one value (sky light 0 underground, block light 0, metadata 0) stored as `Uniform(v)`, dense on first differing write | a (RAM, memory bandwidth; RD 80) | a section is 4 heap arrays = 10 240 B; underground sections fall to ~4 KB: chunk RAM -40..50 % on the client **and** the integrated server (est. >1 GB each at RD 80), smaller snapshot / chunk-apply copies (`CLIENT-PLAN-3` SNAP-REV: 160 KB a column). stress.py RD 80 RSS, `chunk_insert_bench.py` | yes: reads return the same values; saved / sent bytes unchanged | M-L (87 uses in 24 files) | `mc-core/src/chunk.rs:85-103` (`blocks`, `data`, `block_light`, `sky_light`: plain `Vec<u8>`), `:106-120` (clone copies all) |
| 4 | **ZSTD-WIRE**: zstd (level 1-3) for our chunk packets, region chunks and the LOD store, versioned; zlib kept for reading old worlds | a (dedicated server, saves, LOD) | zlib 6 deflate is the cost of every chunk sent and saved; zstd 1-3 compresses roughly 5-10x faster at a similar ratio and inflates faster than libdeflate. Server pool CPU for chunk sends -70..85 %, IO thread likewise. The hz4 print (`integrated.rs:2224`, ms/column), perfbench fly / crowd instructions, stress.py join at RD 32 | data lossless; bytes on the wire and on disk change (rule 3 allows; COMPAT + region version bump) | M | `mc-core/src/compression.rs:17` (`LEVEL = 6`), `mc-lod/src/codec.rs:112` (zlib 3), `mc-lod/Cargo.toml:9` ("zstd is a drop-in later"); no zstd dependency in any crate |
| 5 | **PIPELINE-CACHE**: one `VkPipelineCache` saved to disk (keyed by driver UUID), used by every pipeline create; the emulator's known keys pre-warmed on a helper thread at load | a (start-up, first-use hitches; most on iGPU drivers) | emulator pipelines are made lazily on the render thread when a new GL state first appears, with no cache: est. 1-20 ms hitch each, every launch. Flight record max / p99 frame of the first minute, start-up time | yes | S | 27 create calls all pass `vk::PipelineCache::null()`: `emu/pipeline.rs:436`, `terrain/renderer.rs:2548`, `gpucull.rs:428`, `lod/mod.rs:966`, ... |
| 6 | **HYBRID-CORES + QoS**: frame + render thread on performance cores (CPU sets), worker counts from core classes, opt out of Windows power throttling (EcoQoS), MMCSS for the two hot threads | a/c (Intel 12th gen+ laptops = many weak-iGPU machines) | fewer p99 stalls when below-normal mesh / gen workers and the frame thread share P-cores or the frame thread lands on an E-core. Needs a hybrid machine (user test, flight record p99) | yes | S-M | only `SetThreadPriority` exists (`client/src/main_priority.rs:45`, `mesh_ahead.rs:269`); 0 hits for CPU sets, `EfficiencyClass`, `PowerThrottling`, `AvSetMmThreadCharacteristics`; counts use `available_parallelism` (logical) |
| 7 | **GEN-POOL-WIDE**: generation pool sized from the machine instead of `n/2` capped at 8 | b (12+ core PCs) | RD 80 world fill on a 16-24 thread CPU uses at most 8 gen workers; fill time est. -20..40 % there. `gen_bench.py`, stress.py fill | yes (keyed pool, same results) | S | `mc-core/src/perf/mod.rs:27` (`.clamp(1, 8)`) |
| 8 | **NOISE-SIMD**: Perlin octave inner loops 2-wide f64 (SSE2), 4-wide by runtime dispatch (AVX2), same operations per element, no FMA | a (gen workers, seedgen LOD) | no SIMD in `mc-core` at all; gen -10..20 % if noise is > 40 % of gen (step 0: profile with `wgbench.py`) | yes, bit-exact (test against the scalar path) | M | `mc-core/src/noise.rs` (scalar; SIMD only in `client/src/frustum.rs`); 0 hits for `is_x86_feature_detected` |
| 9 | **VRS-FAR** (option, default OFF): `VK_KHR_fragment_shading_rate` 2x2 for sky, clouds and far LOD draws | c (weak iGPU, fragment-bound) | GPU ms est. -5..15 % on iGPUs; `gpu_gate.py` / micro-bench on the iGPU rig | **near-lossless**: on those draws one shade covers 2x2 pixels - texel edges and cloud edges move by up to 1 px; near terrain, entities, GUI untouched | M | probed but unused: `render-vk/src/caps.rs:122, 412, 563` |

Order for a CPU-bound player at RD 32-80: 1, 2, 3 (all three scale with loaded chunks), then 5 (S), 4 (servers), 6.

## Already done, with a remark
- SOD-23 (`buried_plain_cube`) is the per-cell form of #1: right result, most of the cost left.
- libdeflate (queued) only speeds inflate; with our own wire format #4 replaces both directions. Do libdeflate for old-world reads only.
- The autosave's zlib and disk went to the IO thread (20a76ca4c) but the NBT build of every chunk stayed on the tick thread (#2).

## Top 5 as builder briefs

**B1 MESH-BITMASK (builder, client perf lane, setting `mesh_bitmask` default ON, lossless).** In the section mesher
(`render_world.rs` loop at :292) build once per section a bitset of `is_solid_render_id` over the section plus one cell of
border (from the same view the loop reads; leaves follow `fancy`). `exposed = !(all six shifted neighbours)`. In the y/z/x loop
keep the order; for a cell whose id is in `plain_cube_table` and not exposed, do exactly what the SOD-23 arm does
(`block_renderer.rs:1886-1890`: the brightness end state) without calling `tesselate_in_world`. If no cell of the section is
exposed and every id is a plain cube, return the empty mesh at once. Off while `render_face_always` / `forced_sprite` (as SOD-23).
Tests: mesh bytes equal with the setting off over the mesh_bench worlds + a fuzz of random sections; report `mesh_bench`
before / after and stress.py fill at RD 32.

**B2 AUTOSAVE-DIRTY (check first: parity or builder).** Step 0: read vanilla's `Chunk.needsSaving` / `isModified` set points
in `reference/` and compare with `queue_all_chunks` (`storage.rs:913`). If vanilla skips unmodified chunks, this is a parity
fix (porter, `docs/ref/PARITY.md`): add `Chunk::modified`, set it at vanilla's points (block, metadata, light, height map,
entities, block entities, population, inhabited time), clear it on save, and save a chunk when `modified` or (has entities and
the time changed). Safety net in the `checked` profile: for a skipped chunk still build the NBT and assert it equals the last
saved one apart from `LastUpdate`. Report the perfbench `save` phase and the max tick ms across tick 900 at view 10 and 32.

**B3 SECTION-UNIFORM (builder, core, no setting: same values; M-L).** Replace `data`, `block_light`, `sky_light` in `Section`
(`chunk.rs:101-103`) by a `Nibbles` type: `Uniform(u8)` or `Dense(Box<[u8; 2048]>)`, with `get`, `set` (densify on a differing
write), `as_bytes()` for save / packets (a shared static for uniform 0 and 15) and `from_bytes` (collapses when all equal).
Keep `blocks` dense. Move the 87 direct uses (24 files) to the methods; hot loops that index the slice take `as_bytes()` once.
Gate: the whole oracle suite untouched (bytes equal), `chunk_insert_bench.py`, and RSS at RD 32 / 80 in stress.py.

**B4 ZSTD-WIRE (builder, COMPAT + region version bump, setting `chunk_codec` default zstd; old worlds still load).** Add the
`zstd` crate (static, C; check the gnullvm cross build first). (a) proto2 chunk packets: a codec byte, zstd level 1 on the
existing compress pool and memo (`mc-server/src/shared_chunks.rs`, `deferred.rs`); old clients negotiate zlib (no kick, memory
`no-version-kick`). (b) region chunks: compression type 3 = zstd level 3 next to vanilla's 1 / 2 in our region reader / writer.
(c) LOD store `codec.rs:112`. Parity goldens run with zlib (setting off). Report ms/column from the hz4 test both ways, packet
bytes, and perfbench fly / crowd instructions.

**B5 PIPELINE-CACHE (builder, Vulkan, S, lossless).** One `vk::PipelineCache` in `Device`, loaded from
`<data>/cache/pipelines-<vendor>-<device>-<driverUUID>.bin` (validate the header, drop on mismatch), saved on exit and after
the first minute; pass it at all 27 `create_*_pipelines` sites. Then record the emulator's `PipelineKey`s seen in a session
next to it and create them on a helper thread during world load (pipelines only; draws unchanged). Report start-up time and
the max frame of the first 60 s, cold and warm, on the PC and on lavapipe.
