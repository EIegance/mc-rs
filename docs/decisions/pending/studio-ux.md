# studio-ux (branch studio-ux): World Studio usability fixes from the 2026-11-19 audit

Fixed: audit 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 14. Skipped: 11 (formations read-only distance list, Land `min` rebuild), 13 (measure Size 0.5 vs 1 in the
Rarity simulator, then align tip and doc: needs a GPU-free but long simulator run; the tip now says "may cover somewhat less").

Decisions the spec did not settle:

1. **Banner**: one frame above the preview tab strip (all tabs), "Preview paused: <first problem> (and N more)" plus "Go to <page>" (hidden when
   already on that page). The per-view notes stay. `Op::Focus("goto:page=<title>")` is the new jump op. A size problem of the user's own surface
   biome points at the Surface page (the vanilla biomes' sizes stay on Biomes).
2. **Size**: the box clamps to 0.25..4 in `size_control` (the shared control is not clamped for other numbers). Problems of the biome's own
   `layers.biome_sizes[k]` entry show under the box. A Size is disabled, with the reason as a small line and in the tip, when the biome has no
   temperate pick weight (snowy-only row, weight 0, only a rare variant / sub-biome rule, no row at all).
3. **Placed by row** (biome editor, surface biomes only): the biome's first weighted row (weight box + share + Size + "Go to placement", which opens
   the Surface page and scrolls to the Weighted pick section), "+N more rows", and one line per rare-variant / sub-biome rule.
4. **% column**: the share is weight / (vanilla table + weighted rows reaching the temperate regions, climates temperate and any). Placement rows
   show the same share. Snowy-only rows show none (that group is a different pick).
5. **Block data** (audit 8): the metadata box sits inline after Top block / Filler block of a surface rule (0 removes the key; the two tick rows
   are gone). A surface biome's OWN top / filler block gets the same box, with no config change: the data is stored as `top_meta` / `filler_meta`
   of the biome's first surface rule without conditions (created at the end of the list when there is none, with the biome's two blocks). A line
   under the row says where the data lives, or that a plain rule with other blocks wins. Band (non-surface) biomes have no box (they shape nothing).
6. **Patch Size** (audit 9): sand / clay / gravel rule Size is 3..9 and its tick starts from `decoration.*_size` (clamped to 3..9); ores 1..64.
   Whole-number boxes of the decoration rules stop at their range (`number`).
7. **Wording** (audit 7, 10, 14): "Min size" of rare variants is now "Needs room" (a higher number = rarer, not bigger); surface biomes' tips say
   "biome", not "band"; the cold-keep / cold-fallback tips point to the Surface page.
8. Hidden screenshot hook `MC_STUDIO_NEW_SURFACE=1` (presses "New surface biome" once at start).
