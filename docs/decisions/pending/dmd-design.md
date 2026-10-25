# DMD design decisions (pending, 2026-10-24)

- Difficulty attaches through vanilla attribute modifiers with three fixed UUIDs (speed op 1, attack damage op 1,
  follow range op 0), applied by a reconcile step that compares (target, level, epoch) at the top of each AI step and
  right after the target step, in both AIs. No target write site is edited.
- A 0.0 bonus is never added as a modifier: a level-0 or exempt target leaves the mob byte-identical to vanilla, which
  lets the existing mob oracle goldens double as the "on but nothing unlocked" gate.
- The DMD UUIDs are in `AttrMod::serialized`'s not-saved list: world files never carry them (targets are not saved in
  1.6.4 either).
- Curves are rational `max * x / (x + half)` (IEEE only, no libm): diminishing returns, no hard cap.
- Tracking never gives continuous exact positions beyond vanilla's 60-tick window: periodic noisy pings, bounded memory.
- Parkour is a post-goal step (not a goal in the selector, not an A* change), adapted from barribob/mobs-attempt-parkour
  (CC0) with the 1.6.4 airborne step simulated instead of the mod's fitted constants.
- Exemptions live in `exempt.players` of mob-difficulty.properties (spec: all settings in one file), rewritten in place
  by the command. Extension commands are dispatched only when the extension is on.
- All extension randomness comes from a world-level DMD Random; vanilla Randoms are drawn only by the vanilla calls the
  burst repeats (`doRangedAttack`).
