## D-pending: H1 - a dead player on Peaceful is not healed (LivingEntity.heal guard)

**What.** `PlayerEntity.mobTick`'s peaceful regeneration (`difficulty == 0 && health < maxHealth && naturalRegeneration &&
ticks % 20 * 12 == 0`, i.e. every 20 ticks: `%` and `*` bind left to right) wrote `health + 1` directly (players.rs), so a dead player
on Peaceful got 1 health back (death screen state broken). Vanilla calls `heal(1.0F)`, and `LivingEntity.heal` is
`float h = getHealth(); if (h > 0.0F) setHealth(h + amount);`. The port now calls `living_heal` (which has the guard and the
`setHealth` clamp), as the potions / wither do.

**Audit of every heal call site** (vanilla `heal(` callers: StatusEffect regeneration / instant health / affectHealth, Wither x2,
WitherSkull, Horse x2, Wolf, HungerManager, PlayerEntity):
- StatusEffect (players and mobs, drunk and splashed), Wither (self heal, armor regen, skull heal on the shooter): `living_heal`, guarded.
- HungerManager: `needsHealing` (health > 0 && < max) was already in the port.
- Wolf food: explicit `health > 0` guard already in pets.rs.
- Horse hay/golden food (`heal(var7)`): used an unguarded write, now `living_heal` (not reached by a probe; a dying horse can be
  right-clicked in vanilla, so the guard matters there).
- Horse self heal (`nextInt(900)`): explicit `health > 0` already.
- Ender dragon / End crystal: vanilla uses `setHealth(getHealth() + 1)`, NOT `heal`, so no guard (kept as it is).
- Beacon regeneration is a plain potion effect (`addPotionEffect`), healed by the effect tick = `living_heal`.
- Golden apple: gives the Regeneration effect (no direct heal).

**Evidence.** Probe `healdead` (oracle/java/server-src/oracle/ScenarioHealdead.java, suite worldhealdead, 340 ticks,
pnbt on): two pigs killed under a regeneration II splash (the effect ticks through the death animation), a player killed by /kill on
Peaceful and dead for 140 ticks, then on Easy with food 20 splashed with regeneration II and killed (dead 90 ticks with the
effect running). Test `oracle_healdead` identical; mutants in tests/mutants/h1_heal_dead.py.

**Alternatives.** None: the guard is vanilla. Not reproduced: the dead mob / dead player with regeneration effect were already
correct (`living_heal`), only the peaceful path was wrong.
