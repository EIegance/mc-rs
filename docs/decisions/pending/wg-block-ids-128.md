# WG block ids 128+ and the patch-size panic (2026-10-30)

Found by the WG-B7 exactness fuzz (250 cases). The fix keeps vanilla unchanged (the vanilla generator never makes ids >= 128).

1. **Raw chunk bytes are unsigned ids.** `Chunk::from_blocks` and `from_tall_blocks` read each byte as `0..=255` and no longer assert
   `id >= 0`. The 1.6.4 ids 128..=158 (sandstone stairs .. dropper) and the backport ids 200+ are blocks; the Section stores them as
   the low byte (+ the Add nibble above 255, unused by any id today). Vanilla's `BY_ID[negative]` crash is unreachable from vanilla terrain.
2. **Accepted block ids** (`is_generatable_block`): 1..=159, 170..=173 (unchanged) plus `PLACEABLE_BACKPORT_IDS` = 200..=205, the
   registered backport rows. A mc-core test pins that list to `bp_ext::blocks::is_block` over 0..4096, so a new backport row must join
   the list (the test fails until it does).
3. **Air (0) stays refused.** 0 is the "none" sentinel of the geode shell and crystal blocks and of the rest of the optional block fields.
   The user's "0..=158" is read as 1..=158 for placement; air as an ore block is not offered.
4. **The "bound must be positive" panic** is `feature.rs::disc`: `nextInt(size - 2) + 2` for sand, clay and gravel patch feature rules.
   The validator allowed feature-rule patch sizes 1..=9 (only the decoration patch sizes were 3..=128). A size 1 or 2 patch now fails
   the validator with the reason (`must be between 3 and 9 (got 2)`). The ore of block 136 in the failing case is not the cause; the
   only other `size - 2` draw is that disc.
5. **Fuzz:** patch feature sizes are drawn from 3..=9 (the validator's range); the ore sizes are unchanged.
6. **Open, not tested here:** a backport block placed by worldgen (raw chunk, no `set_block`) is not added to `bp_blocks_used`, so
   the world's stamp may not list it and the loader may erase the stonecutter (200) on a later load. Only 200 is erased by the
   loader (`survives_load`); a follow-up should stamp generated backport ids.
