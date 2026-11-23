# CLI-WATER-DRAWS: shared slabs for the translucent layer's arenas

Finding 1 of `U:/mcwt/reports/client-cpu-audit-1123.md`: the ordered water pass made one `vkCmdDrawIndexedIndirectCount` per run of one region
(one `VkBuffer` per region arena).

- Option (a) of the audit: the translucent layer (layer 1) arenas are ranges of a few big `VkBuffer`s (`terrain/slab.rs`, `SlabPlan` over
  `RangeAlloc`; `PhysArena { buffer, own, slab, base, capacity, stride }`). Layer 0 keeps its own buffer per region arena.
- A slab holds one vertex stride; a new slab is as big as everything of that stride already held, 32 MiB to 256 MiB (so O(log) slabs); a request
  bigger than that gets its own slab. Ranges are freed with the frame tag (`free_after`), a slab left empty is destroyed.
- The ordered pass' list entries carry the arena's first vertex in the slab (3 words per entry, `terrain_order.wgsl` adds it to the section's
  place); a segment is a run of entries in one *buffer* (at most `MAX_SEGMENT` = 32768 entries, the draw's `maxDrawCount`). The unordered GPU
  passes bind the slab at the arena's byte offset (`RegionDraw::arena_offset`), the CPU path adds the base to `first`. No packet, format or
  setting change (lossless; vanilla picture identical), so no registry row and no COMPAT bump.
- Choice: slab sizes 32 / 256 MiB are a guess (largest below Vulkan's guaranteed `maxBufferSize` of 1 GiB); the draw count still depends on how
  the regions fall into slabs (remaining water calls at RD 80: about 1.7k of 5.5k).
