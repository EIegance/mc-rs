# vox-scaffold (2026-11-18) - decisions the spec left open

Spec: user 2026-11-18, masons scaffold with dirt; design in `docs/extensions/villagers/THREATS.md` section 8b.

- **No setting, no version bump needed for the save:** the scaffold list rides in `ThreatState` (count in the formerly reserved header int 16, cells
  between the ledger and the siege works). An old save has 0 there and loads as before. No new block, item, packet or channel: no `COMPAT` bump.
- **Pillar, not stairs:** one 1x1 column, at most 8 blocks, hop-and-place (velocity 0.42, the block goes in when the feet clear the cell).
- **Cleanup of an orphan is the same job:** the target is the highest free scaffold block; out of reach from the ground the mason builds its own
  (temporary) pillar beside the old one. Any block above ground reachable from the ground (<= about 4 up) is simply taken away from there.
- **Interruption:** a goal change (flight, alarm) while up on a pillar teleports the mason to a free ground cell beside the column (no fall damage)
  and ends the job; its blocks stay on the list. A mason up on its pillar keeps its repair goal against the day's schedule (override pick).
- **Pit escape** only while the mason is in the repair goal (as asked), walls 2 high on all four sides and 3 free cells above, 60 ticks stuck.
  Not started when the pit cell is a ledger cell. Dirt goes on the same list (cleaned later, not by the climber).
- **Scaffold dirt is the player's to override:** a non-dirt block written into a list cell forgets the cell; dirt written by the player there is
  indistinguishable from ours (kept on the list, removed later).
- Hostile range 20 (any vanilla monster, `is_monster_kind`), const `SAFE_RANGE`. Quota: removal is not counted against 16 repairs per day.
- Not done: the mason does not climb an existing pillar (it builds its own beside it); a village at the 64-cell cap builds no more scaffold.
