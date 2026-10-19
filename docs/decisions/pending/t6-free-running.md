## D-pending: T6 free-running bosses, endermen and biome AI (N8): three probes, nothing to fix

**What.** Three new scenarios, goldens and tests (`oracle_dragonfree`, `oracle_enderman`, `oracle_biomeai`); all three were identical to
the original at the first run that compared (the port needed no change in `mc-core`). Row N8 of `docs/COVERAGE_GAPS2.md` can go from N to C.

- `ScenarioDragonfree` (`worlddragonfree`, 3000 ticks): the End journey of `Enddragon` but no `dmove`: the dragon flies free; the player
  is invulnerable with a diamond sword on the platform (it hits any part within reach on even ticks); the dragon's health is lowered
  once to 150 (`dhealth`) so the heal beam works (health 150..200 in the run); from 1900 ticks after the arrival one crystal every
  70 ticks (the 3n-th of those alive) is shot by an arrow made 3.2 above it (`hbarrow`, as ScenarioDragonhits): 13 crystals -> 4 (the
  others are in the cages). Per tick: all End entities, `xdragon` (target, wings, flags, health, the seven parts).
- `ScenarioEnderman` (`worldenderman`, 2000 ticks): 16 endermen in 8 gardens (grass, sand, gravel, TNT under a roof; pumpkin, flowers on
  dirt, melon, clay in the open), day, rain 1100..1400, night from 1500; stares (300, 600, 710 with a pumpkin on the head, 1600), the
  player moved 27 blocks away at 340 (an angry enderman teleports beside it) and back at 520, the first carrying enderman saved to NBT,
  removed and read back at 900 and 1500. The client is healed every tick (`health`), so the blows never kill it. From 60 to 300, in rounds
  of 40 ticks, the endermen's own Randoms are pinned (`epin`, as PinRandom does) to pick up whenever a block is in reach and then put it
  down at the first spot (the 1 in 20 and 1 in 2000 rolls); an extra enderman under a roof 5.5 blocks from the player is stared at
  for 36 ticks (it comes within 4 blocks and teleports away while looked at). Reached: 38 pick-ups (grass, dirt, sand, gravel, TNT in the
  last run; flowers, melon in earlier ones), 29 put-downs, 175 teleports, 472 angry enderman-ticks.
- `ScenarioBiomeai` (`worldbiomeai`, 880 ticks): night, full moon, the chunks within 9 painted in a 3 x 3 grid of 6 x 6 chunk cells (desert,
  jungle, ice plains / mushroom island, swamp, ocean / taiga, plains, ice mountains), spawning free on (monsters, animals, water, bats),
  a snow golem and a 17 x 17 stone platform in the eight cells round the player's (three wolves in the taiga's), rain 150..700.
  Reached: 13 kinds of mob lived (zombie, skeleton, spider, creeper, enderman, slime, sheep, pig, cow, chicken, wolf, squid, snow golem), bats;
  snow layers 43 / 45 / 66 / 1 round the golems of the ice plains / taiga / ice mountains / ocean cells and none in the hot and mild ones.

**Why 880 ticks for the biome probe.** Past the 900-tick autosave the identity hashes of the ticking chunks are not reproducible
(D133 note); the End probe crosses three saves and its two captures differ at tick 901 most of the time (the xtickorder hashes after the
save): `oracle.py` re-captures up to three times per run and got two identical runs on the 2nd and 3rd `remote.py capture` (the golden is
valid whichever run is kept: the port replays the recorded chunk orders). A later re-capture of `worlddragonfree` may need several tries.

**Alternatives.** Cutting the End probe to 890 ticks (kept the 3000 of the brief); `save-off` in the probe (also stops chunk unloading,
which the test harness does not model).

**Test notes.** `oracle_enderman`: an entity read back from NBT is `read_entity` + `add_existing_entity` (the probe has no prepared
entity to burn an id and a Random, unlike `ScenarioDims.entNbt`, which the `dnbt` replay of `common/dims.rs` follows with `add_entity`).

**Mutants (mc-server/oracle_enderman, 30 of old_ai.rs lines 134-735 sampled, `tests/mutants/t6-free-running*.py`).** 15 of 30 killed at the
first run; the probe was then changed (lanes between the pillars: the endermen could not walk; pinned rolls; the roofed close-up stare;
a second far-away cycle) and the 7 survivors worth killing rerun: 2 killed (the put-down spot, the teleport when stared at within
4 blocks). Survivors left, explained: the stare maths (`sin(.. + pi)` is `sin(.. - pi)` through the table, `>=` for `>` on a float
boundary, a zero vector for an enderman at the player's eye, `Vec3dPool` slot counts which only the `poolStats` records see, a
player-less `isLookedAtBy`) are equivalent or unreachable; `below >= 0` (air has no block), `by >= 0` in the teleport's drop (the
extra pass finds air and fails as before), and the `true` for `bypassesArmor` of the rain damage (no armour on an enderman) are
equivalent; `attackedByPlayer = false` in the rain / fire teleport and `setAngry(false)` of the 1-in-100 calm roll need an enderman angry
without a player's blow outside rain (a TNT blast, lava): not reached; `dx*dx - dy*dy` needs a target at a different height near the 4
and 16 block thresholds; `targetFarAwayTicks = 1` after a successful teleport to the target needs a second far-away cycle that the
probe's two never completed. Follow-up probes: TNT near endermen, a target on a pillar.

**Rows for NOT_PORTED.** None. Suggestions: ender pearl / arrow hits on endermen (the 64 `teleport()` tries of `takeDamage` with a
projectile source), an enderman carrying each of the 14 holdable blocks (the run reached some), a second `biomeai` with another moon phase.
