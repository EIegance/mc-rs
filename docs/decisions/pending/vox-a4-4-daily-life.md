# VOX A4-4 daily life, server half (decisions)

Spec: `U:/mcwt/reports/vox-alpha4-proposal.md` A4-4 row and paragraph; Q5 answered by the recommendation (rain: shelter, thunder cancels the gather). No visitors.
Five switches, all default on, page Schedule, apply to the next tick (server setting file keys): `life.carry`, `life.rain`, `life.chatter`, `life.friends-home`,
`life.dusk-watch`. Everything runs under `vox_village_life` and the alpha 3 audience rule (`beats.player-range`, 0 = off): no player near, nothing is computed.

- **Carry.** Bit `flag::CARRY` (1<<28, runtime, stripped on load) set by the beat tick on a work visit, cleared by the goal's stop; `show::tick_held` shows
  `carried_item(prof)` in equipment slot 0 (fish 349, wool 35, book 340, paper 339 for the cartographer, brick 336, leather 334, arrow 262). The toolsmith carries nothing
  (its tool is in the hand). Nothing moves. Fletcher (to the guards' post, weaponsmith) and leatherworker (armorer, cartographer) got work visits so that arrows and leather exist.
- **Rain** (`is_raining`): no work visit starts (the work itself continues); a villager that would wander (jobless, nitwit, the morning) or whose gather it is in thunder
  walks to its bed and waits within 3 blocks (a bedless one: the vanilla goals; in thunder the gather is gone for it too). Children at play wait at the family bed;
  friends stop meeting. Meal, sleep, bell call and alarm are untouched. A villager under a roof is not special-cased: it goes home too (stable target, no oscillation).
  Without a player near the plain schedule runs (a village nobody watches still gathers in thunder; the social need's 1-of-2-days rule absorbs the difference).
- **Chatter.** The lead of a friend pair (lower uuid hash) plays `mob.villager.haggle` (volume 0.6, pitch 0.9..1.1 from the pair hash, no Random) every 200 ticks
  (phase `time + id`) while its friend is within 3.5 blocks.
- **Friends home.** The pair the gather found (kept in `rt.beats.pairs`, never saved) walks to the lead's bed from tod sleep-start - 300 to + 300 (plain clock),
  only when the villager has eaten or is already in the sleep phase and not in bed; then each goes to its own bed. Needs the gather of the same day (a village nobody watched has none).
- **Dusk watch.** In the last 500 ticks before `guard.patrol-start` (not before the muster) a child of a village with an eligible patrol guard (one entity query a day
  per bell) leaves its bed or play, stands 3..5 blocks from the bell, faces it and waves (`act::CELEBRATE`, an existing pose). "The gate" is the bell (the muster point).
- Bench: `TOWN_BENCH=gather|dusk|day|night|dawn`, `TOWN_LIFE=0` (switches off, A/B in one binary), `TOWN_WEATHER=rain|thunder` (town_bench.rs).
- COMPAT: no new packet, block or item; the flag bit never leaves the server (the client metadata uses SLEEPING_NOW / ANGRY_NOW only). No bump.
