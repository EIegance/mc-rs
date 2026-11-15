# LOD-LOOK LK-5 ambient occlusion: decisions (agent a36d4fa2, 2026-11-14)

Spec: LOOK-IMPL.md "LK-5". Setting: none of its own (plan decision 3 / 7: AO on in the distant terrain, follows Smooth Lighting: the option's Minimum or Maximum = on, Off = off; live, sent when the
option changes). `MC_LOD_AO=0` switches it off whatever the option says (development A/B, like the other `MC_LOD_*` knobs).

- **Occupancy** (`mc_lod::mesh::occupancy`, 34^3 bits, `Class::Opaque` only): built by `mesh_job` on the mesh workers for levels 0..=2 (`AO_MAX_LEVEL`) with solid quads; edge / corner apron
  voxels copy the nearest face-apron voxel; an absent neighbour is open. Travels in `SectionMesh.occupancy`. Level 3+ gets none (an 8-block voxel's corner rule would darken whole hills): AO 1.
- **Side buffer** (`render-vk` binding 9, host-visible storage, 64 MiB = 16 M words, `RangeAlloc` sub-allocation, frees held back `FRAMES_IN_FLIGHT`): 1230 words a section (flags word + occupancy);
  offset in entry word 13 (`NO_SIDE` = none; the direct CPU path passes it in `Pc.info.z`). Overflow = the section has no side data (no AO), never a failure. Estimate (not measured; the F3 / `MC_LOD_LOG` line now prints it): ~3000
  resident sections on the bench world, up to ~2000 with occupancy = ~10 MB. `HostBuffer::flush` now flushes only the touched atoms (was: the whole tail of the buffer) for non-coherent memory.
- **Shader**: owner voxel from the quad's packed x y z plus `uvb / scale` (no new varying for the local position); corner rule `1 - 0.2 k`, both sides solid = 3; the vanilla "corner visible" test uses the
  front layer (plan's simplification). Coarse voxels: the plan's one-block ramp (`ao_ramp`). Water layer gets none. Smooth Lighting Minimum and Maximum are equal here (vanilla's two differ only in the light terms).
  Debug view 5 shows the raw factor.
- Frame uniform grew by one `ao` vec4 (stride 9472 -> 9728).
- **Mip light dropped (the other half of the plan's LK-5)**: implemented (mean of the open children, codec FORMAT 4, channel VERSION 5, COMPAT 34) and measured with the rig: terrain / foliage dE
  per band unchanged (mean delta -0.02 .. +0.01 in the 64-256 bands, scene noise in the far band), so not landed (reverted in the branch, history keeps it: commit f8153b77c). It cost a codec / channel format bump
  for nothing visible in these scenes; worth a second look only with a scene that has deep forest shade at 128-256 blocks.

## Numbers
Rig (view 32, ring 4, 1080p, same exe, AO off = `MC_LOD_AO=0`, `lk5-ao-off` -> `lk5-ao-on`): terrain dE 64-128 S 7.52 -> 6.89, E 7.51 -> 6.10, N 9.53 -> 6.03, W 8.90 -> 8.22; 128-256: S 12.36 -> 11.88,
E 10.98 -> 10.41, N 14.78 -> 15.04, W 13.51 -> 13.31; SSIM 64-128 up in all four (0.47..0.71 -> 0.52..0.78). Foliage and water within noise (water gets no AO), far band 256-512 noise (+-1).
GPU (RTX 4060 Ti, stress lod256, 3 runs each, shared with other agents' clients): `#gp_lod` 0.45 / 0.56 / 0.56 ms on against 0.55 / 0.56 off; main 0.42-0.44 on, 0.43 off. No measurable cost; no iGPU run.
No per-tick main-thread work: the occupancy is built on the mesh workers; the renderer thread copies 4.9 KB a section at upload time.
Pictures: `U:/mcwt/reports/lod-look/lk5-ao-on/*-sheet.png` (T | L | heat), `lk5-ao-off/`, numbers in each `numbers.txt`.
