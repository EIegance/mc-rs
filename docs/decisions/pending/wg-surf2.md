# WG-SURF2 decisions (surface rules v2, strata, meta plane, distance fields)

Plan: `docs/extensions/worldgen/PRESETS-2.md` 3.2, 3.4, slice 3. Defaults used unless the user says otherwise.

1. **Distance fields** are measured on the 4-block noise-biome grid (exact Euclidean, Felzenszwalb, cached tiles of 128 x 128 cells with a
   cap + 1 margin, so any window / order gives the same numbers), then bilinearly interpolated to the block. A column whose own biome is in the
   set is 0. Sets: `ocean` (0 + 24), `land` (not ocean, not river), `river` (7 + 11), `{ids:[..]}`. One field per set, cap = the largest range
   any reader names + 4 blocks. Later readers (regions, shore variants, formations): `OverworldGenerator::distance_cells` / `distance_columns`.
2. **`SurfaceRule` new keys**: `top_meta`, `filler_meta` (0..15), `depth` (1..32, replaces the natural filler thickness; the natural depth still
   decides the bare-stone `depth <= 0` case), `y_jitter` (NoiseTerm: the altitude tests use `y - noise * amplitude`), `ocean_distance {min,max}`,
   `distance {to,min,max}` (any set), `snow_layer` (78 on the surface block when the air above is free), `under_water {block,meta}`.
3. **`under_water`** is read as "the seabed block": vanilla writes the filler where the surface block is below `sea - 1`; with the key the rule
   writes this block there (the filler below it is unchanged). The plan only said "`under_water` top".
4. **Strata** (`BandBiome.strata`, <= 4 per biome, <= 16 bands, thickness 1..32) run at the end of `generate_base` (after the surface build, before
   the carvers), so caves cut through bands and every path (server, Studio base) gets them. They replace stone only, per column biome. `tilt` is
   blocks per 100 along +x, `tilt_z` along z (the plan names one tilt). `shuffle` = SplitMix64 Fisher-Yates of (seed, biome id, stratum index).
5. **Meta plane**: `RawChunk.meta` = packed nibbles, same index as `blocks`, created by the first non-zero meta (so a config without meta keeps
   `None`). A carver can replace a block after its nibble was written; `chunk_from_raw` ignores nibbles on air and fluids (ids 0, 8..11).
   Other carver fills that are solid keep a stale nibble (rare; no shipped carver fills with a solid block over a metadata block).
6. No `COMPAT` bump: no new block id, packet or world format (chunk metadata is ordinary chunk data).
