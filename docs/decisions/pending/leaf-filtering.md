## D-pending: leaf shimmer report - the terrain filtering was right, the camera angles were not lerped

**Report**: distant leaves look more shimmery in motion and less resolved in the Rust client than in 1.6.4.

**Checked, vanilla = port (no change)**
- Terrain atlas filtering: 1.6.4 has no mipmaps, no anisotropic filtering and no LOD bias. `TextureUtil.upload` sets
  `GL_TEXTURE_MIN_FILTER` / `MAG_FILTER` to `GL_NEAREST` (`blur` false) and the atlas is one level; the port's
  `Texture::upload` and `apply_mcmeta` do the same (`grep MIPMAP|ANISOTROPY|GenerateMipmap crates/client` finds nothing, and
  vanilla has nothing to port). The only `GL_LINEAR` uses are the lightmap, the title panorama and `blur` mcmeta textures.
- Window / pixel format: the client asks for a 24-bit depth, 8-bit alpha config, no MSAA, no sRGB framebuffer, physical
  pixel sizes (`PhysicalSize`), so no DPI upscaling. Hardening: the config picker now takes the one with the fewest samples
  (it took `configs.next()`: a driver listing an MSAA config first would have smoothed edges that vanilla leaves hard).
- Oracle scenes at the user's window size (2000x1125, a swamp's leaves out to 128 blocks): `leaves_big` and `leaves_big_step`
  (0.35 degrees turn) are pixel-exact: the static render, fog and leaf alpha test are not the cause.

**Found and fixed (motion only; every old scene pins last == current, so none could see it)**
- `GameRenderer.transformCamera` draws the first-person view at `lastYaw + (yaw - lastYaw) * tickDelta` and the same for
  pitch (also the sleeper's view); the port rotated by the current `yaw` / `pitch`. Now lerped (`game/hand.rs`).
- `WorldRenderer.render` re-sorts the chunks (when the camera moved 4 blocks) and orders them by `camera.x/y/z`, not by the
  interpolated position; the port used the interpolated one (`render_world.rs`, `render_pass(cam, pos, ..)`).
- Scenes can now pin the previous tick: `lastx lasty lastz lastyaw lastpitch` (SceneShot sets `lastX` and the world
  renderer's `prevX`, which vanilla keeps apart; the port's `prev`, `last_yaw`, `last_pitch`). Scenes `leaves_big_lerp` (all
  five + partial 0.37) and `leaves_big_yaw` (yaw only, partial 0.5) are exact; with the old rotation `leaves_big_yaw`
  differs in 60 % of the pixels (negative control).

**Open**: `leaves_far.pending` = the same camera at view distance 0 (far plane 512): 0.012 % of the pixels differ by <= 3
levels, only on the fog-attenuated far rim (hill and tree silhouettes at ~250 blocks); view distance 1 and a 854x480 window
at distance 0 (max 2) show the same kind, so it is the far range, not the size. Not chased: invisible, and not a filter.
Scripted demo / play-test setups that assign `self.yaw` directly now sweep the lerp for one tick (`last_yaw` catches up at the
next tick); cosmetic.
Alternatives rejected: adding mipmaps (not in 1.6.4; would make the port differ from the oracle).
