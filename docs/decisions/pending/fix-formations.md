# fix-formations (audit worldgen-new-code-audit 2026-11-17, package C)

- #8 Sinkholes (dry sinks, cenotes) are refused when the terrain within their reach + 4 blocks holds water: any density grid column with
  a non-solid cell between the sinkhole's lowest row (6) and the sea level (the raw terrain fills those with water). Read from the density
  grid, a function of the position, so order independent. Stricter than "ground below sea" (also catches flooded pockets under overhangs).
  Fewer sinkholes near coasts and rivers; frozen/digest rows of presets with sinkholes change.
- #15 Extra carvers (only; the vanilla carvers keep 1.6.4's floating sand): a cell emptied under sand or gravel is recorded; after all extra
  carvers and fluid zones ran, sand over a still-empty cell becomes sandstone, gravel becomes stone. Deferred so the carvers' order does
  not matter (a carver that removes the sand itself leaves no stand-in). Affects every config with extra carvers: frozen/digest rows of
  those presets change. The presets keep 12 and 13 in their `carves` lists.
- #16 Not changed: a crater pool next to a cave carved in a neighbouring chunk can drain, as vanilla oceans and lakes do over vanilla
  caves (a carver checks for water only in its own chunk). Accepted as vanilla-like.
