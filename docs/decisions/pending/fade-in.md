## D-pending: Chunk fade-in (FADE-IN; not vanilla, an extension, Vulkan only)

User 2026-10-25: like the "chunksfadein" mod, new terrain sections fade in instead of popping in. **Revised 2026-10-26 (PT9-FADE)**: a true opacity fade (0 % to 100 %, the
world behind shows through, no colour shift) instead of a blend towards the fog colour; the slide-up and `chunk_fade_slide` are removed (see `pt9-client.md`).

Keys (Video > Details, all Live, Vulkan rows greyed on OpenGL): `chunk_fade_in` (off), `chunk_fade_time` (0.2 / 0.3 / 0.4 / 0.6 / 0.8 / 1.0 / 1.5 / 2.0 s, default 0.6).
Env `MC_GFX_CHUNK_FADE_IN|TIME`. Off: the pass uniform lanes stay 0 and the shader takes its old path (no changed draw).

How: the terrain book already stored a `first_drawn` time per section in the section table; a rebuild of a section already there now keeps it
(`Book::first_drawn_for`), a section made new (first load, chunk reload, a section that was empty) takes the clock. The vertex shader makes
`fade = smoothstep((now - first_drawn) / time)` (flat to the fragment) = the section's opacity. The opaque and cut-out layers are dithered away (8x8 Bayer on the
pixel, `discard`; with MSAA the sample mask keeps the fade's share of the samples) so what is behind shows through at any draw order; the solid quads' pass has its
own entry point (`fs_solid_fade`) so the pass without the fade keeps its early-Z; the blended water layer's alpha is multiplied by `fade`. Lanes: `aa.y` time,
`aa.z` clock, `aa.w` 1 for the blended pass.

Decisions the spec left open:
- **Fade time is a choice list**, not a slider: the slider model only knows whole-number notches and the fog scale's /100 form; 0.2 to 2.0 s in eight steps.
- **"First shown" is the time the mesh became drawable** (uploaded), not the first frame it is inside the view: the GPU culling decides visibility without a
  round trip to the CPU. A section meshed behind the player has finished fading when the player turns round. Fine for chunks loading in the distance.
- **Switching the fade on** does not fade the world that is already there (those sections are older than the time); switching the vertex palette form
  drops and re-uploads every section, so that one toggle fades the whole world once.
- **A section that becomes completely empty and is filled again** (the first block placed in an air section) counts as new and fades.
- **OpenGL**: not implemented (the fixed-function display lists have no per-section state); the two rows are Vulkan rows.
- Test hook `MC_GFX_CHUNK_FADE_HOLD=0..1` holds every section at that progress, for the mid-fade screenshots (`fade_*` scenes).

Merge note (main has CLOUDS-FAR on Video > Details): the chunk_fade rows sit on Video > Fixes, not Video > Details, because Details (12 controls with its navs) and Video and Vulkan are full, and a page under Details would be a third level the launcher page list does not show. The keys, their order and their defaults are unchanged.
