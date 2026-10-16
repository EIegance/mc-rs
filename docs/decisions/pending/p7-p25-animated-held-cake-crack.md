## D-pending: animated block sprites in the hand / hotbar, and the mining crack through the block renderer (P7, P25)

**What.** (1) A block drawn in the hand or the GUI (nether portal 90, fire 51, water 8-11, end portal 119, any animated block
sprite) now follows the block atlas's animation. Vanilla draws them from the one stitched atlas that `TextureAtlas.updateAnimations`
writes into; the port draws held / GUI blocks from textures of their own (`Ctx::bind_sprite`, first frame) and the hand's flat items
from a second atlas copy (`Ctx::bind_atlas_sprite`), neither of which was ever updated. `AtlasAnimator::tick` now returns the changed
(sprite, frame) pairs; `Game::tick` hands each to `Ctx::set_block_frame`, which keeps the current frame per sprite name (used when a
texture / the atlas copy is first made) and uploads it into the existing own-texture and the atlas copy. A scene's pinned animation tick
goes through `Ctx::pin_block_sprites` (same frames as `SceneShot.pinSprites`).
(2) The crack overlay (`WorldRenderer.renderMiningProgress`) is now `BlockRenderer.renderMiningProgress` = the block's own
`tesselateInWorld` with the `destroy_stage_N` sprite forced, tesselator offset by minus the camera and `uncolored()`, blend
(DST_COLOR, SRC_COLOR), alpha 0.5, polygon offset: the shape follows `updateShape` (cake 1/16 inset, 0.5 high, bites; slabs; stairs;
fences...), not `bounds_of`'s cube. `render_world::draw_mining_progress` and its `face_uv` are gone.

**Why.** User playtest (P7 / P25a: portal and fire do not animate in hand / inventory; P25b: a cracked cake shows a full-cube crack).

**Alternatives.** Drawing held blocks straight from the renderer's atlas texture (needs the GL texture shared between the world
renderer and `Ctx`, a larger change); drawing the crack with a hand-written box (what it was; wrong for every non-cube block).

**Evidence.** New oracle scenes (original client vs port, 0.000 % mismatch): `hand_anim_90_a3/a11`, `hand_anim_51_a3/a11` (portal and
fire in hand at two pinned animation ticks: the frames differ), `hud_anim_a3/a11` (hotbar with portal, fire, water, lava, end portal),
`crack_cake` (bitten cake, stage 8), `crack_cake_whole`, `crack_slab_top`. New scene key `crack=x:y:z:stage` (SceneShot.java
`updateBlockMiningProgress`, Rust `SceneExtra.crack` -> `Game.scene_crack`) and world `crack` (tools/screens/build_world.py).
`screens.py all`: SCREENS OK 182/182. Clippy -D warnings clean (client).

**Not covered.** The live (unpinned) animation in hand is by the same code path as the pinned one but only the pinned frames are
compared against the original; the crack's live stage ramp (mining.rs) is unchanged.
