# LOD F1: the column plane (slice 6 of PT22-PLAN.md)

Data only; nothing is drawn yet (F3 draws, F2 writes it from the seed). Code: `crates/mc-lod/src/colplane.rs`.

Decisions the plan left open:
- **File name.** `column.rs` already holds the server cache's column-node version / burial code, so the plane is `colplane.rs` (`mc_lod::colplane`).
- **Units.** `top` / `bottom` are blocks above the section's bottom edge (`0..=32 << level`, u16), `top > bottom`, a column's segments are highest first and
  disjoint. `sky` = the sky light nibble (0..15) of the voxel above the segment's top (15 at the section's top edge). `state` = the top block's state.
- **Kinds.** Segments are runs of one kind: ground (opaque), water, leaves, other translucent. Same-kind segments merge when their gap < the column width
  (`1 << level` blocks), the highest top keeps state and sky. Different kinds never merge ("canopies stay their own segment"; water stays on its floor); where
  they overlap the higher one keeps the overlap. Past 4 segments the pair with the smallest gap merges (any kind, the lowest pair on a tie).
- **Heights** come from the fill plane for ground (exact inside the voxel), the water fill nibble for water, a whole voxel for leaves / glass.
- **Mip.** Level 3 reads the level-2 children's voxels + fill (derived); above that the children's stored plane (else derived). A parent column = the union of
  the 2 x 2 child columns over both vertical children. A column the children leave empty takes the seed `base`'s column (`downsample_over`).
  Known limit: a column only partly covered by present children is made from those alone (the base is used only when the result is empty).
- **Storage.** The mip stores the plane only when it differs from the one derived from the voxels (flat ground on the voxel grid stores nothing);
  `Section::columns()` is `None` then, `colplane::plane_of` gives either. A voxel write (`Section::set`) drops the plane. The plane is part of the section
  version (a section without one keeps the voxel-only hash).
- **Format.** codec `FORMAT` 7 -> 8: flag bit 5, payload tail = plane bytes + their length (u32 LE), after the fill plane. Format-7 blobs fail `decode_meta`
  with `BadFormat`, so stores and caches rebuild (existing test `a_store_of_the_old_codec_format_is_rebuilt`).
- **Channel / COMPAT.** `MCRS|Lod` `VERSION` 8 -> 9 (an old client ignores the channel and builds its own LOD; no kick). `mc_update::COMPAT` 55 -> 56 per the
  repo rule for a changed channel (only drives the update offer); drop the bump if the coordinator wants F1 to ship without an update prompt.
