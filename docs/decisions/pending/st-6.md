# ST-6 loot tables: decisions taken without the user (2026-10-29)

Format and draw order: `docs/extensions/studio/LOOT.md`. User decision 4 (modern style, vanilla tables exact) is met as below.

- **Exactness by construction**: the vanilla tables are built from the same constants the generators use, and the evaluator's draw order matches 1.6.4
  (`once` functions, rolls, pool functions, pick, entry functions, slot). Where modern Minecraft differs, a field says so: `draw_single` (draw to pick a
  single entry), `once` (the enchanted book's enchantment is drawn when the table starts, not at the pick), pool `functions` (the witch's count before the
  pick), `drop_singly`, `looting_enchant.always_draw`, `set_count.max_per_looting` (Looting widens the same draw), `random_int` and `mob_state`
  conditions. A uniform number always draws, also with `min == max`.
- **Off = vanilla**: a site rolls a table only when a pack replaces its vanilla id (or the test switch `MC_LOOT_FORCE_TABLES=1` is on). No pack, no extra draw.
- **Not tables**: horse inventory drops. The cave spider shares the spider's table. (The rare drop, equipment drops, experience and the creeper's disc are tables now: below.)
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
- Not done: Studio lists the item name by text with suggestions (no icon picker); no "quality" / luck; `bonus_rolls` ignored; tables for rare drops (done, below).

## Follow-up: the rest of a mob's death is table-driven (2026-10-30)
- **Stages**: a pool has `"stage"` (`drops` default, `extras`, `final`) because 1.6.4 draws the mob's Random in separate places (main drops, a variant's
  drops, equipment + rare drop, then after the death status the creeper's disc). Pools roll in stage order, not file order. `extras`/`final` pools of a
  non-mob table are ignored by the mob sites (the roll of a chest or a variant's table runs every pool).
- **Absent = none** for pools (as the user asked: a replaced zombie table without the rare pool drops no iron; same for equipment and the creeper's disc).
  **Absent `experience` = the mob's own value** (a replaced table written before this change keeps its XP; `experience: 0` turns it off). A variant's `xp` beats the table's.
- Every vanilla mob table has the rare-drop gate pool, also those with nothing to give (an `empty` entry), because 1.6.4 draws `nextInt(200)` for every mob
  after a player hit. A mob with no table (bat, wolf, villager ...) keeps the 1.6.4 code.
- Equipment is an entry type (`minecraft:equipment`); it ignores the entry's functions and drops whole stacks even with `drop_singly`. New conditions:
  `rare_drop` (`nextInt(bound) - looting < threshold`) and `killed_by_skeleton`. Experience: amount from the world's Random, equipment bonus from the mob's.
- A variant's own `drops` still roll between the main drops and the extras, as before.
- Studio: pool "When" menu, an "Experience" row, the equipment entry type, two conditions; the simulator rolls the whole death and shows the mean XP,
  with "wears a sword and helmet" and "killed by a skeleton" boxes. No screenshot (no local build).
