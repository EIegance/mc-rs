## D-pending: T10a - stronger NP4 / NP4b / NP5 / NP5b probes (survivors of the NP mutation campaign)

**What.** Three second probes, each a new scenario file with its own suite, golden and test (the first goldens and tests are untouched):
`Boatfall2` (`oracle_boatfall2`, 260 ticks), `Npdata2` (`oracle_npdata2`, 340), `Attrmod2` (`oracle_attrmod2`, 150). The 13 real
survivors of `tests/mutants/np-campaign.py` (#8, 14, 16, 18, 24, 25, 30, 33, 35, 36, 38, 39, 42) are in `tests/mutants/t10a-np4-np5.py`.

**Probes.**
- Boatfall2: ten boats with a pig on top fall 5 blocks, the pigs fed (`lovePlayer()`) one tick apart, so the love timer is at every phase
  mod 10 when the boat lands. A reset that comes at the pig's own tick instead of the boat's lets the love tick draw its hearts first
  (#8).
- Npdata2: odd-width maps (65 x 64, 127 x 33; #30), a `ThrownPotion` made from save data with a `CustomPotionEffects` tag, read and
  written again and then landing on a pig (#14), custom potions drunk with effect 13 / 23 / 12 + 14 + 16 (the metadata colour; #16, #18), three
  dispensers with flint and steel (Unbreaking III new, I worn, III worn) pulsed 20 times with the fire cleared in between (#24, #25).
- Attrmod2: 12 and 14 modifiers in one item tag with a tie pair in the item's `HashSet` bucket (UUIDs found by search, `HashMap.hash`
  spread; #35, #36), the same UUID under two attributes / a repeated (attribute, UUID) pair / an attackDamage pair hit on a pig (#42), a
  modifier with no `Operation` / no `Amount` (#38, #39), a zombie with sword and helmet modifiers whose save data is recorded (#33).

**Equivalent / unreachable (argued from the source, not run).**
- #0, #1 (horse_ride.rs:55-56 riding deltas of a bucked mob): the deltas are read only while `vehicle` is set, and every code path that sets
  a vehicle (`Entity.startRiding`, the loaders, the jockey) resets both to 0 first.
- #10 (flee cooldown 60 to 61): `fastMovementCooldown` is read only by `PathFinderMobEntity.aiTick` / `AnimalEntity.findTarget`, which run
  for mobs with `aiEnabled() == false`; every kind `animal_fall_reset` acts on (pig, cow, sheep, chicken, mooshroom, wolf, horse, ocelot)
  uses the goal AI.
- #19 (`max_damage >= 0`) and #22 (`<=` 0.6): `stack_take_damage` has one caller, the dispenser's flint and steel (max damage 64, not armour,
  so neither the branch nor the armour draw is reached).
- #32 (`splash` flag): `PotionEffect.splash` is read only by a unit test.
- #48 (knockback resistance `min(1.0)` to `min(1.1)`): the only readers compare `nextDouble() <` / `>=` it, and `nextDouble() < 1`, so any
  value from 1.0 up behaves alike.

**Found, not fixed (out of scope).**
- A modifier `HashSet` keeps its table size when elements leave (`modifiersByOperation` in `ModifiableEntityAttributeInstance` is never
  rebuilt); `java_modifier_order` sizes the table by the current count. After an item with 13+ maxHealth modifiers is taken off, the order of the
  remaining ties differs (seen at tick 93 of a first Attrmod2 that re-held the 12-modifier stack; the final scenario avoids it).
- `LivingEntity.writeCustomNbt` marks the equipment's attributes dirty (remove, then add), so a save of a mob sends maximum health / speed
  next tick; the port writes on a copy. `oracle_attrmod2` sets the two dirty flags after comparing the save data.
