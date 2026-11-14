# VOX A3-6 Living-village content (beats), builder decisions 2026-11-14

User: "We're not doing visitors" (struck from PLAN / LIVING-VILLAGE); "just do whatever is next" = this package. Code: `world/vox/beats.rs`, `vox_ext/beats.rs`
(rules, caches), tests `world/vox/beats_tests.rs`. Hooks: `schedule.rs` (a child's pick, the adult's last step, `PHASE_BEAT` 12, the gather loiter step), `sleep.rs`
(`BED_YAW` visibility), `vox_ext/mod.rs` (`rt.beats`). Under `vox_village_life`; no new switch; 10 keys in `villagers.properties` (section Schedule).

Keys (defaults): `beats.player-range` 64 (0 = beats off), `beats.slot-ticks` 1200, `beats.min-ticks` 400, `beats.max-ticks` 1200, `beats.work-chance` 40,
`beats.nitwit-chance` 70, `beats.friend-chance` 70, `beats.child-hop-ticks` 200, `beats.family-bed-radius` 24, `beats.points-radius` 32.

Decisions (the spec left them open):
- **No RNG, no state to save.** Every choice is a hash of (uuid, day, slot or hop). A beat is cached per villager (`rt.beats.cur`) so its target is stable through
  the slot (the goal restarts when the target changes). Off = no `Random` draw; the gather loiter keeps its draw when no friend spot applies.
- **"Cached by the dawn pass"**: the dawn eval has no interest-point cache, and `scan.rs` stays untouched. The cache is built lazily once a day per anchor (the job
  site, or the bell) from the POI index (`beat_points`), plus one entity query per child / friend-seeker per day. Nothing is scanned per tick.
- **Audience rule for everything**, children's bed included: no player within `beats.player-range` of the villager = the plain schedule (vanilla goals for a child).
- **Children's bed:** the nearest adult's bed within `beats.family-bed-radius`, chosen once a day. The child lies on the foot half and does not take the bed's occupied
  bit. No adult bed near = vanilla night. A hit or a missing bed ends it for the night (`DEAD` target); no flag is set, so no dawn-eval change for children.
- **Children's play:** every hop the pack (same bell / bed + day + hop = same spot) runs to a ring cell near the bell (8) or the family bed (5), each child jittered.
  This is the "tag": running packs, no chase entity logic.
- **Nitwit:** in the work window, per slot: 1/3 sit at the bell (SIT pose), 1/3 watch a workstation near the bell, 1/3 vanilla wander.
- **Work beats (6 professions):** fisherman -> fletcher / butcher / Consul; shepherd -> leatherworker / fletcher; librarian -> cartographer / Consul / cleric; cartographer
  -> Consul / librarian; mason -> guard post / toolsmith / armorer; toolsmith -> farmer / fisherman / shepherd / mason stations. Only after the villager worked today
  (`WORKED`), so the need is never starved by beats. The farmer, butcher, cleric and the smiths keep their own goals.
- **Friends:** the villager of the same bell with the lowest pair hash (symmetric); the pair rolls `beats.friend-chance` together and both stand at the ring cell
  (2..3 from the bell) the pair hash gives, inside the gather goal (MET, sharing, breeding unchanged). Not every villager is in a mutual pair; a one-sided friend
  waits alone at its own spot. Nitwits, guards and bandits have no friend. "Walk home together" is not built.
- Held items / carried hauls and emote bubbles are not part of this package (round 17: no bubbles).
- Bench (3 x 30 villages, player at the middle bell, beats on vs `beats.player-range=0`): `bench_beats_tick` (ignored test), numbers in the report.
