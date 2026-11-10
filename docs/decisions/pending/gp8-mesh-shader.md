# GP-8 spike: VK_EXT_mesh_shader terrain (Nvidium-style ideas), measured 2026-11-10 - recommendation NO-GO

Question: would a task / mesh shader terrain path (task culls per section or meshlet, mesh expands compact quads) measurably cut GPU or CPU frame time?
Docs only, no engine code. Ideas only from Nvidium (nothing copied). Rig: `tools/scripts/gpu_gate.py` (GP-0), cross-built client `target/cross/dist/mc-client.exe`
(0.7.8, commit 89963ad), RTX 4060 Ti, bench world (spawn, camera looks all round), 1920x1080 unless noted, medians of 3 rounds (2 for the A/B rows),
900 warm + 500 measured ticks, `MC_GPU_TIMER=1`, `MC_VK_TERRAIN_LOG=1`. Defaults: `vk_gpu_occlusion` on, `vk_vertex_palette` on (16 B vertex).

## 1. Where the frame goes today (ms; GPU = whole frame, passes from `#gp_*`)

| RD | lod | GPU | terrain | lod pass | water | rest | CPU total (render side) | terrain record | draw calls / frame |
|---|---|---|---|---|---|---|---|---|---|
| 16 | off | 0.58 | 0.42 | - | 0.02 | 0.13 | 0.48 | 0.07 | 262 |
| 16 | on | 0.96 | 0.45 | 0.39 | 0.02 | 0.09 | 0.50 | 0.07 | 264 |
| 32 | off | 0.64 | 0.38 | - | 0.11 | 0.14 | 0.84 | 0.20 | 1180 |
| 32 | on | 1.10 | 0.47 | 0.38 | 0.12 | 0.13 | 0.92 | 0.19 | 1188 |

What the terrain draws (frame log + terrain log, last sample): RD 16: 1443 sections listed, 745 tested by the box raster (0.90 M quads), **347 k quads drawn** (1.4 M vertices),
69 % of the listed quads hidden. RD 32: ~5.8 k sections listed, 3.3 k tested (3.0 M quads), **427 k quads drawn** (1.7 M vertices), 85 % hidden. One indirect-count draw per region.
Bytes the drawn quads read: 4 x 16 B palette vertex + 24 B index = 88 B a quad, about 31 MB (RD 16) / 38 MB (RD 32) a frame.

Splitting the terrain pass (GPU ms, terrain pass only, lod off):

| | occlusion on | occlusion off | 4K, occlusion on | 4K, occlusion off |
|---|---|---|---|---|
| RD 16 | 0.42 | 0.64 | - | - |
| RD 32 | 0.41 | 1.21 | 1.29 | 1.79 |

Two-point model per setting, T = G + P x pixels (1080p -> 4K = x4 pixels): with occlusion on, RD 32 is G ~ 0.12 ms geometry / cull / box-raster + P ~ 0.29 ms pixels;
off: G ~ 1.0, P ~ 0.2. The shipped occlusion already removes ~0.8 ms of geometry work at RD 32 (3 x), and what is left is mostly **fragment work** (terrain x3.1 for 4x pixels).
Mesh shaders cannot touch the fragment part.

## 2. What mesh / task shaders could remove (estimates, no prototype)

| item | today | with task + mesh | saving on the RTX | on a weak iGPU |
|---|---|---|---|---|
| vertex + index fetch | 88 B / quad, 31-38 MB a frame | ~32 B / quad for regular quads (corner + facing + uv + light + colour, 4 corners share) = -60 %; irregular quads (plants, fences, slabs: VKDIFF needs the mesher's exact f32 bits) keep the 16 B vertex path | <= 0.07 ms (20 MB at 288 GB/s), less in practice: the whole geometry part G is only ~0.12 ms | 2.5 GB/s at 60 fps of 25-40 GB/s shared: < 10 %; the fragment / ROP side is the limit |
| vertex ALU | 4 x `place()` per quad (the f32 matrix chain of VKDIFF) | same 4 vertices per quad, same chain | 0 | 0 |
| cull + indirect | compute cull (6 k sections) + `drawIndirectCount` per region, 0.07 / 0.20 ms CPU record | task shader per section / cluster, one mesh-indirect per pass: calls 1180 -> ~3 | CPU -0.19 ms of 0.9 ms (RD 32), render thread only; GPU about 0 (the compute is tiny) | CPU x2-3 slower there: ~0.4 ms; the cull itself is not the limit |
| finer culling (per 64-quad cluster instead of per section, facing cone) | per-section facing buckets + section boxes; phase 1 draws all quads of a seen section | cluster boxes in the task shader | real, up to the G 0.12 ms (RTX) | the only part that could matter on an iGPU, but see the next lines |
| fragment work, overdraw | P ~ 0.29 ms of the terrain's 0.41 ms | unchanged (a cluster test that hides more quads does cut some overdraw) | small | small |

Ceiling at RD 32 with LOD on: GPU 1.10 ms; geometry-bound part G is ~0.12 (terrain) + a similar share of the LOD pass (0.38, its own cull + box raster): **at most ~0.2 ms (~18 %) of
GPU time and ~0.19 ms of render-thread CPU**, if the mesh path were free. Real gain lower (the compute cull and box-raster scope break stay or are replaced 1:1). The user's PC
frame is the 4 ms main thread (ROADMAP), not these 1 ms of GPU; wall frame times here are 0.6-1.2 ms only because the bench has no gameplay.

The finer-culling and the draw-call savings do **not** need mesh shaders: sub-section clusters in the existing compute cull + `drawIndirectCount` (cross-vendor, also UHD / Iris Xe / Vega),
vertex pulling with `gl_VertexIndex / 4` instead of the 24 B-a-quad index buffer (M1), and GP-4 T-1 (resident table, no per-pass CPU list) get the same CPU and fetch gains.

## 3. Who would get it, and the cost

`VK_EXT_mesh_shader`: NVIDIA Turing+ (RTX 20, GTX 16), AMD RDNA2+ (RX 6000+, 680M / 780M, Steam Deck), Intel Arc and Xe-LPG (Meteor Lake +). **Not**: UHD 6xx / 7xx, Iris Xe (Gen12 LP),
Vega iGPUs (Ryzen 2000-5000), RX 5000, GTX 10, MoltenVK. The weak-iGPU target (UHD 620, Vega 8, Iris Xe) is exactly the set that falls back to today's path, so the target gains nothing; it would only
speed up hardware that already runs the terrain in 0.4 ms. The device caps probe (`caps.rs`, `MeshShader`) already reports it.

Cost (L, 1-2 weeks): shaders are WGSL compiled by naga in `build.rs` (pure Rust, no SDK); task / mesh stages are not something we rely on there (a glslang / Slang step or hand SPIR-V, to be checked) and break the
no-SDK build; a second compact quad format with a mesher change and memory for both; pipelines for every terrain pass (opaque, cutout, depth-only, blended, fade-in, dynamic light, MSAA); the translucent order and the
occlusion tie rule redone; a permanent second path next to the fallback that must stay.

## 4. Recommendation: **NO-GO**

- GPU gain <= ~0.2 ms (~18 %) on a card at 1.1 ms a frame; no gain on the hardware we target; the terrain's remaining GPU time is fragment-bound (x3.1 at 4K).
- CPU gain <= 0.19 ms render-thread, reachable without mesh shaders (T-1, indirect batching).
- Cost and risk (second pipeline set, two vertex formats, build chain) are high; user's rule "don't add anything that's not good" applies.
- Cheaper, cross-vendor items to take instead if terrain geometry matters: cluster-level cull in the compute pass, indexless quad vertex pull, GP-4 T-1.
- Revisit only if a measurement on a mesh-capable iGPU (780M, Arc) shows terrain geometry above ~30 % of GPU ms (the gate rig with `MC_VK_DEVICE` does this in one run).

Not measured: any iGPU (none on the PC; 4K on the RTX is the proxy, shared-bandwidth effects not reproduced); sub-section culling potential (needs the compute change); RD 16 at 4K.
Raw numbers: `D:/mc-offload/scratch/aa917315ae60eb846/results/*.frames` (deleted with the scratch folder; the tables above are the record).
