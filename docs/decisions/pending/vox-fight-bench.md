# vox-fight-bench: the guard fight-scene bench (combat rebuild slice 0)

Spec: `vox-combat-review.md` sections 5 (slice 0) and 6. Code: `crates/mc-core/src/world/vox/fight_bench_tests.rs`; table and bands:
`docs/extensions/villagers/COMBAT-BENCH.md`. Tests only, no AI change.

Choices the spec left open:
1. Arena = the existing `village_world()` (flat stone, village record around the origin), not a new 48 x 48 world: the guards' code
   needs a VOX village to act at all. Night from tick 13000, no evening muster (guards start armed, duty ON, own posts in a row at
   z = -24, far from the fights).
2. Seeds 1-5 vary only the spawn cells (jitter of up to 1 block); the world's own Random is the same in every seed.
3. A8b "archer on patrol" = the archer at its post on the far side of the village (40 blocks from the skeleton, outside its own
   detection), not a real patrol squad: the patrol needs the dusk forming and would make the scene depend on the schedule.
4. A11 spawns the wave by hand and gives each mob the director's own `apply_focus(Raider)` (what the siege does on release), rather
   than `/village siege start`: the director's composition varies with the walls and would not isolate P19-V4.
5. Creepers hunt by the raider target goal (they go for the nearest villager = a guard in A6 / A7); vanilla creepers hunt players only.
6. Measures that the spec lists but the code has no signal for yet are left out: intent switches, retreat without cause, idle split
   by intent (they need the `Fight` record of slice 1; add them there). "Uncovered" = a monster within 6 blocks of a villager with
   no guard within 8 blocks of it (8 blocks ~ 3 s of a guard's walk), not an arrival-time estimate.
7. Strike uptime = melee hits (a guard within 3.5 blocks of the monster it hurt) x 20 / guard-ticks with a monster within 3 blocks.
8. Bands bound only the worse side, with room around the baseline (see COMBAT-BENCH.md); the user decisions are hard bands in every
   scene: no sword hit on a creeper, no swordsman targeting a creeper (D1); the kit guard is an archer (A7, A8a).
9. The bench runs in the normal test run (13 scene tests, under 0.5 s each in release, deterministic: two runs gave the same table);
   the table is `voxfight_bench_table` with `FIGHT_BENCH=1` (a no-op test without it).
10. A5 puts A1's zombie (same cell, 8 blocks) with the idle creeper 5 blocks off the guard beside its way: its kill time compares with A1
    (the spec's "the zombie dead by the baseline time"). With the zombie at 3 blocks the creeper changed nothing (65 ticks).
11. Uptime counts hits from within 3.5 blocks over guard-ticks within 3.5 blocks (the spec says 3): at 3.0 the knock-back of each hit
    ended the contact and A1 read 203 %. It is a relative number; it can still pass 100 % in short fights.
