# WG-INTERIOR gizmos: the interior rise handles in the Biome builder 3D view

Code: `crates/world-studio/src/gizmo.rs` (`interior_handles`, `rise_ring`, tests `the_rise_*`, `dragging_the_rise_*`, `the_start_and_full_*`).
Fills the hook that WG-T1 left empty (`wg-t1.md` item 6). No config, packet or world change, so no `COMPAT` bump.

1. **Shown only for a biome with `shaping.interior_rise`** (and a base height, as the other biome handles). Without the rise the list is unchanged.
2. **Height H**: a plane at base + H (`rise-plane`, half = half the area / 2) and a vertical arrow beside it (`rise-height`, stands 10 blocks
   off the middle). Both are `Axis` on `interior_rise.height`, 1 block per block, range -512..512. "Base" is the ground the base-height arrow
   stands at (`gy`), so the plane moves with the base arrow.
3. **D0 / D1 as rings round the middle.** The middle is the deepest point of the test bed's forced disc (radius `disc`, the view's `Env.disc`).
   A column `d` blocks inside lies `disc - d` from the middle, so the ring of `d` has radius `disc - d` (clamped to 0 past the disc). Handles
   are `Radial`, `per_unit` -1: dragging outwards makes the biome shallower, so the number goes down.
4. **No disc, no rings.** The whole-area biome (or a view without a test bed) has no placed deepest point; only the height handles stand.
   The approximation: the real deepest point of a non-disc biome is in the Overlay scan, which has no position.
5. **Order clamp**: `start` <= `full` - 4 and `full` >= `start` + 4 (the validator's gap), not just `start` <= `full`. A drag stops at the clamp
   (one document write per step, one undo step per drag, as the other handles).
6. **Colour**: purple. The legend under the 3D view names the purple handles.
7. **Not done**: a drag of the rings does not move the forced disc; the deepest point is assumed to be the disc's middle (the scan's
   "Deepest point in the map" check stays the truth for other places). Summit crags and the custom curve have no handles.
