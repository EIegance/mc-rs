# ST-4 structures: decisions taken without the user (2026-10-28)

- Crates: the `.schematic` reader / writer, rotation tables and the placement live in `mc-core` (`schematic.rs`, `structure/custom.rs`), which now
  depends on `mc-content` for the JSON types (`mc_content::structures`). `mc-content` stays free of NBT and game code.
- Orientation: a schematic is turned so its `entrance` face is the north face, then by the piece's facing (rotations only, no mirror, for
  village houses: vanilla facings 2 and 3 are mirrors, ours are true rotations so metadata stays right). Standalone: optional random mirror.
- Villages: a custom piece draws its maximum after the vanilla draws (no custom piece = no extra draw, vanilla villages unchanged); `replaces`
  keeps the vanilla slot's weight and maximum; the `previous` rule (no same house twice in a row) treats each custom house as its own kind.
- `air` defaults to `clear`; the foundation is cobblestone (sandstone in a desert village), `clear_above` on; floor layer at the average
  ground height (`sink` moves it down). Villagers: `villagers` of them at the middle of the house, one profession for all.
- Standalone: one feature `McsCustom` for all standalone structures (one start per chunk, first in pack order wins); grid like temples
  (`spacing` / `separation` / `chance`) or a hash chance per chunk; no max-slope check (terrain is unknown when the start is made; the foundation
  and clearing hide slopes). Underground structures get a random y in range.
- Sponge `.schem` (v2, v3; `mc-core/src/schematic_sponge.rs`): converted at import, the pack keeps the `.schematic` (no pack or
  reader change, one format on disk). Block states map to 1.6.4 id + meta by a table (families: wood logs / leaves, colours, slabs,
  stairs, doors, torches, chests, ...); a state with no 1.6.4 block (granite, concrete, ...) becomes air and the page warns with the
  count per state. Block entities keep their position and 1.6.4 id, and their contents (follow-up 2026-10-30): containers
  (chest, trapped chest, dispenser, dropper, furnace, hopper) keep `Items` (modern `minecraft:` id -> 1.6.4 id + meta by
  `item_to_1_6_4`: aliases, dye / wool / wood families, then the 1.6.4 item names; `count` (v3) or `Count` (v2)); an item with no
  1.6.4 id is dropped and counted in the warning as `item minecraft:xxx`; a slot past the container's size is dropped. Signs:
  `Text1..4` (v2) or `front_text.messages` (v3), JSON components and `§` codes made plain, cut to 15 units. Spawners: `EntityId`
  or `SpawnData` id (v2) / `SpawnData.entity.id` (v3), for the 1.6.4 mobs (other mobs: no EntityId). Note blocks: a 1.6.4 "Music"
  tile with the state's `note`. Skulls: not converted (unknown blocks, counted).
  `Offset`: NOT applied (the simpler of the two options; the box corner is the anchor, so an origin would need a placement
  change plus a field the .schematic has no room for). Revisit only if a real schematic needs its paste origin.
- Not done: entities in schematics (paintings, item frames), mirrored village houses, loot tables (ST-6: chests with a
  `loot_table` start empty), flat worlds (villages there ignore custom houses), applying a published structure to chunks already generated.
- Region export: reads the saved chunks of an opened world folder (unexplored chunks are generated from the seed); a box picked in the 3D view is
  not done, coordinates only.
- Studio: the structure list lives in the page (not in a file) and goes into the pack on Export / Apply / Publish; "Load from this world's packs"
  brings back what a world's packs hold. The page does not use ST-1's row widget (it is bound to the config schema); each control has a tooltip.
