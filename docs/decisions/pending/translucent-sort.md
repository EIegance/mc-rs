# Translucent sort (playtest of 0.6.31, stained glass bugs A-D), 2026-11-04

Decisions made without the user (closest to the brief):

- **New setting `translucent_sort`** (Video > Details, Live, default ON; env `MC_GFX_TRANSLUCENT_SORT`): it changes vanilla water pixels (water
  behind water now shows), so it is a registry row and `MC_GFX_TRANSLUCENT_SORT=off` is in `VANILLA_LOOK_ENV`. Off = the old path exactly
  (fancy depth-only pass first, plus the stained-glass frame workaround of eb6d75693).
- **On**: the whole translucent layer (water, ice, portal, stained glass, stained panes) is sorted back to front per section (quad centre
  distance, ties in mesh order) and the sections are drawn far to near (section centre distance, every frame). Colour pass: depth test on,
  depth write off, **back faces culled** (modern culls them; that is what hides the inner/back faces of a glass block, bug A). Then a
  depth-only pass of the same sections, so the block outline, rain and clouds drawn later are hidden behind water/glass as before.
- **Water is meshed twice** (each quad plus a reversed copy) while the option is on, so water stays visible from below/inside with the
  culling (modern does the same). Costs the water's vertex count x2 in the translucent layer.
- A layer whose quads all lie in one plane (a still lake's surface, with its mirrored copy) is never sorted or kept.
- **Sorting**: at the mesh on the meshing worker (eye of the last frame), and again on a dedicated `translucent-sort` thread when the eye
  moved more than max(1, distance/16) blocks from where the section was last sorted; at most 96 jobs a frame, nearest first. The frame
  thread only hands jobs over and uploads results (GL: a new display list; Vulkan native: the same arena place and palette place rewritten
  in place, kept drawable until the copy, `Pending::resort`). Measured on Azure: 2048 quads sort in 85 us + 234 us Vulkan conversion, on
  the worker. The mesh-time sort runs where the mesh runs (the frame thread only when meshing is inline, as the mesh itself).
- The sort keeps an original-order copy of each sorted section's translucent layer in memory (128 B a quad).
- **Face culling**: stained glass already hid faces against the same colour; the stained pane now hides its top/bottom strips only against
  a pane of the same colour (was: any stained pane). Clear glass / clear panes keep 1.6.4's rule.
- Not measured: GPU ms (no GPU runs allowed during the playtest). Fast graphics gains a depth-only translucent pass (fancy had one already).
