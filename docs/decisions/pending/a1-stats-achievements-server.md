## D-pending: A1 (part 1) statistics and achievements - the server side (packet 200)

**What.** `ServerPlayerEntity.incrementStat` sends `StatPacket(stat.id, amount)` only for stats that are not `local`; the server stores
nothing. Local (never sent, so only their side effects matter): minutes played, every cm distance (walk / swim / fall / climb / fly /
dive / minecart / boat / pig: their exhaustion is `PlayerEntity.tickNonRidingMovementRelatedStats`, called by `handlePlayerMove`), jumps,
drops, `openInventory`. The achievement parent check (`AchievementStat.parent`) is the CLIENT's (`InputClientPlayerEntity.incrementStat`):
the server always sends (statcraft sends the crafting achievements without any prerequisite). The audit of every `incrementStat` site of
the server jar found four gaps, now ported: onARail (`vehicles.rs`, float `Vec3i.squaredDistanceTo >= 1000000`, sent on every moving
tick; the start is cleared by `PlayerEntity.tick` when `vehicle == null` - `players.rs`), snipeSkeleton (`mobs.rs living_die`: an arrow
source, a player attacker, horizontal squared distance >= 2500, both skeleton types), flyPig (`mobs.rs living_take_fall_damage`: pig,
`distance > 5.0F`, a player rider), and the broken-item statistic of a carrot on a stick (`pig_ride.rs`, both wear sites). Also ported
because the cake needs it: crafting recipe remainders (`menu.rs`: the water, lava and milk buckets leave a bucket - inventory, else the
emptied cell, else dropped).

**Bug-for-bug facts the oracle showed.** A shift-click on a crafting / furnace result sends the crafted stat and the achievement twice
(`onQuickMoved` and `onItemRemoved` both call `checkAchievements`; the second crafted amount is 0). `PlayerEntity.tick` runs only
while the client's move packets match the last teleport, so a player that never answers a dismount keeps its minecart start position.
`mergeBlockStats` removes lava's statistic from `Stats.ALL` but the arrays keep it and it is sent (used lava, 16908299): the table test compares arrays plus `ALL`.

**Call sites (vanilla -> port -> oracle).** `Block.afterMinedByPlayer` + 6 overrides -> `interact.rs mine` / `mining.rs player_after_mined`
-> statmine. `ItemStack.useOn / mineBlock / attack` (used) -> `interact.rs`, `combat.rs:213` -> statmine, statkill, statbreak.
`takeDamageAndBreak` (broken) -> `combat.rs` (attack, shears), `mining.rs` (tools, armour), `projectiles.rs` (bow), `fishing.rs`,
`pig_ride.rs`, `interact.rs` (hoe, flint and steel, TNT) -> statmine, statbreak, statride. `ItemStack.onResult` (crafted) ->
`menu_net.rs crafted_stat` -> statcraft (+ worldtrade). `CraftingResultSlot / FurnaceResultSlot / BrewingStand PotionSlot` ->
`menu.rs` -> statcraft (+ worldpotions). `ItemEntity.onPlayerCollision` (log, leather, diamond, blaze rod) -> `players.rs` -> statkill,
statcreative. `PlayerEntity.attack` (overkill, damage dealt) -> `combat.rs`, `dragon.rs`, `nether_mobs.rs`, `the_end.rs` -> statkill.
`takeKillScore / onKill / die` (mobs / players killed, killEnemy, deaths) -> `mobs.rs`, `hazards.rs`, `mining.rs` -> statkill,
statbreak (a TNT death). Skeleton / pig / ghast / fishing / dimension achievements -> `mobs.rs`, `nether_mobs.rs`, `fishing.rs`,
`dimension.rs` -> statkill, statride, worldportal*, worldfishing. onARail -> statcart. The whole statistic table (`Stats.ALL`
non-local ids and the four per-id arrays after `mergeBlockStats`) is compared with the port's in statcraft at tick 1.
**Not done / for part 2 (the client).** `handleStat` -> `LocalClientPlayerEntity.incrementRemoteStat(Stats.byKey(id), value)` (unknown
id: nothing; local stats ignored); `InputClientPlayerEntity.incrementStat` (achievement: parent null or unlocked, toast if new, then
`stats.increment`); the client's own local stats (walk / jump / drop / minutes, `openInventory`) come from the client's player code, not
the network; the id tables (`interact.rs mined_stat / used_stat / broken_stat`, `menu_net.rs crafted_stat`) could move to mc-core for the
client. Not ported (panics, unchanged): a falling anvil on a helmeted entity (`takeDamageAndBreak`, `anvil.rs`). A 1000-block ride is not
driven for real (2500 ticks): the probe sets the private start position; the real distance arithmetic is exercised by the cart's movement.
**Evidence.** statcraft 320 ticks, statkill 170, statride 700, statcart 120, statmine 1000, statbreak 260, statcreative 150: identical
(captures byte-identical on the GCP and Oracle VMs). 33 mutants (tests/mutants/A1_stats_server*.py): 29 killed; 4 left: flyPig at
`distance >= 5` (the fall's float sum is not exactly 5.0), the snipe's player-attacker filter (every arrow in the probe is a player's;
a dispenser's would be needed), `(60, 2)` for `(60, 3)` (equivalent: the grass merge ran first) and `max_damage > 1` (equivalent).
