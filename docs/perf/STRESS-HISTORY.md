# Stress-suite history

One row per `python -I tools/scripts/stress.py` run (newest last), appended by the script. Client cells from the 2026-11-13 re-record: `fps avg / 1% low fps / main-thread CPU ms / render-thread work ms / render-thread fence wait ms / acquire+present ms / GPU ms / LOD GPU ms / LOD CPU ms` per frame. Work = the render thread's eight busy tags minus the fence wait, acquire and present (what it really does; the wait is the GPU being the limit). LOD GPU = `#gp_lod` (timestamps round the distant terrain's two draws), LOD CPU = `#rt_lod_us` (the render thread recording them; a share of the terrain tag). Rows before the re-record have 5 cells `fps / 1% low / main / render-thread frame tag / GPU`: that 4th cell is the `frame` tag alone, which includes the fence wait, so it was mostly GPU waiting, not work (docs/decisions/pending/lod-render-thread.md). Server cells: `tick wall ms / tick-thread CPU ms / Minsn per tick` (judge by the instructions: wall time follows
the VM's load). Scenarios and recipes: the header of `tools/scripts/stress.py`. The stored baseline is `stress-baseline.json`.

## Server

| date | commit | machine | note | srv-survival8 | srv-crowd8 | srv-farm |
|---|---|---|---|---|---|---|
| 2026-11-13 | dbe0dc50f | oracle VM | baseline x3 | 12.8/12.8/80.23 | 15.0/14.4/102.31 | 4.8/3.5/24.92 |

## Client

| date | commit | machine | note | flyover32 | forest16 | mobs420 | redstone | tnt | native80 | lod256 | lodfly256 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 2026-11-13 | dbe0dc50f | DESKTOP-0LV7FHC / NVIDIA GeForce RTX 4060 Ti | baseline x2 (tnt/mobs shared the GPU with 1-2 other clients) | 856/227/0.8/0.8/1.1 | 1019/289/0.5/0.8/0.9 | 617/127/1.5/0.2/0.5 | 890/196/0.6/1.0/1.1 | 906/118/0.6/0.8/0.9 | - | 260/68/0.8/3.5/3.0 | - |
| 2026-11-13 | 83ca0ee4-LK4fix | DESKTOP-0LV7FHC / NVIDIA GeForce RTX 4060 Ti | LK-4 cost fix vs 3dbf6fea (LK-4 before) x3; round 2 shared the GPU | 844/331/0.8/0.5/0.6/0.0/1.1/0.0/0.00 | - | - | - | - | - | 833/434/0.4/0.4/0.8/0.0/1.0/0.3/0.03 | 921/397/0.4/0.3/0.7/0.0/0.9/0.4/0.03 |
| 2026-11-13 | main-c3880a42e | DESKTOP-0LV7FHC / NVIDIA GeForce RTX 4060 Ti | baseline x3 (origin/main c3880a42e + LOD CPU counter only; another client shared the GPU: superseded by the next rows) | 424/236/1.0/0.7/1.6/0.0/2.2/0.0/0.00 | - | - | - | - | - | 724/366/0.4/0.3/1.0/0.0/1.2/0.5/0.03 | 963/410/0.4/0.3/0.7/0.0/0.8/0.3/0.03 |
| 2026-11-13 | main-c3880a42e | DESKTOP-0LV7FHC / NVIDIA GeForce RTX 4060 Ti | baseline x3 (flyover32 alone on the GPU) | 844/314/0.8/0.5/0.6/0.0/1.1/0.0/0.00 | - | - | - | - | - | 637/239/0.4/0.3/1.2/0.0/1.4/0.6/0.03 | - |
| 2026-11-13 | main-c3880a42e | DESKTOP-0LV7FHC / NVIDIA GeForce RTX 4060 Ti | baseline x3 (lod256: another agent's client on the GPU, 830 fps when alone) | - | - | - | - | - | - | 710/365/0.4/0.3/1.0/0.0/1.2/0.5/0.03 | - |

## Net I/O

The fake-client bench (`stress.py --netio`): tick-thread instructions of the server's tick thread, the worst and the 99th percentile tick, inline against threaded.

### 2026-11-14 d937be95 (oracle VM, bots 1,8,100 x2)

| bots | transport | tick-thread user Ginsn | kernel Ginsn | worst tick ms | p99 tick ms |
|---|---|---|---|---|---|
| 1 | inline | 3.556 | 0.304 | 8.8 | 6.4 |
| 1 | threaded | 3.548 (-0.2 %) | 0.185 (-38.9 %) | 8.3 (-5.7 %) | 6.0 (-6.4 %) |
| 8 | inline | 8.770 | 0.536 | 25.9 | 22.5 |
| 8 | threaded | 8.702 (-0.8 %) | 0.358 (-33.2 %) | 21.8 (-15.8 %) | 19.7 (-12.6 %) |
| 100 | inline | 44.013 | 3.108 | 204.8 | 143.8 |
| 100 | threaded | 44.129 (+0.3 %) | 3.663 (+17.9 %) | 107.2 (-47.7 %) | 96.9 (-32.7 %) |
