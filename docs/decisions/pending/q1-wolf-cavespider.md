## D-pending: Q1 - a wolf biting any mob, a cave spider poisoning mobs

**What.** Two playtest crashes: `a wolf biting a Zombie / CaveSpider is not ported` (pets.rs) and `a cave spider poisoning a mob
is not ported` (combat.rs).
- `WolfEntity.tryDamage` is `target.takeDamage(DamageSource.mob(this), tamed ? 4 : 2)` for every target: `wolf_try_damage` now
  hands the player to `player_take_damage` and everything else to `mob_deal_damage` (the same dispatch the iron golem and the
  monsters use: every `PathMob` kind through `pathmob_take_damage_src`, bats, minecarts, boats ...).
- `WolfEntity.shouldAttack` is completed: a ghast is never attacked (as a creeper), a tame horse is not attacked, a wild one is
  (the `Horse` panic is gone).
- `LivingEntity.takeDamage`: `attacker instanceof WolfEntity && isTamed()` sets `playerHitTimer = 100` and `attackingPlayer = null`
  (loot, rare drops and experience for a mob a tame wolf kills, without a player to credit). Looked up by the attacker id.
- `CaveSpiderEntity.tryDamage` on a `PathMob` victim: after the damage and the thorns roll, poison (7 s normal / 15 s hard, none
  on easy) through `mob_add_effect`. `SpiderEntity.canHaveStatusEffect` (no poison for spiders) is added to `mob_add_effect`; the
  undead rule was there already. The poison ticks (`mob_tick_effects`: 1 damage, never below 1 health) and the synced colour were
  ported earlier.

- Fire Aspect (player attack, the last `fire aspect is not ported`): `PlayerEntity.attack` sets a target that is not `isOnFire()`
  alight for 1 s before the blow, `setOnFireFor(level * 4)` when the blow lands, else `extinguish()`. `isOnFire` is virtual:
  a blaze answers `isFireActive()` (its charging flag; seen in the golden as `Fire` -1 vs 0), a magma cube `false`, the rest
  `!immuneToFire && (timer > 0 || flag)`. A monster's own fire aspect (`MonsterEntity.tryDamage`) stays unported (only commands
  can arm a mob).

**Why.** Reachable in survival: any owner-hurt-target fight, a monster hurt by a wolf retaliating, a wolf hurt by a cave spider.

**Evidence.** `oracle_wolfmobs` (ScenarioWolfmobs): a tame wolf vs zombie, skeleton, cave spider, creeper (never attacked); cave
spiders with the old AI's walk target set to a pig, a zombie (immune), a villager (normal) and a pig (hard) in sealed cells.
`oracle_wolfkinds` (ScenarioWolfkinds): the owner hits one mob of 13 kinds in turn (bites seen on blaze, enderman, iron golem,
mooshroom, ocelot, silverfish, spider, villager, witch, pigman). `oracle_fireaspect` (ScenarioFireaspect): 9 kinds, three blows each.
Left unported (panics, reachable with Thorns armour on hard difficulty): a zombie / zombie pigman hurt by a player's thorns
(`monster_try_damage` has no `MobBase` to call the reinforcements / pigman anger with).
Vanilla facts the probes showed: the spiders use the old AI (`walkTarget`, not `setAttackTarget`), so a cave spider only
bites what it is hurt by or what is its walk target.

**Alternatives.** Keeping one branch per victim kind (the previous code) - rejected, it duplicates `pathmob_take_damage_src`.
