# WG-G2: the Deep biome + biome mob modifiers (decisions)

- **Where the default rule is added.** `GenConfig::ensure_deep_biome()` (deep.enabled and no band rule reaches below y 0). Called when a NEW
  deep world's first config is made (`WorldGenSetup::create_with_bounds`) and by the deep & tall UPGRADE (`UpgradeOptions::deep_biome`, set by the
  game's callers: client screen, `/worldgen upgrade`, mc_serve, Studio; default false so the upgrade tests keep their "version 0 = vanilla"). The
  upgrade publishes vanilla + Deep as version 1 right after version 0 (like a preset), so the old chunks' frontier is recorded. Existing configs
  and worlds are never edited behind the user's back: an already-upgraded world gets the Deep from the Studio (Rules: "Add The Deep").
  "Covers y < 0" = `above` absent or < 0, and `below` absent or > -128 (any such rule, parents or surface condition or not).
- **Stacking.** The modifiers are operation 2 (multiply the total after operations 0 and 1), amount = multiplier - 1, five new UUIDs (not DMD's, and
  saved, unlike DMD's). So DMD (operation 1) x biome = base x (1 + dmd) x biome; baby zombie speed, weapon damage etc. are inside the total.
- **Knockback resistance is an added amount (0..1), not a multiplier** (the base is 0 for nearly every mob; a multiplier would do nothing).
- **Elites replace** the biome's numbers (they are absolute: 2.5x health, not 1.5 x 2.5). The elite roll is one `World.random` double per spawned mob
  in a biome with `elite_chance > 0`; no draw anywhere else. Elites are not marked in any way (no name, no visual).
- **spawn_weight** scales the monster spawn ATTEMPTS at the spot picked by the spawner (whole part = repeats, fraction = chance, 0 = none); it draws
  from `World.random` only for a fractional weight. It does not change the weights inside the spawn list (that would not change anything).
- **Which mobs.** Every mob that spawns into the biome (natural spawner incl. the extra deep-band attempts, mob spawner blocks and carts), not only
  monsters; the biome is the cell/column at the mob's feet. Fortress/witch-hut/village spawns and spawn eggs do not go through it.
- **Silverfish** joined `SPAWNABLE` (the natural spawner already makes them) for the Deep's list. The Deep's id is the first free one from 40 up
  (40 in a config without band biomes).
- **No `mobs` block = no code path**: `has_biome_mobs()` (any band/surface biome with a block) gates the spawner hooks, so vanilla and all existing
  configs draw the same random numbers as before. The block is left out of the document (and the hash) while absent.
