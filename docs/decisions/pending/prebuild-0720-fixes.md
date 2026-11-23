# prebuild-0720-fixes (audit items M1, M2)

## M1 Biome Size grow rule, versioned per entry
- `BiomeSize.share_draw` (serde default false, skipped when false, so old documents keep their text and hash). The grow rule of
  commit 13170695b (share draw) is used only for an entry that has `share_draw: true`; an entry without it keeps the 0.7.19
  representative rule (share 0 in `size_rules`, which `size_area`'s `by_rep` already handles).
- The shrink rule is unchanged (it always had the share draw). The Studio (`surface::set_size`) writes `share_draw: true` for an entry
  it adds or changes. An old entry the user does not touch keeps the old rule; touching its size moves it to the new rule (its patches
  change anyway). Presets use no `biome_sizes`.
- Decision: per entry, not per document, so editing one biome does not silently change the biomes of the other old entries.
- Test: `an_old_size_document_keeps_the_old_grow_rule_and_a_new_one_gets_the_share_draw` pins the old output (FNV of a 400x400 grid).
  The pinned value was taken from the flag-false path, whose only code difference from 0.7.18 is the lines of 13170695b put back
  (`git diff 13170695b^ origin/main -- biome_layer.rs` shows no other layer change).
- Documents written with the flag are not read by 0.7.19 (`deny_unknown_fields`): fine (our own client + server).

## M2 `MCRS|Vehicle` version 1
- `decode_any` reads v1 (58 bytes, `seq` 0) and v2; `encode_as(m, version)`. The server answers a refusal in the sender's version.
  `decode` (the client's) still reads v2 only. No kick; COMPAT not bumped (no new packet, the channel got more tolerant).
