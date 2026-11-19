# studio-fix-d: fixes from the Studio features audit (build 0.7.16)

Source: `U:/mcwt/reports/studio-features-audit.md` (17 items). Branch `studio-fix-d`.

## Fixed
- 1 (MED) tree preview: the plate under the samples is laid with `tree.soil[0]` when the tree has a soil list.
- 2 (MED) "Lakes here" section (water + lava pool chance, tick = own number, 0 = none) in the surface-biome editor, written to
  `band_biomes[i].decorator.{water,lava}_lake_chance` (the generator already read them). Not shown for vertical/cave bands (lakes are
  column-biome only).
- 3 (MED) oak-family leaves (id 18) with a log other than 17 get the no-decay bit on every leaf (`place_shape`, `put_leaf`). Vanilla
  oak/LOG 17 trees unchanged.
- 4 (MED) export of a biome offers (pre-ticked, can be unticked) the features and formations whose biome list names it
  (`parts::used_in_biomes`; not `needs`, no cycle). Ores have no biome list; carvers are not part items (left out, see below).
- 5 (MED-LOW) the feature biome picker lists only column biomes (vanilla + custom biomes a layer row places); a biome the feature
  already names stays listed, marked "never a column biome", so it can be removed.
- 6 (MED-LOW) per-feature `salt` (optional, serialized only when set). Absent = list index, so existing worlds keep their points.
  The Studio writes max(salt/index)+1 on add, library add, duplicate and import, and pins the later features' salts on remove.
  **COMPAT bumped 42 -> 43** (an older client rejects the new key: `deny_unknown_fields`).
- 7 an unreadable `custom_features` entry keeps its row (error + Remove) instead of shifting later rows.
- 8 giant jungle `leaf_radius` range is (1, 4).
- 9 a biome skipped as dangling is removed from the id map, so rows/features/formations naming it are left out with the message.
  (Not done: a second pass for an EARLIER biome that names a LATER skipped one.)
- 10 imported feature names are capped at 40 chars (suffix included); Duplicate truncates its stem (`features_ui::copy_name`).
- 11 "Apply to all biomes" on the water-lake row skips Desert (2) and Desert Hills (17) unless the value is 0 or empty.
- 13 a tree's log / leaves block must pass `is_unsafe_ground_block` (an old pack with such a block now reports an error).

## Skipped
- 12 (base change keeps only name/weight; undo works), 14 (feature preview does not run `settle`), 15 (coarse dirt look vs the
  backport switch), 16 (partial `shape` fills from current defaults), 17 (cave feature with y_range < 0 warning): low value or
  need a design call; left for a later pass.
- Carvers and ores in item 4: carvers are not catalogue items and ore rows carry no biome list.
