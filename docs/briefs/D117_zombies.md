First read `.claude/agents/porter.md` and follow it: it is your role definition.
You work in a fresh git worktree: first `python -I tools/scripts/worktree.py link`, then
`git merge --ff-only main`; never edit files under `U:\Minecraft Rewrite\` itself; commit in your worktree.

# Slice D117: zombies target and attack players; players kill zombies (worldzombieattack)

Vanilla paths below are relative to `reference/src/client/net/minecraft/`. Line numbers are from the decompiled
reference (grep the method name if they drift).

## What exists
- `MobKind::Zombie` is a `PathMob` (`crates/mc-core/src/world/mobs.rs`): `new_animal` builds it (reinforcements
  draw `living.random.next_double() * 0.1f32`, armor 2, attack damage 3, `follow_base` 40, `Navigation::new(40.0)`,
  `can_open_doors`), goals Swim(0), BreakDoor(1), MeleeAttack(2), MeleeAttack(3), MoveTowardsRestriction(4),
  WanderThroughVillageAtNight(5), WanderAround(6), LookAtPlayer 8(7), LookAround(7). `animal_tick` runs
  `zombie_mob_tick_head` (daylight burning, arm swing, brightness) and `animal_server_tick_ai`, which has NO target
  selector: `m.target_selector_ticks += 1` only. `goal_can_start` returns false for `MeleeAttack`
  ("no attack target"); `goal_should_continue` / `goal_start` call `unreachable!` for it.
- Goal machinery: `goal_selector_tick` (`GoalSelector.tick`, every 3rd tick re-check, activation order),
  `goal_can_use` (control bits), `Goal::controls()` in `crates/mc-core/src/entity.rs` (MeleeAttack = 3).
- Navigation (`crates/mc-core/src/world/ai.rs`): `find_path_to_entity`, `nav_move_to_entity` (= `moveTo(entity)`),
  `nav_move_along` (private), `nav_tick`, `look_control_tick`, `move_control_tick`. Every caller passes a constant
  safe-fall distance `3`.
- Damage: `World::living_take_damage_from(.., attacker: Option<Attacker>)` (mobs.rs ~250: window, attacker, status 2,
  markDamaged, knockback `living_knockback`, sounds, `living_die`); `living_die` panics "killing a monster (the
  killEnemy achievement) is not ported" and "a monster's rare drop is not ported"; `living_tick_post_death` drops
  `xp_drop` (5 for monsters) as orbs.
- Players: `World::player_take_damage(p, PlayerDamage, amount)` (`crates/mc-core/src/world/mining.rs` ~385, D102)
  handles only `OutOfWorld` / `Fall` (no attacker, no scaling, no armour, no exhaustion); `player_apply_damage` sends
  the damage-taken stat 2021 from the rest after absorption with an invented `rest < 3.4028235E37` guard (see
  pitfall 9). `spawn_protection_ticks` (60) counts down in `crates/mc-server/src/lib.rs` ~432.
- `crates/mc-core/src/world/combat.rs` `player_attack`: panics "a player attacking a monster is not ported" for
  Zombie / Skeleton / Creeper / Spider.
- `world.difficulty` is 1. `world.day_time` is `WorldData.timeOfDay`; `ambient_darkness` follows it in the world tick
  (worldnight covers that).

## Vanilla to port

### A. The target selector (MobEntity.serverTickAi order: `entity/living/mob/MobEntity.java` 404-432)
`farFromPlayerTicks++`, `checkDespawn`, **`mobVisibilityCache.clear()`**, **`targetSelector.tick()`**,
`goalSelector.tick()`, navigation, mobAiTick, move / look / jump controls. Give `PathMob` a second `GoalSelector`
(`targets`) ticked with the same `GoalSelector.tick` logic (own `ticks` counter, starts 0, same `canUse` rules:
`entity/ai/goal/GoalSelector.java`), plus `attack_target: Option<u64>` (`MobEntity.attackTarget`), `walk_target:
Option<u64>` (`PathFinderMobEntity.walkTarget`) and the visibility cache (two id lists, cleared at the start of
serverTickAi; `canSee` memoises the ray result per id - `MobVisibilityCache.java`). Keep `target_selector_ticks` in
sync (or replace it).
Zombie target goals (`entity/living/mob/monster/ZombieEntity.java` 55-57), all with controls 1:
`(1, Revenge { call_others: true })`, `(2, ActiveTarget { Player, chance 0, check_visibility: true })`,
`(2, ActiveTarget { Villager, chance 0, check_visibility: false })`. Skeleton: `(1, Revenge(false))`,
`(2, ActiveTarget(Player, 0, true))`; creeper: `(1, ActiveTarget(Player, 0, true))`, `(2, Revenge(false))`; animals
none. For skeletons / creepers port `canStart` up to finding a candidate and panic "a skeleton / creeper targeting a
player is not ported" when one would start (their attack, ignition and arrows are not in this slice).

1. `TrackTargetGoal.java` (state: `check_visibility`, `check_can_navigate` (false for every goal here),
   `can_navigate_flag`, `check_can_navigate_cooldown`, `time_without_visibility`):
   - `shouldContinue` (36-58): target null -> false; `!isAlive` (removed or health <= 0; a target no longer in
     `entity_map` counts as not alive) -> false; `mob.squaredDistanceTo(target)` (3D, x/y/z) `> range * range` with
     `range = getFollowRange()` = the FOLLOW_RANGE attribute (`follow_base` + `follow_mods`, double) -> false; if
     `check_visibility`: `cache.canSee(target)` ? `time_without_visibility = 0` : `++time_without_visibility > 60`
     -> false. True.
   - `start` (66-70): the three counters to 0. `stop` (73-75): `mob.setAttackTarget(null)`.
   - `canTarget(target, isPlayer=false)` (77-128): null / self / not alive -> false; `mob.canAttack(class)`
     (`MobEntity.java` 110: not creeper, not ghast: true for players); not tameable; a player with
     `abilities.invulnerable` (creative) -> false; `isValidGoalTarget` (no restriction: true); if
     `check_visibility` and `!cache.canSee(target)` -> false; `check_can_navigate` block (unused here: port it or
     `assert!(!check_can_navigate)`; it would draw `10 + random.nextInt(5)` and run a path search).
2. `ActiveTargetGoal.java` `canStart` (49-63): `chance > 0 && random.nextInt(chance) != 0` (chance 0: NO draw);
   `world.getEntitiesOfType(PlayerEntity.class, mob.shape.grown(range, 4.0, range), filter)` = the players in that
   box in the world's chunk / section list order (`entities_in_box` filtered to `Entity::Player`), each passed
   through `canTarget` (in that order: the visibility cache fills in that order); `Collections.sort` by
   `squaredDistanceTo` (3D) - a STABLE sort, equal distances keep list order; empty -> false; else remember the
   first. `start`: `setAttackTarget(remembered)`, then TrackTargetGoal.start. Villager variant: the port has no
   villagers, so its candidate list is always empty (false, no draw) - say so in a comment.
3. `RevengeGoal.java`: state `last_attacked_time` (0). `canStart`: `mob.getLastAttackedTime() != last_attacked_time
   && canTarget(mob.getAttacker(), false)` (`LivingBase.last_attacked_time`, `LivingBase.attacker`). `start`:
   `setAttackTarget(attacker)`, `last_attacked_time = mob's`, then with `call_others`: every entity of the mob's own
   class (zombies) in `Box(x, y, z, x+1, y+1, z+1).grown(range, 10, range)` other than itself whose attack target is
   null and not on the attacker's team (no teams) gets `setAttackTarget(attacker)` - port it (other zombies are in
   `entity_map`, the ticking one is a clone: skip it by id); then TrackTargetGoal.start.
   Ordering when the player hits a targeting zombie (reached at the first sword hit): on the next 3rd target-selector
   tick the loop visits Revenge (index 0) first -> `canUse` ok, `canStart` true -> queued; then
   ActiveTarget(Player) (active) -> `canUse` false (Revenge, priority 1 <= 2, shares bit 1, is active) ->
   `stop()` = attack target **null**; after the loop Revenge.start sets it to the player again. Only the end value
   is observable, but keep this order.
4. `MobEntity.getSafeFallDistance` (`MobEntity.java` 521-533) - used by `PathFinder` (`PathFinder.java` 164) in
   EVERY path search of a mob: no attack target -> 3; else `var1 = (int)(health - maxHealth * 0.33F)` (float
   arithmetic, then truncation), `var2 = var1 - (3 - difficulty) * 4`, `max(var2, 0) + 3` (health 20 on easy: 8).
   Replace the constant `3` at every mob path-search call site (wander, escape, tempt, breed, follow, melee) with
   this value (creeper's own override is out of scope: assert no creeper has a target).

### B. MeleeAttackGoal (`entity/ai/goal/MeleeAttackGoal.java`), controls 3
Make `Goal::MeleeAttack` carry `target_type: Option<Player | Villager>`, `speed`, `pause_when_idle`,
`attack_cooldown: i32` (0, NOT reset by start/stop), `update_countdown: i32`, `path: Option<Path>`. Zombie:
`(2, Player, 1.0, false)`, `(3, Villager, 1.0, true)`; skeleton `(4, Player, 1.2, false)` (MeleeAttackGoal is added
last, as now); creeper `(4, None, 1.0, false)`.
- `canStart` (38-55): target null / not alive -> false; `target_type` set and not assignable from the target's
  class (a player for a Villager goal) -> false BEFORE any path search; `path = navigation.findPath(target)` =
  `PathNavigation.findPath(Entity)` (`entity/ai/pathing/PathNavigation.java` 92-96): `canUpdatePath` (on ground or
  swimming) else null; `World.findPath(entity, target, followRange (float), ...)` (`world/World.java` 2447: region
  `(int)(range + 16)` around `(floor x, floor(y + 1), floor z)`) to `(target.x, target.shape.minY, target.z)`;
  returns `path != null`. Add a `nav_find_path_entity` that returns the path without moving (the existing
  `find_path_to_entity` with the guard).
- `shouldContinue` (57-69): target null / not alive -> false; `!pause_when_idle` ? `!navigation.isDone()` :
  `isValidGoalTarget(...)` (true).
- `start` (71-75): `navigation.moveAlong(path, speed)` (expose `nav_move_along`), `update_countdown = 0`.
- `stop` (77-80): `navigation.stop()` (path = None).
- `tick` (82-104), in this order: `lookControl.setLookatValues(target, 30, 30)` (`LookControl.java` 21: x,
  `y + getEyeHeight()` - 1.62F for a player -, z); **`(pause_when_idle || cache.canSee(target)) &&
  --update_countdown <= 0`** (short-circuit: no decrement while unseen) -> `update_countdown = 4 +
  mob.random.nextInt(7)` (the zombie's Random) and `navigation.moveTo(target, speed)` (`nav_move_to_entity`);
  `attack_cooldown = max(attack_cooldown - 1, 0)`; `var2 = (double)(width * 2.0F * (width * 2.0F) + target.width)`
  (all f32: 0.6F zombie, 0.6F player, = 2.04F widened); if `!(mob.squaredDistanceTo(target.x, target.shape.minY,
  target.z) > var2)` and `attack_cooldown <= 0`: `attack_cooldown = 20`; held item -> swingArm (a zombie made by
  `Entities.create` holds nothing: panic if it does); `mob.tryDamage(target)` (C).
  The cooldown only counts down while the goal ticks: when the path ends, the goal stops (next selector tick) and
  restarts at a later 3rd tick with a fresh path; all of this is vanilla - port it as is.

### C. The zombie hitting the player
1. `ZombieEntity.tryDamage` (204-211): `hit = MonsterEntity.tryDamage(target)`; then `hit && held item null &&
   isOnFire() (on_fire_timer > 0) && random.nextFloat() < difficulty * 0.3F` -> `target.setOnFireFor(2 *
   difficulty)`. Short-circuit: the draw happens only for a burning zombie that hit; port the draw, panic "a
   burning zombie setting its target on fire is not ported" if it succeeds. (At night the zombie never burns: no
   draw in the scenario.)
2. `MonsterEntity.tryDamage` (`entity/living/mob/monster/MonsterEntity.java` 69-98): damage `(float)` ATTACK_DAMAGE
   (3.0F); `EnchantmentHelper.modifyDamage` / `getKnockbackLevel` on a null held item: 0, no draw (no static Random
   here); `target.takeDamage(DamageSource.mob(zombie), 3.0F)`; if hit: knockback level 0 (nothing), fire aspect 0,
   `ThornsEnchantment.applyDamageWildcard(zombie, player, zombie.random)` (`enchantment/ThornsEnchantment.java`
   44-56): thorns level of the PLAYER's equipment 0 -> `shouldDamageAttacker(0, r)` is false WITHOUT a draw. It does
   NOT call `LivingEntity.tryDamage` (no `setLastAttackedMob`).
3. The target is a player: `ServerPlayerEntity.takeDamage` (`server/entity/living/player/ServerPlayerEntity.java`
   306-331): invulnerable flag; **spawn protection** (`spawnProtectionTicks > 0`, source not the void) -> false
   (the first player's protection runs out at tick 60, the second's at 99 / 100: hits before that are refused with
   no effect at all, but the zombie's cooldown was already set); attacker a zombie (not a player / arrow): on.
   -> `PlayerEntity.takeDamage` (`entity/living/player/PlayerEntity.java` 678-721): isInvulnerable;
   `abilities.invulnerable` -> false; `farFromPlayerTicks = 0`; health <= 0 -> false; (not sleeping);
   `source.isScaledWithDifficulty()` (`EntityDamageSource.java` 34: a living non-player attacker: yes):
   difficulty 0 -> 0, **1 -> `amount / 2.0F + 1.0F` (3 -> 2.5F)**, 2 unchanged, 3 -> `amount * 3.0F / 2.0F`;
   `amount == 0` -> false; **the damage-taken stat 2021 with `Math.round(amount * 10.0F)` here, before
   `LivingEntity.takeDamage`** (so before the invulnerability window and status 2); then `LivingEntity.takeDamage`
   (`entity/living/LivingEntity.java` 583-686) with the attacker: window, `PlayerEntity.applyDamage` (756-774:
   not blocking with a sword - panic if `item_in_use` is a sword; `getDamageAfterArmor` (814-822): `25 -
   armor` (0 armour: `amount * 25 / 25` in f32) and `damageArmor` -> `PlayerInventory.damageArmor` (no armour:
   nothing; armour: panic not ported); effects / protection none; absorption; if the rest != 0:
   **`addFatigue(source.getExhaustion())` = 0.3F for a mob source** (`DamageSource.java` 29; only
   `setBypassesArmor` zeroes it, so the void / fall stay 0) BEFORE `setHealth`; health), `damagedSwingDir = 0`,
   `setAttacker(zombie)` (player's `attacker`, `last_attacked_time`; a zombie is not a player: no hit timer),
   status 2 (trackers + self), `markDamaged` (player's `random.nextDouble()`; velocity packet later), knockback away
   from the zombie (`dx = zombie.x - player.x`, the `Math.random` loop only while `dx² + dz² < 1e-4`, swing
   direction `(float)(atan2(dz, dx) * 180 / (float)PI) - yaw`, `applyKnockback`: the player's
   `random.nextDouble()` against knockback resistance 0, velocity halved, -dx/len * 0.4, +0.4 up capped at 0.4F),
   then the hurt sound `damage.hit` (player's Random pitch, to the others) or, at health <= 0, the death sound and
   `die` (not reached: panic "a player killed by a mob is not ported" - the death message `death.attack.mob` with
   the zombie's name and the zombie's `onKill` are not in this slice).
   Extend `PlayerDamage` with a `Mob { id, x, z }` source (or pass an `Attacker`) and reuse `living_knockback`.
   The zombie ticks as a clone while the player is in `entity_map`: take the player out, damage it, put it back
   (no other code may look the player up meanwhile).
4. The server player then moves by that velocity in its `playerTick` (move packet) and the handler puts it back
   where it was (existing code); `pstate` records the velocity, health and exhaustion bit for bit.

### D. The player hitting the zombie (`combat.rs` `player_attack`)
`PlayerEntity.attack` (842-930) is ported; for a zombie the target's `takeDamage` is:
1. `ZombieEntity.takeDamage` (146-188): `if (!super.takeDamage(...)) return false;` then `var3 = attack target`,
   else the walk target if living, else the source's attacker; **`var3 != null && difficulty >= 3 &&
   random.nextFloat() < reinforcements`** - short-circuit: on easy (1) and normal NO draw. On hard: panic "zombie
   reinforcements are not ported" when `var3 != null` (the draw and the 50-try search with
   `MathHelper.nextInt(random, 7, 40) * MathHelper.nextInt(random, -1, 1)` are not in this slice).
2. `MonsterEntity.takeDamage` (46-66): entity-invulnerable -> false; `LivingEntity.takeDamage` (as ported: window,
   `setAttacker(player)`, `playerHitTimer = 100`, attacking player, status 2, markDamaged, knockback from the
   player, hurt / death sound `mob.zombie.hurt` / `mob.zombie.death`, `die`); if true and the attacker is not its
   rider / vehicle and not itself: `walk_target = attacker`. No flee cooldown, no love (those are AnimalEntity's).
   Damage: iron sword 7 (1 + 6) x (25 - 2) / 25 = 6.44F; the zombie (20) dies at the fourth hit that lands.
3. Death (`LivingEntity.die` 692-725 then status 3): `takeKillScore` (score 0: synced data 18 unchanged, mobs killed
   2023 - ported), **`onKill`: `PlayerEntity.onKill` (1279-1283): victim is a `Monster` -> the killEnemy
   achievement = stat id 5242880 + 13 = 5242893, amount 1**, after 2023 and before the drops (replace the panic for
   zombies; skeleton / creeper / spider keep panicking where attacked); drops: `MobEntity.dropItems`
   (`MobEntity.java` 211-223): `random.nextInt(3)` rotten flesh (367) each `dropItem(id, 1)` (ported as
   `Loot::Zombie`); `dropEquipment` (none: no draws); with `playerHitTimer > 0`: `r = random.nextInt(200) - 0`, if
   `r < 5`: `ZombieEntity.dropRareItem` (244-255): `random.nextInt(3)`: 0 iron ingot 265, 1 carrot 391, 2 potato
   392, `dropItem(id, 1)` (same `entity_drop_stack(e, stack, 0.0)` path) - port it for zombies (skeletons keep the
   panic). Experience after 20 death ticks: `MobEntity.getXpDrop` (148-163): 5 plus `1 + nextInt(3)` per equipment
   slot that holds something (none: no draw) -> orbs 3, 1, 1 (ported).
4. Skeleton / creeper / spider attacked by a player: keep "a player attacking a <kind> is not ported".

Pitfalls
1. Two selectors, one AI tick: the target selector runs completely (its starts included) before the goal
   selector, so MeleeAttack's `canStart` sees the target set in the same tick. Both selectors' tick counters start
   at 0 on the mob's first AI tick.
2. `canUse` false means `canStart` is not called: while MeleeAttack (bits 1|2) is active, WanderAround (1),
   LookAtPlayer (2) and LookAround (3) draw nothing; they draw again once it stops. MeleeAttack(Villager) never gets
   past its class check, so it never searches a path.
3. A mob that is not on the ground (first tick after placement, mid-jump) gets no path: `canStart` false.
4. Safe fall distance depends on the attack target and health (A.4): every path search changes once the zombie has
   a target.
5. Easy difficulty: no reinforcement draw, no fire draw (not burning) - the zombie's Random sequence must not get
   extra draws (`estate` compares its seed every tick).
6. Time: 15000 is deep night (ambient darkness 11 from tick 1), far from the village siege's midnight window
   (sky angle 0.5-0.501, about 18000; its `nextInt(10)` on World.random) and from dawn.
7. Spawn protection: the zombie may reach the player before tick 60 - those hits must be refused silently.
8. The player's stat 2021 belongs in `PlayerEntity.takeDamage` with the scaled amount, before the window (pitfall
   9); `Math.round(float)` = `floor(x + 0.5f)`.
9. D102 put the stat in `player_apply_damage` with `rest` and a `rest < 3.4028235E37` condition that is not in the
   1.6.4 code (no such constant anywhere in the reference); for the void / fall cases of D102 it gives the same
   value. Move it to vanilla's place; `oracle_death` must stay identical.
10. `WanderThroughVillageAtNight` / `MoveTowardsRestriction` stay false (no village collection in the port; a
    village near the seed-3 spawn would break this - none is expected; if the golden shows the zombie walking off
    while not attacking, check this first).
11. The zombie hits during the world's entity tick, the player hits during the network tick: the packets of each
    land in their phase (existing ordering: the player's status / sound / stat as events of the zombie's tick; the
    velocity packet from the tracker after the world's entities).

## Probe scenario (`ScenarioZombieattack.java` + `oracle/suites/worldzombieattack.json`, 300 ticks)
Variant name `zombieattack` -> class `oracle.ScenarioZombieattack` (`Scenario.byName` upper-cases only the first
letter). `worldzombies` (seed-42 boot suite) is taken; `worldzombieattack` is free. Suite file:
```json
{"worldzombieattack": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 300 zombieattack", "boot": true,
                       "spawn-animals": "true", "spawn-monsters": "false"}}
```
Difficulty: `SERVER_PROPERTIES` (tools/scripts/oracle.py 227) sets none, so `DedicatedServer` uses its default
`difficulty=1` (easy, `DedicatedServer.java` 207): zombie hits do 3 / 2 + 1 = 2.5. Do not add a difficulty key.
`spawn-monsters` only feeds natural spawning (off by the gamerule); a placed zombie is not removed by it
(`ServerWorld.tickEntity` 492 removes only animals / NPCs).

`before(c)` (keep the zombie's id in a field):
- every tick `standStill(c)` (move packets; at 1 also `doMobSpawning` off).
- `c.i == 1`: `c.world.getData().setTimeOfDay(15000L);` (the same call as ServerProbe's "night"; it runs before tick
  1 and after the first login, so the login's time packet still has the old time; the tick-20 time packet and the
  second login show 15000+).
- `c.i == 2`: `c.p.inventory.items[0] = new net.minecraft.item.ItemStack(267, 1, 0);` (iron sword, selected slot 0)
  then ONE zombie (entity id 54, `Entities.create`, not initialized: no equipment, no loot pickup, no follow bonus)
  about 5 blocks from the player: a local helper like `placeMobs` with the spots `{5,0},{0,5},{-5,0},{0,-5},{4,0},
  {0,4},{-4,0},{0,-4},{6,0},{0,6},{-6,0},{0,-6}`, first spot with `getSurfaceHeight(bx, bz) == floor(p.y)`, at
  `(bx + 0.5, surface, bz + 0.5)` yaw 0, recorded with the same `mob i:54 d:x d:y d:z f:yaw` line (do not edit
  `Scenario.java`).
- the player hits back (`interact(c, zombieId, 1)`: swing + attack) at 90, 92 (inside the zombie's invulnerability
  window: refused), 105, 120, 135 (should kill), 150 (a dead zombie still in the world: `takeDamage` returns false,
  the sword still wears, stats sent).
- second player at 40: default (yes); estates: default (yes).
Check the golden before porting: the zombie walks to the player (estate), hits are refused before 60 and land
after (the player's entity status 2 and `damage.hit` to `sent2`, a velocity packet to the player, its health 20 ->
17.5 ...), the zombie dies by ~135 (status 3, stats 2023 and 5242893), orbs after 20 ticks. If the zombie cannot
reach or see the player from the first spot, reorder the spot list; if it targets the second player, move the
spot. Capture: `python -I tools/scripts/oracle.py -j 4 worldzombieattack` (must print `deterministic`).

## Test
`crates/mc-server/tests/oracle_zombieattack.rs` from `oracle_shear.rs`: `spawn_animals = true`,
`do_mob_spawning = false`, all `clientpkt` records queued up front; at `t == 1` before the tick
`run.server.world.day_time = 15000;` (mirrors `setTimeOfDay` before tick 1; leave `ambient_darkness` to the tick);
at `t == 2` the sword into slot 0 of the first player, then the zombie from the `mob` record (`new_animal(
MobKind::Zombie, ..)`, `set_position_and_angles`, `add_entity_at`); second login at 40 with `clientpkt2`; every tick
`set_identities`, `tick`, `check_world`, `compare_estates`, `compare`, `compare_sent(.."sent2"..)`; plus the
first player's `pstate` check copied from `oracle_fly.rs` (position, velocity, fall distance, on ground, health,
food, saturation, exhaustion - the knockback and the 0.3 exhaustion show there). Assert the zombie died (it is
gone from the world by 160) and print `zombieattack: N packets in 300 ticks identical`. `oracle_death`,
`oracle_attack`, `oracle_spawning` and the boot suites with monsters must stay identical (regression run).

## May panic as not ported
A player killed by a mob (death message with an attacker, the mob's `onKill`); zombie reinforcements (hard
difficulty with a target); a burning zombie setting its target on fire (after the draw); a zombie / skeleton
holding an item when it attacks (swing, enchantments); a player with armour or blocking with a sword when hit;
skeletons and creepers acquiring a target, and a player attacking a skeleton / creeper / spider; a skeleton's rare
drop; zombies breaking doors (as now); `check_can_navigate` target goals (none use it). Villager targets cannot
occur (no villagers in the port: the goals stay inert).

## Files you own
`crates/mc-core/src/world/mobs.rs`, `crates/mc-core/src/entity.rs` (Goal variants, PathMob / MobBase fields),
`crates/mc-core/src/world/ai.rs` (path search without moving, safe-fall parameter), `crates/mc-core/src/world/
combat.rs`, `crates/mc-core/src/world/mining.rs` (player damage with an attacker), `crates/mc-server/src/interact.rs`
if needed, `crates/mc-core/src/entity_nbt.rs` only if a new field must be read / written (it need not be),
new `oracle/java/server-src/oracle/ScenarioZombieattack.java`, new `oracle/suites/worldzombieattack.json`, new
`crates/mc-server/tests/oracle_zombieattack.rs`. Do not touch docs/, `PlayerProbe.java`, `Scenario.java` or the
suite table in `oracle.py`.

Scope: extend freely (e.g. a second zombie in the box to exercise `callOthersForRevenge`, or the player killed by
zombies in a separate scenario - list what you add). Report as porter.md says.
