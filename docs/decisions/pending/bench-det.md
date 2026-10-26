# BENCH-DET: a server perf bench we can trust, and the verdict on PERF-4/5/6 (2026-10-26)

## Why the bench was bimodal
Not the scene: in every round of the 6-round remeasure the entity counts, pending ticks, chunk loads/unloads and the terrain
pool's counters were identical. The tick thread's cpu time followed the **load of the other jobs on the shared 16-core AWS box**
(1-minute load at the start of the rounds: 23, 17, 16, 16, 9, 3; busy mean 20.6, 22.3, 20.8, 17.3, 14.9, 14.7 ms; even `fly`
fell 9.1 to 7.8). Other agents' test runs keep the box at load 25 to 70 for hours (cache / memory-bandwidth contention that
`CLOCK_THREAD_CPUTIME_ID` does not exclude), so a quiet window is rare: `--max-load` mostly times out.

## What changed (tools only, no game code)
- `perf_probe`: per-tick user-space instructions + cycles of the tick thread (`perf_event_open`), `insn` line per phase,
  `--ticklog` CSV per tick, `quiesce` (terrain pool idle, region writes done) before each phase.
- `perfbench.py` / `remote.py perf`: sets `perf_event_paranoid` 2, parses and tabulates instructions (gain line = the figure to
  trust), best-round gains, load per run, `--max-load N`; per-tick CSVs come back to `U:/mcwt/reports/perf-*-ticks/`.
- Instructions repeat within 0.01 to 0.1 % over 6 rounds on crowd / busy / tnt (fly 1 to 3 %: a worker's chunk sometimes
  is not ready and the tick thread generates it inline); two independent A/B runs agree to 0.03 %.

## Verdicts (survey-busy, AWS, 6 rounds, user-space Minsn per phase; + = B needs fewer)
| change | fly | crowd | busy | tnt | time (mean, best round) |
|---|---|---|---|---|---|
| PERF-5+6 f8e8d8bf -> da5e0f9e | +8.6 % | +1.0 % | +0.75 % | +0.26 % | busy +1.2 / -2.0 %, tnt -3.7 / -0.8 % |
| PERF-4 6f04f07c -> 25ec68c0 | -1.2 % | -0.8 % | +2.07 % | +1.84 % | busy +4.0 / +10 %, tnt +5.6 / +2.4 % |

- **PERF-5/6: not slower** in instructions (never more, 0.3 to 1 % fewer on the heavy phases, 8.6 % on fly) and no measurable
  change in time (inside +-3 %; the earlier -7 % / -21 % was the load drifting between rounds). No revert prepared; keep.
- **PERF-4: a small real instruction win in the steady phases (busy / tnt about 2 % fewer), a small loss (about 1 % more) in
  the chunk-load phases fly / crowd.** Time leans faster on busy / tnt but at load 20 to 70 only the instruction figure is
  reliable. Not a clear win; net positive for steady-state play. Coordinator's call (I lean: land).
- Under load, time differences below about 5 % cannot be told apart; use the instruction gain line.
