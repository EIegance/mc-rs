# VOX alpha 2 review fixes (builder, 2026-11-13)

Fixes for `U:/mcwt/reports/villager-alpha2-review.md`. Decisions the review did not settle:

- H1: a villager's melee hit is its own `vox_villager_try_damage` (ATTACK_DAMAGE, `unwrap_or(1.0)`; no thorns, enchantments or knockback). A guard
  or bandit without the attribute (old save) gets it in `vox_ensure_damage` on its next tick (guard: rank stats; bandit: level-1/guard formula).
- M2: a bandit guard counts down on the nearest record within radius + 16 + hunt range + 16 (not on a stored record id: no new NBT).
- M3: `StructureStart::from_nbt` gives every village piece its start chunk again (no new NBT); `hostile` is decided from seed + start chunk as before.
  Side effect: a village generated before the switch whose pieces are still unpopulated can now turn hostile when the switch is on later
  (1 in `hostile.one-in`); before, pieces read back from a save never could.
- M4: `covered_by` (village index -> its chunks) is the source; the dawn removes exactly those, and the clock crossing `guard.patrol-end` clears all.
- M5: a bandit (by the villager's VOX snapshot) is no aggressor and costs no reputation, hit or killed.
- L1: Guards message gets a `sectors` byte after `tier` (unreleased kind 7: same compat); labels by the sector's middle direction (4: South-east
  ... ; 8: ESE, SSE, ...).
- L4 (billets and forge caps one day late) not fixed: the fix is an ordering change in the dawn, not a one-liner.
- L10: status 14 (happy particles) on the cure start instead of 16.
