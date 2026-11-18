# studio-audit-a (slice A: previews and generation)

- Class (finding 1): the editor's Class row writes `band_biomes[i].kind`; generation reads `decorator.kind`. Kept in sync inside the Studio
  `Editor` (`GenConfig::sync_biome_classes` on load and on every commit), so one edit, one undo step, and old packs load with the shown class.
  Generation is unchanged (mc-core tests set only `decorator.kind`). No validator error for a mismatch: many existing tests set one key only
  and validate. A hand-edited pack with `kind` left at plains and `decorator.kind` = forest is overwritten by the Studio on load (kind wins).
- Treeless (finding 3): "No trees" writes -999 (vanilla plains' value; the extra tree is added to it and stays below 1). The field takes
  negatives for surface biomes only; for a band biome 0 already means none. New surface biome = plains decorator row with its own id; a
  new band biome keeps the bare decorator (its counts only gate the column biome's attempts).
- Add mob (finding 8): defaults Zombie / Pig / Bat / Squid (10, 4, 4; bat 8, 8); a min raised over the max raises the max too.
- Colours from climate (finding 15): reads the jar's colour maps (or the corner blend without a jar); button fills grass + foliage.
- Spawn: custom biomes whose class is not Ocean / River join vanilla's seven (appended in id order). Hell / End / mushroom classes are
  not excluded. Existing worlds keep their saved spawn; only new worlds search the longer list.
