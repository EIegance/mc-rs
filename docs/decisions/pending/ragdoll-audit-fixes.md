# ragdoll-audit-fixes (audit 2026-11-24, M1 + M2)

- M1 tunnelling: the block-collider query box of `Body::refresh_blocks` now also covers the sweep of this tick (the fastest part's
  velocity x 0.05 s per axis, plus 0.5 blocks), but only when the sweep is over 0.5 blocks. REACH (1.5) already covers slower parts, and
  extending the box for tiny velocities changed the box set every tick, woke the body and kept it from sleeping (seen in the first run).
- Safety net 1 (phys): when the torso centre was out of every block box before the tick and is inside one after it, the parts go back to
  their pre-tick frames at rest.
- Safety net 2 (mod.rs): when the point 0.1 above the player's new feet lies in a block's box, the entity stays at the body's last
  accepted position that tick (no move into a block).
- M2: `ragdoll_tick_player` ends the body (End message to the viewers, hold released, nothing moved) when `self.players` no longer has the
  eid (idle kick, disconnect), and releases the hold when the entity is gone.
- Not done (should-fix): S1-S8 of the audit stay open, they are not small and safe (S4/S5 change the kick model, S8 needs a spatial query).
