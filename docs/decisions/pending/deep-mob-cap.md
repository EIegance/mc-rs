# DEEP-CAP: separate Deep mob cap (feat(worldgen): separate Deep mob cap)

Decisions where the 2026-11-04 spec left room:
- Deep = a mob / player whose feet block is below y 0 (`bounds.min_y < 0` is "the world has a Deep"; the bedrock floor is y 0..4 of the core band).
  Above the Deep includes the high band (>= 256).
- "Simulation region" = the spawner's chunk radius (`simulation_distance + 1`, edge ring only marked), as for every spawn: a chunk is eligible for
  the surface when an above-Deep player is within range, for the Deep when a Deep player is.
- A cap is scaled by the chunks of its own region's players (edge ring included), not by the whole map: two far-apart players, one per region,
  each get 49 chunks of cap.
- The sky split stays above the Deep only; the Deep's monsters are one pool (`mob-cap-deep-monsters`).
- Registry: 5 rows (`deep-mob-cap` true, `mob-cap-deep-monsters/-animals/-ambient/-water` = vanilla 70/10/15/5), server page, dedicated, Restart.
  `MobCaps::VANILLA.deep_cap` is true so the integrated server gets it too; it is inert in a world without a Deep.
- Draw order: with every player above the Deep the pass is vanilla's minus the deep band attempts (they are the only change, and exist only in worlds
  with bands). Vanilla bounds / switch off: the old code path, untouched (test `a_world_without_a_deep_is_vanilla_whatever_the_setting_says`).
- The old WG-D3 test `a_zombie_spawns_in_a_deep_band_cave` spawns with a player above the Deep; it now runs with `deep_cap = false`.
- No COMPAT bump (no block/item/packet/world-format change).
