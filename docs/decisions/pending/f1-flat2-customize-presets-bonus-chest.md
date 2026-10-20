## D-pending: superflat Customize / Presets screens and the bonus chest (F1-FLAT2)

**What.** (1) `crates/client/src/flat_screens.rs`: `CustomizeFlatWorldScreen` (title, "Layer Material" / "Height" headers, the layer list
top first with the block icon, name and "Top - n" / "n" / "Bottom - n", Remove Layer / Presets / Done / Cancel) and
`FlatWorldPresetsScreen` (the share text field of up to 1230 chars, the 8 presets with icons, Use Preset / Cancel), wired to the Create
World screen's Customize button (`generatorOptions` is a shared `Rc<RefCell<String>>`; Done writes the settings' `toString()` to it,
Use Preset replaces the Customize screen's settings with `FlatSettings::of(text)`). In 1.6.4 Add Layer / Edit Layer are "(NYI)" and
never shown (`visible = false`, `active = false`), so only removal exists: kept. (2) `FlatSettings::to_java_string()` =
`FlatWorldGeneratorSettings.toString()`; `flat_presets()` = `FlatWorldPresetsScreen.PRESETS`. (3) The bonus chest:
`feature::BonusChestFeature` / `bonus_chest_loot`, `server::place_bonus_chest` (`ServerWorld.placeBonusChest`, called after the spawn
search and before the spawn area is prepared, as `initSpawnPoint` does), `start_with_bonus` / `start_flat_bonus`; the client's
`world_load::create` passes `CreateSettings.bonus_chest` (the "not ported" note is gone).

**Vanilla facts the oracle showed (kept).** `toString()` walks a Java `HashMap`: the features (and each feature's options) come out in
bucket order, not in the order they were given: Tunnelers' Dream is `biome_1,decoration,stronghold,mineshaft,dungeon`, the Overworld
preset `village,biome_1,decoration,stronghold,mineshaft,lake,lava_lake,dungeon`; `FlatSettings` keeps the put order
(`feature_order` / `option_order`) and `to_java_string` iterates a `JavaHashMap` built from it. The preset names are not translated.
`BonusChestFeature` tests the solid top below the chest's WEST neighbour for all four torches. `World.random` is unseeded in a world with
no structure feature, so the bonus chest probes run with structures on (the village / temple start check reseeds it).

**Evidence.** Scenes `flat_custom`, `flat_custom_sel`, `flat_custom_long` (12 layers incl. metadata and air, scrollbar, scrolled),
`flat_presets`, `flat_presets_sel` (the Overworld string in the field), `flat_presets_last` (scrolled, Redstone Ready): `screens.py all`
0.000 % each (`SceneShot` keys `flatgui=` / `flatscroll=`; `flatdump=` writes the original's `presets.txt` and the `settings.txt` of
11 option strings, now unit tests in `flat.rs`). Bonus chest: `BonusProbe` (a dedicated server with `enableBonusChest(true)`), suites
`worldbonus{42,3,53,7,10,18,25,flat,large}`: every saved chunk (chest block entity with its 10 loot picks, torches, light) identical, `World.random`
and level.dat identical (`oracle_bonus.rs`).

**Not ported / open.** Add Layer / Edit Layer do nothing in vanilla either. The dedicated server has no bonus chest option (only the
integrated server's `enableBonusChest`). The retry loop is covered: seeds 3 (2 tries), 25 (4), 18 (7) and 10 (ten failed tries, no chest).
