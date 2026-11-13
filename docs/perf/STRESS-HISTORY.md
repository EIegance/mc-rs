# Stress-suite history

One row per `python -I tools/scripts/stress.py` run (newest last), appended by the script. Client cells: `fps avg / 1% low fps / main-thread CPU ms /
render-thread CPU ms / GPU ms` per frame. Server cells: `tick wall ms / tick-thread CPU ms / Minsn per tick` (judge by the instructions: wall time follows
the VM's load). Scenarios and recipes: the header of `tools/scripts/stress.py`. The stored baseline is `stress-baseline.json`.

## Server

| date | commit | machine | note | srv-survival8 | srv-crowd8 | srv-farm |
|---|---|---|---|---|---|---|
| 2026-11-13 | dbe0dc50f | oracle VM | baseline x3 | 12.8/12.8/80.23 | 15.0/14.4/102.31 | 4.8/3.5/24.92 |
