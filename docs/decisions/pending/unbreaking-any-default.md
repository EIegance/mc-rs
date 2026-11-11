# table.unbreaking-any default: on (2026-11-10)

User's small change (2026-11-10): Unbreaking can roll at the enchanting table on every enchantable item (swords,
armour, bows, tools), not only tools. Default was off so the reference-model goldens stayed exact; now it is on.

Changed (one commit, `feat: table.unbreaking-any defaults on`):
- `EnchConfig::default()` (`crates/mc-core/src/ench_ext/config.rs`): `table_unbreaking_any: true`.
- Settings registry (`crates/mc-settings/src/ext_ench.rs`): default "true". Server Manager's Enchanting page and
  the in-game page read it from the registry.
- Properties template pin (`crates/mc-core/tests/ench_config_defaults.properties`): `table.unbreaking-any=true`.
- Reference model `tools/scripts/ench_sim.py` DEFAULTS mirror it; `cmd_golden` pins `table_unbreaking_any=False`
  so `ench_golden.txt` is unchanged.
- Doc row in `docs/extensions/enchanting-rework-config.md`.

Golden / vanilla-model tests set `table.unbreaking-any=false` explicitly: `ench_table.rs` golden lines and
`beta_zero_has_the_vanilla_law` (it compares with the vanilla table). New test
`unbreaking_rolls_at_the_table_on_non_tools_by_default`: sword (276), chestplate (311) and bow (261) roll Unbreaking
at the table with the default, and never with the option off.

Existing servers: the parser starts from `EnchConfig::default()` and fills missing keys from it. An enchanting config
file that already says `table.unbreaking-any=false` keeps false. One that lacks the key gets the new default (on).
Files that an older build wrote out in full do say `false`, so those servers keep the old behaviour until the key is
changed.
