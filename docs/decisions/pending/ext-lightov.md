## D-pending: EXT-LIGHTOV, the light level overlay (F9)

**What.** A Rust-only extension (not vanilla): `key.lightoverlay` (F9, rebindable in Controls as the sixteenth binding, next to Zoom) flips
`light_overlay` and the client draws, on the top face of every block a mob could stand on within `light_overlay_radius` of the camera, a mark
coloured by the light level: red at or below `light_overlay_red`, green above. Modelled on the Fabric mod lugosieben/lightoverlay (its four
renderers: cross (default), carpet, number, marker; its "hide safe marks" and valid/invalid colours; its threshold: red below N, where N-1 is
our "at or below").

**Options** (`rust-graphics.txt`, applied at once, in game under Options > Video Settings > Rust Graphics > Light Overlay, and in the launcher's
Extensions tab): `light_overlay=off`, `light_overlay_mode=cross|carpet|number|marker`, `light_overlay_radius=4..32` (16),
`light_overlay_red=0..7` (0: only light 0 is red, the modern rule; 7: 1.6.4's `EntityMob.isValidLightLevel`), `light_overlay_source=block|both`
(`both` = max(block, sky - `ambient_darkness`), `World.getBlockLightValue`), `light_overlay_hide_safe=off`. No hover texts (the labels are the text).
Colours are fixed (pure red / green like the mod's defaults); a colour picker was not asked for beyond the threshold.

**Which blocks.** `mc_core::populate::spawn_cells_ok` = `NaturalSpawner.isValidSpawnPos(CREATURE)` on the cell ids: `World.hasSolidTop` below
(now `world::block_has_solid_top(id, meta)`, which `World::has_solid_top` calls: same reads, same order), not bedrock, no solid block or liquid at
the feet, no solid block at the head. The server's `creature_can_spawn` is unchanged (still world reads), so the oracle tests are unaffected.
Slabs (bottom), glass, stairs (low), thin snow are not floors, as for the spawner. No per-biome or per-mob rules.

**Cost.** Nothing runs with the option off (one options read per frame). On: the cells are read from the client chunks (column by column, one
section lookup per cell, light only for the cells that qualify) when the camera enters another 16-block section, an option changes, or every 10
ticks; the nearest 4096 marks are kept; the geometry (lines/quads relative to the scan origin) is rebuilt only on a scan or a quarter turn of the
player (numbers read from the way you look); a frame emits those vertices in immediate mode under one translation, so both renderers draw it
(the Vulkan one through the GL emulator, like the block outline).

**Alternatives.** Display lists for the geometry (the emulator's list support was not needed at <= 4096 marks); textured digits (a 7-segment
stroke font needs no texture and no atlas slot); a per-mob rule (skeleton/spider light differs only in modern versions).

**Evidence.** 21 unit tests in `light_overlay.rs` (spawn table of ids, threshold, colours, nearest-first cap, scan due rule, geometry counts, digit
turn, option parse/round trip); `rust-graphics-sample.txt` pins the six keys for client and launcher. Screens: `plains`, `plains_fast`,
`menu_controls`, `menu_options`, `menu_video` still 0.000 % with the overlay off; Rust-only scenes `xui_lightov_cross` (GL), `xui_lightov_cross_vk`
(Vulkan), `xui_lightov_numbers` draw it (pure red pixels 21733 / 25582 on the grass at block light 0, green when the level is above the threshold).
