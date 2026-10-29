# ST-6 loot tables: decisions taken without the user (2026-10-29)

Format and draw order: `docs/extensions/studio/LOOT.md`. User decision 4 (modern style, vanilla tables exact) is met as below.

- **Exactness by construction**: the vanilla tables are built from the same constants the generators use, and the evaluator's draw order matches 1.6.4
  (`once` functions, rolls, pool functions, pick, entry functions, slot). Where modern Minecraft differs, a field says so: `draw_single` (draw to pick a
  single entry), `once` (the enchanted book's enchantment is drawn when the table starts, not at the pick), pool `functions` (the witch's count before the
  pick), `drop_singly`, `looting_enchant.always_draw`, `set_count.max_per_looting` (Looting widens the same draw), `random_int` and `mob_state`
  conditions. A uniform number always draws, also with `min == max`.
- **Off = vanilla**: a site rolls a table only when a pack replaces its vanilla id (or the test switch `MC_LOOT_FORCE_TABLES=1` is on). No pack, no extra draw.
- **Not tables**: a mob's rare drop (`nextInt(200) - looting < 5`), its equipment drops and experience, the creeper's music disc, horse inventory
  drops, and the cave spider (shares the spider's table). They stay 1.6.4 code, so a replaced zombie table keeps the iron-ingot
  rare drop. A table for them would have to cover the equipment draws between the two (a later slice, if wanted).
- **Chests in custom structures** (ST-4): filled when the structure is placed, with a Random from the world seed and the chest's position (the same chest at the
  same place gives the same items), through the 1.6.4 slot rule. A `loot_table` that names nothing leaves the chest empty (as ST-4 did). A vanilla id is a valid
  name there (`minecraft:chests/village_blacksmith`).
- **Spawn area of a new world**: the loot of the world's packs is set before it is generated (`start_with_content`), so structures at the spawn use it. Superflat
  start (`start_flat`) does not take packs' loot yet. Chunks generated before a publish keep their chests.
- **Fishing**: the table's stacks all fly to the player; the experience orb draws after them. 1.6.4's catch has no draw, so the default is unchanged.
- **Item names** are snake_case from the display names (`item_<id>` always works). Two blocks without items (water, lava ...) have names but are never dropped
  (reported when a pack uses them).
- **Entity variants** (ST-5): `loot_table` in the variant is rolled in addition to its `drops` list (and to the base mob's drops unless `replace_drops`), with
  the mob's Random after the list.
- **Studio**: the page is not an ST-1 schema page (as ST-4 / ST-5). The simulator rolls with `mc_core::loot` itself, so it shows exactly what the game does;
  chest tables roll as 27-slot chests (stacks can replace each other). A screenshot was not taken (no local build allowed).
- Not done: Studio lists the item name by text with suggestions (no icon picker); no "quality" / luck; `bonus_rolls` ignored; tables for rare drops.
