## D-pending: VK-S slab shading fix (`slab_shading_fix`, default off, both renderers)

**What.** Option `slab_shading_fix=off|on` (graphics file key, launcher checkbox, in-game Rust Graphics > Lighting row, `MC_GFX_SLAB_SHADING_FIX`).
Read at start-up like `client_relight` (the chunks are meshed with it; a change asks for a restart). On: `BlockRenderer::light_color`
(the one place the mesher reads a cell's light) also takes, per light type, the light of the cell under a *hanging half block*: a top slab
(44 / 126, metadata bit 8) or an upside-down stair (render type 10, metadata bit 4). Off: the code path is not entered, output byte-identical.

**Why (the cause, proved by the oracle picture).** The user's screenshot (`.gib/vk-reports/slab-corner-shadow.png`) is vanilla's own look: the original
client draws the same black band in `slabfix_ceiling` (world `slabs`, `oracle/golden/screens/slabfix_ceiling/vanilla.png`). A slab cell has
light opacity 255, so its stored light is 0; `WorldRegion.getBrightness` reads a "neighbour brightness" block as the larger light of the cell
ABOVE and the four beside it. For a bottom slab the open half is above (lit), for a top slab it is below, which vanilla never reads: under a
ceiling of slabs every slab cell reads 0, so every face sampled there (the wall blocks of the slabs' layer, the slabs' own rim and their
smooth-lighting corner samples) is black. The ambient-occlusion factors (`getAmbientOcclusionLight`: 1.0 for a slab) are not the cause.

**Alternatives.** (a) Fix `WorldRegion.getBrightness` in the view (also changes entity brightness / particles): rejected, the fix is a drawing
choice of the terrain mesher only. (b) Change the AO of slab neighbours: rejected, the AO is correct. (c) Also cover bottom slabs / snow:
nothing to fix (their open side is above, already read). (d) Cover farmland (60): bottom 15/16, nothing.

**Evidence.** `tools/scripts/vk_slab_shots.py` on `slabfix_ceiling`, `_ceiling_wall`, `_floor`, `_floor_room`, `_stairs` (scenes + `world_slabs`
in `tools/screens/build_world.py`; the originals' pictures captured): GL with the option off 0.000 % against the original in all five (and
`crack_slab_top`, `blocks1a-c`, `overhang_b` 0.000 %: `SCREENS OK 10/10`); with it on 52.4 % / 51.8 % / 33.3 % of the pixels change in the three
ceiling scenes (the band is gone, the ceiling takes the room's light) and 0.000 % in the two slab-floor scenes. Vulkan (native terrain) differs
the same 52.4 % on vs off: the mesher is shared. Vulkan off vs the original is 0.14-0.30 %, the renderer's existing look difference, not this slice.
Tests: `block_renderer::slab_shading_tests` (hanging cells, per-type merge, every other cell and a bottom slab unchanged, a wall's vertices),
options / rows / launcher round trips.

**Left.** The choice (on for Vulkan / both / neither) is the user's: pictures in `.gib/vk-reports/vk-s/`, note `docs/reports/vk-choices/slab-shading.md`.
Not done: a live switch (restart needed, as `client_relight`); mutation run of the new tests.
