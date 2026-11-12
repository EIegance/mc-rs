# CLIENT-PLAN-3 first items (agent cp3, 2026-11-11)

Items: P-1 STREAM-REAL, NOTIFY-DEDUP, INTEG-SCAN landed; SNAP-REV and ARENA-PRESIZE measured and left off the branch. Numbers:
`U:/mcwt/reports/agent-cp3.md`.

1. **A/B switch, no setting.** `MC_CP3_OFF=notify,integ` puts the two optimisations back on the old code path (`crates/client/src/cp3_switch.rs`).
   Same picture / behaviour either way (user rule: same picture = default on, no setting), so the switch is a diagnostic, not a player option. One
   binary was measured against itself in interleaved rounds; the old path stays one line away should a bug show.
2. **NOTIFY-DEDUP keeps the clock per mark.** Plan item (c) (one clock read per call) is not done: after the dedup only distinct boxes call `add`, so
   the reads left are few. A repeated notice's only effects were `settle.last` / `parked` instants a few microseconds apart (the plan accepts this).
   The LOD debounce is told once per column per call (its `touch` is idempotent for the same instant).
3. **INTEG-SCAN falls back** to the cell-by-cell scan for sections outside the core band 0..256, a missing chunk or arrays of a wrong length (the reads
   then do what they always did, including their panics / loads). A stored block entity that is not a moving piston is not asked for again (that call
   only bumped `Chunk::rev`); a piston one goes through the old call (a removed moving block leaves the map there).
4. **SNAP-REV dropped (gain 0).** Kept snapshots reused while `Chunk::rev` holds cut copied snapshot KB by 0.5 % (RD 16) and 4 % (RD 32): a column's
   revision moves with every light / neighbour write, so most snapshots are stale anyway; `ahead_start` got cheaper but `defer_rush` paid it back
   (sum 112 -> 126 ms, 145 -> 155 ms per 15 s). The per-section Arc variant was not tried.
5. **ARENA-PRESIZE dropped (cap broken, no GPU gain).** Hints (own capacity when it went, else the median of live regions, first two growths doubled)
   cut growth copies 271 -> 25 MB (RD 16) and 587 -> 84 MB (RD 32) per 15 s window, but the arenas held +69 % / +44 % memory (286 -> 484 MB,
   982 -> 1411 MB; the D3 cap is +15 %) and `#gp_xfer` (GPU time of the transfer block) stayed 26 / 33 ms per window = 2-4 us a frame, swap / pickup
   unchanged. On this GPU the copies cost nothing; no iGPU was available to see them. A tighter hint (quartile, x1.5) could be tried if an iGPU
   measurement ever shows the copies.
6. **P-1 gaps.** `#gp_xfer` is a timestamp pair round the terrain transfer block (it includes the barrier wait for earlier work). `--cpus 4` pins the
   process with `SetProcessAffinityMask`; the pinned run showed the hitches (frames over 14 ms with 1-2 ms of CPU) are the main thread not running.
7. `--open new:<seed>:creative` (new flag) creates the fresh bench world in creative: a survival player's flight is undone by the server's collision
   move (the bench's pinned pose is not accepted), so no new chunks were sent.
