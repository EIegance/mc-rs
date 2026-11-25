# combat-cleric-fixes (audit 1124: `U:/mcwt/reports/combat-cleric-audit-1124.md`)

Overhaul-only; no new setting, no vanilla path touched (every change is gated by `l.minion`, `vox.is_some()` or a guard's kit).

Fixed: M1, M2, S1, S2, S3, S4 (partly), S5, S6.

Decisions:
- M1: a minion in a nether or end portal poofs (`vox_minion_portal_poof`: removed, dropped from `live`, cloud + fizz) instead of setting `pending_dimension`.
  `write_entity_with_rider` also returns None for a minion, so no path (chunk save, dimension copy) can ever write one.
- M2: `vox_guard_target_keep` drops a creeper target at once (before the spread gate, every tick) when the guard has no bow kit. A kit guard with no
  vantage cell still walks at the creeper with its bow (it never holds the sword: `vox_bow_now`); I did not add an "never Chase" intent for it.
- S2: melee minions (brute, spider) skip creepers; the archer minion still shoots them.
- S3: a minion's target must be within village radius + 24 of the village centre (same reach as the cleric's scene).
- S4: the cooldown is keyed by the cleric's UUID and pruned by the clock, so a chunk unload / new entity id keeps it. A world reload still clears it
  (runtime state, not saved): saving it would need a `VoxVillager` version bump; left out as low impact.
- S5: a minion's arrow passes every mob except its target and the hostile mobs.
- S6: a minion never mounts a minecart (the pusher flag of `minecart_push_living`). Boats need nothing (zombies, skeletons and spiders cannot board).
