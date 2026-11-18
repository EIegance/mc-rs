# vox-h4: patrols - a remembered leader, a heading from the march, one member query a step (2026-11-17)

Slice H4 of `U:/mcwt/reports/vox-hard-fable.md` (F8: #11, #12, #15, #16), finished from Fable's skeleton 477e6e948. Written without compiling.

- **One record per patrol** (`VoxRuntime::squads`, `SquadRt`): leader (id, UUID), heading, the leader's last noted position, the member ids and
  the world time they were gathered. Key: (the guards' vanilla village arena index, patrol id), the same identity the alpha-2 member filter
  (`m.vil.village == ax.vil.village`) already used. Fable's key (arena index without the Option) dropped guards that have no vanilla village.
- **Member list cache (#16).** The first member that steps after the list is `patrol.leader-scan` ticks old rebuilds it: one `vox_villagers_near`
  box (40 x 24, as before) around the *leader*. Everyone else reads the ids and looks each up live (positions, health). `vox_leader_scan` uses the
  list while it is fresh. Counter `rt.squad_queries`: 12 guards over 200 ticks = 20 queries (old code: about 140).
- **Leader.** Kept while it is fit: alive, an adult guard of the patrol and village, no bandit, `eligible` (morale, no garrison). Else an election
  over every loaded member of the patrol (one entity-map pass, only on a lost leader: the first step of a night, a death, a load) by rank, merit,
  UUID. Distance plays no part, so a straggler regroups on the real leader and never leads itself (#12).
- **Not taken from Fable:** handing the lead over when the leader drops below its retreat line. ALPHA2.md says the group goes home when the leader
  drops below 40 % and the next rank takes over only on the leader's death; that stays. (Fable's `keep_leader` would also have re-elected the same
  hurt Centurion, as the election ignored fitness; removed.)
- **The muster drops the village's records**, so each night starts with the Centurion at the bell (a kept Optio from last night would otherwise lead).
- **Heading (#11)** from the leader's movement (`ranks::heading_step`, `HEADING_MIN_STEP` 0.5 blocks), never its yaw; a new record starts from the
  leader's yaw until its first step; a new leader keeps the patrol's heading.
- **Coverage after a load (#15).** A patrol step inside `[guard.patrol-start, guard.patrol-end)` of a village with no `covered_by` entry runs the
  dusk again (same sectors: they depend on the night). Village by `vox_guard_village` (the dusk's own guard filter), not the arena mapping. The
  dusk always writes an entry, so it runs once per village and night; outside the window it never runs.
- **Bows:** nothing patrol-specific (user: no archer rows); H3's `archers.rs` rules apply to patrol members as to any guard.
- **No settings**: the commit added no keys; the new numbers are consts (`SQUAD_RANGE_H/V`, `SLOT_HURRY_DIST` 4, `SLOT_HURRY_SPEED` 0.7,
  `SQUADS_KEEP` 256).
- Found on the way: a ticking entity stays in the map as a husk (`entity_working_copy`), so the old `vox_squad` counted the asking guard twice
  (its own row and its husk) - sizes and slots were off by one. The new code skips its own id. The comment on `vox_villagers_near` ("not the one
  that asks") is stale.
