# Stained glass playtest fixes (build 0.6.30), 2026-11-04

Decisions made without the user (closest to the brief):

- **CTM of stained glass**: joined border pixels take the tint of the nearest pixel inside the border (not transparent). Clear glass, panes
  of clear glass and bars keep the transparent-border tiles. `ctm::is_filled` picks by sprite name (`bp_glass_<colour>`).
- **Translucent order with stained glass**: a frame that draws a section holding stained glass or a stained pane leaves out fancy water's
  depth-only pass (it kept only the nearest translucent surface, hiding water behind glass and glass behind water) and draws the colour pass
  without depth writes (GL: `DepthMask(false)`; Vulkan native: pipeline variant 4). The mesher puts the glass quads after the other quads of
  the translucent layer of its section. Cost: in such a frame water is blended like fast graphics (a water surface seen through another one
  is blended twice); sections are drawn in the game's order, quads of one section in block order, so two glass colours behind each other
  blend in that order (not exactly far to near).
- **Scene mode** now reads the Backports settings for the renderer (`bp_ext::render::set`), so the stained glass CTM can be pictured by a scene.
- **Pick block**: stained glass / pane pick their colour (damage = metadata & 15) in creative, survival bring and Ctrl-pick.
- **Torches** stand on stained glass and stained panes like on glass (shared `torch_can_sit_on_top`, server and client prediction).
- **`clear_glass_water`** (Video / Details, Live, default ON): water draws no face against glass (20) and stained glass (201). Panes (102,
  202) and ice are unchanged: a pane is no cube (modern draws the water face there too), ice already hides the water's side in 1.6.4.
  A change re-meshes (shares the connected-textures generation). Vanilla-look gate: `MC_GFX_CLEAR_GLASS_WATER=off` in `VANILLA_LOOK_ENV`.
- Underwater, glass is still dark in a deep pool: that is the underwater fog over blue-on-blue, not a missing face.
