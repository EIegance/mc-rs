# wg-biome-size (WG-BS)

Decided without the user (closest to the brief; design in `docs/extensions/wg-biome-size.md`):

1. Global size already existed (`layers.zoom_count`, integer 0-10, Studio control). Not changed; no finer global scale
   (the exact GenLayer zoom only doubles). Per-biome sizes give the fine control.
2. Per-biome size = a coarse-grid resample of the biome's pick (grow) / cut into pieces of its own size (shrink), not
   a per-biome zoom depth (one chain cannot zoom one biome alone). Predictable, deterministic per cell, smooth because the
   normal zooms still follow.
3. Growing keeps the biome's share of the land; shrinking lowers it to about the temperate weight share of the coarse cell
   (shrunk patches cover somewhat less; the tooltip says to raise the weight). Not weight-compensated automatically.
4. Range 0.25 to 4, fractional allowed. Shrink below 0.25 would need more than `biome_zooms` (2) zooms.
5. Snowy regions (cells next to ice plains) are never resized, so a taiga/ice plains boundary is untouched.
6. Stored in a separate list `layers.biome_sizes`, not in the table rows (the table is `[id, weight]` pairs). No format
   version bump: new optional field, left out of the hash while empty.
7. The Size control sits on the biome-table rows and the weighted placement rows. Rare variants and sub-biomes have none.
