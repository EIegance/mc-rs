# Open registry questions (from the 2026-11-11 registry rules audit)

Source: `U:/mcwt/reports/registry-rules-audit.md`. Not changed in code; each line is a question for the user.
Recommendation is the audit's; "none" means the audit gave no recommendation.

## A (rows that break a rule)

- **A1 `stats_per_world`**: game default `off`, but the launcher passes `on` at every launch. Which value is right? Rec: one value, the launcher should not override the game's default.
- **A9 cost tags**: `fps_limit`, `frame_limiter`, `limiter_point`, `terrain_path`, `particle_path`, `entity_path`, `gui_path`, `sky_path`, `item_path`, `client_relight`, `flight_key` have no cost tag on graphics/perf pages. Rec: add a `Cost` tag, or confirm "no tag" for pure selectors.
- **A10 `update_auto`**: every extension is also an in-game setting, but this one is file-only (page full). Rec: add an in-game row, or write an explicit decision note.

## B (unclear rows)

- **`crowd_push_cap`**: SPX behaviour change, default on; the server-perf memory says default off. Rec: decide the default (`farm-drops-scatter.md` lists it as open).
- **`vk_solid_split`**: same-picture perf option, default off, no recorded reason. Rec: on, unless measured slower or risky (weak-iGPU target).
- **`gl_no_error_context`**: same-picture perf option, default off, not recorded. Rec: none; record the reason if it is risky.
- **`entity_parallel`**: default off, recorded in `gp3-c8.md`. Rec: revisit after CULL-ASYNC (no change now).
- **`far_chunks`**: look-changing, default on, on Performance > Chunk Loading. Rec: decide the page; the default is already decided.
- **`perf_layer`**: master of the lossless perf layer, shown at top level. Rec: keep top level if intended, otherwise move under Advanced.
- **`fog_cull`**: default `exact` (same picture) on Low-End, not under Advanced. Rec: fine as is; confirm the page.
- **`shine_emissive`**: no `.vk()`, though terrain glow is Vulkan only. Rec: probably correct; mark `shine_tint` and `shine_bloom` `.vk()` when built.
- **Look-changing rows defaulting on** (`connected_textures`, `clear_glass_water`, `translucent_sort`, `item_model_fix`, `vk_watertight_seams`, `rod_fix`, `deep_view`): each has a recorded decision. Rec: none; confirm the decisions stand.
- **`extended-view-distance`**: SP switch missing; SP slider stops at 15. Rec: decide whether SP may go to 32.
- **`share-skins`**: LAN host could want the SP/LAN permission. Rec: low priority, none.
- **`voice-enabled` (server)**: hint says a new profile starts on, default is `false`, no `SERVER_DIFFERENCES` row. Rec: none; fix the stale hint or add the row.
- **Client rows with server-side logic** (`survival_pick_block`, `portal_death_screen`, `command_suggestions`, `craft_shift_into_grid`, `craft_shift_into_inv_grid`, `inv_sort*`): Rec: confirm they need no server row.
- **`emu_thread`, `vk_vertex_palette`**: Live. Rec: confirm with `live-apply-audit.md`.

## Decision 2026-11-12 (user)
`update_auto` stays file/launcher-only (no in-game row); recorded at the integration batch.
