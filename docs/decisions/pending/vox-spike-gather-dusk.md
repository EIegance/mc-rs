# vox-spike: the gather and dusk spikes (perf)

Cause: a spawned or bred villager has uuid (0, 0) (uuids are random in the original and kept zero here for the oracle). The G10 day shift
(`schedule.offset` +-600 ticks) and every beat hash (`uuid_hash`) are taken from the uuid, so all villagers of a town had the same shift (-600) and the
same beats: the whole town started the gather at tod 9600, the meal at 11600 and the sleep at 12600 in one tick (200 path searches at once, the
VoxSchedule goal start is not under the A4-5 path budget). Not a bench artefact: the bench uses the same spawn path as the game.

Fix: `rules::vox_key(&EntityBase)` = the uuid, or a hash of the entity id while the uuid is zero; used for the day shift (schedule.rs) and the beats
(beats.rs: own hash, friend pairs). No new Random draws, no packets, no format change (no COMPAT bump). Villagers that have a real uuid (loaded from a save
that has one) keep it.

Decisions:
- Timing only: every villager's gather/meal/sleep start moves by its own -600..+600 shift (as G10 designed); the day hashes of the benches change.
- The entity id is not stable across a reload (ids are handed out again), so the shift of a villager can change after a restart: harmless (timing only).
- Not changed (open): other users of a zero uuid are identities, not hashes: `patrols.cleric == Some(e.uuid)` (clerics.rs:184), mourning
  `add_mourning(.., e.uuid)`, the patrol `Member.uuid` tie-breaks, `trade::vox_reroll_offers` (already falls back to the villager id). With several clerics
  or guards at uuid (0,0) these collide; a real random uuid at spawn would fix all of them but changes entity NBT (oracle zeroes UUIDs, so it is
  possible); left for a decision.
- Tests: the two beats tests that were tuned to the all-equal hash now allow a beat in progress at the end of the window / warm the caches over two passes.

Measured (oracle VM PMU, 4x50 town bench, instructions per tick, 3 rounds, spread under 0.1 %): gather peak 211.3M -> 18.2M, dusk peak 288.9M -> 18.3M,
dawn peak 51.1M -> 14.1M; means: gather 5.82M -> 7.20M (the town now gathers over the whole window instead of one tick, so more villagers are active in
it), dusk 8.71M -> 6.24M, dawn 4.81M -> 5.06M, day 4.14M -> 4.13M, night 3.67M -> 3.65M, alarm 5.90M -> 5.88M.
