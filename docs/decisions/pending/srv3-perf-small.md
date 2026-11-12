# SERVER-PLAN-3 small lossless items (agent srv3, 2026-11-11)

Landed on the branch: item 1 (SP3-TRACK), item 2 (SP3-SEND). Left off, kept on branch `srv3-dropped-items`: item 4, item 6.

Measured (oracle VM, tick-thread instructions, 2 rounds, B vs A; + = B needs fewer):
- Item 1 tracker tick: busy +0.98 %, tnt +1.17, crowd +0.75, convoy +1.14, farm +1.55, field +2.15, fly +1.80, forest +3.44.
  Below the 2-3 % line in most scenes but fewer in every one; kept (the plan expected +2..4 %).
- Item 2 send (single viewer, the probe's default): -0.07..+0.66 %, nothing. With `perf_probe --viewers 24` (new flag, 24 extra
  players at the spawn): busy +2.5, tnt +3.5, crowd +1.6, convoy +3.0, farm +4.2, field +0.5, forest +0.1. Kept: it pays with players.
- Item 4 entity removals in one pass: +0.04..+0.36 % (fly +0.18): the probe's unload bursts are too small for the quadratic to show. Dropped.
- Item 6 spawner counts in one walk: +0.20 % busy / tnt / convoy, 0 elsewhere. Dropped.
Digest: `perf_probe --digest` equal for busy tnt crowd convoy farm field fly forest, base vs final tree (agent-srv3-digest-final.txt).

Decisions:
- Item 2's index lookup is a validated guess (`Net::player_index_of`: direct-mapped cache checked against `players`), not a maintained table:
  no hook in the places that push / remove / reorder `players`. It returns the first match only when network ids are unique (they are).
- Item 3 (writer thread), 5 and later were not in this brief.
- The soak (12 / 32 bots) was not run: perf_serve.py samples wall time, the instruction counter needs the probe; `--viewers` stands in.
- perfbench.py: `--probe-args` values starting with `--` need a leading space (`"--probe-args= --digest"`); run_probe now creates the
  out dir (--digest wrote digest.txt into a missing one). Two perf jobs of one agent share one bench dir on a VM: run them one at a time.
