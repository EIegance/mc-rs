# Render distance 80 without a toggle (supersedes the switch part of native-rd-80.md)

User 2026-11-16: "'Extended view' shouldn't be an option to turn on 80 render distance; if someone wants 80 render distance they just increase
their render distance in the slider; let's not have these redundant settings."

- Client: the setting `extended_view_distance` (Extensions > World > Simulation) is gone from the registry, `ExtOptions`, the launcher and the
  server manager. Video "Render Dist." (Vulkan) is 2..80 directly; OpenGL keeps 2..16 (Far; no change, GL was never extended).
- The slider label is plain vanilla style, "N chunks", or "N chunks (server max)" when a server sends less (`rd_state::cap_label(asked, served)`).
  User 2026-11-16: the "~N GB" memory estimate is removed entirely (`rd_state::memory_label` / `memory_estimate_mb`), not moved. The old
  "(Extended View off)" label and `gfx_options::limit_render_distance` are gone.
- Single-player server: view distance = the render distance, or Server View, always 3..80 (`integrated_start::sp_view_distance`); the Server View
  option is no longer held to vanilla's 15. Far Chunks reads up to the slider's end. Fill gate radius cap is 84 always.
- Dedicated server: `view-distance` up to 80 directly (`settings::MAX_VIEW_DISTANCE`, `clamp_view_distance(requested)`), more is limited to 80 with
  the start-up notice. The old gate only unlocked values above 15; there was no other CPU/memory protection to fold in, the limit 80 is the
  protection. Consequence: a server with `view-distance=20` (formerly clamped to 15 without the key) now runs 20.
- Old files: `extended_view_distance=...` in rust-extensions.txt and `extended-view-distance=...` in server.properties are plain unknown keys,
  ignored (server.properties keeps the line as it keeps every unknown key; the Server Manager shows it under "Other keys").
- A `render_distance` above 32 in rust-graphics.txt now stands without the old switch (it was limited to 32 before).
- No COMPAT bump: no packet, block or world format change.
