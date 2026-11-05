# PERF-ENT-FARM: a hidden mob farm costs more than a visible one

User 2026-11-05: facing a farm of ~300 mobs hidden behind terrain, fps 600-700 -> 180-220 (flight record: world 4.1 ms, entities 1.2, ~2.7 ms in no
named span). Repro: `tools/scripts/farm_repro.py` (Azure, lavapipe, dedicated server on 127.0.0.1, superflat: a sealed lit box of 250 persistent
zombies / skeletons / creepers behind a stepped hill, the same box with its roof off seen from above, and a "buried" farm: 250 mobs in a lit room
under a stone ground, 44 blocks off and 8 below the eye, like the user's).

**Cause found (entities).** Every hidden mob was still drawn *dry* (C1 / SOD-9: its whole renderer ran, only the model parts' lists were left out),
so a hidden mob cost about as much CPU as a visible one plus its proof (buried: 0.64 ms for 250 hidden mobs vs 0.06 looking away). The record's
entity draws did not say "dry", so they looked drawn.
**Fix (perf layer, default on, no setting; `MC_ENTITY_SKIP=off` for A/B).** `occlusion::Query::verdict`: skip / dry / draw. A mob is *skipped* (its
renderer not run at all) when (1) its kind's renderer leaves nothing a later draw reads (`skip_safe`: zombie, pigman, skeleton, creeper, spiders,
cow, mooshroom, pig, sheep, chicken, squid, witch, blaze, silverfish, villager, wolf, ocelot, golems, ghast, bat; not the enderman (shared
Random), slimes (leave GL_NORMALIZE on), horse (kept tracks), wither / dragon (boss bar), players, named / leashed / riding / arrow-stuck mobs or
the targeted one) and (2) everything it draws is hidden: `skip_bounds` = model bounds + the shadow's cells. Order: the section graph's walk for
those bounds; one proof per crowded section (`group_entities`: the union of a section's mobs, 3 or more, one object's budget); the model parts' rules as
before; only for a mob already proven dry the proof of its skip bounds. Decided: no GPU occlusion results for entities (2-3 frames late: an entity
coming into view would be skipped for 2-3 frames; not identical).
**Proof of identity.** `MC_GFX_DIFF=entity_skip` (`tools/scripts/entity_skip_diff.py`, lavapipe): 200 random cameras each on farm_rooms (new
Rust-only scene, occl_caves' 480 mobs seen from the slab top), occl_caves, occl_chests/corner/f5/glass/names/open/shadow/window/zoo/zoo2/zoo_open,
ents_hostile/misc/passive/villagers/wolves, n1_mobs, n1_zoo2: 0 differing frames, 20 393 of 50 723 judged entities skipped.

**Flight recorder.** The `world` stage is now split: w_setup, w_sky, w_update (chunk update + pick + counts), w_clouds, w_prep (fog, graph camera,
dynamic lights), w_blockent, w_water (translucent passes), w_outline, w_weather, w_hand (from the frame log's laps; one clock read per lap) plus
counts ent_wet / ent_dry / ent_skip; entity draw lines end in ` dry` for dry draws. The user's ~2.7 ms unnamed was NOT reproduced (repro: unnamed
0.3-0.5 ms median, mostly w_update spikes while streaming); the next record names it.
**Not changed.** Packet rates (velocity / move / head packets per mob are the vanilla tracker's); C1's per-entity proof for mobs the graph reaches
(bounded by its budget).

**Before / after** (Azure lavapipe, RD 16, 426x240, `MC_ENTITY_SKIP=off` / on, same binary, medians of the last 20 s of each spot, main-thread ms;
two rounds ab2 / ab3, the shared VM moves the frame rate by up to 3x between runs, so read the entities column):

| spot | mobs judged / skipped (on) | entities off -> on | world off -> on | unnamed off -> on |
|---|---|---|---|---|
| buried farm (44 off, 8 below) | 250 / 250 | 0.62-0.65 -> 0.16 | 1.6-2.1 -> 1.2-1.4 | 0.33-0.95 -> 0.38-0.85 |
| sealed box behind a hill, near | 216 / 216 | 0.54-0.55 -> 0.10-0.15 | 1.2-1.3 -> 0.5-1.0 | 0.12-0.14 -> 0.05-0.14 |
| sealed box behind a hill, far | 160 / 152 | 0.64-0.74 -> 0.55-0.57 | 1.4-1.6 -> 1.5-1.7 | 0.12-0.15 -> 0.12-0.16 |
| open farm, all in sight | 214 / 0 | 0.71-0.76 -> 0.51-0.83 | 1.0-1.1 -> 0.6-1.2 | 0.12 -> 0.05-0.13 |
| plains, looking away | 0 | 0.05-0.06 -> 0.06 | 1.2-1.3 -> 1.3-1.6 | 0.13-0.14 -> 0.15-0.18 |

Left: "far" keeps ~0.5 ms of C1 proofs (about 24 mobs the graph reaches through the box's edge sections, behind a stepped hill: a failing proof
spends its whole budget, ~20 us here; the union of a section does not prove there). The 2.7 ms the user's record has outside the named spans is
not in this repro; the w_* stages will name it in the next record.
