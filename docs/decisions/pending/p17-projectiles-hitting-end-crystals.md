## D-pending: projectiles hitting an ender crystal (P17: the arrow and fireball panics, the bobber's own blast push)

**What.** User playtest in the End: an arrow hit a crystal and the sandbox died with `unreachable!("an entity without collision")`
(`arrow_damage_entity`), then with `no entry found for key` (`World::entities`).
- `EnderCrystalEntity.hasCollision()` is true, so every projectile's entity search finds it. The throwables (`thrown_damage_entity`)
  already handled it; two paths did not: the arrow (`arrow_damage_entity`) and the fireball / small fireball
  (`fireball_damage_entity`: "a fireball hurting ... is not ported"). Both now call `crystal_take_damage` (any damage explodes it,
  power 6; the crystal's `takeDamage` is true, so the arrow is gone and a small fireball sets it on fire for 5 s - on an entity that is
  `removed` already). The arrow's `setOnFireFor(5)` before the damage stays on the crystal (it is put back into the map first).
- The second panic is a consequence of the first, not a separate bug: `arrow_damage_entity` takes the target out of `entity_map`, then
  hit `unreachable!`; the sandbox catches the panic per tick and goes on, and `World::entities` (and `entity_order`) then find an id with no
  entry. No other caller keeps a crystal's id (the dragon's `connected_crystal`, the bobber's `hooked_entity` look it up with `get`).
- Found by the oracle, not by reading: the fishing bobber that hits a crystal is NOT removed (the others are). Its tick runs on a clone
  while the map holds the copy of the tick's start, and the crystal's blast pushes every entity near it - the bobber included, in vanilla
  its own object, so the push counts in the very tick's `move`. The port added the push to the map's copy, which the clone then replaced
  (x 273.274 vs 273.157 at tick 169). Fix in `bobber_tick`: the current bobber replaces the map's copy for the `takeDamage` call and is
  taken back afterwards. Nothing else changes for the other targets (the same state goes in and out).

**Probe.** `ScenarioCrystalhits` (`worldcrystalhits`, 400 ticks): the overworld, an obsidian stage, one crystal per round five blocks east
and FOUR UP (not on the floor: a ghast fireball's explosion is `isFlaming` and lights fires on the solid blocks it reaches with
`Explosion.random`, an unseeded `new Random()`, so the first capture was NON-DETERMINISTIC at the fireball round; floating crystals keep
the solid blocks out of its reach). Rounds: egg, splash potion and XP bottle (neither hurts what it hits: the probe damages the crystal
afterwards), arrow (full draw), Flame arrow, fishing bobber, a dispenser's burning arrow (no shooter), large fireball, small fireball (player
and none), wither skull and charged skull (a chicken shoots), ender pearl last (the thrower lands where the crystal was). 13 crystals,
all exploded, no `chmiss`. `oracle_crystalhits`: the packets, the player's state, every entity's `estate` and `enbt` hash of every tick.

**Tooling.** `tools/scripts/oracle.py`: `concurrent.futures.as_completed(futs)` iterated the dict's keys (tuples) and crashed every world
capture ("'tuple' object has no attribute '_condition'", after the runs); now `as_completed(list(futs.values()))`.

**Alternatives.** Merging the map copy's velocity delta into the clone after the call (rejected: float order differs from `v += push`).
A generic "the ticking entity lives in the map" mechanism (not needed: only a surviving projectile that is blasted is affected; a bobber
is the one).

**Evidence (GCP, release).** `oracle_crystalhits`: 400 ticks identical (failed at tick 169 before the bobber fix; the arrow and fireball
rounds panicked before their fixes).
