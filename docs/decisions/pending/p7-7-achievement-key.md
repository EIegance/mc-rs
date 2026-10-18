## D-pending: achievement hint formats the inventory key (P7-7)

**What.** The "Taking Inventory" description (`achievement.openInventory.desc`, "Press '%1$s' to open your inventory.") is now
formatted with the current inventory key name, as vanilla does. `client_stats::achievement_description` is the one place that
produces an achievement's description; the tutorial toast (`render_toast`) and the achievements screen tooltip
(`stats_screens::render_tooltip`) both call it.

**Why.** Vanilla `Minecraft.java` sets `Achievements.OPEN_INVENTORY.setFormatter(...)`: `String.format(value,
GameOptions.getKeyName(options.inventoryKey.keyCode))`. `AchievementStat.getDescription()` applies the formatter when one is
set; `ToastGui.setTutorial` and `AchievementsScreen` both read `getDescription()`. The Rust port drew the raw translation.

**Details.**
- Only `openInventory` has a formatter. `mineWood` and the other achievements return the plain translation, placeholders
  included (asserted in the unit test: "Mine %1$s").
- The key is read at each draw, so a rebound key shows at once (vanilla reads `options.inventoryKey` on every call too).
- The key name is `GameOptions.getKeyName`: `Keyboard.getKeyName` for keyboard codes, `key.mouseButton` with `keyCode + 101`
  for mouse buttons (negative codes). `options::GameOptions::key_name` already implements this.
- Rust `Lang::translate_format` takes the key and formats the translation, as `I18n.translate(key, args)`.

**Alternatives.**
- Format every description with `%1$s` substitution: wrong for mineWood etc. (vanilla leaves those placeholders raw).
- Store the formatted text at `set_tutorial` time: vanilla formats on each `getDescription()` call, so a rebind after the
  toast starts would differ. Rejected.

**Evidence.** Unit tests in `crates/client/src/client_stats.rs`: default key (E) and rebound key (F, mouse button 1) for
openInventory; mineWood unformatted. `the_jars_inventory_description_formats_the_default_key` reads the jar's own
`lang/en_US.lang` and asserts the default formats to `'E'` (skipped without `vendor-private/1.6.4/client.jar`).
