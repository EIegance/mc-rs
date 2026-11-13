# LOD GPU: LG-3 (device-local quad arenas) and LG-1 (4-vertex quad strips), 2026-11-13

Branch `worktree-agent-a712d06638a8798fe`. Measured on the user's PC (RTX 4060 Ti, 1920x1080, nobody else on the GPU), interleaved A/B, medians of 3 rounds.

## Heap found (LG-3 first step)
The old arenas (`HostBuffer`, `CpuToGpu`) live in **device-local, host-visible memory** (ReBAR VRAM): the client log says `quad arena of 8 MiB in device-local memory
(host visible) ... rebar true`. So on this PC the old path never read the quads over PCIe and LG-3 can gain nothing here.

## LG-3 decisions
- `ArenaMode` (`lod/mod.rs`): `Host` (direct writes, the old path), `Device` (`GpuOnly` arena + per-frame-slot staging buffer + `vkCmdCopyBuffer` in the frame's upload
  command buffer, a barrier to vertex input, the table entry set only when the copy is recorded so a section appears whole), `Sysmem` (debug).
- Auto choice: `Device` only for a **discrete GPU without ReBAR** (host-visible window 256 MB: the rest of a host-written buffer is system memory read over PCIe).
  ReBAR cards, integrated GPUs and the lavapipe tests keep `Host` (identical to before). `MC_LOD_ARENA=host|device|sysmem` overrides. If device memory runs out, an arena
  falls back to host memory by itself.
- Measured (lod256 stress, gpu ms, 3 interleaved runs each, same exe): `Host` 1.17 / 1.17 / 1.17, `Device` 1.17 / 1.17 / 1.17 (equal: ReBAR), `Sysmem` (the proxy for
  a card without ReBAR whose BAR is full) 1.20 / 1.35 / 1.35. So LG-3 is worth about 0.15-0.18 ms (13 %) there, nothing on this PC. Landed anyway because the
  auto choice leaves this PC on the old path (no risk); drop commit `9c36897fd` + `ed1e04e55` if it is not wanted.
- Not done: the LK-4 tint clipmap buffer (`tints`) is still `CpuToGpu` (not in this branch's base).

## LG-1
Triangle strip of 4 vertices per quad instead of a 6-vertex list (`lod.wgsl` `place`: corner order 1, 2, 0, 3 gives the triangles (1,2,0) and (0,2,3): the old
(0,1,2) and (0,2,3) with the same winding and diagonal; `lod_cull.wgsl` writes vertexCount 4; `cull::QUAD_VERTICES`). No index buffer needed. The box pass keeps its list.
Measured, 3 interleaved rounds, medians, vs the LG-3 build: `gpu_gate.py` LOD pass `#gp_lod` 0.41 -> 0.37 ms at RD 16 (lod 256) and 0.39 -> 0.36 ms at RD 32
(base was 0.40 / 0.42); stress frame GPU `lod256` 1.17 -> 1.13 ms (-3 %), `lodfly32` (new scenario, RD 32 flying, lod 256) 1.43 -> 1.37 ms (-5 %), better in every round.
The RTX 4060 Ti at 1080p is nowhere near GPU-bound here (frame 1.1 ms); the gain scales with quads, a weak iGPU is the target.

## Picture proof
The look rig (`lod_look_shots.py`, scenes E and N, base / LG-3 / LG-1) is not deterministic: base vs LG-3 (a pure memory change) already differs in 3-4 % of the pixels
(leaf noise of the real chunks, streaming), so it cannot prove 0 pixels. The proof is `render-vk/tests/lod.rs` `the_pictures_of_a_fixed_scene_are_pinned_on_host_and_device_local_arenas`:
eight poses of a fixed scene, FNV hashes taken on the base commit (before both changes, lavapipe), asserted equal on the new code with host and with staged arenas.
A strip with the corner order 1, 2, 0, 3 draws the old triangles (cyclic vertex rotation), so equal hashes are expected; a hash mismatch would show in the VM test run.
