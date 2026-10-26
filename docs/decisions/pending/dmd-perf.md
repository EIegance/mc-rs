# dmd-perf: why the DMD tick costs +9 ms

- Decision: no game code changed. The profile (see docs/extensions/dynamic-mob-difficulty-playtest.md section 11) puts 96 % of
  the +8.5 ms in `World::find_path` (A* nodes per search x1.88 = the follow range squared, searches x1.13); the extension's own
  per-tick work is under 0.3 ms (noise). That is inherent to the bonus (wider follow range), not a hot path of the extension.
- The bench scene is a worst case: the probe's player hovers 2 blocks above ground, so 98 % of the searches never reach their
  target and flood the whole range. A reachable target is a few nodes per search.
- Not done (out of scope, would change vanilla code too): a cheaper A* (`blocking_type`, `valid_node`, node map), or caching
  failed floods. Either needs the oracle path tests; a pathfinder-speed item for the parity/perf lane.
- Tooling kept: `perfbench.py` / `remote.py perf` take `--probe-args` / `--probe-args-b`, so one revision runs as an on/off A/B
  with perf_probe flags (`--rev X --rev X --probe-args "--mobs 60 --vulnerable" --probe-args-b "... --dmd 60"`).
