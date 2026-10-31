# Deep carver rarity (placement) - decisions

Feature: `ExtraCarver.placement` (optional; absent = everywhere, as before). Code: `mc-worldgen-config/src/caves.rs` (`Placement`),
`mc-core/src/overworld/extra_carvers/placement.rs`, Studio `rarity_ui.rs`.

- **One nested `placement` object**, skipped when `None`, instead of flat fields: old files, packs and content hashes are unchanged.
  Studio stores `None` again when a placement changes nothing (Everywhere, no group, no row range).
- **No FORMAT_VERSION / ENGINE_VERSION bump**: `format` is part of the config hash (a bump would re-hash every config and break the
  frozen deep-cave hashes), the key is additive and optional, and an older build refuses a file that uses it (`deny_unknown_fields`).
- **Rarity = `one_in: f64`** (1 = everywhere; presets 2 / 4 / 10 / 30; custom 1..1000).
- **Regions** = jittered grid (one point per `region_size` cell), a column belongs to its nearest point (like biome regions); a region has
  the carver when a hash of the point is below 1/N. Each non-grouped carver has its own region field (salt = list index), so two rare
  carvers do not coincide. Reordering the list changes the regions (same as the other per-index noise).
- **Edge**: inside an active region the weight falls from 1 to 0 over `edge` blocks towards an inactive neighbour (distance to the bisector);
  a smooth 2D noise (10 blocks) decides which columns of the fade are kept, so it thins out. Per column, not per cell (cheap, vertical walls).
- **Group**: regions use the first member's `region_size` (list order). Members with N > 1 get a 1/N share each (scaled down if they sum to
  more than 1); the "everywhere" members split the remainder by `weight`. Disabled members still hold their share (toggling does not
  move other regions). A region may therefore have no cave type at all when the rare shares leave no everywhere member.
- **Rows** (`y_range`): in the units of `min_y` / `max_y` (rows from the bottom; deep = y + 128), inclusive, a hard clip for every kind
  (including caverns, shafts, rifts that reach past their rows). Intersected with a kind's own rows.
- Applies to surface extra carvers too in the engine (same code path); the Studio shows the section and the map overlay for the deep only.
- A carver with no column in a chunk is skipped for that chunk (speed up for rare carvers).
