## D-pending: Q24 - a fireball with no shooter hitting a player (or a fireball)

**What.** `DamageSource.fireball(fireball, null)` is `ProjectileDamageSource("onFire", fireball, fireball)`: the fireball is its own
attacker (a non-living entity), the source is a fire + projectile source named `onFire` (not `fireball`). Ported for a player victim
(`PlayerDamage::Fireball { own: 1 | 2 }`: large / small): damage not scaled with the difficulty (the source entity is no living
entity), knockback away from the fireball, `setAttacker` never runs (no revenge target, no hit timer), the tracker record's attacker is
the fireball (`Fireball` / `Small Fireball`, not living, not a player), the death message is `death.attack.onFire` with the fireball's
display name. Also a shooterless fireball hitting a large fireball: `ProjectileEntity.takeDamage` marks it damaged, returns true
(attacker != null), leaves the velocity (`Entity.getLookVector()` is null) and the shooter (the attacker is no `LivingEntity`).
Mobs already worked (D225 leftfire). Crash fixed: the live server panicked ("a player hit by a fireball without a shooter ... is not
ported") when a ghast's fireball reloaded from a chunk (shooter not saved) or a dispenser's fire charge hit a player.

**Why this shape.** Mirrors the dispenser arrow (`Arrow { living: false }`, D224): the attacker id is the projectile's own.

**Evidence.** `oracle_firelone` (ScenarioFirelone, suite worldfirelone, 240 ticks, deterministic): a shooterless large fireball hits the
player (health 20 -> 14), one kills a pig, two fly at each other (one survives, damaged, into a glass wall), a dispenser's fire charge
hits the player (burning), a large one kills the player (death message packet). Every packet and `estate` / `enbt` of every tick match.

**Probe notes (vanilla quirks found).** (1) A new player is protected for 60 ticks (no fireball damage). (2) With `mobGriefing` true the
first blast destroys the glass floor under the player and later fireballs pass through the player (the entity search no longer finds
him: the probe's stand-still resets his position without moving his chunk-list entry); both original and port agree, so the scenario
sets `mobGriefing` false. (3) A fireball ending in natural terrain gives its blast's fire an unseeded roll (nondeterministic golden):
the stage has a glass floor (not solid-render) and a glass wall.

**Not ported.** Shooterless wither skull (wither.rs); a player-deflected fireball hitting a player (`attacker.player` is not carried
into `PlayerDamage::Fireball`, untested).

**Alternatives.** None: bug-for-bug.
