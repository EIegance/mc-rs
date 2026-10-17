## D-pending: Q1b - thorns hurting zombies / pigmen on hard, a monster's Fire Aspect / Knockback on a mob, two players and wolves

**What.** The three open crashes of the Q1 note, plus the cheap neighbours.
- A monster hurt by a player's Thorns armour (or by a mob victim's) used to go straight to `LivingEntity.takeDamage` and panicked on
  hard difficulty for zombies / pigmen. `monster_try_damage` now takes a `MonsterParts` (the target fields, and for the kinds that
  need them the enderman's, the pigman's and the silverfish's state) and the thorns blow goes through the new
  `monster_take_damage_parts` = the monster branch of `pathmob_take_damage_src` on parts (`pathmob_take_damage_src` delegates to it):
  enderman rage, pigman anger (`becomeAngryAt` for the pigmen within 32 blocks, each on its own Random, then itself), silverfish call,
  `LivingEntity.takeDamage`, `MonsterEntity.takeDamage`'s walk target (the attacker; now also set for the non-zombie monsters, which
  the old shortcut skipped), the zombie's reinforcements (`zombie_reinforcements_parts`, `spawnReinforcements` roll and the 50 tries).
  `old_ai_tick` / `old_target_in_sight` / `blaze_target_in_sight` carry the extra state; the goal AI's kinds use `MonsterParts::goal(m)`.
- `MonsterEntity.tryDamage` on a living target: Fire Aspect (`setOnFireFor(level * 4)`, a player's worn fire protection shortens it)
  and Knockback (`addVelocity`, the attacker's own velocity * 0.6) for a mob target, Fire Aspect for a player target. Order as vanilla:
  damage, knockback, fire aspect, thorns.
- Two players: `wolf_should_attack` for a player target (pvp, teams) and for another player's wolf already worked; the "owner out of
  the map" panic cannot be reached (both callers just found the owner as a player in the map) and is an `unreachable!` now.
  Not reproduced as a crash; proved by the oracle (the wolves bite the other player and the other player's wolf).
- Fire Aspect on a dragon part / a fireball (`player_attack_dragon_part`, `player_attack_fireball`): vanilla gates all three steps by
  `target instanceof LivingEntity`, so the "fire aspect is not ported" asserts are simply gone.
- Found by the probe: the tracker's tie order for `HashSet<attribute instance>` (both attributes in one hash bucket): a maximum health
  that only has a modifier (a leader zombie's "Leader zombie bonus", added by `initialize`) is inserted after the speed the constructor
  set, not before it (`initial_tracked`).

**Why.** All reachable in survival (Thorns armour is common; Fire Aspect only with commands/mods, but cheap); the wolf item turned out
to be a dead path.

**Evidence.** `oracle_combatpanics` (ScenarioCombatpanics, `worldcombatpanics`, 720 ticks, hard, night): a leader and a plain zombie
hitting the player in Thorns armour (reinforcements called: 2 zombies added), three pigmen (one hit by the player, thorns anger them
again), a skeleton with a Fire Aspect II / Knockback II sword (player thrown back and set alight), cells: a zombie with such a
sword vs a villager (knockback seen in the velocity packets in a 7 x 7 cell), a leader zombie vs a villager in Thorns armour; two
players with a wolf each (first hits second, second hits first, first hits second's wolf). Every packet of both connections and every
entity state identical. Temporary counters showed all new paths hit (thorns on monsters 10x, on pigmen 4x, on zombies on hard 2x,
reinforcements spawned 2x, fire aspect/knockback on players 4x and on mobs 3x, wolf player target 2x, wolf vs other owner's wolf 1x).
Probe facts: the original sends a player's health to himself when its dirty flag is set, so a blow (19) and a probe reset (20) between
two flushes sends 20 only in the original; the port diffs the value. The probe therefore never resets health in the tick after a blow
(not a vanilla-reachable situation: regeneration is 80 ticks apart).

**Mutants** (30 on the diff + 4 rechecked after a Knockback I zombie was added): 26 + 4 killed. Survivors: `fire_aspect > 0` ->
`>= 0` twice (level 0 sets fire for 0 s: equivalent), `velocity_dirty = false` (the hurt knockback already marked it dirty:
equivalent), the 32-block pigman box grown by 0.1 (no pigman 32.0-32.1 away), the rider / vehicle / self conditions of the walk
target (`&&` -> `||`, `!=` -> `==`: only a mounted monster or a self-hit differs; not in the probe), the walk-target fallback of the
reinforcement target (always the same entity as the attacker in the probe).

**Alternatives.** Rebuilding a temporary `PathMob` from the parts for the thorns blow - rejected (nav, goals, ... cannot be cheaply
rebuilt and the zombie in hand is the live copy). A deferred "hurt by thorns" queue applied after the tick - rejected (draw order
and packet order would differ).

**Left (still panics, not reachable in the probes):** `a skeleton changing its weapon while its goals run` (mobs.rs), `a villager
killed by an attacker that left the world` (golems.rs), `a monster attacking <not a player or mob>` (only a mod can arrange it).
