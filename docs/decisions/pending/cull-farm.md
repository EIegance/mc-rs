# CULL-FARM: hidden farm objects kept costing frame time (user 2026-11-07, 0.7.3)

Record "culling 0.7.3.txt": standing still at -4799,64.6,-6449 looking at the mob farm ~8 below: work 1.2 -> 2.8 ms, w_blockent 1.2 ms, entities 0.8 ms,
ent_wet 142 / ent_skip 25, hang 33 drawn / 23 skipped, constant from frame to frame. The user's world is not available, so the causes below are read from
the code and checked on the buried-farm repro (`tools/scripts/cull_farm.py`, scene `cull_farm.sh`), not on the record's own geometry.

**Causes found (all in the proof memos of `be_cheap_culling`, `occlusion.rs`).**
1. A mob in a farm moves a little every frame, so the exact box of its proof is never the one proven before: the entity memo (keyed on the exact box bits)
   hit for none of them, and every mob the section's union proof (`group_entities`) could not hide paid its whole 150-probe budget, every frame
   (about 5-20 us each: 50 mobs = the record's 0.5 ms of the 0.8).
2. Every memo (chests, mobs) was keyed on `Source::mask_epoch`, which moves when ANY section of the window is remeshed (`replace`, a translucent
   resort): the farm's own water / redstone / hoppers, a chunk streaming in, another player building. One remesh anywhere = every kept verdict gone,
   every chest and mob proven again.
3. Not a cause: the probe cap is per object (150), not per frame; the graph rule is exact, not conservative about air paths (a cave path that turns away
   from the eye does not reach the room: the repro has one).
4. Not covered (no proof exists for them): items, orbs, minecarts, boats, other players, TNT, arrows, falling blocks are always drawn (the record has ~4-6
   minecarts 37 blocks down and a player 300 blocks off in the Deep). The recorder now counts them (`ent_other`).

**Fixes (no new setting: they are the `be_cheap_culling` row's proofs; `MC_CULL_KEPT=off` is the A/B aid, as `MC_ENTITY_SKIP=off` is).**
- Kept verdicts stand on the sections their proof read: `Source::window_epoch` + `Source::section_version(key)`; the query notes the sections `face()` reads
  while it proves; an entry is valid while those versions are unchanged (fast path: the epoch is the one it was made at). The renderer bumps a section's
  version in `replace` only when its opaque faces or the existence of its opaque list changed (a water level or a sign text remesh changes neither), and
  the window epoch when the window moves, the world is replaced or a slot gets another section.
- Movers (mobs, crowds) are proven as the box grown to a 0.5 grid (`quantize_out`), with a larger budget (400) because the answer is kept; hidden for the
  large box means hidden for every box inside it (sound; test `a_mover_is_proven_as_its_coarse_box_and_what_is_hidden_is_hidden` checks the sampled points
  against a brute-force ray walk). A mob whose coarse box is not proven gets its exact proof only for the first 12 per frame, the rest are drawn.
  Drawing a hidden mob costs its draw and no pixel; the picture is identical by construction.
- Flight recorder columns `be_cand`, `be_proofs`, `ent_proofs`, `ent_other` (the next record names what is still drawn and why).

**Decided.** The exact-proof cap (12) and the grid (0.5) are guesses from the repro; a mob at the edge of a hiding wall may be drawn where the exact proof
hid it before (never the reverse). Items / orbs / vehicles are NOT given a skip here (each renderer's GL leftovers need their own audit, see
`occlusion_audit.rs`); queue them if the next record shows `ent_other` large.

**Before / after** (`cull_farm.py after before@MC_CULL_KEPT=off`, one binary, GCP VM lavapipe, RD 16, 426x240; mean per frame over the last 400 ticks of each
spot; the room shares the surface's 16-block section, 60 mobs, 42 chests, 24 items, 6 minecarts below; the VM's frame rate swings, read the proof counts):

| spot | be proofs before -> after | mob proofs before -> after | entities ms before -> after | l_blockent ms before -> after |
|---|---|---|---|---|
| still, looking at the room | 30.3 -> 0 | 2.85 -> 0.31 | 0.187 -> 0.149 | 0.094 -> 0.079 |
| still + lamp/water churn in the room | 21.9 -> 0 | 2.02 -> 0.59 | 0.142 -> 0.125 | 0.060 -> 0.057 |
| strafing (eye changes every frame) | 42 -> 42 | 3.5 -> 4.0 | 0.111 -> 0.140 | 0.084 -> 0.106 |

All 60 mobs and 42 chests are hidden by the section graph here (skipped, 0 drawn), so the repro cannot show the record's 1.2 ms: those proofs are cheap when
they succeed. The numbers show the mechanism (kept verdicts no longer die with every remesh; movers are not re-proven every frame) not the record's size.
**Left (open).** (1) A moving eye (walking, view bobbing) still re-proves every block entity and mob each frame: a proof valid for an eye region needs the
footprint hull over the eye box (sound, about 16x the corner work) - not done. (2) The record's farm probably shares a 16-block section with the surface
(farm y 56, ground y 63): the section graph then touches the farm's sections and only the per-object proofs can hide it; a cell-level rule (the walk's
per-section component masks + a cell -> component map, 4 KB a section) would hide a sealed room exactly - not done. (3) Items / orbs / minecarts / players
(`ent_other`; items beyond 16 blocks are not drawn at all by vanilla's distance rule).
