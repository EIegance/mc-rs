# worldgen-fix-b (audit 2026-11-22, findings 3-5)

## 3. Biome Size, grow mode (fixed, on by default: it is a bug fix, vanilla stack untouched)
Grow mode decides each coarse cell with the share draw the shrink path uses (`set_chunk_seed(cx,cz)`, `next_int(FIXED) < share`), instead of
"the biome iff the coarse cell's first cell is". 24 seeds, 640x640 cells, desert (id 2) / forest (id 4), cells = share of the land:

| biome / size | cells before | cells after | patches before -> after | mean patch area before -> after |
|---|---|---|---|---|
| desert 1 | 846282 | 846282 | 1384 | 611 |
| desert 2 | 898460 (1.06x) | 990247 (1.17x) | 843 -> 953 | 1066 -> 1039 |
| desert 4 | 676925 (0.80x, 2 seeds none) | 987726 (1.17x, 3 seeds none) | 583 -> 649 | 1161 -> 1522 |
| forest 4 | 1026823 (1.07x) | 1152968 (1.20x) | 1090 -> 1118 | 942 -> 1031 |

Decisions: (a) a growing biome with no share in the temperate pick table (a rare variant) keeps the old representative rule (a share of 0
would silence it); (b) the share stays ~1.17-1.2x at sizes 2 and 4 (bigger patches survive the zooms' smoothing better than 1-cell noise): not
calibrated away, tell me if you want the share held at exactly 1.0x; (c) "tiny" patches (under 16 cells) are still about half of all patches
(733/1384 at size 1, 363/649 at size 4): they are zoom speckle, river / beach cuts and coast edges, present in the vanilla stack as well, not
produced by the Size layer. If the "very small biomes of its type" report is about those, it needs its own look (a minimum-size cleanup).
No preset uses `biome_sizes`, so no frozen golden moved.

## 4. Extra carver water sides (rule implemented, OFF; the user decides)
New per-carver key `dry_sides` (default false, left out of the file / hash while false): a cell with water at one of its 4 horizontal in-chunk
sides is not carved (as the vanilla carvers skip any step touching water). Probe (5x5 grid of 3x3 chunks, 2 seeds), air cells with water at
their side, off -> on: lush-grottos 1085 -> 1000, echoing-chasms 479 -> 169, winding-caverns 37 -> 0, cheese-hollows 190 -> 0,
cathedral-halls 136 -> 0, wonders-plus 2 -> 0, underground-rivers 1130 -> 1130 (its own water fill), lava-tubes / alpine-tarns / fjordland /
basalt-shore / sunken-groves / tall-mountains 0 -> 0 (the sample hit no tarn: it is rare; fjordland water was in the sample, no wall).
Look: a one-block rock rim stays between a cave and a lake (`U:/mcwt/reports/worldgen-fix-b-shots/`). Not set in any preset. Chunk borders
(neighbour chunk water) are not checked.

## 5. Deep carve memo (done)
Sharded memo (16 shards by chunk, 6 entries each = the 96 of before): output identical, test with 4 threads.

## Tooling
`remote.py` `_backoff` overflows (`1.5 ** n`, n > ~1750) when the probe-cache lock is contended for over an hour; `n` should be clamped.
