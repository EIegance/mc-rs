# review-1124-fixes (warden / ATM-6 / cleric minions)

Decisions where the review left room (2026-11-24):

- **Minion revenge**: `monster_take_damage_parts` skips `walk_target = attacker` for a minion (same rule as `combat.rs`).
- **Warden post end**: a post also ends when its door left the village door list, when no child was inside for `LOST_TICKS` (100), or when no monster was
  within `PICK_RANGE` of the door for `QUIET_TICKS` (200). A post that ended for quiet puts its door on `WardenRt.quiet`: no new post there until a monster
  is within range again (else the same scan would re-pick it). Cleared when the village's alarm ends.
- **ATM-6 stale Need**: no format change, no COMPAT bump. `ClientSession::on_chunk` ignores a chunk it did not ask for (held pack, index outside the offer,
  chunk that does not continue the pack) and restarts a pack on offset 0. `ServerSession::on_need` restarts an already queued, part-sent pack from byte 0
  (the client's `Need` comes after its reset). No client re-request on a mismatch (it would restart the pack on every ignored chunk).
- **ATM-6 oversize publish**: `Host::offer_content` returns `Err`; the previous offer stays and the publish / remove reply carries a note. A world cannot
  exceed 64 packs (`add_pack` refuses), so in practice the limit hit is the 32 MiB total.
- Low items 5-10 not done.
