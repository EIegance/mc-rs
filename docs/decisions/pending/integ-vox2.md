# integ-vox2 (VOX batch 2 merge, 2026-11-17)

Merged in order: vox-h12, kids, fisher, h3t (tip e5832df4b), sync-b, threats, siege, moments, h4, ai-5. Plan: `U:/mcwt/reports/vox-batch2-merge-plan.md`.

- **Renumbering:** `PHASE_REPAIR = 18`, `PHASE_FISH = 19` (runtime only). Villager `Vox` NBT `VERSION` stays 6. `VILLAGES_VERSION` 4 -> 5 (Threat, Life,
  Defend). `mc_update::COMPAT` 40 (main, batch 17) -> 41 (the villages file, the fisher's metadata 21, new villager state).
- **Unloaded villages are frozen** (user 18:00): `resolve_offscreen`, the pending counters, `Cause::Offscreen`, `Ledger::credit` and the siege pressure
  are removed. The director's clock counts loaded days only (a loaded dawn moves `last_end_day` / `born_day` on by the unloaded gap). A strike that cannot be
  set up in a loaded village is called off (no losses). The saved ints they used are written as 0 and ignored (threat save version stays 2: never shipped).
  This reverts the reviewer's owed-loss change along with the whole path.
- **Defender discount:** 2 % per kill of a threat mob, +4 % when a villager stood within 8 blocks of it (saved), cap 20 %, through the day after the
  last kill (DEFENDER_DAYS = 1, so 1-2 days). A later threat's help starts over once the old discount ran out. Saved as `Defend`. The price tooltip
  shows it in the personal step: for a stranger the label still reads "Stranger fee (+n %)" with the net percent (no packet change).
- **Moments:** no gifts; THANKS = pose + food + one rocket; `due`, `seen_threat`, `harvest` saved in `VoxVillage.life` (`Life`); the master is a UUID,
  resolved at the start (not found: forgotten); PUDDLES never saved; the start needs an audience (not a spectator).
- **H4 patrols** keyed by (VOX village id, patrol); `VoxRuntime::squad_home`; a guard that is not fit no longer elects (the review note).
- **Retreat thresholds** verified: go-home 0.25, aura 0.15, tactics fall back 0.30.
