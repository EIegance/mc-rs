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

RESULTS_TABLE
