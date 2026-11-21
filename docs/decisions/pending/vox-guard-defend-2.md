# vox-guard-defend-2: creepers, craters, infested houses (overhaul on only; off = vanilla)

User decisions of 2026-11-21 are in `docs/extensions/villagers/GUARDS-DESIGN.md` section 11. No setting; code in `world/vox/menace.rs`, hooks marked `VOX-GUARD-DEFEND-2`.

- **D1, creepers.** Only a guard with a bow kit (`flag::ARCHER`) takes a creeper as a target (`track_can_target`, `vox_guard_cands`; share 2 archers, 0 swordsmen); the bow is used at any distance up to 20 with a line of sight, never the sword
  (`vox_bow_now`). A guard within 6.5 blocks of any creeper (9 when its fuse burns) walks away from it (`vox_tactics_move` hook in both attack goals; `vox_guard_pick` for a guard with no target), 8 directions x 3 steps, a
  standable cell at least 2.5 further out. A villager flees a creeper that hisses or hunts a villager (the zombie flee goal, range 8). Sappers of a siege count as creepers for all of this (an archer may shoot one: it is a good thing).
- **D2, crater record.** A creeper blowing within 16 of a village with one of its guards within 24 records the blocks the vanilla blast destroys (`explosion_damage_blocks` hook), into the existing damage ledger as `Cause::Blast`:
  same caps (48 per event / 192), no item drop for a recorded block, containers drop their contents and come back empty, protected blocks never, upper door halves not (their lower half is). "Village structure" = within 9
  blocks (horizontal) / 10 (vertical) of a registered door of the village: houses, their yard and floor, nearby walls; a player's build farther out is vanilla (destroyed, never rebuilt). Chosen because the record has no owner data.
  Repairs cost no materials (the existing machinery's rule), 16 blocks per mason per day. Needs `village_life` and `guards`.
  A shot creeper does not explode in 1.6.4, so "shot and blows up" has no case apart from the fuse running out.
- **D3, hostile in a house.** Infested = monster (not an enderman) within 4.5 blocks of the point 2.5 inside a village door, or 2.5 of the door. Villagers' picks into the house (3 blocks around that point + 5.5) go to the bell,
  `StayIndoors` skips the door, the guards get an alert at the monster every 100 ticks and the house's monsters count as at a child for the choice. A villager already inside gets the bell as its pick (it comes out when it can); the zombie flee goal still runs first. A flee that runs for the door was tried (villagers shut in with a zombie) and dropped: a closed door made the paths stop at it and villagers died in the doorway, no better than the vanilla corner flight.
- **Cost**: one box query per loaded village every 10 ticks, and a `vox_pick` wrapper that checks an empty list. Nothing runs for a village without creepers or infested houses.
- **A/B switch**: `rt.menace.off` (tests only, env `DEFEND_OFF=1` in the report tests) makes every rule above behave as before.
- **Measured** (5 seeds, villagers / guards dead, rules off -> on; `voxdefend_report_*`, `DEFEND_OFF=1` for off): night 0/0 -> 0/0; siege 0/0 -> 0/0; complex (guards 30-50 blocks out on their rounds, a zombie spawned in a house that
  3 villagers are in) 7/1 -> 6/0; creeper (3 hunting creepers + zombies) 0/3 -> 0/0 (creepers: 10 shot, 2 blew up; off: 10 blew up); house (zombie in the house the villagers sleep in) 0/0 -> 0/0 (one run had 1: noise).
  The 5-6 complex deaths left are the villagers already inside the house when its zombie spawns at t0: the nearest free guards are 33+ blocks away and arrive at t180, the zombie needs 140 ticks for one villager.
- Town bench (oracle, mean instructions per tick, before -> after, 8 phases x 2 layouts): +0.06 .. +0.16 % (about 4k instr), the no-VOX rows -0.2 .. -0.3 % (noise).
