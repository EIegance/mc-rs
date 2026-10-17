## D-pending: potion names, tooltips, colours and sprites follow the damage value on the client (Q7)

**What.** Playtest 3: nether wart brewed into water bottles still showed "Water Bottle" with the water-bottle texture on the Rust
client (vanilla: "Awkward Potion", "No Effects"). `item_render::gui()` looked a stack up in the generated `item_gui_table.rs`,
which records only the damage values of the creative tab, and fell back to the item at damage 0 for any other value. Every
potion a stand brews that the tab does not list (awkward 16, thick 32, mundane 8192 / 64, splash variants without effects,
every extended / amplified combination) therefore took the water bottle's name, tooltip, drinkable sprite and glint.

**Fix.** `crates/client/src/potion_gui.rs` builds the `ItemGui` of any potion from its damage value (`PotionItem.getName`,
`addHoverText`, `getColorTint`, `getSprite(meta, layer)`, `hasEnchantmentGlint`; `PotionHelper.getPrefix` / `getColor` /
`getStatusEffects` from `mc_core::potion`), as the same translation markers the table uses, cached per damage value.
`gui()` routes item 373 there. The server side was not at fault: the slot packets already carry the brewed damage value
(`Event::Slot` / `Event::Items` store the stack through `slot_of_mut`; a test pins that the screen then shows the brewed
potion).

**Evidence.**
- Test `the_built_entry_is_the_recorded_one_for_every_table_potion`: the built entry equals every potion the table records
  (tooltip markers, tints, sprites, glint, rarity), so the build is held to the original client's own output.
- `every_damage_value_builds`: all 32768 damage values build (no missing colour / effect name / second attribute modifier).
- Scene `brewing_awkward` (survival inventory with potions of damage 0, 16, 32, 8192, 64, 16400, 16416, 8208, 8224, 16384):
  pixel-identical to the original client (`SCREENS OK 1/1`, 0.000 %). Effect potions are not in the scene: their glint runs on the
  wall clock, which scenes do not pin (the unit tests cover them).

**Vanilla quirks kept.** A potion without effects loses its splash prefix (`PotionItem.getName` only uses it on the effect path:
a splash awkward potion is "Awkward Potion"); the water bottle is only damage 0; a potion with several attribute-modifier
effects would iterate a `HashMultimap` in hash order (never happens with the recipe flags; asserted, not ported).

**Alternatives.** Extending the generated table to all 32768 values (large, and the generator needs the jar); rejected for the
dynamic build checked against the table.

**Not ported.** Potions with `CustomPotionEffects` NBT (name / tooltip / glint from the tag): `panic!("... is not ported")`, as the
anvil's `potion_name` already does server side.
