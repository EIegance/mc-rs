# DMD-5 / DMD-6: creeper lunge, skeleton burst, creeper blast (decisions)

Spec: `docs/extensions/dynamic-mob-difficulty-design.md` 4.4, 4.5, 7.7, 7.8. The lunge / burst keys already existed (DMD-1).

- Lunge cooldown runs down once per AI tick (before the goals), also while the ignite goal is inactive.
- The lunge fuse test sees the fuse after the creeper's own tick added 1 (the port ticks the fuse before the goals).
- Lunge distance is horizontal (dx, dz) to the target body; the chance draw (`world.dmd.random.next_float`) happens only when
  every other condition holds, only when `lunge.chance` < 1.0.
- Burst: starts only for `burst.shots` > 1; the extra cooldown is added after vanilla's cooldown formula. A burst is dropped on
  goal stop, target change, a lost target sight / range at the follow-up tick, or when burst is switched off / the mob kind removed.
  Follow-up arrows use the skeleton's own Random exactly like a vanilla shot; scales of exactly 1.0 are skipped.
- Burst arrows get the DMD-2 arrow damage bonus (`damage.arrows`), then `burst.damage-scale`.

## Creeper blast (user addition, same slice)
New keys in a new file section "Creeper blast" (end of `mob-difficulty.properties`):
`blast.enabled=true`, `blast.unlock-level=30`, `blast.power-per-level=0.02`, `blast.max-bonus=1.0`.
- Bonus = min(max-bonus, per-level * (level - unlock)) for level > unlock, 0 at and below it (vanilla 3 / charged 6 exactly).
- Level used = the level of the creeper's applied target (after `level.cap`, exempt = none). If the target is gone when the
  fuse ends (state cleared), the explosion is vanilla.
- The bonus is added to the power only when != 0.0; the power is a plain float (3.02 ... 4.0), the explosion packet carries it.
- Charged creepers get the same absolute bonus (6 -> 7 at the cap).
