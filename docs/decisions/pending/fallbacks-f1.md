# fallbacks-f1 (decisions of the F1 builder, 2026-11-13)

- COMPAT bumped 31 -> 32: the new `MCRS|Ids` channel and handshake. `fallback::FLOOR_LEVEL` = 32 is the rollback floor (the first build with F1-F5, user decision);
  an mc-net test keeps `FLOOR_LEVEL <= COMPAT`. If another branch of the batch also bumps COMPAT, keep the higher number.
- Stand-ins: exactly the spec's suggested rows, with 218 ledger -> 47 bookshelf, 217 guard post -> 85 fence, 214 grindstone -> 145 anvil. Items: block items as their
  block (damage 0, tag dropped); 2400 -> 321; 2401 and 2402 -> 2256 (record 13; before, the strip routine removed a Blank Disc, now it becomes a record).
- Level of a client below FLOOR for an id with no row (placeholder): bedrock block / bedrock item (7). Unspecified in the spec for items; chosen to match the block.
- `BeFallback::Keep` is defined (spec) but unused: only the Sonar block entity is `Drop`; the barrel's `Chest` and the lathe's `RecordPlayer` are vanilla kinds.
- All mobs are `EntityFallback::Vanilla` (the VOX villager is a vanilla villager); only the Custom Painting is `Marker`.
- The unknown block's class is "Block" (the generic class the vanilla table uses, so no dispatch by class name can panic on it); id -1 generic, `unknown_block_for(id)` gives the
  per-id copy (OnceLock table of 3922 entries, built on first use).
- The unknown sprite is code-drawn (`fallback::unknown_sprite`), no asset file.
- Sonar / Custom Art strip routines now read the table; Blank Disc strips to record 13 instead of removal only via the table row when F3 uses `item_for` (the old
  `strip_stack` still removes it: unchanged on purpose).
