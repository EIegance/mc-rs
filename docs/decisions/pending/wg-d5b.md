# WG-D5b: band light on the client (decisions the spec left open)

- **What was wrong.** The v2 band section records already carried block + sky light (WG-D5), but (1) the window pass never sent an *air* section, so the light a torch
  spills into an empty section above it never reached the client (a missing section below the core band reads dark); (2) a section sent whole next to a section the client did
  not have went stale at the seam (the changes of a block that lands in a section the client lacks are not sent as block packets, so nothing relit its neighbour); (3) the
  client's band block change skipped `band_height_changed`, so a roof over the high band did not shade the cells under it (the server's did).
- **Empty sections with light are sent.** `Section::carries_light(sy)`: any block light, or sky light other than what a missing section of that band reads as (deep 0, high 15).
  The window pass sends a section when it is non-empty *or* carries light. Dark air sections are still never sent.
- **Light changes are resent as whole sections.** `World::band_light_track` (set by the server's tick, off for the client / tools) records the band sections (cx, cz, sy) whose
  light changed in `bl_set`; `Net::proto2_send_band_light` (end of the chunk map tick) sends them, whole, to the v2 players that have them (max 24 sections per tick, the rest next
  tick; with no v2 player the record is dropped). The client still relights a block change itself (D6), the section then overwrites its copy with the server's values.
  Cost: a torch placed in a deep cave resends the 2..8 sections it lights (zlib, a few KB each); bulk edits are capped per tick.
- **Not resent / not done.** A player that lacks a light-changed section gets it with the next window pass (<= 20 ticks), no poke. Light written to *core* rows by the band engine
  across a band edge is not tracked (the core band keeps vanilla's client relight and `server-relight`). The v1 packets are untouched; vanilla-bounds worlds never set the flag.
- **Not in main yet.** WG-D9's "band light on reload" fix and WG-E2 were not in `main` when this was built (the screenshot scene reloads a saved world and the light came back
  right here anyway: the load recompute of D4).
- Evidence scene: `crates/mc-server/tests/wg_d5b_scene.rs` (`#[ignore]`), screenshot `docs/extensions/worldgen/img/d5b_deep_torch_vk.png` (Vulkan, mc_serve + mc-client).
