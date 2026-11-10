# LOD look, slices LK-0 + LK-1 (2026-11-10)

Spec: `docs/extensions/lod/LOOK-PLAN.md`. Vulkan only; GL unchanged.

## User direction (2026-11-10, relayed by the coordinator)
"Just take a lot from how Voxy and DH does it. Heavy on the GPU like Voxy, seamless like DH, full textures on the nearby area like Voxy, and coloured noise
texture on far distant like DH." Read as: GPU-heavy LOD work (Voxy), seamless near -> far transitions (DH's crossfade / shading match), real mip-filtered
textures on the near LOD rings, and on the far rings per-block averaged colours with a subtle coloured noise texture instead of a flat colour (DH).
Ideas only: DH is LGPL-3.0, Voxy's licence is all rights reserved; no code copied. Effect on this work: LK-0's metrics (std ratio, dE per distance band) are
banded 64-128 / 128-256 / 256-512 so near and far rings can be judged separately; the far "noise texture" is an LK-2 decision (a far band whose std ratio
target is met by noise instead of mips).

## Decisions made in LK-0 / LK-1
(filled in below as the work goes)
