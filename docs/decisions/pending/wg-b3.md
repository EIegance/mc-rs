# WG-B3: World Studio 3D preview - decisions

New files in `crates/world-studio/src`: `gen3d.rs` (blocks), `mesh.rs` + `look.rs` (CPU mesher, block look table), `atlas3d.rs`
(jar textures), `gl3d.rs` (renderer), `camera.rs`, `view3d.rs` (the tab). One mc-core hook: `ChunkSource.raw_cache`.

1. **Render path: egui_glow paint callback** (eframe's existing `glow` backend, GL 3.3 core shaders, `depth_buffer: 24` in the
   window options). Robust on Windows (same context as the rest of the app, no wgpu, no second window). If the 3D shader does
   not compile the tab says so instead of drawing. Meshes are 16-byte vertices, drawn per chunk with frustum culling.
2. **Generation = the server's own code.** Stage 1 (raw: terrain, surface, caves, ravines) is `OverworldGenerator::generate`
   on a worker pool; stage 2 (decoration) is the server's `World::load_chunk` path with the raw chunks handed in through the
   new `ChunkSource.raw_cache` (None in the game and the server = the generator runs; nothing changes there). Structures are
   on, as in a default server. A chunk is shown Full once it and its -x/-z/-x-z neighbours are populated; the area is loaded
   one ring wider for that. Load order is nearest-the-middle first (the plan's "one valid order", question 12).
3. **Stage awareness** mirrors the B2 epochs: raw key (seed, terrain, surface, layers, carvers) -> everything; population key
   (decorators, decoration, ores, biome extras, features, structures) -> only stage 2 on the cached raw chunks; moving or
   resizing the area keeps both. Stale jobs stop at their next chunk. Old chunks stay on screen until their replacement comes.
4. **Big areas.** 4..48 chunks per side; beyond the central 32 x 32 the chunks are "Far": terrain + surface only (no caves,
   no decoration), which meshes like a heightmap. 48 x 48 = 3.2 M faces, 6.4 M triangles: fine on a desktop GPU, heavy for a weak
   iGPU (not measured there; the slice is a tool, not a perf option).
5. **Surface culling by visibility.** A face is only made toward air that is reachable from the open sky (flood fill over the
   area, per remesh) or outside the area / cut away, so sealed caves cost nothing and the area's edge shows the world cut open.
6. **Caves x-ray** = faces around see-through cells more than 2 blocks below the natural ground (highest stone/dirt/sand/...
   block, max over +-3 columns; trees and buildings do not count). Cave mouths and ravines count; sealed pockets too.
7. **Ore view** = ore blocks drawn solid, unshaded and tinted with one hue per ore (coal grey, iron orange, gold yellow,
   redstone red, lapis blue, diamond cyan, emerald green), every face not touching another ore; the rest of the visible world is
   drawn dim and see-through. Ores = ids 14 15 16 21 56 73 74 129 (dirt/gravel veins are not "ores").
8. **Block looks are approximate**: slabs, stairs, fences, panes, rails, doors, ladders, vines are boxes; plants, torches, webs
   are crossed quads; signs, levers, buttons, gates, skulls are not drawn; anything unknown is a magenta cube. Water/lava use the
   first frame of their animated textures; grass/foliage use the jar's colour maps per column (no 3 x 3 blending).
9. **Textures** are read at runtime from `MC_STUDIO_JAR`, else `vendor-private/1.6.4/client.jar` above the working directory /
   exe, else `%APPDATA%/.minecraft/versions/1.6.4/1.6.4.jar`; "Locate client.jar..." in the tab picks another. No jar: flat
   colours, same renderer. Nothing of the jar is copied.
10. **Camera.** Orbit (drag, right-drag pans, wheel zooms), fly (drag looks, WASD, Q/E, Shift, wheel), isometric (orthographic,
    45 degrees around, 30 down, quarter turns, drag pans). The isometric mode is what the builder's live slice reuses.
11. **UI.** The preview pane has two tabs (Seed map / 3D view); the heading and tabs stay above the scrolling content. A click on
    the 2D map picks the spot (marker + the area's square); the 3D tab centres on it. The 3D tab is wide like the map's "Wide".
    The seed is the map tab's seed field. Hooks for screenshots: `MC_STUDIO_TAB=3d|map`, `MC_STUDIO_3D="n=16;mode=caves;cam=iso;
    yaw=;pitch=;dist=;ycut=;xcut=;zcut=;overlay=1;at=x,z"`, `MC_STUDIO_PICK=x,z`, `MC_STUDIO_JAR=none`.

Left: block hover info (which block is under the cursor), per-biome tint blending, the builder's slice mode (uses this
camera), measuring GPU ms on a weak iGPU.
