## D-pending: Explosion credit (`Explosion.getSource()`) and per-blast source flags

**What.** `explosion.rs` now models `Explosion.getSource()` as a `BlastCredit` (id, x, z, is-player): a primed TNT's igniter (any
living entity, not only a player), else a living source itself (creeper). It replaces the `igniter_pos` / `attacker` pair.
- Crash 1 (explosion.rs:409-412): a TNT lit by a skeleton's burning arrow panicked on any entity in the blast. The skeleton is now the
  attacker (`PlayerDamage::Explosion { source }` for players, `explosion_attacker` for mobs, no creative check for hanging).
- Crash 2 (explosion.rs:477-480): the igniter that left the world (respawn / portal / logout) is read from `World::ghosts` (the Java
  object it still is), hurts the cart / boat as attacker (creative check on that object), and is put back into the ghost table, not
  the world. `tnt_cart_explode` no longer re-inserts a ghost attacker into the entity map for the blast. If even the ghost was
  pushed out of the 2048-entry table the position falls back to `removed_positions` (player assumed), instead of a panic.
- Row 3: `TntBlock.onExploded` hands `explosion.getSource()` to the chained TNT (`tnt_on_exploded(.., igniter)`).
- Row 4: `cart_blast` / `explosion_charged_skull` (the TNT cart's and charged skull's `getBlastResistance` / `canExplodeBlock`) apply
  to the rays of the blast whose source they are only; they are put away during the entity loop so a crystal / cart / skull set off
  inside it has its own (none).

**Why.** Parity audit `parity-read-explosions.md` rows 1-4; the original credits XP, drops, knockback, revenge target and death
messages to the igniter through the chain.

**Evidence.** Probe `ScenarioTntchain` (suite `worldtntchain`, 100 ticks, deterministic): player-lit chain, skeleton-lit chain,
skeleton-lit single TNT, creeper blast (`world.explode(creeper, ..)`) chain, mobs around each. `oracle_tntchain`: identical.
Unit tests `world/parity_blast_credit_tests.rs` (skeleton igniter, chain igniter inheritance incl. creeper and none, ghost player
with cart + boat creative / survival, crystal inside a charged-skull / TNT-cart blast).

**Not covered.** Row 2 (ghost igniter) has no oracle (needs a kill + respawn / portal in the probe); unit test only, vanilla
behaviour read from the Java (`MinecartEntity` / `BoatEntity.takeDamage` use the old player object). Rows 5, 6 (fireball deflection,
dragon attacker), 7 (client sound draws) left. Row 4 has unit tests only, no oracle.

**Alternatives.** Panicking for the evicted-ghost case ("not ported") was rejected: it is reachable after 2048 removals.
