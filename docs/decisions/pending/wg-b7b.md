# WG-B7b: fixes for what the exactness fuzz found

Long runs after the fixes: `WG_FUZZ_CASES=3000` (stream 0xb7f0225eed) and `WG_FUZZ_SEED=12345 WG_FUZZ_CASES=1500`: 0 mismatches,
0 crashes, 0 refusals. The fuzz now draws every field over the validator's whole range (see `random_config`).

1. **Preview != server (cases 89, 184): the preview was wrong.** The generator's one `Random` is shared with population; the
   server generates the chunks a population reads on demand inside `load_chunk`, which reseeds that Random mid-population (vanilla's
   cascade, ported). The preview handed in cached raw chunks (`ChunkSource::raw_cache`), so nothing reseeded it and the feature
   draws after the first on-demand chunk differed (lily pads). Fix: `RawChunk::random_after` records the Random's state after a
   chunk was made (`JavaRandom::state` / `set_state`), and a cache hit puts it back. Vanilla world generation is unchanged (the cache
   is only used by the World Studio; `generate()` itself draws as before).
2. **Validator tightened (values that crashed the generator, with a message that says why):**
   - `carvers.range` 2..=16 (1: `nextInt(0)` in the tunnel length).
   - sand / clay / gravel sizes 3..=128 (the disc radius is `nextInt(size - 2) + 2`).
   - block ids of ores and the gravel patch block: `1..=159` and `170..=173` only (`is_generatable_block`; any other id stops the server
     with "block callbacks not ported yet"). A test in mc-core pins the list to `World`'s placeable table. When more blocks get ported
     that test fails and the list grows.
   - "Already decorating" is now predicted: a patch size above 9 is refused while any biome places that patch (attempts > 0); the
     message names the decorator and the key. Reach: origin 8..=23 blocks into the 32-block loaded square, radius <= size - 1, so
     size <= 9. A gravel block that looks at its neighbours when placed (torch, rail, fluid, chest, ... `placing_reads_neighbours`)
     reads up to 2 blocks past the disc (a rail): size <= 7. All 250 refusals of the 500-case run came from these discs.
3. **Made robust instead:** carver `max_y` above 127 (the chunk arrays are 128 high): the carve stops at 127 (a `max_y` of 127 and 255
   give the same chunk). Vanilla's 120 is untouched. WG-D2 (height engine) can lift it.
4. Decision for the user: the size limit for patches (9) is a bound, not a probability; a size of 12 would refuse only when a patch
   lands near the loaded square's edge on water. I chose the sure bound because the server panics on the first refusal.
