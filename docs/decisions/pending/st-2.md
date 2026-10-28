# ST-2 (World Studio 3D preview: fixes + look) - decisions and open items

Code: `crates/world-studio/src/gl3d.rs` (renderer, `ViewLook`), `atlas3d.rs` (mip chains), `camera.rs`, `mesh.rs`, minimal wiring in `view3d.rs`.

## Decisions (user 2026-10-28 and mine)
1. **No MSAA** (user). `ViewLook.aa = Off | Fxaa | Taa`, default Fxaa. FXAA = one fullscreen pass (5-tap edge search + 3.11's
   contrast early-out) in the finishing pass. TAA is in: jittered projection (Halton 2/3, 16 frames), two history textures, 3x3
   neighbourhood clamp, no motion vectors: the history is dropped whenever the camera, the look, the area or the meshes change, and FXAA
   covers the first frames of a move. The view asks for repaints until TAA has converged (16 frames).
2. **Mips** are built per tile on the CPU (`atlas3d::tile_chain`, 16 -> 1 texel, alpha-weighted colours, per-level alpha scaled to keep the
   cut-out coverage, hole colours bled outward in level 0). The client's `atlas_mip.rs` was not reused: the client crate is not a studio
   dependency; this is a smaller copy of the idea. The atlas is a texture array (one layer per tile), so a mip can never mix two tiles.
   Mag filter stays NEAREST (blocky close up), min is trilinear + anisotropic (default 8x, clamped to the GPU).
3. **Ore view** (`ore_ghost`): the dimmed world is ONE layer (depth pre-pass, then colour where equal, fresnel alpha from the screen-space face
   normal), then the depth buffer is cleared and the ores are drawn on top, so they always show through. To keep a depth cue, each ore face
   carries its depth under the ground in the vertex `pad` byte (`mesh.rs`) and the shader fades it (`exp(-depth/32)`). Off = the old stack of
   alpha-66 faces.
4. **Sorted see-through pass**: chunks far to near by centre distance every frame; the quads inside a chunk are re-sorted when the eye moved
   (more than 1 % of the distance), at most 6 chunks per frame, nearest first. Quads of two touching chunks are not interleaved (approximation).
5. **E1** chunk bounds: `ChunkMesh.y_range` (real vertex rows) -> frustum box. **E4** `Camera::clip_planes`: near = clamp(dist / 200, 0.3, 8),
   far = dist + 1.2 * width (max 6000); fly camera near max 1. **E5** a fluid side next to the same fluid with a lower surface is emitted from
   the lower surface up. **E6** `Camera::fit_box`: once the whole area is meshed, the camera is fitted to the real row range (sphere fit for
   orbit, projected box for iso) unless the user touched the camera or a spec set it; it replaces `lift` / `drop_for_deep` as the final framing
   for every height (vanilla heights frame slightly differently now).
6. Fog: haze to the horizon colour from the target distance outwards (none in iso); sun tint from the screen-space face normal; grade
   contrast 1.07 / saturation 1.12 / vignette 0.18; outline = depth edges (iso only by default).
7. If the finishing pass is not needed (`ViewLook::off()`, no FXAA / grade / sky / outline) the scene is drawn straight into egui's framebuffer
   as before; if the framebuffer cannot be made the same fallback is used.

## Open
- The look is not persisted and has only a small checkbox row in the 3D view's toolbar (`look_controls` in `view3d.rs`); ST-1 should move it
  to the View menu (`View3d.look` is public).
- Viewport size (E7) is ST-1's; AA / grade costs scale with the viewport pixels (measured at 735 x 254).
- Hooks: `MC_STUDIO_3D` accepts `aa=off|fxaa|taa`, `fog=0`, `sky=0`, `sun=0`, `grade=0`, `outline=off|iso|always`, `ghost=0`, `mips=0`,
  `aniso=N`, `look=off`; `MC_STUDIO_GPU_TIME=1` prints GPU-waited callback ms every 120 frames; `MC_STUDIO_BENCH=1|still` repaints every frame
  (and turns the camera unless `still`).
- Not measured on a weak iGPU (PC only).
