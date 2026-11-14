## D-pending: fishing bobber crashes and the Deep item cell test (2026-11-13)

What
- `player_use_fishing_rod` no longer panics when the bobber the player holds is not in the player's world.
  Vanilla `retrieve()` runs on the object `player.fishingBobber` names, wherever it is:
  - another dimension (a nether portal keeps the player object): `Net::reel_in_other_dimension` (interact.rs) swaps into the bobber's
    world, runs `bobber_retrieve` there (fish lands there, stat event), collects the experience orb in `World.foreign_spawns` and adds
    it in the thrower's world after swapping back; the wear goes to the thrower's world through `World.foreign_reel`.
  - a chunk that unloaded: `World.stranded_bobbers` keeps the bobber that `tick_entities` drops for an unloaded chunk (never ticked
    again, `fishingBobber` still names it); the reel runs on it (the fish is refused by the unloaded chunk, as `World.addEntity` does).
  - a hook that names nothing (not reachable in vanilla): dropped, wear 0, no panic.
- A bobber hooked to an ender dragon part whose dragon left the map: the part is never `removed` in vanilla and keeps its last box,
  so the bobber now stays where it is (the thrower checks still apply) instead of panicking. Non-part entities already cleared the
  hook on `removed`.
- Deep (min_y < 0) only: `item_tick_rest` floored x and z as well as y for the "moved to another block" test; vanilla truncates all three
  `(int)`. Now x / z always truncate, only y floors below row 0. Vanilla bounds are unchanged.

Why: crashes at fishing.rs:569 / :181 and the parity read `parity-read-fishing-xp.md` (items 1-3).

Alternatives: clearing the player's hook on dimension change / unload (not vanilla: the old bobber would stay in the world and the
reel would differ); freezing a dragon-part bobber at the last tick's position is exact except for a possible one tick lag when the dragon's
last tick runs after the bobber's.

Evidence: tests `fishing::tests::{a_bobber_hooked_to_a_part_of_a_gone_dragon_stays_put, a_bobber_of_an_unloaded_chunk_is_reeled_in,
a_stranded_bobber_in_an_unloaded_chunk_drops_no_fish, a_hook_naming_nothing_is_dropped}`, `fishing_dim_tests`, `crash_fix_tests::
an_item_changes_*`. No oracle probe (suggested: `fishxdim`, `fishdragon`). `bp_fishing` (modern) bobbers across dimensions reel in the
bobber's world completely (the modern retrieve adds its orb there).
