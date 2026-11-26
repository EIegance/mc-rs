# LOD-PT22-GAP decisions (slice 1 of PT22-PLAN.md, 2026-11-26)

- **Near stand-in cap off by default.** `lod_draw.rs` `near_cap_from`: unset / `0` = off, `MC_LOD_NEAR_CAP=<blocks>` = the old cap with that reach (A/B). The
  cull code (`render-vk/.../cull.rs`, `lod_cull.wgsl`) is untouched: reach 0 already disables it.
- **Ring order.** `lod_order.rs`: the two nearest rings (`RINGS_BEFORE_BASE`) get ring numbers 0 and 1, the base (level >= 4) is ring 2 (`Rings::base_ring`), the
  rings further out follow (3...). Ring 0 is therefore the nearest ring, no longer the base: the `[lod-order]` log lists the nearest ring first; "ring 1 complete"
  in the rig is the first entry. With fewer than two near rings the base takes the next free number. The 95 % rule is unchanged and counts over the plan's own nodes
  (the `Rings` map is rebuilt from every new plan, so a node that left the plan never counts, a moving camera's new base members are only in the new totals).
  Decision: rings beyond the base still wait for the base (95 %): it is the "far land is never empty" picture; only the near detail no longer does.
- **Empty mesh keeps its key.** `hand_over`, the "mesh gone" arm (the section left the store / has no mesh any more): stops drawing, drops its version and size, but
  stays in `layers` (resident-empty, like the empty-quads arm) and no longer sets `ready_strict`. A plan that no longer lists the key removes it as before.
- **Seed gate start: NOT changed (judged wrong to do).** The ~3 700 "ready and empty" nodes that flip unready when `set_gated(true)` arrives late are what lets
  the coarse ancestors stand in over an unanswered area (an unanswered empty node would hide its parent: the existing test
  `a_view_filled_by_a_server_asks_for_unanswered_nodes...` asserts it). Keeping them ready would reopen the gap. Their only cost is the birth stamp, and a fresh stamp
  when the server's data does arrive is the right one for the fade-in. If the user wants it anyway: set the gate before the first plan (`lod_client.rs` seed start).
