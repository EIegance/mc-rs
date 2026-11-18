# lod-churn: the LOD that "never settles" at taiga (446,-103) and forest (302,136)

Cause: not the LOD plan. The look rigs pin the player's body (no-clip, flying) to the scripted pose every tick, but the world is SURVIVAL:
the server has no flight for it, moves it by the packet, finds the move blocked by the terrain / `moved wrongly` (handler.rs) and teleports it
back to the spawn chunk (10,16). The client then flips between spawn and pose every few ticks (the `[lod-ring] player (10,16)` / `(27,-7)`
lines alternate 356 times in one run; the settled jungle spot has one). The LOD plan's camera jumps 300+ blocks each time, the mesh queue is
cancelled and made again (`apply_plan`: `moved` -> `cancel_queued`), 250k mesh jobs per 2400 ticks, "waiting" stays 320-640. The real chunks
at the pose were never sent either.

Evidence: the same spot, same exe, world made creative (the server leaves the body alone): one ring line, `waiting 0` at tick ~1100 in the first
(cold) round, 10k mesh jobs by tick 1100 against 260k.

Decision: the rigs make the copied world creative (`tools/scripts/rig_creative.py`, called from `lod_seam_shots.fresh_world`);
`MC_RIG_SURVIVAL=1` keeps survival. No game change: a plan that sees its camera jump 300 blocks every 3 ticks cannot settle, and real play does not do that.
Side effect: the HUD of rig pictures has no hearts / food bar (creative), truth and test alike. Earlier look pictures taken where the terrain
blocked the pinned body (any spot the server pulled back) were shot at the wrong place with a flipping camera.
