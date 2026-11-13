# Parity reading audit: combat, damage, potions, food, XP, enchanting (2026-11-11, read-only)

Scope: the Rust server (`crates/mc-core/src/world/`, `enchant.rs`, `anvil.rs`, `potion.rs`, `menu.rs`) against
`reference/src/server` with every extension off. No cargo, no oracle run; every item below needs a probe before any fix
(parity lane, `docs/ref/PARITY.md`).

## Coverage found (`oracle/suites/world*.json`)
- Covered: anvil (`anvil`, `anvil2`, `anvilhelm`, `anvilmobs`), bows and arrows (`bow`, `bowench`, `arrowlone`, `arrowmobs`,
  `arrownoshoot`, `arrowveh`, `dragonarrow`), enchanting table (`enchant`, `enchmine`), protection (`protect`, `protect2`,
  `armortag`), thorns (`np9thorns`, `np10thorns*`, `thornskill`, `thornsmm`, `thornsmob`, `pvpthorns`), pvp (`pvp*`), potions
  (`potions`, `splash`), deaths (`deaths1-3`, `leftdeath`, `portaldeath`), falls (`npfall`, `boatfall*`), wolves (`wolfbite`,
  `wolfkinds`, `wolfmobs`, `wolfwalk`, `leftwolf`), XP bottle (`xpbottle`), spawn protection (`spawnprot*`).
- Thin or none: a player punching a non-living target (boat, minecart, painting, item frame, fireball) with a tamed wolf
  around; `doMobLoot false` with a player death; dispensed fire charges; NBT-invulnerable mobs; starvation / regeneration
  over long runs; furnace XP fractions.

## Suspected mismatches (ranked)

| # | Rust | Java | What differs | How a player notices | Conf. | Probe scenario |
|---|------|------|--------------|----------------------|-------|----------------|
| 1 | `combat.rs:706` (vehicle), `nether_mobs.rs:806` (fireball), `the_end.rs:340` (crystal), `dragon.rs:663` (part); consumer `targets.rs:273` -> `targets.rs:110,132` | `PlayerEntity.attack` -> `LivingEntity.setLastAttackedMob(entity)`: a non-`LivingEntity` target stores **null** (time still updated); `OwnerHurtGoal.canStart` then gets `canTarget(null)` = false | Rust stores the boat / minecart / fireball id as `last_attacked_mob`. A tamed wolf's `OwnerHurt` goal reads it: `entity_alive` is true for a boat that survived the punch, then `target_body(..).expect("an alive target has a body")` **panics** (non-living has no body). Also the previous living target is not cleared as in Java. | Server crash when the owner of a tamed wolf (online, wolf loaded) punches a boat or minecart once (or deflects a ghast fireball). | high (code) | Dedicated server, tamed wolf standing next to its owner, a boat and a minecart on the ground; owner punches the boat once, waits 10 ticks, punches the cart, then hits a zombie and the boat again: record wolf target / metadata per tick. |
| 2 | `hazards.rs:375-387` `player_death_xp` | `LivingEntity.tickPostDeath`: `!isMultiplayer && (playerHitTimer > 0 \|\| shouldDropXp()) && !isBaby() && gameRules.getBoolean("doMobLoot")`, then `PlayerEntity.getXpDrop` | The dead player's orbs ignore `doMobLoot`; Java drops none with `doMobLoot false` (`keepInventory` is checked by both). | With `/gamerule doMobLoot false` a dying player still drops XP orbs in Rust only. | high (code) | Player at level 10, `doMobLoot false`, `/kill`; capture 25 ticks of spawned entities (variant with `doMobLoot true` as control). |
| 3 | `mobs.rs:536-545` (wolf halving `!a.player && a.living`), attacker built at `nether_mobs.rs:617` | `WolfEntity.takeDamage`: `attacker != null && !(attacker instanceof PlayerEntity) && !(attacker instanceof ArrowEntity)` halves `(amount + 1) / 2` | A shooterless fireball (dispenser fire charge) is its own attacker (`DamageSource.fireball(f, null)` = `ProjectileDamageSource("onFire", f, f)`): not living, not a player, not an arrow, so Java halves; Rust's `a.living` test skips the halving. | A wolf hit by a dispensed fire charge takes 5 in Rust, 3 in Java (wolf health, death sooner). | med-high (code) | Dispenser with fire charges facing a pen with an untamed and a tamed wolf, redstone pulse; record wolf health (data 18) and status per tick. |
| 4 | `hanging.rs:143-147` `player_attack_hanging` (reached from `combat.rs:52`) | `PlayerEntity.attack` on a `DecorationEntity` (`canBePunched` true): only when attack damage `> 0`; after a successful `takeDamage`: sprint knockback (`velocity *= 0.6`, `setSprinting(false)`), overkill achievement, `setLastAttackedMob(null)`; always `addFatigue(0.3F)` | Rust breaks the painting / frame directly: no `dmg > 0` gate (Weakness II bare-handed: attack damage 0, Java does not break it), no sprint stop, no exhaustion 0.3, no last-attack time. | Sprint-punching a painting keeps the sprint in Rust; hunger drains slightly slower; Weakness II fists still break paintings. | med (code) | Player sprinting into a painting and an item frame, punch each; variant with Weakness amplifier 1 and an empty hand; record player metadata (sprint flag), exhaustion via food packets, entity removal. |
| 5 | `mobs.rs:514-557` `living_take_damage_from`, `golems.rs:290-317`, `combat.rs:101-142` | `LivingEntity.takeDamage` / `applyDamage`, `AnimalEntity`, `MonsterEntity`, `WolfEntity`, `BatEntity.takeDamage` all start with `if (isInvulnerable()) return false` | Mobs and bats never check `EntityBase::invulnerable` (read from the `Invulnerable` NBT tag, `entity_nbt.rs:797`); only players, hanging entities, vehicles, crystals do. An NBT-invulnerable mob is hurt, knocked back and killed in Rust. | Mobs from a world or spawner with `Invulnerable:1` die in Rust, are immortal in Java. | med (code), low impact | Spawner / saved chunk with a zombie and a cow tagged `Invulnerable:1`; player hits each, lava and a fall below; record health and status. |
| 6 | `combat.rs:127-140` | `HorseBaseEntity.takeDamage`: `rider.equals(attacker) ? false : super.takeDamage` (AnimalEntity's reset comes after) | Rust resets the flee cooldown (60) and `in_love` (0) before the rider check, so a rider punching its own horse clears the horse's love in Rust only (`golems.rs:303-310` has the right order). | Breeding a ridden horse: the rider's punch cancels the love hearts in Rust only. | high (code), low impact | Player riding a tamed horse fed a golden apple (in love), punches the horse (inside its box); record entity event 18 / love state per tick. |
| 7 | `mining.rs:2272-2283` `player_take_damage` | `LivingEntity.takeDamage`: `else if (attacker instanceof WolfEntity && isTamed()) { playerHitTimer = 100; attackingPlayer = null; }` | Missing for a player victim: a tamed wolf's bite does not clear `attacking_player` nor set the 100-tick timer. | Only the kill credit of a later death (`getLastAttacker` falls back to `attackingPlayer`): nearly invisible. | med (code), low impact | Pvp on: player A hits B, A's tamed wolf then bites B, B dies to a fall; record the death message / kill score. |

## Read and found matching
- `PlayerEntity.attack` (`combat.rs:48-248`): attribute damage, enchantment extra by mob type (first `ench` entry per id,
  `getShort`), knockback + sprint, crit conditions (fall, ground, climbing, water, blindness, vehicle, living), fire aspect
  pre-ignite / extinguish, `takeDamage`, animations 6 / 7, overkill at 18, thorns on the attacker's Random, `ItemStack.attack`
  wear (sword 1, tools 2, saddle), damage-dealt stat `Math.round(x * 10)`, fatigue 0.3; dragon parts and crystals separately.
- Damage sources: bypass-armour set, exhaustion 0 for those, fire / projectile / explosive / fall flags, difficulty scaling
  only for `EntityDamageSource` with a living non-player source (projectiles, indirect magic and player explosions not scaled).
- `ServerPlayerEntity` / `PlayerEntity` / `LivingEntity.takeDamage` for players and mobs: spawn protection (dedicated + pvp
  falls), `canAttack` (pvp, teams), sleep wake-up, zero-damage return, damage-taken stat before the window, fire
  resistance, falling-block helmet wear `(int)(a * 4 + r * a * 2)` and `* 0.75`, invulnerability window `> 10` with the
  difference, `markDamaged` draw, swing direction / knockback with `Math.random`, hurt / death sounds (player's excluded).
- `applyDamage`: sword block `(1 + d) * 0.5`, armour `(25 - prot) / 25` with `damageArmor(max(d / 4, 1))`, resistance,
  `modifyProtection` (cap 25, `(p + 1) >> 1 + RANDOM.nextInt((p >> 1) + 1)`, cap 20), `getExtraProtection` floats,
  absorption, witch magic `0.15` / self 0, zombie +2 armour capped 20.
- Thorns (`applyDamageWildcard`: highest level over the equipment, held item included for mobs; `0.15 * level`; damage draw
  before `takeDamage`; wear 3 / 1, unbreaking with the armour 0.6 skip); `MonsterEntity.tryDamage` order.
- Fall damage (jump boost, `ceil(d - 3 - boost)`, sounds, step sound block at `y - 0.2 - eye`, `CM_FALLEN`), creeper fuse.
- Potions: recipe tables, duration / amplifier formulas and multipliers, splash `* 0.75 + 0.5`, `shouldApply` shifts,
  `apply` (regen, poison > 1, wither, hunger, saturation, instant `6 << a` / `4 << a`, undead inversion), splash box 4/2/4,
  `1 - sqrt(d) / 4`, hit entity 1.0, `> 20` ticks, instant incl. saturation, `combine`, Strength 1.3 / Weakness -0.5 /
  Health Boost / Absorption modifiers, `tickStatusEffects` swirl draws.
- Food: `HungerManager` (tick, `add`, cap 40, starvation thresholds by difficulty), peaceful regen `ticks % 20 * 12`, food
  table and eat effects, golden apples, stew, milk, drinking; exhaustion sources (server jump 0.2, mining 0.025, swim, walk).
- XP: `increaseXp`, `addXp` sound gate, `getNextLevelExperience`, orb pickup cooldown / sound, `roundSize`, mob
  `getXpDrop`, furnace XP map (coal 0.1 overwrites charcoal 0.15) and the `Math.random` fraction.
- Enchanting table: bookshelf ring, `getRequiredXpLevel`, `getEnchantmentEntries` (Java 8 HashMap bucket order),
  weights, min / max XP of all 22, compatibility, book picks one, `isEnchantable`.
- Anvil `updateResult` (all branches, weight switch fall-through, rename costs, prior-work penalty, 39 / 40 caps), result
  slot 0.12 wear, falling anvil damage and break chance.
- Bows / arrows: `stopUsing` power, crit at 1.0, power / punch / flame, Infinity, arrow damage `ceil(|v| * dmg)` and crit
  draw, bounce, skeleton `doRangedAttack`.
- Extension leaks with switches off: `enchantments_all` (fishing / illumination rows only when on), `bp_stat`,
  `ench_ext`, `ArrowMomentum`, DMD multipliers (skipped at 1.0) - none found active.
