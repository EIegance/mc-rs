# lod-high-pending (review-lod-1124 finding 3)
- The LOD cover mask (`remote.rs` `meshed`) now also needs `!chunk.high_pending`. The flag (`Chunk::high_pending`, client only, not saved) is set by
  `Chunk::refresh_high_pending` after each core packet, band packet and band unload: tall world, no high section in memory (even light-only), and a
  block at y 255 in the column (terrain that reaches the core's ceiling may go on above it).
- No protocol change (no COMPAT bump): the server sends no "empty" marker, so "known empty" is inferred from the core: terrain ending under y 255
  means nothing is coming. Known cost: a plateau at exactly y 255 with nothing above it keeps the LOD drawn under that real column (a duplicate
  draw, no hole). A server marker would remove it; skipped as rare.
- Side effect (wanted): a player below y 32 never gets the high band, so peaks over 256 now keep the LOD instead of a permanent sky hole.
