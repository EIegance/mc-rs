---
name: capture
description: Record oracle golden data from Mojang's original 1.6.4 jars for one or more suites (probe variants), in parallel and determinism-checked. Use after adding or changing a probe variant or suite in oracle/ or tools/scripts/oracle.py.
---

# Capturing goldens

```bash
python -I tools/scripts/remote.py capture worldbreed worldattack -j 8     # on a VM; never oracle.py -j 8 on the PC
```
Parity lane only. The goldens stay on the VM (a worktree's land in an overlay that `land.py` promotes); `oracle.py` is what runs
there. 8 JVMs x 2 GB must never run on the user's PC.
- World suites (`WORLDS` in `tools/scripts/oracle.py`) run as separate JVMs (2 GB heap each), each twice for the
  determinism check, `-j` at a time (default 6). The probe sources are recompiled first.
- New player-scenario suite: `oracle/java/server-src/oracle/Scenario<Name>.java` (variant `<name>`, extends
  `Scenario`: second player and `estate` records on by default; helpers in `Scenario.java`) and
  `oracle/suites/world<name>.json` (`oracle/suites/README.md`). Do not add to `PlayerProbe.java` or the table in
  `oracle.py` (parallel slices collide there). Pick a name not taken (`python -I tools/scripts/oracle.py` refuses a
  duplicate).
- Output: `oracle/golden/<suite>.golden` (gitignored) and the manifest; the line `... deterministic` per suite.
  `NON-DETERMINISTIC` means the probe reads something unpinned (time, identity hashes, an unseeded Random):
  pin it in the probe or record it, never accept it.
- Goldens are Mojang-derived: never commit them.
