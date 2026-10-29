# WG-TALL-320: a custom biome with blocks up to y 320 and above (decisions)

User 2026-10-28: "in the world studio we're gonna need the ability to generate biomes with blocks going up to at least 320y".

**What limited it** (measured with `mc-core/tests/wg_tall_320.rs`, a biome forced over the whole area, 16 x 16 chunks, seed 20261028):
the generator was NOT the limit. WG-D7's tall grid already reaches the world's top; the limits were all configuration and guidance:
1. `terrain.max_height` defaults to 128 and the world's top to 256 (a vanilla-bounds world cuts the column at 256). With limit 128 the highest block of base 3.0 / variation 4.0 is y 127; at limit 512 it is 360.
2. The density grid fades out over its top `terrain.top_blend` x 8 = 32 blocks, so a peak at y P needs a limit of at least P + 32 (320 -> 352).
3. The 2D map sampled a 128-high stage (columns were `u8`, `MAX_Y` 127): a tall biome was flat at 127 on the map and in the hover text.
4. Nothing told the user: the validator said "must be between 60 and 128" for a peak of 320 and the world strip did not say the world was too short.

Highest solid block before / after (generator unchanged, it already did this once the limit is raised): limit 128 -> 127, and with the limit raised: peak 320 at limit 384 -> 374; peak 480 at limit 512 -> 499;
base 3.0 / var 4.0 at 512 -> 360; with the default limit 128 -> 127. The map: 127 before, now the real top (test: 320+).

**Changes**: `mc-worldgen-config/src/height.rs` (`height_for_peak`, `top_fade`), peak validator message names the needed limit; Studio: "Height limit" warning + one-click
"Raise the height limit to N" under Peak y (`shaping_ui::peak_need`, `raise_height_limit`), a note in the world strip when the config's limit is above the opened world's top
(`open::height_note`, points to "Upgrade to deep & tall world"), tooltips with the limits (Peak y, base height, variation, terrain height limit), the 2D map samples the tall stage
(`Columns` are `u16`).

**Decisions**
- `peak_height` is NOT recalibrated (it would move every config that uses it): it is where the typical crests stand; the highest block of 16 x 16 chunks is up to ~17 % above, a 6 x 6 chunk
  area (the Studio's slice / test bed) ~12 % below (peak 320: 283 in 6 x 6, 374 in 16 x 16). A user who wants a visible summit at 320 in a small preview picks 360+ (the tooltip says so).
- The needed limit = peak + 32 rounded up to 16; the validator still accepts a peak up to `terrain.max_height` (existing configs and tests stay valid); the warning is Studio-only advice.
- Base height (max 3.0) and variation (max 4.0) ranges are unchanged: base 3.0 / var 4.0 reaches ~360, so no new range was needed; peak height is the tool for 320 at normal numbers.

**Open**: the integrated (single-player) server still opens vanilla-bounds worlds (WG-D6 note), so a 320 biome is for dedicated / tall worlds. The side view and 3D view were already tall.

**Cost** (VM, idle, terrain + surface stage, ms/chunk, 12 x 12 chunks): plains at limit 128 0.52, plains at limit 384 0.54 (the early-out skips the empty rows), mountain peak 320 / limit 384 1.23,
mountain peak 480 / limit 512 1.58. Vanilla config untouched (no generator code changed).
