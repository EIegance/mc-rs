# BEACON-LOOK (user 2026-11-07): beam animation, white lines, stained glass tint

Branch worktree-agent-aeb7a887265f25be1. Code: `crates/client/src/beam_tint.rs`, `block_entity_render.rs` (`render_beacon`).

1. **Choppy animation.** The draw already uses `world.time + partial` every frame; there is no draw cache or per-tick uniform (checked:
   the block-entity list cache holds positions only, a beacon is never judged by the occlusion / Cheap Culling verdicts). The cause found:
   `var11 = time as f32 + partial` is an `f32` like vanilla's, and an `f32` has no room for the partial tick once the world is old (the scroll's step is as coarse as a frame's 0.02 from ~1 million ticks, 14 hours; spacing 1
   tick at 8.4 million ticks = 4.9 days, 4 ticks at 33 million = 19 days: the beam then steps 5 times a second). Fix: `beam_tint::phase`
   is vanilla's `f32` arithmetic below 2^14 ticks (14 min, bit for bit) and the same formulas in `f64` above. No setting (a precision bug fix; below
   the limit nothing changes). If the user's world is younger than ~5 days of ticks this was not his cause: say so and I look at the
   server's time packet (it resets `w.time` every 20 ticks, which jumps the scroll by the client/server drift).
2. **White lines.** Compared with the original client (capture `blook_near`: the same world and camera 1.4 blocks from the beam, and the
   existing `vkd_beacon`): the texture (16 x 16, nearest, repeat), the two layers (inner: blend off, depth write on, alpha 32 as colour only;
   outer: blend on, no depth write), the vertices and the colour are the same; the beam's column profile matches the original's pixel for
   pixel up to the turn angle. The light lines are the vanilla texture: its edge columns are darker (146,188,184) and its centre column
   lighter (214,224,224), seen on the faces as the beam turns. No change made. If the user wants a calmer beam, a flat-texture option is a
   separate decision.
3. **Tint (`bp_beacon_tint`, Backports > New Blocks, on, live, client only).** Modern/1.8 rule: each stained glass block or pane above the
   beacon starts a segment of its colour from the glass block's bottom; the first glass gives its colour, each further one the average (per
   channel, rounded down) of its colour and the segment below; the same colour only lengthens the segment. Decisions: the colours are the
   modern dye diffuse colours (`DyeColor.getTextureDiffuseColor`), not 1.6.4's sheep table; opaque blocks do NOT stop the beam or the scan
   (vanilla 1.6.4 draws 256 blocks through anything and activation is unchanged); the texture runs on across segments; the outer glow is
   tinted too (alpha 32 as before). Panes count (modern 1.14+). Needs the stained glass backport only for the blocks to exist.
