# LOD-VERTICAL-HOLES (P19-6, vertical case) - not reproduced; one band-specific mask gap fixed

Rig (scratch, not committed): a fresh TALL world on a 127.0.0.1 mc_serve (`worldgen=true`, `worldgen-height=tall`, presets vanilla,
grand-range-tall, tall-mountains), the pinned bench camera moving only vertically; also the same save in SP. Holes = sky-colour pixels
(lodhold_rig `count`), and "settled" holes = sky pixels absent from the last, settled frame.

| run | mode, RD / LOD | path | hole frames / pictures |
|---|---|---|---|
| tall-mountains, settled LOD | MP 24 / 48 | y -60 -> 440 -> -60 at 3 b/tick | 0 holes (sky px only at the horizon past the LOD edge, the same up and down) |
| tall-mountains | SP 32 / 64 | y -60 -> 440 at 6 b/tick | 0 / 84 (max 16 px) |
| tall-mountains | MP 24 / 48 | warm at y 10 (high band not sent), teleport to y 200 | 0 apart from server set-backs (see below) |
| grand-range-tall, vanilla-tall (fresh world, still generating) | MP 24 / 48 | -60 -> 440 at 3 b/tick | 0-1 |

Rig pitfalls found (not game bugs to fix here): a pose away from the spawn column makes the server set the body back every tick
(creative: collision set-back; even spectator flips), so the LOD replans every tick and churns (uploads == removed, 500 nodes waiting
forever). With the pose in the spawn column the LOD settles (waiting 0) and a vertical move changes nothing (uploads +19 over 340 ticks).
A 190-block vertical teleport in MP still drew a few server set-backs (spectator, too-quick rule) - pictures of the old place, not holes.

Code read, ruled out for a vertical-only move: the CPU plan is horizontal (`SelectParams::new(x, z)`, `column_y_range` covers -128..511 for
every world); the GPU walk, range and too_coarse use horizontal distances; the face mask is conservative in y; the far plane is
max(2 RD, 1.2 LOD distance) (clips only at heights over 0.66 x the LOD distance: never at the default 80 chunks).

Fixed (code-proven, band-specific): the cover mask (`remote.rs` `meshed`) waited for a column's rows up to `highest_section_offset`,
the CORE band's top. A tall world's peak over y 256 is in the high band, which the server sends only above y 32 (8 columns a tick,
dropped below y 16: `proto2_net::wanted_fall`) and which compiles after the core: the LOD was hidden over the peak before its real
sections were drawn. Now `highest_offset_all` (any band). `complete` (the MP plan cover) is left on the core top on purpose: making it
wait for the high band would collapse the hold cover to the player's column on every rise above y 32 (a replan of the whole window).

Open: the user's own world/save would decide it; with the "settled" metric the next suspects stay P19-6 (c) too_coarse after a
horizontal replan and memory-audit M2/M3, which a vertical move only reveals, not causes.
