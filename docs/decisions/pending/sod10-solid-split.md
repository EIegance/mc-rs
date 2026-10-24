## D-pending: SOD-10 solid / cutout terrain split (Vulkan, option, default off)

**What.** With `vk_solid_split` on, the Vulkan renderer's layer-0 opaque terrain is drawn in two passes: the quads that no alpha test can
discard (texels opaque in every frame and mip level) first, with a shader without the alpha test, then the cutout quads with the existing
alpha-tested shader. Code: `crates/render-vk/src/terrain/solid.rs` (classification, buckets), `draw.rs` (order), `vertex.rs`, `renderer.rs`.
Option `MC_GFX_VK_SOLID_SPLIT` / `vk_solid_split`, wired like `vk_opaque_front_to_back`: in-game row "Early-Z Terrain" on the Terrain
Passes screen, launcher checkbox, applied live.

**Default: off.** It stays off in every default.

**Why off (measured, RTX 4060 Ti, GPU ms).**
- No gain. The differences are within noise in most scenes and worse in some: explore 4K +17 %, forest 1080p +10 %. The extra pass costs
  what the early-z saves.
- Only about 30 % of opaque quads qualify as solid, so the first pass covers a minority of the fragment work.
- Kept for possible gains on integrated GPUs, where the terrain fragment pass is a larger share of the frame. Not measured there.

**Correctness (CPU draw-list diff, `solid_split_diff.py`).**
- 10 scenes x 2 seeds x 2000 cameras: byte-identical with the switch on.
- Mips 2-4 with anisotropic filtering 4 and 16: identical.
- Exception: `view_water` camera 0 differs. It also differs with the switch OFF, so the split does not cause it. Open: not yet explained.

**Open.**
- Measure on an iGPU (`solid_split_bench.py`, A/B interleaved, concurrent load noted) before any default-on proposal.
- Explain the `view_water` camera 0 difference (it exists with the switch off, so it predates this slice).
- The two-pass order for sections that still have solid buckets and the default-off switch were edited last; they are covered by the
  render-vk and client test runs in the branch report, not by a separate gate.

**Alternatives.**
- Default on for integrated GPUs only: needs the iGPU measurement first.
- Drop the feature: not chosen. The code is tested and costs nothing with the switch off.

**Layout side effect.** The Performance screen could not hold two more rows (layout test), so "Near-to-Far Terrain" and "Early-Z Terrain"
moved to a Terrain Passes screen under the Rust Graphics hub. Same keys, same behaviour.
