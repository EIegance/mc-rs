# SHINE: coloured light, emissive glow, masked bloom (QUEUE row SHINE)

User roadmap 2026-11-03: "Shine-inspired". One Graphics page "Shine" (hub button "Shine...", in-game: Graphics > Shine). Vanilla look when everything is
off. All three features are **off by default in code; the user decides** (a) and (b). Slice 1 = (b), shipped with this plan.

## Settings (registry rows in `crates/mc-settings`, file `rust-graphics.txt`, all Live)

| key | page | default | state |
|---|---|---|---|
| `shine_emissive` | Shine | off | slice 1 (the toggle, "Emissive Glow") |
| `shine_glow` | Shine | 100 % | slice 1 (slider, "Glow Strength", needs `shine_emissive`) |
| `shine_tint` | Shine | off | not built: file-only, no screen shows it |
| `shine_bloom` | Shine | off | not built: file-only, no screen shows it |

`shine_tint` and `shine_bloom` are `Shown::FileOnly` until built, so the page never offers a switch that does nothing. Env: `MC_GFX_SHINE_*`.

## (b) Emissive glow (slice 1)

What glows: a texel that is lit in the sprite (redstone dust and its power colour, torch flames, redstone torches, powered repeaters / comparators / rails,
lit furnace fire, jack o'lantern faces, end portal frame eyes, lava, glowstone, fire, the portal, lit redstone lamps) plus two lit things that are not
terrain: XP orbs and redstone dust particles. Spider / enderman / dragon eyes, blazes, magma cubes and fireballs are already full bright in 1.6.4 (their
lightmap coordinate is 240, 240): nothing to do.

Data: a sprite-name table (`client/src/shine.rs` `rule_of`) says which texels of a sprite glow with a rule on the texel colour (all, flame = red >= 170,
saturated red, fire, lit face, green eye) and a strength. Only lit variants are named (`repeater_on`, not `repeater_off`), so "off" blocks do not glow.
`emissive_mask(atlas)` makes the atlas-sized R8 mask plus 4 box-filtered mip levels, sent to the sink with every atlas (`TerrainSink::atlas_emissive`,
next to `atlas_opaque`). Redstone ore shares one sprite lit and unlit in 1.6.4: it gets a gentle 55 % glow so an unlit ore is not a lamp.

Vulkan terrain (`render-vk/shaders/terrain.wgsl`): bindings 8 (R8 mask, mip chain) and 9 (immutable sampler). In every fragment entry point
`lm = mix(lm, white, mask * glow)` before `t * color * lm`: the lightmap only goes up, so it never darkens. One extra texture tap (the level follows the
screen footprint, so a speck does not flicker at a distance) and only while the glow lane `pass_u.dyn_count.y` is not 0: off is the old code path, byte for
byte (pixel test `tests/terrain_glow.rs`). The lane rides in the unused `y/z` of the dynamic lights' `dyn_count`; no uniform grows. The mask is a 1 x 1 zero
image until the client sends one, so the descriptor is always valid.
Entities / particles (both renderers): the XP orb's and redstone particle's block light is raised towards 240 by the glow (`shine::glow_block_light`),
in the existing `set_entity_light` / `light_level_with`; 0 % is the vanilla line.
GL renderer: fixed function, no per-texel path. The terrain texel glow is Vulkan only (the row's hint says so); XP orbs and particles work on both.
Dropped items / held items / mob-rendered blocks (emu path) are not masked in slice 1; a later slice can sample the same mask for item quads.

Budget (weak iGPU): +1 R8 texture (64 KB for 256 x 256, 5.3 MB for 4096 x 4096 with mips), +1 tap per terrain fragment with the option on, 0 with it off.

## (a) Coloured block light (next slice)

Wanted: torch warm, glowstone / lava / fire orange, redstone red, portal purple, rest white; subtle, 1.6.4 lighting stays recognisable.
Options considered:
1. A real second light channel (RGB block light, own flood fill): exact, but the chunk data, the packets, the relighter and the vertex format all change;
   too big for a look option.
2. **Chosen: tint by the dominant emitter near the vertex, baked into the vertex colour by the mesher.** At mesh time, for a vertex with block light `b` and
   sky light `s`, find the emitter of highest `level - distance` in a 5 x 5 x 5 box of the section's cached neighbourhood (a per-block-id tint table; the
   mesher already reads these cells for smooth lighting), and multiply the vertex colour by `mix(1, tint, share)` with `share = b / (b + s + eps)`.
   Zero GPU cost, both renderers, no new attribute, remesh on a light change is what vanilla does anyway. Risk: a tint is per vertex, so a face lit by two
   different emitters takes the stronger one; that is fine for "subtle".
Table: `shine_tint_table(block id, meta) -> [u8; 3]` in `shine.rs`; settings: `shine_tint` plus later a strength slider.

## (c) Masked bloom (later)

Only the emissive texels bloom. The terrain pass writes `colour * mask * glow` into a second attachment (R11G11B10, full res, MRT), which is down-sampled
to 1/4 and blurred (two 9-tap separable passes, a 1/4-res target is 0.5 % of 1080p) and added before the AA / upscale pass. Cost: one extra full-res
write in the terrain pass (bandwidth, the real price on an iGPU), ~0.3 ms for the blur at 1080p. Entities / particles join by writing the same
attachment in the emu shader. Needs the render-graph change of the post chain; `shine_bloom` stays file-only until then. Default off.

## Order

1. Slice 1 (this): settings page, emissive mask + Vulkan terrain glow, XP orb + redstone particle glow, tests, A/B screenshots.
2. Coloured light (mesher change + table), then item / emu quads read the mask, then bloom.
