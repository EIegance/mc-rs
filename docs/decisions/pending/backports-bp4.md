# Backports BP-4 (Statistics): choices made

Spec: `docs/extensions/backports/PLAN.md` item 16. Code: `mc-core/src/bp_ext/stats.rs` (ids, the custom counters), `mc-core/src/world/bp_stats.rs` (`World::bp_stat`),
the hooks in `world/{players,mining,mobs,hazards,block_use,brewing,beds,vehicles}.rs`, `mc-server/src/{interact,menu_net}.rs`, `client/src/{modern_stats,client_stats}.rs`.
Switch: `bp_more_stats` (Gameplay, launcher-only, default on, bit 8 of `MCRS|Ext` v2). `modern_stats_screen` now defaults to **on** (plan 2.2).

- **Storage is the client's, as in 1.6.4.** The server counts nothing itself: the world reports `EntityEvent::Stat`, the server sends packet 200, the client adds it to its
  record (`stats_<user>.dat` or the per-world file). New ids live in `BASE = 0x0B00_0000` in blocks of 4096 (picked up, dropped, killed, killed by, custom, mined-any), so a vanilla
  key is never touched and a world played with the switch off has no key of the range. No new packet or channel.
- **Counters the client keeps itself** (like minutes played): sneak time, time since death, time since rest, distance sprinted / crouched / by horse. A packet 200 for them is
  ignored; the two timers are restarted by the server with the amount `i32::MIN` (`RESET`), which the client turns into "back to 0" in the world's record only (not the profile aggregate,
  which therefore sums them as plain play time).
- **Walking is split like modern.** With the switch on, sprinting metres go to "sprinted", sneaking metres to "crouched" and only the rest to "walked"; 1.6.4 counts all of it as walked.
  The fatigue the metres add is unchanged.
- **Mined, every block**: a second counter (`MINED_ANY + block`) beside the vanilla one, because the vanilla table skips crops, fire and the like and merges grass into dirt. The Blocks tab shows
  `max(new, vanilla own)` so a world with older counts still shows them. Counted where the vanilla mined statistic is (a survival player's harvest, not creative).
- **Picked up**: the items that went into the inventory. 1.6.4's `addItem` answers false when its last round added nothing, even after an earlier round filled a stack (so the vanilla
  pickup sound, packet and achievement are skipped); the items are in the inventory all the same and count. **Dropped**: Q and a click outside a menu (the vanilla "items dropped" counter's
  places); the inventory spilling at death is not a drop.
- **Killed / killed by**: by `Entities.getId` (`LivingBase.mob_type`, set where a mob is made; 0 is a player). Killed: where `mobKills` / `playerKills` count. Killed by: the dying player's
  last attacker (the shooter for an arrow), mobs and players only; fall, fire, void have no entry.
- **Damage**: dealt / taken are the 1.6.4 counters. New: absorbed (the absorption hearts), resisted (armour, protection enchantments, resistance effect) and **blocked with a sword**
  (1.6.4 has sword blocking, not shields; "Damage Blocked with Sword" in the General tab). All in tenths like the vanilla damage counters.
- **Interactions** are counted when the window opens / the use succeeds (cake only when a slice is eaten, a pot only when the plant goes in, a cauldron only when it changes). A trapped chest
  counts both "chests opened" and "trapped chests triggered". The hopper minecart and horse windows are not counted. Villagers: "talked" on opening the trade window, "traded" per completed trade.
  Items enchanted: a paid enchanting-table button (also in creative). Note blocks: "tuned" by a right click, "played" by a punch (not by redstone). Records: inserting one into a jukebox.
- **Not done**: shield / bell / raid / beehive / campfire / smithing counters and walking on or under water (1.6.4 has no such blocks or the mode is not separate); "damage dealt/taken absorbed by
  shield". Hopper and dropper counters read "searched", as in modern Java.
- **Screen**: with the switch on in force (the client knows it from the announcement, `bp_ext::render`), four tabs General / Blocks / Items / Mobs; Blocks lists every block with a count
  (blocks without an item of their own - bed, door, crops, sign - show with the item that stands for them), Items lists the rest; columns Mined / Crafted / Used / Picked Up / Dropped
  and Broken / Crafted / Used / Picked Up / Dropped. The two new column icons are a hopper and a dropper item (the 1.6.4 stats sheet has none; the modern sprites are not extracted). Mobs lists the
  mob types with a kill or a death. With the switch off the screen is the three-tab one it was.
- **Scenes**: `screens.py` runs every scene with `MC_OPT_MODERN_STATS_SCREEN=off` now that the screen is on by default; the `xui_stats_modern_*` and the parity scene set it on.
- No screenshot was taken (nothing is built on the PC).
