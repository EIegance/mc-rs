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

## 4. Extra carver water sides (user 2026-11-22: ON by default, switch kept)
`dry_sides` is on in `ExtraCarver::new` (presets, deep carvers, Studio carvers); a document WITHOUT the key reads false, so a world made before keeps
its carve (old stored configs unchanged; the preset documents now carry `"dry_sides": true`, so their content hashes changed). Switch: the key per
carver (Studio row "Rock rim at water"). Probe (5x5 grid of 3x3 chunks, 2 seeds), air cells with water at their side, off -> on: lush-grottos
1085 -> 1000, echoing-chasms 479 -> 169, winding-caverns 37 -> 0, cheese-hollows 190 -> 0, cathedral-halls 136 -> 0, wonders-plus 2 -> 0,
underground-rivers 1130 -> 1130 (its own water fill). Shots: `U:/mcwt/reports/worldgen-fix-b-shots/` (one-block rock rim between cave and lake).
Re-blessed frozen rows (list in `worldgen-fix-b-shots/reblessed.txt`, 13 rows, engine 1 kept: the old behaviour stays reachable by the stored
documents): echoing-chasms 7, cheese-hollows 7, cavebuilder-{swiss-cheese,big-caverns,long-tunnels,echoing-chasms} 7, deep-cavebuilder 12345/7/42,
more-biomes+karst_spires 101, hollow-hills+hollow_hills 0, windcut-steppe+windcut_steppe 0, crevasse-glacier+crevasse_glacier 1. Chunk borders
(neighbour chunk water) are not checked.

## 3b. Stronger Size (user 2026-11-22)
Measured (6 windows of 1536 cells, rivers up to 3 cells wide bridged, patch = what a cell of the biome lies in): typical (cell-weighted) patch area
desert 10204 -> 51865 (size 2) -> 131980 (size 4) = 12.9x; forest 8485 -> 124457 = 14.7x; cells of the biome in patches under 16 cells 0.03-0.04%
(0.06-0.07% at size 1). The plain mean over ALL patches only goes 2463 -> 6289 (desert) because of the many small cuts that vanilla has too (rivers,
mountain-edge rings, beaches): they are not made by Size, and a "keep the biome whole" cleanup layer after the smoothing (tried) changed nothing
(147 vs 144 patches) and was dropped. Share of the land: 1.35x at size 4 over these 6 windows (1.17x over 24 smaller ones): Weight still
sets the rarity, Size adds some area; not calibrated away. Shot pair: `desert-size1-vs-size4.png` (seed 7920, 512x512 cells).
Rivers were not made to avoid sized biomes: say if you want `RiverMode::Avoid` for them.

## 5. Deep carve memo (done)
Sharded memo (16 shards by chunk, 6 entries each = the 96 of before): output identical, test with 4 threads.

## Tooling
`remote.py` `_backoff` overflows (`1.5 ** n`, n > ~1750) when the probe-cache lock is contended for over an hour; `n` should be clamped.
