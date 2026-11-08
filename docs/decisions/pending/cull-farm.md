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

**Round 2 (coordinator: the complaint is steady FPS while the eye moves).**
- *Eye cell.* A kept proof holds for every eye of the 1-block cell (`EYE_CELL`, `Query::with_eye_cell`) the eye is in: the footprint hull is taken over the
  8 corners of the eye box x the 8 corners of the target (the crossing point is monotone in every coordinate, so the extremes are at corners), planes keep
  `NEAR_GAP` from the eye box, the memo tables are keyed on the cell. Strafing, bobbing and turning the head (the eye moves by rounding noise there)
  keep every verdict until the eye leaves its cell; then one frame re-proves. Test: `what_the_eye_cell_proof_hides_is_hidden_from_every_eye_of_the_cell`
  (brute-force rays from sampled eyes of the cell to sampled points of every hidden box; the cell proof keeps at least half of the exact eye's hides).
- *Cell-level graph rule.* `Done` keeps the walk's reached components per slot, the cells it reached in start sections and the sections' `SectionVis` (which
  now stores its components' cells, ~0.5 KB per component). `unreached` asks `bounds_unreached_cells`: a box is unreached when in every section it touches
  the cells of the box are not among those the walk reached (touched is no longer enough). A room sealed in rock that shares the surface's section is hidden
  exactly (`a_sealed_room_in_a_touched_section_is_unreached_at_the_grain_of_cells`). With the seams OPEN (`vk_watertight_seams` off, GL) the border-column
  quads do not block, the rays get into the rock and the rule hides nothing more than before: sound, not useful there. `MC_CULL_KEPT=off` restores the
  section rule.
- *More kinds skipped.* Dropped items (the item frame's safety rule: no map, no glint, no translucent block, not burning), experience orbs and plain empty
  minecarts, with bounds of their own plus the shadow. Gate: `entity_skip_diff.py` on the new Rust-only scene `occl_misc` (26 entities of those kinds and
  8 item frames among mobs, hidden and in view) and `occl_zoo`, `ents_paintings`: 150 random cameras each, 0 differing frames (`MC_BE_MEMO_CHECK=1`: every
  kept verdict also proven again), about 5800 of 11900 judged entities skipped. The other scenes of the old gate (occl_hang, occl_chests, ents_items,
  ents_misc, occl_zoo2/zoo_open) need worlds that are not built on the GCP VM: not rerun.
  NOT done: players (the name tag shows through walls up to 64 blocks, the renderer queues deferred skins, held items and armour leave state), the
  other block entities (skull, enchanting table, spawner, beacon, portal leave GL state), boats, arrows, TNT, falling blocks.
- *Repro.* `/summon item_frame {TileX,TileY,TileZ,Direction,ItemRotation,Item:{id:..s}}` (and `painting`) now exists in `modern_commands` (the server
  change is only the two names and their default entities), so the farm scene has 28 frames on a pillar; spots `hidden_walk` (strafing with bobbing) and
  `hidden_turn` (the head turns every 10 ticks).

**Before / after, round 2** (`cull_farm.py after before@MC_CULL_KEPT=off`, one binary, GCP VM lavapipe, RD 16, 426x240; mean per frame over the last 400
ticks; room in the surface's section, 60 mobs, 42 chests, 14 hoppers, 28 item frames, 24 items, 6 minecarts below; "before" = the round-1 state with
`MC_CULL_KEPT=off`, i.e. the code of the user's 0.7.3 for the proofs; the VM's frame rate swings 2x, read the proof counts, the ms columns are noise level):

| spot | chest proofs/frame | entity proofs/frame | entities ms | l_blockent ms |
|---|---|---|---|---|
| still | 36.5 -> 0 | 77.2 -> 0 | 0.227 -> 0.148 | 0.116 -> 0.097 |
| strafing (view bobbing) | 42 -> 3.0 | 86.5 -> 8.3 | 0.226 -> 0.232 | 0.150 -> 0.076 |
| turning the head | 19.7 -> 0 | 30.4 -> 5.5 | 0.139 -> 0.160 | 0.083 -> 0.085 |

Everything hidden here is hidden by the section graph's walk or one proof per crowd, so the ms are small in absolute terms (the proofs succeed early); a scene
whose proofs FAIL (visible chests, the record's 1.2 ms) pays the whole budget per object and per frame without the kept verdicts: 36 -> 0 proofs is the
saving, at 5-20 us each. No GPU numbers (no PC run: the scene needs the Linux driver script; the skipped draws are fewer GPU draws by construction).

**Still open.** Players and the other block entities (above); a mob whose coarse box fails is still re-proven (12 exact proofs a frame at most);
the eye cell proof hides less than the exact one near walls (the cell is 1 block): `EYE_CELL` 0.5 would hide more and re-prove twice as often.
