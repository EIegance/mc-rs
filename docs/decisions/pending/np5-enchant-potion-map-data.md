## D-pending: NP5 enchantment / potion / map data (triage batch B7, 11 sites)

What: one multi-case probe (`ScenarioNpdata`, suite `worldnpdata`, 480 ticks) and one test (`oracle_npdata`, d164 runner) clear
the B7 sites. Result: `npdata: identical` against the original (release, GCP). Mutation run skipped on the coordinator's order
(one campaign over all NP batches at the end).

| site | result |
|---|---|
| `potions.rs:24` `potion_effects_of` | cleared: `CustomPotionEffects` (`StatusEffectInstance.fromNbt`: Id/Amplifier bytes, Duration int; `Ambient` read, never used: the copy constructor drops it) |
| `anvil.rs:238` potion name | cleared: the first custom effect names the potion (damage value's effects ignored, splash prefix, an empty list falls back to the prefix name, damage 0 = Water Bottle); the probe renames each to its own `getHoverName()` (no result) and to another name |
| `dispense.rs:102` splash with a tag | cleared: `ThrownEntity.potion_nbt` (kept in `PotionEntity`'s saved `Potion` compound, used by `potion_impact`, the player's throw and the dispenser's `item.copy()`) |
| `dispense.rs:220` enchanted flint and steel | cleared: `ItemStack.takeDamage(1, World.random)` with Unbreaking (`stack_take_damage`); probe: Unbreaking III over 5 pulses, a worn Unbreaking I one that breaks |
| `combat.rs:671` attack modifier operation | cleared, REAL survival path: Strength is operation 2 (+1.3 per level), so drinking Strength and hitting a boat/minecart panicked. Now `attribute_value(1.0, mods)`; probe: Strength, + iron sword, + Weakness (operation 0, -0.5) |
| `maps.rs:207` non-128 maps | cleared: `readNbt` ported exactly (centred copy `(128 - w) / 2`, missing keys read 0, a wrong-typed key or an index outside an array is an exception `SavedDataStorage.load` swallows AFTER the constructor ran: the map exists with what was read; the `||` bounds checks are always true). Probe: 64x64, 100x80, 128x64, 32x128, 200x128 (exception at the first element), 64x64 with 100 colours, no width/height, an int width, plain 128x128 with scale -3 / 9 clamped |
| `potion.rs:374` colour table | cleared (table of all 23 effects; `effects.rs` now uses it). Server-unobservable: only the client reads `potion::color(meta)`, whose brewable ids were already armed |
| `enchant.rs:88,127,143` | D: the 22 registered ids (0-7, 16-21, 32-35, 48-51) are all armed; any other id is `Enchantment.BY_ID[id] == null`, an NPE in `AnvilMenu` / `EnchantmentHelper` in vanilla (no vanilla path writes one) |
| `maps.rs:212` colours != 16384 on a 128x128 map | D1 (kept panic): vanilla keeps the array, then `ArrayIndexOutOfBounds` in the server tick (malformed file) |

Open (not done, silent divergence): `ItemStack.getAttributeModifiers()` reads the item's `AttributeModifiers` tag (any attribute
name, operations 0-2); the port only knows the id-based tool/weapon modifier (`item_attack_modifier`). Only an NBT-edited item has
the tag. A map whose `data` compound is missing reads as an all-default map in vanilla; `host.rs` skips the file.
