## D-pending: every item and block sprite of the client is drawn out of the stitched atlas (S5)

**What.** D246 moved the held and the dropped item to the stitched 512 x 256 items atlas; the other sprite users still bound
a texture of their own per sprite (`Ctx::bind_sprite`, 16 x 16, coordinates `0.01 / 16` in from the edge). Now they all take
`[uMin, uMax, vMin, vMax]` from `Ctx::bind_atlas_sprite` (`TextureAtlasSprite.init`) and bind the stitched atlas, as the
original does (`TextureManager.bind(TextureAtlas.ITEMS_LOCATION / BLOCKS_LOCATION)`):
- the GUI item (`ItemRenderer.drawTexture` -> `render_gui_item`: flat sprites, both passes of layered ones, the blocks atlas
  for flat block items) and the empty armor slot icons (`container.rs`, `GuiElement.drawSprite`);
- the blocks drawn as items (`renderAsItem`: GUI, dropped blocks, TNT, the enderman's block, carts, item frames): `Shape`
  now holds the sprite's rectangle (`Shape::bind`) and `u(d)` / `v(d)` are `sprite.getU(d)` / `getV(d)` of it, the
  `minX < 0 || maxX > 1` fallback is `getMinU` / `getMaxU` (`getMinV` / `getMaxV` for v), the crossed planes use the corners;
- the item particles (`ItemParticle`, layer 2): the items atlas bound once, one batch like the other layers (was: one batch and
  one texture per particle); the fragment is `getU` / `getV` of the sprite's rectangle (`Particle::item_uv`, `fragment_uv`);
- `ItemSpriteRenderer` (snowball, egg, pearl, splash potion bottle and its overlay, experience bottle, eye of ender,
  firework rocket) and `ProjectileRenderer` (fire charge): the billboard takes `getUMin` .. `getVMax`.
`Ctx::bind_sprite`, the `#sprite/...` texture copies and their `glTexSubImage2D` updates (compass, clock, animated blocks) are gone:
`tick_special_sprites` / `set_block_frame` update the stitched atlases only. `item_render::UMIN/UMAX/uv` are gone.

**Why.** The sampled texel at an alpha-tested edge depends on the exact interpolated floats (D246), so only the same
texture size and the same coordinates reproduce the original wherever a pixel centre lies a hair from a texel edge; the
cases the 140 old scenes did not hit would show as one-pixel flips.

**Scene-harness bug found on the way.** `scene_entities.rs` made `smallfireball` 1 x 1 (vanilla's
`SmallFireballEntity(world, x, y, z, dx, dy, dz)` sets 0.3125 x 0.3125 after `ProjectileEntity`'s 1 x 1); the two old scenes
had it outside the view, the new `ents_fireball_close` showed a 3.5 x larger fire overlay. Fixed (not game code).

**Evidence.** Scenes before / after: every old scene 0.000 % (max 0) in both runs (see the report); new scenes
`ents_thrown_close`, `ents_fireball_close`, `part_item_close`, `inv_items_atlas` 0.000 %. Unit tests: `atlas::interpolated_u/v`
(getU rounds product first, getV quotient first), items atlas sprite coordinates (`TextureAtlasSprite.init` of 11 sprites),
the item particle fragment, `Shape::u/v` inside the atlas rectangle.

**Not done / open.** The mipmap levels (`mipmapLevels` option, default 4 in the original) and anisotropic filtering of the
atlas are not modelled anywhere in the client (`Texture::upload` is nearest, no mipmaps, for both atlases); no scene has the
GUI or the held items at a distance where a mipmap level would matter, and the scenes set no option for it. If a scene ever
shows a shimmer difference on distant dropped items, that is the place.
