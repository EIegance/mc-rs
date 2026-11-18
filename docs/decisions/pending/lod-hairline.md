# lod-hairline (branch lod-hairline, on lod-voids-fix)

- `lod.wgsl` `column_cut`: the LOD overlaps the cover mask by COVER_BAND = 0.05 block on every edge of the covered area. A fragment is cut only if its column is
  covered at its position AND at +-0.05 along x / z (and the diagonal) where it lies within 0.05 of a chunk plane; one mask fetch elsewhere. Symmetric on all four edges
  (the old 0.5 block shift that hid the crack on -X / -Z is gone since lod-voids-fix). The cut-wall test (`FLAG_CUT`, column in front) still uses the plain mask.
- Cost: up to 3 extra mask fetches only inside the 0.05 band of a chunk plane (about 0.6 % of a covered area's fragments).
- Decision: band 0.05 (the brief's number), no setting (it only removes a crack; off-by-default is not useful). Z-fight in the band is the same ground / water
  colour as the exact renderer's (no sliver seen in OC, CO, HC, FE, HO).
- Finding: the OC hairline of lodint-shots Part 3 did not reproduce in any fresh shot (final C, floor-9 exe `c`, D, D with floor 9): it was state dependent. The band
  is proven by the GPU test `the_lod_overlaps_the_covered_chunks_by_a_band_on_all_four_edges`, not by a before / after picture of the hairline.
- No COMPAT bump (shader only).
