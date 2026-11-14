# VOX alpha 3 audit (read-only, architect, 2026-11-14)

Scope: `docs/extensions/villagers/` (PLAN, ALPHA2, LIVING-VILLAGE, TEST-PLAN), `U:/mcwt/reports/villager-alpha2-review.md`, `vox-alpha2-*.md`, code on main 17d8dbc5e
(`world/vox/*`, `vox_ext/*`, client `vox_show.rs`). Out of scope (running elsewhere): VOX-TRADE-UI, VOX-JOBLESS (jobless spawn, clothes, nitwit look),
WS-RENDER-1113, BARREL-PLAIN. Of the alpha-2 review, H1, M1-M5, L1, L2, L6, L10 are fixed on main; L3, L4, L5, L7, L8 and part of L9 are still open.

## Findings, ranked by what a player notices
| # | what | where | player impact | size |
|---|---|---|---|---|
| F1 | **There is no bell block.** Id 216 has no block, texture or function ("no texture, no function yet"). The kit puts no bell on the well. Tests pass only because they write the raw id 216 into the world. Everything that needs a bell is dead in real play: the bell chest (`larder.rs` `v.bell?`), funerals, the promotion and feast shows, the alarm ring (`events.rs` `vox_nearest_bell`), and the Ledger room check (`scan.rs:433`). With no valid Ledger there is no Consul and no `rec.ledger`, so no Town/City tier, so no feast or festival, and every player pays the +50 % stranger fee in every village (`trade.rs:437`). L2 armorers and weaponsmiths sell item 216 (`trades.rs:364,373`), which is not a valid item | `mc-backports/src/ids.rs:23`, `bp_ext/vox_blocks.rs:234`, `kit.rs:4`, `tests.rs:108` | very high: half of alpha 1+2 cannot happen; ALPHA2 checklist rows 9, 12-15 and the TEST-PLAN bell and Ledger rows cannot pass | M |
| F2 | **Walks longer than ~16 blocks fail.** VOX goals call `nav_move_to` directly with the villager follow range of 16 (`entity.rs:3946`). Vanilla's `PathFinder` only expands nodes within `range` of the target (`PathFinder.java:115`), so there is no path to a target 17+ blocks away. Vanilla villagers step with `findRandomTargetBlockTowards` instead (StayIndoors, `villagers.rs:425`); VOX retries the same failing path every 40 ticks (`schedule.rs` goal tick). Result: villagers freeze when the bed, job or bell (search radius 48) is far away; muster followers never reach the bell; hunt spots are radius..radius+24 from the centre (>= 32), so the leader never leaves the bell; hurt guards cannot retreat home; regroup beyond 24 fails | `schedule.rs:203`, `patrols.rs:360-466`, `clerics.rs`, `events.rs`, `larder.rs`, `pens.rs` | very high: "villagers stand still", "patrols never go out". **Verify first** with a world test (bed 30 blocks away on flat ground) | M |
| F3 | **Villagers never lie in bed.** `flag::SLEEPING_NOW` (`types.rs:244`) is never set, so the client's lying pose (`entity_render.rs:809,2182`) never shows; at night villagers stand next to their beds. The alarm's "skip sleepers" filter (`events.rs:236`) is blind too | `schedule.rs` PHASE_SLEEP | high, seen every night | S-M |
| F4 | **Morale drains the patrols away.** Morale is -15 per dawn (`config.rs:522`) and +10 per kill, and a guard needs 30 to patrol. With F2 (no hunting) and coverage refusing 50 % of spawns, a guard at 50 drops below 30 after 2 kill-less dawns, so patrols dissolve by night 3. Once coverage is gone the spawns return, then the kills, then the patrols: an oscillation | `guards.rs:34-89` | high: "patrols worked for two nights, then stopped". Question Q1 | S |
| F5 | **Alpha-2 stubs.** Patrol leash and target hand-out: followers chase with their own ActiveMonster goal (range 16) and break formation (`patrols.rs:332-393`). No path caps (moot until F2). Dark-spot morale rule (leave it off until Q1 is answered). The 2 vault guards wander (`hostile.rs`). No title when the player enters a village. The bell uses the placeholder `note.pling` (`events.rs:351,371`). L4: billets and forge caps apply a day late. L7: `rt.cleric_cd`, `rt.alarm` and `rt.titles` are never pruned | as listed | medium: formation breaks on first contact; iron gear a day late | S each |
| F6 | **The village moves in lockstep.** `rules::activity` (`rules.rs:160`) has no per-villager ±600 offset and no per-profession window (LIVING-VILLAGE G10, section 1). The whole village turns around on the same tick at 2000, 9000 and 12000 | `rules.rs`, `schedule.rs:54` | medium-high: looks robotic | S |
| F7 | **Children have no schedule.** `vox_pick` returns none for `age < 0` (`schedule.rs:59`): no bed and no play windows (PLAN 1.2). Children roam at night while the adults sleep | `schedule.rs` | medium | S-M |
| F8 | **Gaps in the work show.** `work_effect` (`client/src/vox_show.rs:134`) gives the fisherman, fletcher, leatherworker, Consul and nitwit nothing; the shepherd and mason get a sound only; the farmer gives off trade sparkles (`happyVillager`) every 10 ticks for 7000 ticks. Re-roll day is silent | client `vox_show.rs`, `eval.rs:316` | medium | S |
| F9 | **Performance with 50-200 villagers.** (a) Each villager's dawn runs its own walk flood (`scan.rs:248`: SipHash `HashSet<(i32,i32,i32)>`, up to 3072 cells) plus its work box, staggered only by `id % 100` (`eval.rs:62`). The PLAN 3 read budget (4,096 reads per tick, one walk graph per village) was never built: about 2 full evaluations per tick for 100 ticks at 200 villagers, and they collide after `/time set`. (b) `vox_pick` and its 4 override picks run every tick for every villager through goal-continue (`schedule.rs:146`). (c) A solo guard with no spot found retries 8 candidates every tick, with no backoff (`patrols.rs:416`, `dt = 1`). (d) `deposit_split` allocates 2 Vecs per tick while the bell chest is full (`larder.rs:83`). (e) `vox_alarm_look` makes 2 full `entity_map` scans per village every 20 ticks at night (`events.rs:211,229`) | as listed | dawn tick spikes; steady cost above the PLAN 3 target (2 us per villager) | M |
| F10 | **Bugs found by reading.** The bell chest accepts only `BlockEntity::Chest` (`larder.rs:96-102`): check barrels after BARREL-PLAIN lands. L3: the count is one short when a bandit is marked inside its own tick. L5: the vault door row can load chunks synchronously. L8: a spawned bandit is found by its position | `larder.rs`, `hostile.rs` | low-medium | S |

Not proposed (user decisions): gossip and per-player prices (round 4, PLAN intro), names and bubbles (round 17), golem summoning by villagers (PLAN 1.12 keeps
the 1.6.4 rule), raids (round 7: a later backport), creeper repairs (round 17: "not for now"). Built, but not reachable until F1/F2 are fixed: almost all of
alpha 2's show content.

## Questions for the user (recommendation first)
- **Q1 Morale (F4):** (a) *recommended:* a night patrolled to dawn costs no morale; -15 only for a guard that neither patrolled nor slept, and kills still add;
  (b) keep -15 every dawn, as PLAN 1.8 says (patrols fade in safe villages: "guards lose levels" is the stated purpose); (c) a covered sector counts as +5 morale per night.
- **Q2 Alpha-3 content after the fixes:** (a) *recommended:* work beats + children and nitwit life + friends (LIVING-VILLAGE 1, ranks 4/11), then (visitors struck, user 2026-11-14) 
  loom/grindstone/cartography functions; (b) visitors first; (c) the chronicle and weddings first.
- **Q3 A player rings the bell:** (a) *recommended:* by day it calls a gather (villagers within 48 walk to the bell for 600 ticks); at night with a hostile
  in the village it starts the alarm; (b) sound only.

## Alpha 3 packages (disjoint files; each runs `preland.py --quick --vm gcp`; one INTEG merge for the parallel ones)
New `villagers.properties` keys only, no new switch: `schedule.offset` 600, `walk.giveup` 600, `dawn.read-budget` 4096, `bell.call-ticks` 600 (A3-0 adds them).

**A3-0 contract (coordinator or Haiku, S, lands first).** `vox_ext/config.rs`, `mc-settings/src/ext_vox.rs` (the 4 keys; `ext_schema.rs` pins them),
`vox_ext/mod.rs` (`VoxRuntime.assign: HashMap<u64, u64>`, member -> target), `world/vox/mod.rs` + NEW `world/vox/walk.rs` with
`pub(in crate::world) fn vox_walk_to(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, to: (f64, f64, f64), speed: f64, safe_fall: i32) -> bool`
(body for now: `nav_move_to`). Test: `ext_schema`.

**A3-1 Bell block (Sonnet, M; starts after WS-RENDER-1113 and BARREL-PLAIN land, same files).** `mc-backports/src/ids.rs` + block rows, `bp_ext/vox_blocks.rs`,
`client/src/vox_blocks.rs`, `mc-backports/assets.tsv`, `structure/village/kit.rs`, the recipe table. Bell 216: floor-mounted bell shape, texture from the user's modern
jar (`entity/bell/bell_body.png`, with a fallback); sound `bp.bell.ring` (`sound/bp/bell/ring.ogg`, fallback `sound:note.pling`; export the name as `BELL_RING_SOUND`).
Hitting or right-clicking it rings it (sound + swing); Q3 behaviour through the existing `vox_events_alarm` plus a `rt.alarm`-style call. The kit puts it on the
well (no draw from the vanilla Random). Item 216 becomes valid, so the trades work. Tests: place/break round trip; `vox_nearest_bell` finds a placed bell; a Ledger
room is valid next to it; the kit's bell keeps vanilla's Random draws identical with the switch on and off; item 216 has a name and places.

**A3-2a Walks, sleep, offsets (Sonnet, M-L; after A3-0).** `world/vox/{walk,schedule,larder,pens,events,clerics,rules}.rs`, NEW `world/vox/sleep.rs`.
- `vox_walk_to`: within follow range - 2, `nav_move_to`; else a step with `target_finder_ext(14, 3, towards)` (the StayIndoors pattern), repeated when the
  path is done. After `walk.giveup` ticks without progress the target is unreachable for the day (need hint "Couldn't reach ..."). Replace every
  `nav_move_to` in the VOX goal ticks of these files.
- Sleep (`sleep.rs`): within 1.5 blocks of the bed head, snap onto the bed (yaw from the bed meta), set `SLEEPING_NOW` and the bed's occupied bit; wake
  (clear both, step out) on damage, an alarm or the end of the phase (`vox_goal_stop`).
- Offsets: `tod + hash(uuid) % (2 * offset + 1) - offset` in `vox_pick` for non-guards, only with `vox_village_life` (off = alpha 1).
  `vox_pick` re-picks every 10 ticks (immediately when an alarm starts). L9: the deposit check at most once per 20 ticks. Bell sound `bp.bell.ring` in `events.rs`.
- Tests: a villager 40 blocks from its bed reaches it by 13000 (flat world); a walled-off bed gives the hint and the villager stops trying; sleeping is set in
  bed and cleared by a hit; offsets spread departures over 1200 ticks; a full chest makes no Vec per tick.

**A3-2b Patrols finish (Sonnet, M; after A3-0, parallel to A3-2a).** `world/vox/{patrols,guards}.rs`, `vox_ext/ranks.rs`. Leader scan every 20 ticks
(16, or 24 while hunting): assign the nearest free member to each hostile within 12 of the leader (`rt.assign`); a follower drops a target more than 12 blocks
from the leader (the leash). Hunt spot within path 48 (64 with an Optio alive) through `vox_walk_to`, 600-tick timeout. A failed spot pick backs off 40
ticks. Morale per Q1. Tests: a follower drops a zombie 14 blocks out; the nearest member is assigned; the leader reaches a spot 40 blocks out; a solo guard tries
at most 8 candidates per 40 ticks.

**A3-3 Dawn and performance (Sonnet, M; parallel).** `world/vox/{eval,scan,village_data,barracks,gear}.rs`. One walk flood per village per dawn (the reached
set from the bell; each villager checks its bed and job cells; FxHash); a dawn queue with a `dawn.read-budget` per tick in place of `id % 100`. L4: the village
slots run before the villagers' dawn. L7: prune `rt` maps in the village pass. Re-roll day: status 14 + `mob.villager.yes` when a player is within 32. Bench:
PLAN 3 world (3 x 30) plus a 200-villager world, instruction A/B: steady <= +3 %, dawn peak <= +1 ms. Tests: dawn results match the per-villager flood on the
Testville fixture; the read budget holds; billets give gear the same day.

**A3-4 Client look (Sonnet, M; after VOX-JOBLESS and VOX-TRADE-UI land).** `client/src/{vox_show,entity_render,mob_models,vox_ui}.rs`,
`client/src/net_client/entities.rs`, `mc-server/src/vox_net.rs`, `mc-net/src/vox_channel.rs` (Title kind 2 "enter"). Lying flat on the back in the bed (not the
dying roll). Work effects: fisherman splash + quiet `random.splash`, fletcher `crit`, leatherworker `iconcrack_334`, shepherd `tilecrack_35`, mason
`tilecrack_1`, Consul `enchantmenttable`; the farmer's sparkle once per 60 ticks. Entering title: village name + tier, at most once per village per 5 minutes.
Tests: pose and effect tables; title throttle; Title kind 2 codec.

**A3-5 Hostile finish (Sonnet or Haiku, S; parallel).** `world/vox/hostile.rs`, `vox_ext/hostile.rs`. 2 bandit guards hold the cell in front of the vault
door (6-block leash, return after a chase); L3 (count the ticking bandit), L5 (door row in the ground check), L8 (spawned id). Tests: 2 guards stay within 6
of the door over a day; the conquest comes exactly at the last guard.

**A3-6 Living-village content (after Q2 and A3-2a; L).** NEW `world/vox/beats.rs`, `vox_ext/beats.rs`, one hook line in `schedule.rs`: children (bed with the
family, play 3000-6000 and 10000-12000), nitwit beats, friends pairing at the bell, work beats for 6 professions to interest points cached by the dawn
(LIVING-VILLAGE 1 and 6; no new scans, only with a player within 64). Plan its numbers after Q2.

Order: A3-0 -> {A3-1, A3-2a, A3-2b, A3-3, A3-5} in parallel (A3-1 waits for the two running block jobs) -> INTEG + the alpha-2 checklist re-run -> A3-4 -> A3-6.
User test after the INTEG: ALPHA2 checklist rows 1, 6, 9, 12-15 with a crafted bell, plus "villagers walk 30+ blocks home and lie in bed".
