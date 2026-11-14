## D-pending: Explosion credit, rows 5-7 (fireball deflection, the dragon as the target, the client's sound draws)

**What.** Rows 5-7 of `parity-read-explosions.md`, after rows 1-4 (`parity-blast-credit.md`).
- Row 5: `Explosion.damageEntities` -> `ProjectileEntity.takeDamage(DamageSource.explosion(explosion))` of a ghast's large fireball inside a
  blast with a living `Explosion.getSource()` (a creeper, a player-lit or mob-lit TNT, the wither's spawn blast): markDamaged, the velocity
  becomes the source's look vector, the acceleration a tenth of it, the source the fireball's shooter (then the blast's own push is added).
  `explosion.rs` now has the arm (`fireball_take_damage`, the same helper a punch or an arrow uses); no source: only marked damaged.
- Row 6: `EnderDragonEntity.takeDamage(part, source, amount)` -> `damageDragon(source)` keeps the explosion's attacker.
  `DragonDamage::Explosion` carries `Option<Attacker>` (the crystal and the unlit TNT stay `None`); the blast passes
  `explosion_credit(source)` (with the player's looting, as for any mob). The dragon now recoils from / is credited to the igniter.
- Row 7: client `ParticleManager::explosion` draws the two `nextFloat` of the `random.explode` pitch (`damageBlocks` plays the sound
  before the particles) before the puff and the per-block draws. Unit test `an_explosion_draws_its_sound_pitch_floats_before_the_particles`
  (draw order: 2 + 5 per block). The client random is the manager's own seeded `JavaRandom` (vanilla's is the client world's), so
  nothing can be compared with the original: no oracle, the order of draws is all there is to match.

**Why.** Parity read; all three are reachable in regular play (a creeper blowing beside a ghast fireball in the Nether, a TNT at the
dragon in the End, any explosion on a client).

**Evidence.** Probe `ScenarioFireblast` (suite `worldfireblast`, 100 ticks: a creeper blast, a TNT lit by the player, one lit by a
skeleton, one unlit, each with a fireball two blocks along the source's look and a pig and a zombie on that line) and
`ScenarioDragontnt` (suite `worlddragontnt`, 200 ticks: blasts and TNT lit by the player / by a chicken / unlit beside the seven dragon
parts in turn); tests `oracle_fireblast`, `oracle_dragontnt`.

**Left.** The evicted-ghost source of a fireball deflection (`attacker_look_vector` panics "not ported" if a TNT's igniter is gone from the
ghost table too: the 2048-entry limit of `parity-blast-credit.md`); the wither's spawn blast has no probe of its own (same code path
as the creeper's, the source is the wither).
