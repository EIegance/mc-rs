## D-pending: S2 - difficulty matrix and the dead-state soak (4 fixes, matrix identical)

**What.** New probes: `dead0..3` / `dead2s` / `deadhc` / `deadride2` (ScenarioDead: a survival player killed with a chest open and a bow
drawn, 120 ticks dead while effects, commands, hazards, TNT, lightning, items, mobs, the second player's blows and the dead client's
packets come; a second life with keepInventory teleported into lava), `deaths1..3` (fourteen deaths in a row, each respawned),
`diffmatrix` (one 400-tick script at easy, normal, peaceful, hard: monster blows, poison, creeper, skeleton arrows, zombie + villager,
fire spread, starvation, natural regeneration with `naturalRegeneration` on and off, hard starvation death), `natdiff0/1/3` (night
spawning at peaceful, easy, hard, nothing pinned). Tests `oracle_dead`, `oracle_deaths`, `oracle_diffmatrix`, `oracle_natdiff`.
The real client keeps sending its position while dead; the server ticks a player (tickPlayer) only when such a packet comes and after the
client answered a teleport (`hasMoved`) - the scenarios answer every `/tp` and respawn; `dead2s` is the silent dead client.

**Fixed (bug-for-bug, found by the soak).**
1. `write_player` wrote `generic.maxHealth` with the boosted maximum as the base and no `Modifiers` (Health Boost): base 20 + the
   modifier `potion.healthBoost` now (also knockbackResistance from the living state).
2. A player that left (kicked for "Flying is not enabled" while dead, after its body was removed) was dropped from every tracker
   viewer set; vanilla leaves it there (no removal event: the body is no longer in the entity list) and the trackers go on sending to
   the closed handler, which the departed connection's list shows (an item falling 20 ticks later: velocity + teleport).
3. The move's events (`Entity.move` burn: damage, the damage-taken statistic) were drained at the end of the tick, after the chunk
   packets; vanilla sends them where they happen (`handle_player_move` drains after the move).
4. `LivingEntity.setHealth` marks the watcher entry dirty when the value differs, so a health that went down and came back inside one tick
   (fire damage + the peaceful regeneration, the same tick) is sent all the same: `LivingBase.health_version` + the tracker.
5. A destroyed boat/minecart puts its rider back on it (`rider.startRiding(this)`); the attach packet carried -1 because the vehicle
   (being ticked) is out of the map: the network id is handed over (`vehicle_nid_hint`).
6. The player's own movement in tickPlayer did not see the player in the chunks' lists (plates, string): a stand-in copy, as `player_move`
   already had (a dead body on a pressure plate when its removal falls due presses it before the health packet).

**Matrix (system x difficulty): all identical** (diffmatrix / natdiff / dead*): starvation (easy stops at 10, normal at 1, hard kills),
peaceful regeneration every 20 ticks and the gamerule, hostile removal on peaceful, monster blow scaling, cave spider poison (none /
7 s / 15 s), creeper blast, skeleton arrows, zombie vs villager conversion (never / half / always), fire spread, night spawning with
`initialize` at easy and hard, hardcore (difficulty 3 whatever `/difficulty` says; the respawn request bans and kicks), a dead rider of a
boat, keepInventory, xp, the stats and death messages of 12-14 causes at three difficulties.

**Open / not covered.** Zombie door breaking (needs `initialize` to set `canBreakDoors`), reinforcements (hard, needs a hit by a zombie
with the roll), the lone nether portal pigman roll (1 in 2000 per random tick), spider effects at spawn on hard (covered only if the
spawner hits one), wither skull effect at difficulty (witherbuild covers 0 / 2), drowning, a save + reload while dead (`dead_quit.rs`
covers the quit), bed respawn variants. `getLocalDifficulty` exists in 1.6.4 (chunk inhabited time + moon): ported, used by
`initialize`.

**Evidence.** All the tests above identical; regression 758 passed, 0 failed; CLIPPY OK. Mutants (`tests/mutants/S2_difficulty_dead.py` and `_b`, Oracle VM, 18): 17 killed, 1 survived (the local difficulty factor 1/2 on easy: only a rare equipment roll sees it).
