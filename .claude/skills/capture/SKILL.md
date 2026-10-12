---
name: capture
description: Record oracle golden data from Mojang's original 1.6.4 jars for one or more suites (probe variants), in parallel and determinism-checked. Use after adding or changing a probe variant or suite in oracle/ or tools/scripts/oracle.py.
---

# Capturing goldens

```bash
python -I tools/scripts/oracle.py -j 8 worldbreed worldattack
```
- World suites (`WORLDS` in `tools/scripts/oracle.py`) run as separate JVMs (2 GB heap each), each twice for the
  determinism check, `-j` at a time (default 6). The probe sources are recompiled first.
- New player-scenario suite: add a variant block to `oracle/java/server-src/oracle/PlayerProbe.java` (copy the
  nearest existing one; add the variant to the `i == 40` second-player list and the `estate` list) and a
  `"world<name>": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players <ticks> <variant>", "boot": True, ...}`
  entry. Pick a suite name that is not taken (`grep -n '"world' tools/scripts/oracle.py`).
- Output: `oracle/golden/<suite>.golden` (gitignored) and the manifest; the line `... deterministic` per suite.
  `NON-DETERMINISTIC` means the probe reads something unpinned (time, identity hashes, an unseeded Random):
  pin it in the probe or record it, never accept it.
- Goldens are Mojang-derived: never commit them.
