# VOX alpha 2 integration (E0-E6 merged, 2026-11-13)

Seven branches merged without conflicts (E0 base, E1, E2, E3, E4, E5, E6). COMPAT stays 31 (E0 bumped it 30 -> 31 for the channel kinds 7-9; E1-E6 added no packet).

Cross-package hooks wired here:
- **Smith advanced role** (`scan.rs`): >= `role.smith-furnaces-adv` furnaces + a water source (was: chest). Matches `vox_ext::needs`.
- **Guard advanced role** (`eval.rs`): morale >= adv + `guard.billet.is_some()` (was: chest).
- **Festival rare roll** (`RollCtx.extra_rare`, `trade.rs`, `trades.rs`): the village's `extra_rare` flag feeds `happiness::rare_chance_festival` in both rare rolls
  (offer row and book). Off / no festival: `rare_chance` unchanged (no extra draws).
- **Clothing health for guards** (`gear.rs`): `max += clothing::health_bonus(clothing_level)` when `vox_village_life` is on.
- **Guard line-up** (`events.rs::vox_events_guard_pick`, first line of `vox_guard_pick`, only with `vox_village_life`): while the alarm rings, garrison guards and billeted
  guards in their sleep hours go to the bell (`PHASE_EVENT`); at a promotion the patrol members line up at the bell (`PHASE_MUSTER`, E1's group walk).
  Other guards keep E1's pick (patrolling guards are not pulled in).
- **Fisherman catch** (`schedule.rs`): `1 + level` cooked fish with `vox_village_life` on; alpha-1 value 3 otherwise.
- **Conquest title text:** E6 already has "Village conquered" for title kind 1; nothing to add.

Stubs left (listed in the ALPHA2.md checklist): patrol leash + target hand-out, path caps, dark-spot morale rule, 2 guards at the vault.
