# E2-GPU-POSE-PLAN - entity part matrices on the GPU (plan, 2026-11-10)

User decision D4 (CLIENT-PLAN-2, 2026-11-10 questionnaire): **plan it now**, visually lossless, behind an option, screenshots for the user. Vulkan
renderer only (`crates/render-vk`); the GL renderer and its calls stay vanilla's. Behaviour identical: nothing here touches ticks, packets, `Random`
or the game thread's model poses. Sources: CLIENT-PLAN-2 items 4 / 6 / 15 and section 4, GPU-PLAN GP-3, `docs/decisions/pending/gp3-c8.md`,
`perf-gen-3.md`, `sod18-model-walk.md`.

**One-line design.** The render thread stops multiplying part matrices: for each model region it appends the matrix ops to a per-frame **pose
tape** (a persistent linked list, no arithmetic), each part's instance record carries a pointer into the tape instead of its matrix rows, and one
compute dispatch recorded into the frame's `upload_cmd` (which the GPU runs before the frame's draws) fills the rows and the normal matrix of every
tagged record in place. The draws, batches, pipelines and `vs_inst` stay exactly as they are.

## 1. Current cost model (facts, with the code)

**Path of one model part today** (Vulkan, `emu_thread` on, `vk_native_model_walk` on, `entity_path=native`; all defaults):
1. Game thread: the model's `render` opens a region (`entity_model.rs` `let _region = mx::region()`, e.g. :387, :451, :715) and
   `Part::render_in` (`entity_model.rs:186-229`) issues `mx::translate` / `push` / `rotate` x0-3 / `pop` and `call_list` -> `sink().draw(id)`
   (:82-121). With `emu_thread` these become `RegionOp` words in the thread's SOD-18 buffer (`vk_entity_sink.rs:94` `region_begin`,
   `entities/walk.rs` `Buf::put`), handed over as one queue command per batch. Cheap: a few words per op, no math on the game thread.
2. Render thread: `Inner::region_batch` (`walk.rs:225`) decodes the words and calls `Inner::region_op` (`entities/mod.rs:274`) per op:
   - `Begin`: reads the emulator's modelview once (`r.m.enter(*self.st.modelview.top())`, :284);
   - `Translate` / `Rotate` / `Scale` / `Push` / `Pop`: `PartMatrices` (`mstack.rs`): `translate_affine` (12 mul + 12 add, :48),
     `rotate` = 64-entry cache of `Mat4::rotate` then `mul_affine` (36 mul + 36 add, :21, :255), `push` copies 64 bytes (:205);
   - `Draw(mesh)`: `entity_draw(mesh, Some(top))` (:182): epoch check / `Prep` (only on an epoch change), then `Instance::new` (:259) =
     rows copy + **normal matrix** (`instance.rs:35` `nrm_rows`, kept-3x3 cache, else `lighting::normal_matrix` `lighting.rs:194`: a 3x3
     inverse in `f64`, a division and a square root), `write_to` builds 128 bytes into `ent.bytes` (`instance.rs:75`);
   - `End`: `PartMatrices::leave` writes the region's final matrix back to the emulator when its bits changed (`mstack.rs:185`): vanilla's
     `translate(x) .. translate(-x)` residue is part of the GL state that follows.
3. Flush (`flush_entities` :361 -> `record_entity_batch` :378): ring alloc + `memcpy` of the batch's records (:392-397), one indexed /
   indirect draw per run. `vs_inst` (`shaders/emu.wgsl:247-300`) reads `Inst` (m0..m2, n0..n2, color, uv1) at `instance_index`.

**Numbers we have** (PC, 5950X + RTX 4060 Ti; CLIENT-PLAN-2 section 1, perf-gen-3.md, walk.rs comment):
- Crowds are render-thread bound: frame 0.71 / 1.13 / 1.60 ms at 50 / 150 / 360 mobs = the render thread; **~2.9 us of render thread per
  visible mob** vs ~2.0 us of main.
- Render-thread profile in crowds: `region_op` (part matrices) **8.5 %**, `normal_matrix` **6 %** (12 % before the kept-3x3 cache), `memmove`
  7 % (queue blocks, texture uploads, and the instance `memcpy`), the rest is GL-state emulation (~14 000 un-batched state calls a frame),
  `Prep`, and the Vulkan commands.
- ~50 region ops per mob (25 000 a frame at 500 mobs), ~10 part draws per mob (a zombie with armour: 7 + 7).

**What E-2 can remove, and what it cannot.**
| render-thread work per part | E-2 | note |
|---|---|---|
| affine products of translate / rotate / scale, push copies | **removed** (tape append: 5-12 words, no math) | `Rotate` still reads `Mat4::rotate` from the existing cache (exactness, 4.1) |
| normal matrix (f64 inverse + sqrt) | **removed** (GPU, f32) | the T2 part of the picture (4.2) |
| 128-byte record build + `memcpy` | partly (rows / normals not written; E2-4 shrinks the record) | |
| epoch / `Prep` / batching / leave_state | kept | the state is the emulator's; same batches |
| GL-state emulation of the renderer's calls | kept | EMU-WET's job (CLIENT-PLAN-2 item 2) |
| game thread (renderer, culling verdicts, op words) | kept | C8 / ENT-BAKE's job |

**Ceiling.** ~15 % of the render thread in crowd scenes today (8.5 + 6 + a share of the copy), realistic **7-12 %** after the tape's own cost
(est.): 360 mobs 1.60 -> ~1.42-1.48 ms on the PC. GPU-PLAN's "~0.2 us a mob" assumed the whole model walk and its state calls leave the CPU; this
plan corrects it: E-2 moves only the matrix work. **Where E-2 matters most:** machines where `entity_parallel` / ENT-BAKE cannot run (THREAD-BUDGET
turns the pool off at <= 8 logical cores: the weak-iGPU laptops of `target-weak-igpu`), and entities ENT-BAKE refuses (players, horses, endermen,
slimes, bosses, riding / named / burning mobs: `entity_par::eligible`), since E-2 works on every native region regardless of who recorded it.
After MSTACK-SIMD (T0, halves the same costs) the E-2 gain shrinks again: E2-0 decides with numbers.

## 2. Design

**2.1 The pose tape (render thread, CPU).** Inside a taken region with `vk_gpu_pose` active, `region_op` keeps, instead of `PartMatrices`'
values, a stack of tape indices:
- `Begin` (outermost): append `BASE` (the emulator's modelview rows, exact) -> `cur`. Nested `Begin`: depth only (as `nest()` now).
- `Translate` / `Scale`: append `{prev: cur, kind, x, y, z}` -> `cur`. `Rotate`: append `{prev: cur, ROT, 9 floats}` where the 3x3 is the
  `Mat4::rotate` result from the same 64-entry cache (`mstack.rs:255`): a hit costs a hash and a copy.
- `Push`: save `cur` on a 32-deep stack (overflow / underflow counted and ignored exactly as `PartMatrices::push` / `pop`). `Pop`: restore.
- `Draw(mesh)`: `entity_draw` as today, but the instance record gets `{tape: cur, lit}` and the tag instead of rows / normals (2.2).
- **Root track (exactness of the GL state):** an op made while no `Push` is open (stack length 1) is also applied on the CPU with the `mstack`
  functions (mostly translates: cheap), so `End` writes back the very bits `PartMatrices::leave` would. Inside pushes the CPU does no math.
- **CPU evaluator** `tape::eval(cur) -> Mat4`: walks the chain to `BASE` and applies the ops forward with the `mstack` functions. Same ops, same
  order, same functions as the stack -> the same bits (unit-tested). Used by: a draw whose state is not batchable (`batch.rs:30`, logic op: the
  plain path needs the matrix), the non-finite switch below, chains longer than the GPU's `MAX_CHAIN`, the dispatch fallback (5), and check mode.
- **Non-finite argument / non-affine base** (`PartMatrices::affine` false, `mstack.rs:173`): the region leaves the tape at once: the stack is
  rebuilt from the saved indices with the evaluator (<= 32 entries) and continues on the CPU as today. Rare (a broken entity).

**2.2 Tagged instance record (same 128 bytes, same buffer).** Words 0-23 (rows, normals) of a tape part are free until the GPU fills them:
word 0 = tape index, word 1 = flags (bit 0 lit), word 23 (`n2.w`, always 0.0 in today's records) = the tag `0x7FE2_0001` (a NaN pattern no real
record holds). Words 24-31 (colour, `uv1`, bindless `tex`) are written by the CPU as today. `vs_inst` is unchanged; the batch, its descriptor set
(`gpu.rs:593` `inst_set`), `firstInstance` and the indirect commands are unchanged.

**2.3 The expand pass (GPU).** `shaders/entity_pose.wgsl`, `@workgroup_size(64)`, one invocation per record of a range:
`if rec[23] != TAG { return }`; walk `tape[cur].prev` to `BASE` collecting <= `MAX_CHAIN` (64) indices; apply forward in the CPU's operation order
(`s = 0; s += a*b; ...` per element, the `+ 0.0` of `translate_affine` / `scale_affine` kept); write rows; if lit, the normal rows: 3x3 inverse via
cofactors in f32 (same formula as `lighting.rs:197-208`, det == 0 or non-finite -> identity, scale = 1 / |row 2|), `n0.w` = scale, `n1.w = n2.w =
0`. A chain longer than `MAX_CHAIN` never reaches the GPU (the CPU evaluated it at the draw).
- **Recording:** the CPU tape is one `Vec<u32>` per frame (indices stay valid across batches; ~0.3-0.5 MB at 400 mobs, est.). `EntityState` keeps
  the ring ranges that hold tagged records (`(buffer, first, count)`, contiguous ranges merged: a frame's batches mostly sit in one chunk). Before
  the frame's command buffers are submitted - in `end_frame` after `flush_batches` (`emu/mod.rs:273`) and in `read_pixels` after `flush_batches`
  (`emu/rec.rs:928`, the mid-frame readback that `frame.rs:1248` submits) - `Inner::pose_dispatch` uploads the tape (one ring alloc + copy), and
  records into `frame.ctx.upload_cmd`: bind the compute pipeline, one descriptor set (instance chunk read-write, tape read), push constants
  `(first, count)`, `vkCmdDispatch(ceil(count / 64))` per range, then one buffer barrier COMPUTE_SHADER/SHADER_WRITE -> VERTEX_SHADER/SHADER_READ.
  `upload_cmd` is submitted before `cmd` in the same submit (`frame.rs:1080-1088`), so no rendering scope breaks and no mid-frame drain.
- **New objects:** a compute pipeline + layout, a tape `Ring` per slot (`STORAGE_BUFFER`, like `inst` at `gpu.rs:166`), a descriptor set cache per
  (instance chunk, tape chunk). The instance ring already has `STORAGE_BUFFER` usage; the compute writes it in place (host-visible memory: on the
  RTX the vertex stage reads it from there already; on UMA it is the same memory).
- **Timing:** a GP-0 mark pair around the dispatches (`gpass::Pass::Pose`, written on `upload_cmd`) -> flight column `g_pose`.

**2.4 Why this shape (alternatives rejected).**
- *Compose in the vertex stage* (Flywheel's literal form): the chain walk and the inverse per vertex (24-72 vertices a part): ~40x the GPU ALU of
  the compute pass, worst on the target iGPU. Rejected.
- *Compute inside the frame's scope* (where the batch is recorded): needs a rendering-scope break per batch (a drain each; CLIENT-PLAN-2 names them
  the iGPU's worst cost). Rejected: `upload_cmd` runs first and needs none.
- *Resident skeletons* (per model kind a GPU part tree, per mob only angles): skips `render_in` on the game thread too, but needs a second
  description of 30+ models' `render` (baby branches, layer scales, children) that must not drift from the Rust one; the game thread's walk is
  already cheap words (SOD-18). Rejected for now.
- *Raw walk words to the GPU, sin / cos on the GPU*: least CPU, but Vulkan's `sin` / `cos` allow 2^-11 absolute error and the rows could never be
  exact; the cached `Mat4::rotate` 3x3 costs little. Kept as a fallback idea if E2-1 shows rotation-cache misses matter.

## 3. Data layout (std430, little endian, `u32` words)

| record | words | content |
|---|---|---|
| `BASE` | 2 + 12 | `kind=0`, `prev=!0` (the chain's end), the modelview rows 0-2 (4 floats each, as `Instance::with_nrm` takes them from the column-major matrix) |
| `TRANSLATE` / `SCALE` | 2 + 3 | `kind=1/2`, `prev`, x, y, z |
| `ROT` | 2 + 9 | `kind=3`, `prev`, the 3x3 of `Mat4::rotate` (columns 0-2, rows 0-2) |
| instance (tagged) | 32 | w0 tape index, w1 flags, w2-22 zero, w23 tag; w24-27 colour, w28-29 `uv1`, w30-31 bindless `tex` (as `instance.rs:75`) |
| instance (filled) | 32 | today's `Inst` (`instance.rs`, `emu.wgsl:247`) |

Push constants of the expand pass: `first`, `count`, `tape_base` (the tape's word offset in its chunk). Expected bytes a frame at 400 mobs
(est.): tape 0.3-0.5 MB, records unchanged (3 600-4 000 x 128 B).

## 4. What the picture loses (tier T2, possibly better)

**4.1 Rows.** The GPU applies the same ops in the same order from the same base. Vulkan requires correctly rounded f32 `+` and `*`, so the only
sources of difference are (a) FMA contraction by the driver's compiler (naga emits no `NoContraction`), (b) signed zero / denormal handling
(`shaderSignedZeroInfNanPreserveFloat32`, denorm modes are optional). (a) is removable (E2-3); (b) touches only zero signs and values below
1e-38. **So the rows can likely be bit-exact** with E2-3, and are within ~1 ulp of eye space without it (sub-pixel; T2).
**4.2 Normals.** CPU: f64 inverse then cast; GPU: f32 cofactors. Relative error ~1e-7 in the light dot products: an 8-bit colour flips by 1 only at
rounding boundaries (est. well under 0.1 % of an entity's pixels). Many iGPUs (Intel Xe) have no `shaderFloat64`, so f32 is the one path.
**4.3 Depth-EQUAL pairs** (the hurt / death overlay `entity_render.rs:2428`, the armour glint :1910, the item glint): the overlay draws the same
model again with `GL_EQUAL`. Both passes go through the tape with identical ops and base -> the same shader on the same inputs -> the same bits, so
the overlay still passes. The rule that keeps this true: **all draws of a region are posed the same way, and the choice (tape or CPU) depends only
on the ops** (non-finite, chain length), never on resources mid-frame; the dispatch fallback (5) expands every tagged record of the frame on the CPU
together. Scenes `ents_hurt`, `ents_glint` prove it (overlay pixels present in both variants).
**4.4 Unchanged by construction:** batch order, state, textures, the emulator's modelview after each region (root track), TAAU (entity motion comes
from the game thread, `client/src/taau.rs:133`), shadows, name tags, items, everything outside native regions.

## 5. Fallbacks (feature off when unsupported)

Setting `vk_gpu_pose` ("GPU Model Pose", Advanced Performance > Vulkan Optimisations, **default on** (the flip of commit 30d62b79d; the user kept it on, 2026-11-25: "keep today's defaults (vk_gpu_pose on ...)"), Live,
`.vk().needs("emu_thread")`, env `MC_GFX_VK_GPU_POSE`; registry row next to `vk_native_model_walk`, `registry.rs:553`). Read at the outermost
region's `Begin` (a region finishes as it began, like walk.rs's switch). Inactive, with the CPU path exactly as today, when:
- the GL renderer, `emu_thread` off (the GL thread's own stack in `vk_entity_sink.rs`), `entity_path` not native, a region not taken (matrix mode
  not modelview, a list being compiled), the dry sink (hidden entities draw nothing);
- the queue family lacks `COMPUTE` (checked once; the device check VK11 `gpu_culling` uses), or the compute pipeline fails to build: logged once, off
  for the session - decided **before** any tagged record exists;
- per frame: the tape upload fails (ring alloc) -> `pose_dispatch` expands every tagged record of the frame on the CPU with the evaluator (exact
  CPU bits; consistent for EQUAL pairs).
Invariant (debug assert + check mode): no tagged record reaches a submit unexpanded.

## 6. Slices (each landable; client lane; builders; builds and unit tests on the VM `--vm gcp`)

Timing runs are client runs on the PC's RTX (GPU tasks; A/B interleaved, 5 rounds, medians, other `mc-client` processes noted), never while the user
playtests; correctness runs (check mode, lavapipe) on the VM. Read every record by CLIENT-PLAN-2's rule: limiter = max(main, `rt_busy`, `gpu`).

**E2-0 (S, T0, diagnostics only) - the ceiling and the go / no-go.** `MC_EMU_PROFILE` totals split inside `region_op` / `entity_draw`:
`pose_math_ns` (stack ops), `pose_nrm_ns` (normal rows), `inst_write_ns` (record build + its share of the flush copy), counts of parts, ops, rotate
cache misses, and a histogram of chain lengths (sets `MAX_CHAIN`; a tape is simulated, nothing drawn differently). Scenes `par_near_50/150/400`,
`occl_open`, `ents_horses`, `ents_players` with `MC_ENTITY_PAR=0` and `=1`. **Go** if the three timers sum to >= 10 % of `#emu_worker_us` at 150+
mobs on the main branch of that day (after whatever of EMU-WET / MSTACK-SIMD / ENT-BAKE has landed), or >= 10 % with `MC_ENTITY_PAR=0`
(the <= 8-core case). Else shelve E-2 with the numbers (`dont-land-what-isnt-good`). Output: `docs/decisions/pending/e2-gpu-pose.md`.

**E2-1 (M) - tape + expand pass + check mode, option default off.** Files: new `render-vk/src/entities/tape.rs`, `entities/mod.rs`
(`region_op`, `entity_draw`, `flush_entities`, `pose_dispatch`), `instance.rs` (tagged write), new `shaders/entity_pose.wgsl`, `emu/gpu.rs`
(pipeline, ring, sets), `emu/mod.rs` / `emu/rec.rs` (dispatch hooks), `emu/gpass.rs` (`Pass::Pose`), `client/src/flight.rs` (`g_pose`),
`mc-settings` row + `gfx_options` live switch. Tests:
- random region programs (the generator of the `mstack.rs` tests): tape evaluator == `PartMatrices` bit for bit at every draw and at `End`,
  including overflow / underflow, nested regions, the non-finite switch, the root track;
- a Rust **shader twin** (the WGSL's arithmetic, element by element) vs the evaluator: equal without contraction, <= 2 ulp with an explicit FMA
  variant; a test that the WGSL source and the twin name the same op order (string check of the kernel's lines, as `emu.wgsl` twins do);
- the tagged record layout (`the_record_is_128_bytes_in_the_shaders_order` style) and "no tagged record left" after `pose_dispatch`;
- **check mode** `MC_GFX_VK_GPU_POSE_CHECK=1`: the CPU also computes today's records; after the frame's fence the ranges are read back and compared
  (max ulp of rows, max abs of normals, count of differing words; panics over `rows > 4 ulp` or `normals > 1e-5`). Run on lavapipe on the VM over
  `par_mobs_50`, `ents_hurt`, `ents_glint`, `ents_horses` for 300 frames, plus one mid-frame screenshot (the `read_pixels` path);
- `MC_GFX_DIFF=vk_gpu_pose:2000:7` registered with `exact: false` (`main.rs` `GfxToggle`), run with `MC_GFX_DIFF_LOOK=1`: the share of differing
  pixels per camera on the SOD-18 entity scene list, `par_near_150`, `ents_*` (budget: <= 0.05 % of the frame's pixels per camera, max channel
  difference <= 2, else the slice explains each case).
Measure: `entity_par_bench.py` gets `--ab KEY` (the two variants `MC_GFX_VK_GPU_POSE=0/1`), on `par_near_50/150/400` and `occl_open`:
`#emu_worker_us`, `emu_worker_cpu`, `#gpu_us`, `#gp_ent`, `#gp_pose`; and `gpu_gate.py --proxy 4k` style runs of the same scenes for the GPU side.
**Land** (default off) only with a measured `emu_worker_cpu` win at 150 and 400 mobs and `gpu` + <= 0.05 ms on the proxy.

**E2-2 (S) - the look proof for the user.** `tools/scripts/gpu_pose_shots.py` (modelled on `lod_seam_shots.py`): per scene at 1920x1080 A (off),
B (on), heat |A - B| x 8 (`screendiff.py --diff`), `numbers.txt` (pixels over 0, max channel difference); a "motion" strip: 9 frames of walking mobs
(the scene's mobs animate; same ticks in A and B) to catch shimmer. Scenes: `par_near_150`, `ents_passive`, `ents_hostile`, `ents_players`,
`ents_horses`, `ents_hurt`, `ents_glint`, `ents_villagers`, `ents_night`. Output to `U:/mcwt/reports/gpu-pose/`; the PNGs go to the user
(`share-screenshots`), who decides the default.

**E2-3 (S, optional, decision Q1) - exact rows.** A SPIR-V post-pass in the shader build adds `NoContraction` to every `OpFMul` / `OpFAdd` /
`OpFSub` of `entity_pose` (naga has no switch for it). Check mode then expects **0 differing row words** (signed-zero differences reported apart).
If `MC_GFX_DIFF=vk_gpu_pose` exact passes 0 differing frames on the PC (only the f32 normals could still flip a pixel), the option is look-identical
and, under `identical-perf-default-on`, proposed default on.

**E2-4 (S-M, conditional on E2-0 / E2-1's `inst_write_ns`) - compact jobs.** The CPU writes a 32-byte job (tape index, flags, colour, `uv1`,
`tex`) instead of the 128-byte record; the expand pass writes full records into a device-local (UMA: host-visible device-local) output buffer that the
batch's `inst_set` points to. Only if the record build + copy is >= 3 % of `#emu_worker_us` with E2-1 on.

**E2-5 (S, after the user's call) - default and gate.** The chosen default, `land.py --full`'s screens gate, docs (`docs/extensions/perf/`
ROADMAP row, the settings hint in vanilla words).

Order: E2-0 any time (S, cheap); E2-1 .. E2-5 after CLIENT-PLAN-2 steps EMU-WET -> MSTACK-SIMD -> ENT-BAKE, as D4's "last" ordering says, unless
E2-0 shows the <= 8-core case alone justifies it earlier.

## 7. Risks

| risk | effect | guard |
|---|---|---|
| the gain is small after the T0 items | a slice that saves < 5 % of the rt | E2-0's go / no-go; land only measured wins |
| a tagged record drawn unexpanded | garbage triangles | dispatch in both submit paths, debug assert, check mode, CPU fallback expands all |
| EQUAL overlays (hurt, glint) lose pixels | missing red flash / glint | one posing rule per region (4.3); `ents_hurt` / `ents_glint` in check mode and shots |
| a submit path not hooked (a future mid-frame submit) | as above | `pose_dispatch` asserted before every `submit_client` (a debug flag set by it, checked in `frame.rs`) |
| compute -> vertex barrier at frame start on the iGPU | the frame's draws wait for the pass | the pass is ~4 000 threads (est. 5-20 us RTX, 50-100 us iGPU); `g_pose` measures it; dispatch skipped when no record is tagged |
| driver ignores `NoContraction` (E2-3) | rows within 1 ulp, not exact | check mode reports it per device; T2 still holds |
| tape memory with huge crowds | ring growth | ring chunks as `inst`; alloc failure -> CPU expansion for that frame |
| interplay with ENT-BAKE (records made on pool threads) | two routes for the same cost | with both on, ENT-BAKE's spliced records stay untagged (exact CPU), E-2 takes the rest; E2-0 re-measures |
| lavapipe timings mislead | wrong verdicts | timings only on the PC's RTX; the VM runs correctness only |

## 8. Open decisions for the user (recommendation first)

1. **Exact rows (E2-3):** try `NoContraction` so the part matrices are bit-exact and only the f32 normals can differ (then propose default on), or
   accept "within 1 ulp" (T2). Recommended: try it (S).
2. **Default:** off until you have seen E2-2's screenshots and the measured win; then your call. Recommended: on only if the shots show no visible
   difference and `emu_worker_cpu` drops at 150+ mobs.
3. **When to build:** after EMU-WET / MSTACK-SIMD / ENT-BAKE with E2-0's go / no-go (recommended), or E2-0 + E2-1 now for the 4-core laptops.
4. **Normals:** f32 on every GPU (one path; Intel iGPUs have no f64) or f64 where `shaderFloat64` exists. Recommended: f32 everywhere.

## User decisions (2026-11-10)

- Timing: **build it now** (not after the other render-thread items). E2-0 still measures the ceiling first and its numbers are reported.
- Exact matrices: **"whatever is best"** - aim for the picture to be identical where it's cheap (E2-3), look-preserving otherwise, judged
  by screenshots.
