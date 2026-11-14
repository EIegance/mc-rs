# BARREL-PLAIN (playtest 0.7.11)

- The barrel (207) keeps its 27 slots in the chest's block entity (`BlockEntity::Chest`, saved as the `Chest` tile entity). A new
  `Barrel` variant would touch ~45 sites (hoppers, villager larder / food / events, comparators, scatter, menus) for no visible
  change, and the saved form would be unchanged anyway. So there is NO migration: old chest-based barrels already are the new
  barrels. Only the look was wrong: the client's tile entity loop drew the chest model (and looked at joining neighbours) for it.
  The loop and `update_chest_shapes` now skip a `Chest` entity under block 207 (`block_entity_render::is_barrel_storage`): the
  barrel is its own cube mesh only, no model, no lid, no joining. (Server side it never joined: `chest_same_type`.)
- Ghost placement: `Game::block_has_use` lacked 207, so a block in hand was predicted (placed) on the client although the server
  opened the barrel. 207 joins the chest list: the one use packet goes out (the open), nothing is predicted; sneaking with a stack
  skips `block_has_use` as for chests, so it places.
- Other VOX workstations with a `use` (grindstone, loom, ...) may have the same ghost-placement gap in `block_has_use`: not touched
  (out of scope, see the workstation QUEUE row).
