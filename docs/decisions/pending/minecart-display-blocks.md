## D-pending: minecarts draw their display block (chest, lit furnace, TNT with its fuse flash, hopper)

**What.** `MinecartRenderer.render` is ported whole: `getDisplayBlock` / `getDisplayBlockMetadata` / `getDisplayBlockOffset`
(`MinecartEntity::display_block*` in mc-core: the class defaults chest 54 offset 8, furnace cart 62 meta 2, TNT 46, spawner 52,
hopper 154 offset 1, others offset 6; a custom block from synced data 20 / 21 / 22 wins), the 0.75 scale, `offset / 16`,
`renderBlockInMinecart` (brightness, own matrix), then the colour reset and the cart texture again. `TntMinecartRenderer`: the
scale pulse under 10 ticks of fuse and the white flash (`fuse / 5 % 2 == 0`, `renderAsItem(TNT, 0, 1.0F)` with texture and
lighting off; `renderAsItem` sets its own colour, so the flash is opaque white: kept). The hopper block is drawn by a port of
`renderHopper(..., isEntity = true)` in `item_render.rs` (render type 38; `Shape.origin` is the `x, y, z` of `tesselate<Face>Face`).
The lit furnace needs its metadata-2 sprites (the item table only has the inventory's).

**Corrections to the brief.** A furnace cart always shows `Block.LIT_FURNACE` (62): the lit flag (data 16) only drives the smoke, so
there is no "unlit" picture to test. The hopper cart's offset is 1, not 8 (`HopperMinecartEntity.getDefaultDisplayBlockOffset`).

**Not reproduced.** The code before this change drew the chest cart's chest correctly in the `carts_blocks` scene (only the
furnace, TNT and hopper boxes and the cart shadows differed), so "even chests are empty" was not seen in the scene path; it was
only the other three types that were missing. If the user still sees an empty chest cart, look at the build they run.

**Shadow bug found by the scenes.** `MinecartEntity.getShadowHeightOffset()` and `BoatEntity`'s are 0.0F (not height / 2): the
shadow under every cart and boat was too light. Fixed in `shadow_height_offset`. `PrimedTntEntity` and `WitherEntity` (height / 8) also
override it; not touched (their scenes pass; see report).

**Client plumbing.** `Entities::data` applies data 20 - 22 in place; entity event 10 primes a TNT cart (80) and its client tick
burns the fuse with one `smoke` puff a tick (`TntMinecartEntity.tick`; the explosion is the server's). The data of the spawn packet
(`data` = variant) was already right.

**Left out.** `SpawnerMinecartRenderer`: the block is drawn, the spinning mob is not (needs a client `MobSpawner` per cart).
Furnace cart smoke particles (`FurnaceMinecartEntity.tick`). NOT_PORTED row: "spawner minecart display entity".

**Evidence.** Scenes `carts_blocks` (rideable, chest, furnace, TNT, hopper), `carts_tnt` (fuse 60 / 40 / 12 / 7 / 3 / 1 at partial 0.5:
flash on and off, pulse on and off), `carts_pose` (yaw / pitch / position interpolated, boat): 0.000% mismatch against the original
client, also with `perf-layer`. New scene kinds `minecart variant=<n> fuse=<ticks>` and `boat` in `SceneKinds.java` and
`scene_entities.rs`. Unit test `a_cart_keeps_its_display_block` (defaults, custom block, event 10, fuse tick).

**Mutation coverage.** Rendering branches are covered by the scenes: chest (render type 22), furnace sprites, TNT idle / primed
(pulse, flash on / off, the `var5 > -1` guards), hopper's six + five + six faces, the offsets of all variants, the yaw / pitch
transform. Headless: display block / meta / offset per variant, custom block, invalid id, event 10, the fuse tick.
