## D-pending: LOWEND-6 Entity Distance down to 25 % and Entity Shadows (Low-End)

**What.**
- `entity_distance` (Video, Live) minimum 100 -> 25 %. Factor 0.25..4 in `entity_cull::parse`; `ENTITY_DISTANCE_RANGE` (25, 400) in
  `ext_options.rs`; the registry slider `slider("entity_distance", Video, ..., 25, 400, 5, ...)`. Rendering only (ticking, sounds,
  particles untouched, as before). 100 % stays vanilla.
- `entity_shadows` (on|off, default on, page Low-End, Both, Live, env `MC_GFX_ENTITY_SHADOWS`). Off skips `render_shadow`
  (`entity_render.rs`, vanilla `EntityRenderer.renderShadow` gated on fancy graphics, shadow size > 0, not invisible).

**Why.** The mob-heavy scenes are draw bound; 50 % entity distance draws about a quarter of the open-field entities, and a
shadow is one more draw per mob. Both are Low-End options, off the default path.

**Alternatives.**
- Clamp factors below 0.25 to 0.25 (like `parse_number` clamps percent values). Not done: the factor parse keeps its rule
  "below the minimum or garbage = vanilla" (the old rule was below 1). The launcher/file path (`parse_number`) still clamps.
- Skip the whole `render_shadow` call when off. Not done: `render_shadow` leaves GL state (BLEND off, blend func 770/771,
  shadow texture bound, depth mask on, colour white). The off path calls `shadow_net_state`, which sets those end values, so the
  next draw sees the same state as with shadows on. The per-block world reads and the quad draw are what it saves.

**Evidence.**
- Unit tests: `entity_cull::the_factor_goes_down_to_a_quarter`, `ext_options::a_value_out_of_range...` (25 / 10 / 24 / 50),
  `gfx_options::entity_shadows_is_on_until_it_is_turned_off`, `entity_render::shadow_option_tests` (the gate). All pass on the Oracle VM.
- Scenes `xlow_entdist50` (MC_ENTITY_DISTANCE=0.5) and `xlow_noshadow` (MC_GFX_ENTITY_SHADOWS=off), Rust-only; golden is
  `occl_zoo2` (the n1_mobs world), since a `rustonly` scene has no golden of its own.
- Not run: `screens.py all` (defaults 0.000 %) and the GL trace / bench on a GPU. The user is playing on the PC, so no PC runs
  (no-pc-runs-playtest rule). To do when the PC is free: `screens.py all`, then `n1_mobs` / `occl_open` with
  `MC_EMU_PROFILE` at 100/50/25 % and shadows on/off.
