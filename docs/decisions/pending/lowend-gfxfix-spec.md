## D-pending: LOWEND-2..10 and GFXFIX-1..4 spec decisions (docs/research/LOWEND_GFXFIX_SPEC.md)

These are the non-obvious calls in the spec. The coordinator or the user can overturn any of them before the slices run.

1. **Biome blend is already 3 x 3 in vanilla.** The 1.6.4 reference shows this for grass, leaves and water: `GrassBlock` / `LeavesBlock` /
   `LiquidBlock.getColorTint` average the 3 x 3 biome columns, each channel divided by 9 with integer division. Tall grass and vines take
   their own column only. So `biome_blend` is a radius 0..7 with default 1 = vanilla, not "0 = vanilla" as the task assumed. With r != 1,
   tall grass and vines use the same radius as grass, so they do not stand out against it.
2. **Item Model Fix, 1.6.4 form.** The gaps come from the 0.01-texel sprite inset (`TextureAtlasSprite.init`): the front face's alpha
   edges are offset from the strips at x = k / w by up to 6e-4 slab units. 1.8's "texture zoom" (MC-73186) does not exist in 1.6.4.
   - The fix puts the side quads on the true alpha edges, only on exposed runs, grows them by 2^-12, and lets the glint reuse the fixed
     geometry.
   - Atlas seams and entity-model seams were checked and left alone: there is no evidence of them in 1.6.4.
3. **A look option that is default ON (Item Model Fix)** keeps the screens parity scenes vanilla:
   - `screens.py` sets a `VANILLA_LOOK_ENV` (the option off) before a scene's own `env.` lines;
   - a new compared Rust-only scene kind `lookmask=1` proves that only the masked item pixels change.
4. **Pages.**
   - Video is full (12), so Slab Shading Fix, Fishing Line Fix and Watertight Seams move to a new sub-page Video > Fixes, together with
     Item Model Fix. Biome Blend and Dynamic Lights go on Video.
   - Far Block Chips and Potion Swirls move to Low-End > Particles, which makes room on Low-End for the new rows.
   - File keys are unchanged.
5. **Dynamic lights use the per-vertex shader term (Vulkan), not the mesher overlay.**
   - The overlay would remesh up to 27 sections per moving light: 2-5 ms CPU per update and ~1 MB of uploads, which is what an iGPU
     laptop lacks.
   - The GL overlay is an optional later slice (GFXFIX-4).
   - The falloff is euclidean L - d with no occlusion, as in LambDynamicLights.
6. **Upscalers.**
   - Nearest and Bilinear come first (LOWEND-2), then FSR 1 (MIT) EASU + RCAS and a one-pass sharpened bilinear (LOWEND-4).
   - TAAU only after the user's screenshot crossroads: it has no entity motion vectors in the emulator, so moving mobs ghost.
   - GL gets the FBO blit (Nearest / Bilinear) only.
7. **Rejected: a lower lightmap update rate.** 256 texels at 20 Hz, uploaded only when dirty (X2), is a win below 0.01 ms.
