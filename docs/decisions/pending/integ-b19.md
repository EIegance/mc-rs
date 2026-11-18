# integ-b19 (merge of vox-fix3, town-bench, lod-reingest)
- Merge order: vox-fix3, review fixes (vox-fix3-precompile.md items 1, 2, 3, 5, 7), town-bench, lod-reingest. No conflicts.
- T9: the mason's stand skips cells that are open ledger entries (the village found through the mason's arena); None for the unit tests.
- F1: bobber offset follows in CAST, FLOAT and BITE; written only when an axis moves by 2 or more eighths (0.25).
- T7: filter_blast ties break by horizontal distance to the centre, then y (bottom up), so the sapper's own column opens first.
- Not applied (notes only): review items 4 (client bobber twitch after a push), 6 (hole 4+ above ground out of reach).
