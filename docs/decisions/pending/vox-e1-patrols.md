# VOX alpha 2, E1 (patrols and ranks): decisions and gaps

Decisions where the spec left a choice:
- **Forming time:** the patrols form at the muster (12000), not at 13000, so the group can line up at the bell; dusk (13000) only assigns sectors, sets
  `coverage` and flags the band chunks.
- **Eligible = morale >= `patrol.morale-min` and not garrison**, checked at the muster. A guard that is not eligible gets patrol 0 / rank none (it stays at its
  post); its merit stays. It re-enters as a "new" Legionary when its morale recovers.
- **Leader** = best rank, then merit, then UUID, among the eligible members within 40 blocks (re-decided every 20 ticks, so an Optio leads when the Centurion falls).
- **Rank stats** are applied by recomputing `health_of(level) + bonus` and `damage_of(...) + bonus` (`apply_rank_stats`) at the muster, at dawn after E2's gear
  slot, and on a PatrolEdit; no attribute modifiers with UUIDs. If E2 changes how base health or damage is built, `apply_rank_stats` must follow it.
- **Witch merit** needs the victim: `mobs.rs` now calls `vox_guard_kill_by(killer, witch)` (one line); a witch kill is stored as +1000 in `VoxWorld.kills`, which only
  `vox_guard_kills_credit` decodes (`eval.rs`, 6 lines). With `vox_patrols` off the alpha-1 line runs unchanged.
- **Morale cap** (+30 per night) counts own kills only (via `form[0]`); group-kill morale (+5) is not capped.
- **Peaceful / no mob spawning:** morale is set to 50 at the guard's dawn (patrols on).
- **Sleep (G1):** guards sleep 23500-5000 in the billet (E2's field) or their bed; without a bed they follow the alpha-1 day.

Not done (stubbed for the playtest):
- the leader's target hand-out and the 12-block leash (followers fight with their own monster-target goal);
- the path length caps (48 / 64 with an Optio);
- the morale rule "0 on a slept night with >= 16 reachable dark spots";
- NBT of nothing new (the E0 fields are used as they are).
