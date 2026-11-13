# Parity read: enchanting, anvil, brewing, status effects, beacon (2026-11-13, read-only)

Scope: `crates/mc-core/src/{enchant,anvil,potion}.rs`, `world/{effects,potions,brewing,beacon,protection,drops,mining,
monsters,mobs,witch,zombies}.rs`, `entity_nbt.rs` (effects / attributes), `crates/mc-server/src/{respawn,tracker,
dimension,commands/player}.rs`, the client's `potion_gui.rs`, `inventory_screen.rs` (effect panel), `item_render.rs`
(tooltips) against `reference/src/{server,client}` with every extension off. No cargo, no VM, no oracle run.
Earlier reads in the same area (not repeated here): `parity-read-combat.md` (enchanting table, anvil, potions, thorns,
protection, bows), `parity-read-containers.md` (brewing / enchanting / anvil / beacon menus, M1 brewing `removeItem`),
`parity-read-items.md` #5-#7 (malformed potion / `ench` NBT).

## Result in one line
No vanilla divergence a player meets in regular play was found, and no new crash. One finding is an extension-world bug
(tall worlds), the rest are NBT-only edge cases (deferred). The class has 30+ goldens; two probe-only packages close
the gaps that no golden covers yet.

## Coverage found (`oracle/suites/world*.json`)
- enchant, enchmine (silk touch on 18 blocks, fortune III / II on ores, gravel, glowstone, melon, crops, wart, tall
  grass, leaves; efficiency V with the right and the wrong tool), bowench, anvil, anvil2, anvilhelm, anvilmobs, anvilws,
  looting0-3, doloot, nploot, protect / protect2 / armortag, respiration, blastknock, blastzoo, thorns x8, effects
  (food effects, milk, golden apples, absorption, resistance), potions (every drinkable kind, strength / weakness
  modifiers), splash (undead inversion, distance scaling), brewing, brewclick, beacon (1-4 layers, secondary, amp 1,
  sky loss), witch, cavespider, zombiecure, npwither / witherfight / witherinv, xpbottle.
- Not covered: Haste / Mining Fatigue in the server's mining-speed check; amplifiers above 127 (byte wrap in the
  packet and the save) and amplifiers at which the shifts wrap (`/effect ... 255`); a save / reload with Health
  Boost or Absorption running.

## Findings (ranked)

| # | Where | Impact | Repro | Fix | Size |
|---|-------|--------|-------|-----|------|
| E1 | `world/beacon.rs:103` `b.max_y = 256.0` (Java `var4.maxY = world.getHeight()`) | Extension worlds only (TALL bounds `-128..512`, the world upgrade's Tall mode): a beacon built above y 256 has a box from `y - r` to 256, so it reaches only players between `y - r` and 256 (none for a beacon at y 310); a beacon below 256 does not reach players above 256, while vanilla's rule reaches up to the build height. Vanilla bounds unchanged. | Tall world, 1-layer iron pyramid at y 299, beacon at y 300, Speed chosen, player at y 302: no effect. | `b.max_y = self.bounds.max_y as f64` (equals 256.0 for vanilla bounds, so vanilla output is identical). Feature lane, not parity. | XS |
| D1 | `world/effects.rs:174-183` `set_absorption` (player only) | NBT-only: Java `LivingEntity.setAbsorption` (`LivingEntity.java:1486`) works for every living entity, so a mob that loads with an Absorption effect (`ActiveEffects` Id 22) loses `4 * (amp + 1)` absorption when the effect ends. Rust keeps it (the damage path already uses `l.absorption`, `mobs.rs:997`). There is no `/summon` in 1.6.4, so only an edited world has this. | Deferred | Make `set_absorption` clamp-and-store for mobs as well (no `absorption_version` bump). | XS |

Deferred (vanilla crashes too, or only reachable with edited NBT; list only):
- An `ActiveEffects` id outside 1..23: Rust asserts in `should_apply` (`effects.rs:41`), vanilla NPE / AIOOBE in the tick (same crash).
- `ConcurrentModificationException` paths in vanilla `tickStatusEffects` (an effect added from inside `apply`): none
  reachable, because poison, wither and instant damage add no effect.
- Splash potions on the ender dragon (`EnderDragonEntity.takeDamage` only through parts). Not checked; a dragon fight with harming potions is rare.

## Read and found matching (no action)
- `StatusEffect.isReady` (50/25/40 >> amp, Java shift masking via `wrapping_shr`), `apply` for players and mobs
  (heal gate, poison > 1, wither, hunger exhaustion cap 40 and the `invulnerable` gate, saturation `add(amp+1, 1.0)`,
  instant `6 << amp` / `max(4 << amp, 0)`, undead inversion), `StatusEffectInstance.tick` / `combine`,
  `tickStatusEffects` (removal, the `% 600` re-send, `effectsChanged` sync of data 7 / 8 / invisible, the swirl's draws
  incl. the non-short-circuit `&= nextInt(5)`), the client's multiplayer tick (count down only, no removal).
- `addStatusEffect` (`canHaveStatusEffect` undead / spider, the wither's no-op, upgrade = remove + add modifiers),
  modifiers (speed 0.2F / slowness -0.15F op 2, strength 1.3 / weakness -0.5F, health boost +4 with the health clamp
  on removal, absorption), packet 41 clamp 32767, packet 42 on removal / milk / `/effect 0`, the effects re-sent at login,
  on a dimension change and by the tracker, none copied on respawn (End exit included, as in vanilla).
- Effect sources: golden apples, cave spider (difficulty seconds), wither skeleton 200, wither skull (10 / 40 s, amp 1),
  villager trade regeneration, spider jockey `Integer.MAX_VALUE`, zombie cure strength `Math.min(difficulty - 1, 0)`.
- `PotionHelper`: ingredient strings, `DURATION_RECIPES` / `AMPLIFIER_RECIPES`, duration multipliers (0.25 / 0.5 / 1),
  `getStatusEffects` (instant = 1, `>> amp`, `Math.round`, splash 0.75 + 0.5), `applyIngredient`, brew's
  reference-equality rule (null == null, per-damage cache), the potion name and prefix, the client tooltip
  built from the damage value for brewed potions that are not in the creative table (8198, 64, 8192 ...).
- Splash: `LivingEntity` box 4 x 2 x 4, `d < 16`, `1 - sqrt(d) / 4`, the hit entity 1.0, `(int)(prox * dur + 0.5) > 20`,
  `applyInstantEffect` with `magic(target, thrower)`, event 2002 at the rounded position, a dispenser's ownerless potion.
- Mining: `getMiningSpeed` (efficiency only above speed 1, haste / fatigue factors, aqua affinity on armour only,
  as `PlayerEntity.getEquipment` = armour), `afterMinedByPlayer` silk touch / fortune split, the silk-touch drop
  overrides, `OreBlock` / redstone / glowstone / melon / gravel / tall grass / crop / leaves / wart fortune counts and XP
  draws, spawner XP after silk touch.
- `MobEntity.enchantEquipment` / `dropEquipment` (looting `* 0.01F`, wear roll), `addRandomEnchantment` (book -> 403).
- Beacon (`updateLevels` loop and its `levels = i++` update, `spreadEffects` amp rule, ambient 180 ticks,
  `setPrimary` (< 3 rows) / `setSecondary` (any row at 4)), `/effect` (instant duration = seconds, bounds 0..255).

## Fix packages (disjoint files)

### P1 - beacon reach in tall worlds (builder, feature lane, XS)
Files: `crates/mc-core/src/world/beacon.rs` only. Change line 103 to `b.max_y = self.bounds.max_y as f64;` with a
comment: vanilla's `world.getHeight()`, 256 with vanilla bounds. Tests in `beacon.rs`: (1) vanilla bounds: the box top
stays 256.0 (existing beacon goldens unchanged); (2) TALL bounds: a 1-layer pyramid at y 299, the beacon at y 300 with
Speed, a player at y 302 gets Speed at the next `time % 80 == 0`; a player at y 400 above a beacon at y 100 also gets it.
`preland.py --quick`. No setting row (it follows the world's bounds; vanilla worlds are byte-identical).

### P2 - high amplifiers and save / reload (porter, probe-only first, S)
Files: `oracle/java/server-src/oracle/ScenarioEffectsamp.java`, `oracle/suites/worldeffectsamp.json`, a new
`crates/mc-server/tests/oracle_effectsamp.rs` (copy of `oracle_effects.rs`). Scenario: one survival player,
`/effect` through the console: haste 30 s amp 255 (shift wrap, swing duration negative), regeneration 20 s amp 255,
poison 10 s amp 31, wither 10 s amp 32, health boost 60 s amp 2, absorption 60 s amp 1, instant health 3 ticks amp 29
(`4 << 29` is negative -> `max(.., 0)` = 0), instant damage 1 tick amp 30 (`6 << 30` is negative damage), then `save-all`, kick, rejoin (the effects reload with the
byte-wrapped amplifier -1 for 255). Record packets 41 / 42 / 44 / health / the saved `ActiveEffects` and `Attributes`.
Expected: identical with no code change; any first difference goes to the architect (job 2).

### P3 - haste / mining fatigue mining speed (porter, probe-only first, S)
Files: `oracle/java/server-src/oracle/ScenarioHastemine.java`, `oracle/suites/worldhastemine.json`,
`crates/mc-server/tests/oracle_hastemine.rs`.
Scenario modelled on `ScenarioEnchmine` (live `getMiningSpeed` driving the finish action at progress 0.7): stone and
obsidian mined with a diamond pickaxe (efficiency V and plain) under haste I / II (`/effect`), then mining fatigue I /
III (fatigue III makes the speed negative), once in water without aqua affinity and once off the ground. Records the
break tick and the block result per block. Expected identical; a difference is a `mining.rs:71-108` fix.
