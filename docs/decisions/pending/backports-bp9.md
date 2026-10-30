# Backports BP-10 (new-block base + inverted daylight detector): choices made

Spec: PLAN.md 2.1 and item 25, user answer 12 and the v0.6.22 playtest notes. (Named bp9 by the brief; the plan calls the slice BP-10.)

- **Second block table**: `mc-core/src/bp_ext/blocks.rs` holds `BlockProps` rows (a `row(..)` helper with `Block`'s defaults), the block items, recipes and
  furnace recipes. `block::by_id` / `item::by_id` ask it only for an id the vanilla table lacks; the opacity / light / block-entity bit tables are built from
  both at compile time. `block::all()` stays vanilla (the registry tests are untouched). The properties are answered whatever the switch (answer 12).
- **Switch off**: placed 205s keep every behaviour; only the creative entry (`in_creative`) and recipes (`crafts`, `craft`) ask the switch. Extra: an inverted
  detector can still be right-clicked back into a normal one with the switch off (a normal one cannot be inverted). Not asked; the alternative was a block
  that can never be undone.
- **Right-click** (`DaylightDetectorBlock` class arm in `block_use`): swaps 151 <-> 205 keeping the power, then recomputes it at once with the new
  formula (modern does the same in `use`). No sound. The client predicts "the click is taken" (`block_has_use`) from the announced `bp_inverted_detector` bit.
  No client-side prediction of the swap: the server's block change shows it.
- **Inverted power**: `15 - (sky light - ambient darkness)` clamped 0..15, no sun angle (ref 1.21.7 from the plan; no decompiled modern jar here). Nether and End
  (no sky) keep their power as for the normal detector.
- **Drop and pick**: an inverted detector drops and picks the normal item (modern: one block); `/give` and the creative tab still make 205 items.
  Name: "Inverted Daylight Sensor" (1.6.4 calls the block "Daylight Sensor"; the user says sensor).
- **Textures**: atlas names `bp_*` (`client/src/backport_blocks.rs`, `SPRITES`). The file of `vendor-private/backports` is stitched while the switch is on. A
  missing file is NOT replaced by a stitched stand-in (the plan's `tint:` fallbacks would add a sprite to every atlas and move the layout the goldens
  check): the name is an *alias* of the manifest's fallback vanilla sprite in the atlas index (same pixels, same layout), so the block draws with the normal top
  without the asset, and also when the switch is off. The next slices (stained glass) that need a tint must stitch it themselves and accept the atlas change.
- **Render rows**: `backport_blocks::render(id)` is `block_render_table::by_id` plus the backport rows (the generated table, tested against a sorted search, is
  not changed). The generated `BlockRender::sprite` (and its generator) reads indices at 0x8000 and above as backport sprite names.
- **World stamp**: `World::bp_blocks_used` (bit n = id 200+n) is set when a backport block is written (`run_added_callbacks`); `Host::save_worlds` writes
  `<world>/mcrs/backports.json` through `mc_backports::stamp::Stamp::record` (once; never for a world that has none). Items held in inventories and
  blocks loaded from older saves are not scanned.
- **Recipes**: `bp_ext::blocks::RECIPES` / `SMELTING` are empty (the detector has none); the machinery (shaped / shapeless, per-switch) is hooked after the
  vanilla list in `crafting::result_in` and in the furnace's `smelting_result_for`, and tested with a table of its own.
- **Id range checks**: `World::can_place_id`, the set-block asserts and `is_placeable_item` accept any registered backport block; the reserved but unused ids
  still panic as unported, like any unknown id.
- Not done: seeing it in a window (no local build); the in-world look of the inverted top is by construction (same row as the detector, one face renamed).
