# Backports BP-1 (Fixes): choices made

Spec: `docs/extensions/backports/PLAN.md` section 5 "Fixes" and the user answers (13: named tamed horses too). Code: `mc-core/src/bp_ext/`
(`ghast`, `mushroom`, `tools`, `pets`), `World::backports` (default none), `client/src/backport.rs`.

- **Plumbing**: `World.backports` is set by `Server::set_backports` (from `HostConfig.backports`: the client's `bp_*` rows for single player, the
  `bp-*` keys of `server.properties` for the dedicated server; an absent key is on, the file does not gain it). Clients take the set the server
  announces. `MCRS|Ext` VERSION 2 is `[2][u8 flags][u32 BE backport bits]` (the plan said `[2][u32]`; the u8 keeps `modern-trapdoors` where it was). A server
  with no backport bit on sends VERSION 1 or nothing, byte for byte as before.
- **Mushrooms**: the item 99/100 has subtypes only while a process-wide switch is on (`bp_ext::mushroom::set_subtypes`: the server at start, a client from the
  announcement, cleared when joining a network server), because the stack/merge code reads `item::by_id(..).has_custom_data` without a world. Stack
  damage 14 = cap, 15 = stem; silk touch on meta 10/15 gives 15, any other 14. The pores-only item (damage 0) is unchanged. No neighbour pores (plan).
- **Ender chest**: the server sends the sound keys `bp.enderchest.open/close` (same draws); a client without the files plays `random.chestopen/closed`
  (manifest fallback). A vanilla client is silent for them (our server and client only).
- **Witch**: client only; the engine looks `mob.witch.*` up in `vendor-private/backports/sound` while `bp_witch_sounds` is on (read when a witch sound plays,
  so live). No files: silent as in 1.6.4. The backports folder is found from `MC_BACKPORTS`, the jar's `vendor-private/backports`, the game dir, the cwd.
  Textures from the folder are not wired yet (no texture in this slice needs it).
- **Hoe**: leaves 18, sponge 19 (wet sponge is its meta 1), hay 170 only (1.6.4 has no nether wart block / shroomlight). Wood 2 / stone 4 / iron 6 / diamond
  8 / gold 12; one durability per block with hardness above 0 (any block, as modern). Adventure mode counts the new speeds as "mines faster than 1".
- **Axe on ladders**: the axe tier's speed; `canMineBlock` stays false for the ladder (no tool needed), so it drops as before.
- **Pet deaths**: 1.6.4 mobs have no combat tracker, so the wording comes from the killing blow only: attacker (mob, player, arrow, fireball/explosion with
  attacker) or fire / fall / drown / explosion / void / falling block, else `death.attack.generic`. Fall assists (`death.fell.*`) and renamed weapons are not
  done. The owner gets it as a system chat line when online (by name, any case); an unnamed pet, an untamed one or one without an owner says nothing.
