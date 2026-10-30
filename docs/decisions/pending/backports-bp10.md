# Backports BP-11 (stained glass + stained glass panes, ids 201 / 202): choices made

Spec: PLAN.md item 26 and the v0.6.22 playtest note (craftable AND in the creative inventory). Setting `bp_stained_glass` (New Blocks, default on).

- **Textures**: the manifest already had the 32 real 1.12.2 files (`glass_<colour>`, `glass_pane_top_<colour>`, light grey = `silver`) with sha1s, and
  `backport_assets.py --check` finds 79 of 79 on the PC; no manifest change. They are stitched while the switch is on (`TEXTURE_FEATURES`). A missing file is
  NOT replaced by a tinted stand-in (bp9 rule: no extra atlas sprite): the name is an alias of vanilla `glass` / `glass_pane_top`, so an install without the
  files draws uncoloured glass. The atlas grows by 32 sprites with the switch on (accepted, as bp9 said).
- **Rows**: 201 class `GlassBlock` (hardness 0.3, resistance 1.5, glass sounds, opacity 0, render pass 1), 202 class `PaneBlock` (render type 18, pass 1).
  Reusing the classes gives silk touch (`GlassBlock`/`PaneBlock` arms keep the metadata) and the pane collision/shape code for free. Drops: nothing
  (`Drop::Nothing`, no chance-roll draw, unlike the vanilla pane's `Item(0,0)`); items have `has_custom_data` so colours do not merge; placed colour = damage & 15.
- **Translucent pass**: the render row says layer 1; the chunk mesher puts it in the same second layer as water and ice, and OpenGL and Vulkan both draw
  `CompiledChunk` layers, so nothing renderer-specific was added. Face culling: stained glass hides a face only against the same colour; panes as 101/102.
- **Joining**: `bp_ext::blocks::pane_joins`: every pane/bar joins stained glass; a stained pane joins glass panes and iron bars and they join it back
  (modern: all panes join). 1.6.4's glass pane <-> iron bars stays "no". Not gated by the switch (the ids only exist where it was on). Pane post (bp_pane_post)
  applies to the stained pane in the server collision and the client mesh.
- **Recipes** (modern): ring of 8 glass round a dye -> 8 stained glass, colour = `15 - dye damage` (wool mapping); 6 stained glass of one colour -> 16 panes.
  Not done: 8 panes + dye -> 8 stained panes (1.14+), dyeing glass with a bucket etc.
- **Creative**: 16 glass after glass (Building Blocks), 16 panes after the glass pane (Decorations), both in the search tab (32 entries there).
- **Names**: "<Colour> Stained Glass [Pane]", light grey called "Light Gray" (1.6.4's dye name); keys `tile.bp.stainedGlass.<meta>.name`.
- **Not done**: beacon beam tint (1.6.4 beacons; the setting's hint no longer promises it); connected textures for stained glass (EXT-CTM only handles id 20;
  follow-up); no in-window look (no local build).
