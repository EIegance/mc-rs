# VOX WP-D (network and client) - decisions

- **No spec for the seams with WP-A/C:** the villager's overhaul state is `VillagerState.vox: Option<Box<VoxVillager>>` (added here, `None` with VOX off); metadata index 17
  (`view::pack_meta`) is sent only for a villager that has it, and registered late (`synced.add(17, 2)`) when the state appears after the tracker registered the entity.
  If WP-C names the field differently, rename it in `tracker.rs`, `world/vox_view.rs` and `scene_entities.rs`; nothing else reads it.
- **Village link:** the Ledger UI and the Needs village block find a villager's `VoxVillage` by the nearest Ledger within 96 blocks (`world/vox_view.rs`); WP-C's `VoxId`
  match should replace `vox_village_near`. A village without a Ledger has no Ledger UI (and happiness 255 = "no village" in Needs). Mourning `until` is read as a world time in ticks.
- **Hints:** the dawn job stores only `need_bits`; the server derives a default hint per need (`vox_net::default_hint`). WP-C can store richer hints (numbers, `have/want`) later.
- **Permissions (`vox_ext/ledger.rs`):** Kings edit, anyone views. Join: anyone (first claimer becomes King), a King can switch the village invite-only (new `VoxVillage.invite_only`,
  `EDIT_INVITE_ONLY`); a stranger cannot join an invite-only village. Leave: any member; the last King cannot leave or be removed. Kingdom by name: a new name makes the kingdom
  (the sender its King); an existing kingdom takes a village only from a King of that kingdom (so nobody walks into someone's empire). Edits need the player within 48 blocks of the Ledger.
- **Protocol additions (COMPAT 27 -> 28):** `VillageInfo.invite_only`, edit ops 7 (invite-only) and 8 (leave), kind 6 `Inspect` (the Ledger asks for one villager's needs).
- **Consul:** with the channel a right click on the Consul opens the Ledger UI instead of a trader window; the Ledger block (`BlockUse::OpenLedger`) does the same. A client without
  the channel gets the ordinary (empty) trader window.
- **Trading screen:** drawn with flat fills in vanilla colours (no new texture); tabs Trades / Needs / Village replace the offer list; click on an offer = `trade_select` + Pick.
  Needs of the unemployed show "Needs a workstation" (RoleBasic is applicable to them).
- **Textures:** index 16 stays the 1.6.4 family, so the old five looks stay and the new professions share their family's texture; no modern placeholder art was added. The guard is drawn
  as the zombie villager (model, armour and weapon of that renderer) with the zombie villager texture until user art exists.
- **Sleeping:** a villager with `flag::SLEEPING_NOW` is drawn lying on its side (the dying mob's roll); WP-C must place it at the bed and set the flag.
- **Not done:** village name shown on entering and on maps; persistence of Ledger edits is WP-C's `mcrs_villages.dat` (the edit changes `World.vox` in memory only).
