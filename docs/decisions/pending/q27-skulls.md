## D-pending: Q27 heads / skulls (playtest 2026-10-16/17: every head drew with the skeleton texture)

**What.** The cause was the server-game client having no handler for packet 132 (`handleBlockEntityUpdate`): a placed skull's block
entity stayed the lazily made default (`SkullType` 0 = skeleton). Q3 (ebc33a14 / b6330a9f) added the handler; Q27 verified the whole
chain instead of assuming it: server `block_entity_packet` (type 4, `writeNbt` = id/x/y/z/SkullType/Rot/ExtraType; oracle_blockuse2 and
oracle_dragonskull identical), client `apply_update` -> `block_entity_read_nbt`, renderer `render_skull` / `skull_texture`.
Found and fixed one more divergence: the tooltip / hover name of a player head with a `SkullOwner` was "Head" (the table's name) instead of
`SkullItem.getName`: "<owner>'s Head" (`item.skull.player.name`); `item_render::skull_owner_name`, used by `hover_name` and `tooltip`
(an anvil name still wins; a non-string `SkullOwner` panics like `anvil.rs` does: ClassCastException is not ported).

**Vanilla-confirmed, unchanged.**
- `SkullRenderer.render` texture switch (0 and unknown = skeleton, 1 wither, 2 zombie + 64x64 model, 3 steve, 4 creeper); a named head
  keeps `steve.png` (the owner's skin download is never answered for offline accounts); wall offsets / fixed turns for metadata 2..5.
- Worn skull in `PlayerRenderer` / `UndeadMobRenderer.renderMore`; the item sprites per damage (`skull_skeleton` ... `skull_creeper`, any
  other damage = the skeleton's: `getSprite` clamps); names per damage, damage >= 5 = skeleton (`getTranslationKey` clamps).

**Scenes (0.000 %, original client vs Rust):** ents_skulls, ents_skulls_close (worn, existing), blocks1n (floor, Rot 0..15 x 5 types), new:
skull_walls (wall metadata 2..5 x 5 types), skull_hand0..4 (first person), skull_held_tp (third person: players / zombie / skeleton /
pigman), skull_items (dropped), skull_gui (inventory, damage 0..4 and 7), skull_gui_tip / skull_gui_tip2 (tooltips of a head / a zombie
head). The scenes load saved worlds (block entities from NBT); the packet path is covered by unit tests, not by a scene.

**Tests.** client: `every_skull_type_of_a_packet_reaches_the_block_entity_the_renderer_reads`, `the_skull_type_picks_the_texture_and_the_model`,
`a_skull_item_is_named_after_its_type_and_a_player_head_after_its_owner`; mc-server: `a_skull_sends_its_type_rotation_and_owner_as_a_type_4_update`.
Mutants: tests/mutants/q27_skulls.py.

**Open / not done.** The client never builds the item NBT of a skull from the block (pick-block gives damage = type, no `SkullOwner`;
vanilla 1.6.4 does the same). `getName` of other NBT-dependent items in the client tooltip (written book title) is outside this slice.
