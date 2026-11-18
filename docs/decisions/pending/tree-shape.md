# tree-shape (alpha, 2026-11-16)
- Preview rendering: the entity turntable's software rasteriser (model3d.rs, a few `pub(crate)`) instead of embedding View3d/Vulkan: the 3D
  page's scene is tied to its window host; a tree is ~2k faces. Flat colours per block, no atlas textures (no jar needed).
- The trunk height is the ordinary `height` of the tree (default 5-8, 3-32), not a field of `shape`.
- Defaults: no branches, blob canopy radius 2-3 height 4, no roots (a round oak). Branches default to 3-5 long at 35 degrees once the count is raised.
- Size cap is 12 blocks horizontally / 32 trunk; the editor's maxima (canopy radius 8, branch length 10) are validated; a lean is scaled to fit.
- Branches that meet a solid block are cut there (the trunk must be clear or the tree does not grow); leaves are just skipped.
- A canopy only counts the trunk top (each fork top) plus optionally branch ends (3/5 size); no canopy on a root.
- Leaves far from a log carry no-decay bit 4 (not in vanilla trees); the preview and worlds show them the same.
- No `mc_update::COMPAT` bump: no new block/item/packet; config gains an optional `shape` key (an older engine refuses a config that has it).
- Coordinator fixup (compat audit item 6): a Shape tree must carry `shape` (validator error when missing); creation writes the full defaults and height [5, 8]; a missing key on an old file reads the frozen v1 literal table.
