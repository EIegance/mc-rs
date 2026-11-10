# Texture edge lines (user 2026-11-10, Vulkan client)

Reported: (1) a white line along the top of distant redstone ore with the emissive glow on, AF off; (2) slight edge lines on a wall of dirt in motion with AF on;
(3) clear lines on cactus with AF on.

## Causes (found with the pictures of `tools/scripts/edge_line_shots.py`, scenes `el_*`, world `edgelines`)
1. **Emissive mask** (`terrain.wgsl` `glowed`): the mask image is one atlas-wide mip chain read with a LINEAR minification filter and no tile clamp, so at
   a distance (lod 1..3) and at lod 0 on a tile's edge it read the texels of the neighbouring sprite (a glowing neighbour = a white-ish line). The mask is
   read in the glow lane whatever the atlas' mips (also with Mipmaps off), so the atlas' tile clamp did not help.
2. **One lookup for two levels** (`read_taps`): between two mip levels (a fractional lod) the shader clamped the lookup into its tile with the margin of the
   COARSER level and read both levels there. The finer level was read up to half a coarse texel inside the sprite: along every block edge a band of one
   flat colour (dirt wall: thin lines that change with the distance, so they crawl in motion), and for a cut-out the transparent border row (cactus top and
   bottom: row 0 and 15 are transparent, the quad shows rows 1..14; a pane's edge) was read on the boundary to the first opaque row = half alpha = drawn:
   the rim of the sprite stuck out 1/16 block in front of the cactus' sides as a dark line at every stacked joint. Vanilla (no mips) discards that row.

## Fix (Vulkan only; GL untouched; mips off / AF off keep their old look: the clamp is only in the mip path)
- The emissive sampler's minification filter is NEAREST (still linear between levels, nearest magnification): a texel of a mask level (<= 8 x 8 atlas
  texels) lies inside one tile, so the mask never leaves its sprite. No tile lane needed, no extra reads.
- `read_taps` reads the two levels apart, each clamped with the margin of its own texel size (`tap_level`), and mixes them (same eight texels as the
  hardware's trilinear; two instructions instead of one per tap). Integer lods and lod 0 (magnified, nearest) read one level as before.

## Decisions
- Per-level clamp (replicate the edge texel of each level) instead of periodic wrap inside the sprite: cheap, correct for sprites that differ from their
  neighbours; a periodic bilinear would need four point fetches per tap.
- No atlas padding / texture arrays: the atlas is already mipped per tile and the shader keeps every tap inside its tile; the defect was the margin, not the data.
- Mask minification NEAREST changes a distant glow speck's look slightly (no blur inside a level); trilinear between levels keeps it from flickering.
