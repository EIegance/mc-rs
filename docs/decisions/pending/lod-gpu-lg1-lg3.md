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

## LG-1: SHELVED (branch `lod-lg1-fan-shelved`, commits `f43ec000d` strip, `c3dc10ffb` fan)
4 vertices per quad (a triangle strip with the corner order 1, 2, 0, 3, then a fan 0, 1, 2, 3 whose triangles keep the list's vertex order) instead of 6-vertex lists;
`lod_cull.wgsl` vertexCount 4 (`cull::QUAD_VERTICES`). GPU, interleaved, RTX 4060 Ti 1080p: `gpu_gate.py` LOD pass `#gp_lod` 0.40 / 0.42 ms (base, RD 16 / 32) -> 0.37 / 0.36
(strip); stress frame GPU `lod256` 1.17 -> 1.13 ms, `lodfly32` 1.43 -> 1.37 ms. A small win (the GPU is far from the limit here).
**Not landed: the picture is not proven identical.** The pinned test (below) taken on the base commit gives the same 8 hashes on two VMs (gcp, ibm), but strip and fan
both change poses 0, 3 and 4 (the camera inside / next to the merged ground quads: near-plane clipped triangles) identically on lavapipe, the other 5 poses are equal.
So lavapipe's primitive assembly / clipper does not give a bit-identical result for a strip or a fan; whether NVIDIA does is unknown (the look rig is too noisy to say).
Way to a byte-identical LG-1: an **indexed** draw (indices 0,1,2,0,2,3 over 4 vertices, `vkCmdDrawIndexedIndirectCount`, 20-byte commands: `cull.rs` CMD_BYTES, `lod_cull.wgsl`
`w = pos * 5`, the readback / reference types of the tests, a 12-byte index buffer), which keeps every triangle's vertex order; worth trying only if the pinned hashes then match.

## Picture check
The look rig (`lod_look_shots.py`, scenes E and N) is not deterministic: base vs LG-3 (a memory change only) already differs in 3-4 % of the pixels (leaf noise of the real chunks,
streaming). The guard is `render-vk/tests/lod.rs` `the_pictures_of_a_fixed_scene_are_pinned_on_host_and_device_local_arenas`: eight poses of a fixed scene, FNV hashes taken
on the base commit `bb1244930`, asserted equal with host and with staged (device-local) arenas.
