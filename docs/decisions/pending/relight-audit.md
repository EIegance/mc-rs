# RELIGHT-AUDIT (2026-11-07): ways light stays stale

User: "in some chunks I might have seen some unupdated lighting issues". The `server-relight` engine
(`world/light_engine.rs`) was hard-wired to y 0..256, and while it is on vanilla's light passes are off, so in the deep + tall
world (-128..512) nothing relit rows below 0 or above 255 except `band_light.rs` for band writes and core rows within 15 of an edge.

## Fixed
1. **Engine rows.** The window now spans the world's bounds (`min_y..max_y`, vanilla 0..256): sections of the deep and high bands come
   from `Chunk.ext`; queue entries pack y above the floor in 10 bits (x 6, z 6, y 10, level 4, dirs 6); the column change, the sky seeds,
   the emitter scan and the border scans use the world's rows. Same code path and same cost at vanilla bounds (stride 16).
2. **Frozen bands.** A band that is not in memory (blob not parsed, deep layer not generated) reads its implicit light and is never
   written or created by a run (`ExtBands::band_parsed`); `band_light_load` lights it when it loads (unchanged).
3. **Routing.** With the option on, `check_light` and `set_block_band` go to the engine for every row (band writes also record the
   column's height change). Before, band writes and core rows near y 0 / 255 used the band flood, which neither marks the SRL-3 state
   nor knows the engine's lit chunks, and the engine itself never crossed the band edges.
4. **Initial lighting** clears and recomputes the band sections in memory too, and its border scan bound counts light-only high
   sections (`highest_in_memory_offset`; `highest_offset_all` only counts non-empty ones).
5. **Clients.** Engine writes in band sections go to the band channel (`band_light_note`, WG-D5b) so v2 players get the section again.

6. **Height map in a Deep world** (found by the fuzz): 0 means "no opaque block", but a first opaque block placed in the Deep (y < 0)
   never raised an empty column's height (`y >= old` false), so the open shaft above it read as shaded (stale sky light). Fixed in
   `Chunk::update_column_height_after_write`; `World::update_height_map` now walks down to the world floor (was 0), so emptying a core
   column over the Deep no longer drops the Deep's solid top from the height. Vanilla bounds: identical code path.

## Evidence
Fuzz `mc-core/tests/relight_audit.rs` (3 seeds x 90 edits, compared with a from-scratch recompute every 6 edits, heights checked too):
vanilla-height and deep+tall, option on: 0 wrong cells. Option off in deep+tall: 0 wrong cells in the Deep and above 255 (one seed shows
280 block-light cells at y~107, vanilla's own core-band quirk: parity). Perf (`the_engine_costs_little`, VM, same load): initial lighting
0.086 -> 0.094 ms/chunk, block change 0.0196 -> 0.0214 ms (vanilla 0.085 ms).

## Audited, no change
- Vanilla engine (option off) in deep + tall worlds: `check_light` routes band rows and rows within 15 of an edge to `band_light.rs`;
  `update_light`'s reads/writes go through `get_light_outside` / `bl_set`; `wg_d9_fuzz` already checks the fixed point there.
  `lightGaps` / `checkBorderLight` stay core-band only (their quirks at vanilla heights are parity); band cells are lit by
  `band_light_load` and the band engine.
- Client repair (`client_light.rs`, option `client_relight`, default off): by design (WG-D6) it covers the core band of chunks
  without bands only; a chunk with bands is drawn with the server's light (`chunk_loaded_with` skips it). Not extended: with the
  server engine on, the server's light is the truth. Open if the user wants the repair in the Deep.

## Decisions
- Unparsed band = frozen (implicit light, no writes) rather than "absent": identical to `bl_get`'s approximation.
- A deep section made only to hold light goes through `section_or_create` like `bl_set` does (it is stored from then on).
