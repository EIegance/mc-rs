# SOD-22: the sky after the opaque terrain (`vk_sky_after_opaque`)

Decisions taken where the spec (`docs/research/SODIUM_GAPS.md` row 8, section 7) left room:

1. **Not with clouds drawn before the terrain.** The clouds (camera below y 128, `clouds` on, overworld) blend over the sky *and write depth*
   (both the fast plane and the fancy pass 0), and the terrain behind a cloud then fails the depth test. Moving only the sky behind them would change
   the cloud blend; moving the clouds too would let far terrain show through them. So in that case the old order stays (the common case with clouds on
   at ground level); the option helps with clouds off, above the cloud layer (y >= 128), in the End, under water with clouds off, and in the Nether
   (no sky, nothing changes). Making it work with clouds needs a second depth value per pixel (cloud depth apart from terrain depth), left out.
2. **Only with the native terrain** (`terrain_path=native`, `terrain_active()`). The native pass reads no GL state, so the state the sky leaves
   (blend func, fog, texture) is the same at the entity pass as before; with the emulated terrain the terrain draws would see the previous frame's
   leftovers where the sky used to set them. Emulated terrain keeps the old order.
3. **Depth range via an emulator flag, not `glDepthRange`.** The GL dispatch has no `glDepthRange`; `Emu::sky_depth_flat(on)` sets a flag in the emulator's
   state that the draw's dynamic state carries (`DynState::depth_flat`, so merged draws and entity batches never straddle it) and the viewport takes
   `maxDepth = 0` (reverse-Z: far = the cleared 0). Under reverse-Z the clear is 0.0 exactly, so `GL_EQUAL` passes only on clear pixels. The flag is
   cleared at every frame start.
4. **State restore.** After the late sky the client sets back what the terrain left: `DepthFunc(LEQUAL)`, fog (`setup_fog(0)`), the atlas binding and the
   lightmap, before the existing disable / FLAT / enable lines. `setup_fog(-1)` still runs early in both orders (the terrain's fog culling reads its end).
5. **Default on, Vulkan page, Live.** The picture is the same (`MC_GFX_DIFF=vk_sky_after_opaque`, 0 differing frames). Env: `MC_GFX_VK_SKY_AFTER_OPAQUE`;
   `MC_EMU_SKY_LATE=0|1` forces it for the bench tools.
