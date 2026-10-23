## D-pending: EXT-CTM - connected textures for glass, glass panes and iron bars (client extension, default off)

**What.** Option `connected_textures=off|glass|glass+panes` (rust-graphics.txt; `MC_GFX_CONNECTED_TEXTURES`; in game Options > Video Settings > Rust
Graphics > Textures, live; launcher Extensions page, "Connected textures"). OptiFine-style: a glass face whose neighbour in the face's plane is the same
block drops its border on that side; `glass+panes` does the same for glass panes and iron bars (the pane's wall quads). Not vanilla; **off (default) is
the original's atlas, meshes and picture**: the `ctm_*` scenes (8 oracle captures of glass walls / floors, pane and bar walls, windows, rings) render
0.000 % off the original's with the option off.

**How.**
- Textures are generated, no asset: `ctm.rs`. A tile's border ring (`w/16` px) on each connected side is made fully transparent (interior streaks stay, as in
  OptiFine / CTM-mod glass; user feedback 2026-10-22 corrected a first version that mirrored the inner band); a corner next to one connected side carries the
  unconnected line on; where two connected sides meet the corner is transparent too, except the original corner pixel stays (the inner-corner dot) when the
  diagonal neighbour is not connected. Only the outer boundary of a glass area keeps its frame. Key = 4 side bits +
  4 dot bits, 47 valid keys = the 47-tile set. Sprites `glass_ctm_<key>` (glass blocks and panes) and `iron_bars_ctm_<key>` are stitched into the blocks
  atlas by `Atlas::stitch_with(.., level)` only when the level asks (`Atlas::ctm` records it; items atlas never). 94 tiles still fit the 512 x 512 atlas.
  The tiles are made of the loaded sprite, so a resource pack's glass is connected too; an animated or missing base gets none (the vanilla sprite is drawn).
- Mesher (`block_renderer/connected.rs`, shared by GL and Vulkan): reads `atlas.ctm` (not the option, so mesher and atlas cannot disagree). Glass block
  (id 20): `sprite_world` picks the tile from the 8 neighbours in the face's plane; texture directions per face derived from the vanilla face
  tesselators (side faces unmirrored seen from outside; top / bottom: u = +x, v = +z). Panes / bars: `tesselate_pane` computes 4 tiles (left edge west /
  east / north / south) and each 4-vertex wall quad uses the one whose left edge is where that quad's u_min is. Vanilla draws the two quads of a plane
  mirrored and its half-arms with u_min..u_mid, so the groups differ (z plane: arms front = north-left, the full quad front = south-left); the unit
  tests pin each case. Connected = the same block id (a pane next to a glass block or stone keeps its frame there, as OptiFine's CTM does).
- Live: `edit_many` bumps `ctm_generation`; `App::frame` sees it, `Ctx::reload_block_atlas` drops the GUI's copy and sets `resources_reloaded`, and
  the resource-reload path stitches the atlas again and meshes every section again (`apply_resource_reload` -> `Game::reload_resources`).
- Pane top strips and end caps (`glass_pane_top` columns 7..9) are not changed (only the wall quads connect).

**Findings.** Vanilla's glass.png border is irregular (gaps at (3,0), (6,15), (7,15), (10,15)); the outer frame keeps those gaps. Iron bars' texture has almost no border pixels: the bars change by ~0.5 % of a
frame (the cross-bars at block joins), far less than glass; the user judges from the screenshots whether bars need more (e.g. hand-made tiles).

**Alternatives.** (a) Patch UVs without new tiles: not possible, the border is in the texture. (b) Variants always in the atlas: changes every sprite's
place (and so every UV) with the option off. (c) 16 tiles (no corner dots): simpler but inner corners look wrong; the 47 set costs 94 tiles only.
(d) Check the neighbour's front cell like OptiFine's `innerSeams`: not done, same block id is the rule.

**Evidence.** Off vs the original: `ctm_* mismatch 0.000 %` for 8 scenes (screens.py diff). Live switch = fresh start, both directions, GL and Vulkan:
`live_gfx_check.py --cases connected_textures` -> `LIVE GFX OK (8 runs, 0 failed)` on each. Unit tests: ctm.rs (47 keys, tiles), connected.rs (glass faces, dots,
off / forced sprite, pane quads in x and z runs), atlas stitch with the jar, options / rows / screens / launcher file round trip. Screenshots off vs on:
`.gib/ctm/` of the main checkout (`<scene>_off_on.png` side by side; `vulkan_*` for Vulkan; `*_close_off_on.png` close-ups).
