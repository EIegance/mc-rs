# PT9-SPAWN: underground = sky light 0 (mob caps split)

What: the `mob-cap-split-monsters` split (SPAWN-FIX) no longer classifies a position by the straight column test
(`hasSkyAccess`). A position is underground exactly when its block's stored sky light is 0
(`World::is_underground`, via `get_light(LightType::Sky)`); otherwise surface. Applies both to counting the existing
monsters (by feet block, `World::split_monster_counts`) and to the per-spot check before a spawn.

Why: user, 2026-10-26: a tree canopy or a floating platform counted as underground. Sky light spreads sideways and
loses 1 per block, so open-sided shelters and tree cover stay surface; a closed roofed room or a cave reaches 0.

Decisions:
- The threshold is exactly 0 (user's choice), not "dim" (below 8 or similar).
- y < 0 is underground, y > 255 is surface (the rule has no light value there).
- An unloaded chunk keeps the old column test (`has_sky_access`), so the two readings never disagree on missing data.
- Nether / no-sky worlds: the stored sky light is 0 everywhere, so every monster counts as underground there. This
  follows the rule as stated; the split is off by default and only the spawner's pools are affected.
- The split is still the only path that reads light; with the extension off the spawner makes no extra reads or draws.
- The light engine only updates a block where its 17-block neighbourhood is loaded (vanilla `isAreaLoaded`). The tests
  load a 5x9 chunk block around their synthetic structures for that reason; without it a platform's underside stays 0.

Tests: `crates/mc-core/tests/mob_split_underground.rs` (superflat world): open field, tree canopy, platform 3 up, closed
roofed 5x5 wooden room and a sealed cave (a synthetic cave, not a generated one), the height limits, and the pool counts
(4 surface, 3 underground). `mob_caps.rs`'s split helper now classifies with the same test.
