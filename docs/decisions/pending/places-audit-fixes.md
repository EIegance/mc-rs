# places-audit-fixes (branch places-audit-fixes, audit `U:/mcwt/reports/places-audit-1124.md`)

Overhaul-only (`world/vox`); nothing changes with VOX off. No setting, no packet, no COMPAT bump (runtime state only).

Fixed: S1 S2 S3 S4 S5 S6 S7 S8 S9. Left: M1 (hurt villagers never heal: waits for the user's answer; `attend.rs` untouched).

Decisions (closest to the spec, say if you want another):
- S1: a waiting cell is held in the village's `taken` grid like a seat (the heart lattice, other chests' and stalls' waiting cells, `crowded()`
  all see it). A queue position whose cell another villager holds answers `Full` (asked again after the mingle period) instead of a shared cell.
- S8: a waiting cell a player built on is dropped from the anchor's queue when it would be given (a block read per new waiter only).
- S7: chest, station and bed anchors read their block once per claim. A changed block rebuilds the anchor (holds let go). A block that is
  gone (air, loaded chunk) empties the anchor: every claim answers `Full` until a block stands there again. An unloaded chunk counts as unchanged.
- S3: a role's outer claim (garrison, muster) at a full heart takes an outer seat from a lower-priority holder (a gatherer, whose goal
  re-picks; S4 makes the goal end). A muster that still gets no seat lines up at the bell (the pre-P6 formation); its goal's 20-tick refresh
  asks for a seat again (S2: `PHASE_MUSTER` joins the re-claim branch).
- S2: a muster walk that gives up takes another outer seat (`place_shuffle`), also when it is not near the seat.
- S4: a `PHASE_PLAZA` goal that lost its hold takes the same seat again at the next pick (10 ticks) or ends.
- S5: with `vox-village-life` and `vox-village-work` both off the show / alarm / muster walks to the bell and never uses the places.
- S6: a rope with no seat falls back to the walk to the bell's floor (the ringer / Consul goal starts).
- S9: fixed in `vox_event_tick` (a villager with no vanilla village walks to its target and stands) instead of `vox_sick_pick`, which is left alone for M1.

Town-bench recorded states: see the report (none re-recorded unless noted below).
