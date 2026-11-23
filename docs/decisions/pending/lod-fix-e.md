# lod-fix-e: far tall grass blends into the ground (code-only, uncompiled)
- Scope cut: the package-E mip plant fill / stretched L1 cards / SAMPLER_VERSION bump were NOT done (they add a new imposter shape, contradict "no visible card", touch mip/mesh/seed formats, and need a compile to be safe). The coverage side already exists (plant_cover tint of the grass top, complementary smoothstep).
- Done (shader `lod.wgsl` + `render-vk/src/lod/look.rs`, no format change): in the plants' band fade (frame.ao.y..z) a card (1) sinks to 0.4 blocks high at the band end (vertex shader, jitter y unchanged) and (2) loses texel contrast toward its tile's mean colour (70 % at the end) so it matches the ground's plant-cover tint. Distant Plants off (ao.z = 0): no change.
- Constants CARD_FAR_HEIGHT 0.4 / CARD_FLATTEN 0.7 are eyeballed; tune after a GP1/GP2 shot.
- Band widening (frame.ao.y..z) left to package D as the report says.
