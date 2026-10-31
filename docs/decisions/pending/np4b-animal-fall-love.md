## D-pending: NP4b animal fall damage resets love (Rust already matches)

**What.** QUEUE NP4b asked whether a loved animal that takes fall damage keeps its love in Rust. It does not: the reset is
already ported. Vanilla: `Entity.checkFallDamage` -> `LivingEntity.takeFallDamage` -> `takeDamage(FALL, ceil(d - 3))`, a
virtual call that reaches `AnimalEntity.takeDamage`, which returns at `isInvulnerable()` and otherwise sets `inLoveTimer = 0`
before `super.takeDamage`. Rust: `living_take_fall_damage` (`world/mobs.rs`) sets `animal_fall_hit = !invulnerable` and the
damage; `animal_fall_reset` (same file, called at the end of the animal's tick and after a boat's rider fall) clears
`in_love` for the animal kinds whose vanilla class extends `AnimalEntity`. Chicken is excluded at the source (empty
`takeFallDamage`, `fall_damage = false`).

**Why the end-of-tick reset is equivalent.** Vanilla `LivingEntity.tick` runs `mobTick()` (the love countdown and hearts)
before the movement that falls. Rust runs the AI/mobTick closure before the move too, and applies the reset after the move.
Both leave `inLoveTimer == 0` at the end of the tick, and the next tick's `mobTick` sees 0 in both.

**Evidence.** Existing oracle `npfall` (`ScenarioNpfall`, `oracle_npfall.rs`: cow, pig, sheep, chicken, wolf, loved or not,
dropped 4/6/10 blocks) and `boatfall2` (a boat's fall resets its rider's love). New plain world tests
`world/np4b_fall_tests.rs`: a loved cow that falls 6 blocks is out of love and hurt; a loved cow that stays down keeps
its love; a loved chicken that falls keeps its love. All three pass (`remote.py test -k np4b_fall`, 3 passed).

**Alternatives.** A probe variant and fix were not needed: the differential oracle already covers the direct fall.

**Open (not changed).** The horse path (`horse_take_fall_damage`) sets the flag, but a ridden horse may not reach
`animal_tick_inner` in the same tick, so its reset could land a tick late. Not checked here; no oracle covers a ridden
horse's love after a fall.
