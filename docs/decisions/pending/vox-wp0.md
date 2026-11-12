# VOX WP-0 (skeleton) - decisions

- **Page:** `PageId::Villagers` is a hub page of its own ("Villagers..."), not a child of Gameplay: Gameplay is full at 12 controls and navs
  (`the_bedrock_switch...` test pins it). In the game the five rows are the category "Villagers" of the big Gameplay page, so the user sees
  Gameplay > Villagers as planned. The Server Manager shows them in its Gameplay category.
- **Switch keys:** `villager_overhaul` / `villager-overhaul` (master), `vox_levels`, `vox_economy`, `vox_happiness`, `vox_guards`, all default on,
  NextWorld, `.needs("villager_overhaul")`. The four part switches are `VoxConfig.parts` (not file keys); the file is read only while the master is on.
- **`villagers.properties`:** 162 keys (every number of plan section 1 that was a number), generated from one table into
  `mc_core::vox_ext::config` (loader, typed fields named after the key: `levels.days.2` -> `levels_days_2`) and `mc_settings::ext_vox` (schema,
  comments). `crates/mc-server/tests/ext_schema.rs` pins both. Alpha-2 numbers (bandits, cleric magic, clothing) are not in the file yet.
- **Master default ON** per the plan's assumed answers: the server and single player pass `Some(VoxConfig)` to `HostConfig.villagers`; every test
  config keeps `villagers: None`, so oracle and old tests stay vanilla. `World.vox` is `Some` only through `Server::set_villager_overhaul`.
- **Block ids 206-217:** constants in `mc-backports/src/ids.rs` (+ `VOX_BLOCKS` range); NOT in `BLOCKS` yet (WP-B adds the rows).
- **COMPAT not bumped:** the plan makes WP-D bump it (27 -> 28) once at alpha 1, when the channel and the blocks go live; WP-0 adds only the codec and
  constants, which no packet carries yet.
- **Channel:** `MCRS|Vox` slots carry the vanilla gzip NBT tag bytes (`[i16 len][bytes]`) so enchanted-book results fit; hint codes 0-13 are a
  starter table in `vox_channel::hint` (WP-A/C append).
- ExtSpec order: `villager-overhaul` is last in `ext_files::SPECS` (after mob-difficulty); schema pages are always listed by the Server Manager.
- **Consul (plan section 6):** `Prof::Consul` has id **17** (16 stays free for the alpha-2 bandit of 1.14); workstation `TOWN_HALL` = block id **218** (VOX_BLOCKS is 206..=218); family 5 (any unemployed villager may claim it). `VoxVillage` gained `name`, `governors`, `town_hall: Option<BlockPos>`. `MCRS|Vox` gained kinds 4 VillageInfo (S2C, with the villager list rows) and 5 VillageEdit (C2S: rename / add / remove governor); names are limited to 64 bytes.
- **Ledger / kings / kingdoms (plan 6.1, supersedes the governors above):** block 218 is `LEDGER` (was TOWN_HALL). `VoxVillage { name, kingdom: Option<KingdomId>, kings, members, ledger: Option<BlockPos> }` and `Kingdom { id, name, kings }` (`VoxWorld.kingdoms`; versioned with `mcrs_villages.dat` V). Config `price.stranger-fee` = 0.5 (+50 % for non-members). `VillageInfo` carries role (stranger / member / king), kingdom name, kings, members, ledger; `VillageEdit` ops: rename, add/remove King, add/remove member, join, set kingdom.
- **Workstations (plan 7):** armorer -> KILN (208, was blast furnace), butcher -> BUTCHER_BLOCK (209, was smoker), librarian -> the enchanting table (116, the lectern id 213 is left unused), mason -> stonecutter (200). Other ids unchanged (barrel 207 is a working container, WP-B).
