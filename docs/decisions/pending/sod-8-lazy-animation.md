## D-pending: SOD-8 animated sprites uploaded only when a draw samples them (`anim_lazy.rs`, `MC_LAZY_ANIMATION`, default on with Vulkan)

**What.** Vanilla's `TextureAtlas.bindAndTick` ticks every animated sprite and writes each changed frame at once. The port (not vanilla, an extension of the
performance layer, invisible) still ticks every sprite on the same tick (`AtlasAnimator::advance`: the phase is vanilla's) but writes a frame to a texture only just before
a draw that samples that sprite. Switch: env `MC_LAZY_ANIMATION=on|off` (no launcher row yet); default on with `renderer=vulkan` (`anim_lazy::DEFAULT_ON_VULKAN`; off again
if Vulkan falls back to GL), off with GL (opt-in there: GL's call sequence is the parity reference). Follows the concept of Sodium's animated-sprite tracking
(plan row X1), reimplemented, no code copied. Four destinations hold the blocks atlas, each with its own use rule:
- **Terrain** (the native Vulkan terrain's image, or the GL texture for display lists): the mesher scans each layer's quads (`AnimGrid::scan`: a quad's texel footprint
  against a grid of the animated sprites; one bit per animator slot, slots from 63 on share bit 63) into `CompiledChunk::anim` (a separate hook in `compile_chunk_in`, not
  in `block_renderer`). The native terrain takes its image copies once per frame, before the frame's first pass, so the first terrain pass (`pass == 0`) writes the sprites
  of every visible section of both layers plus those of the frame's block particles (`set_extra_sprites`). A section compiled with the switch off counts as every sprite;
  a mipped atlas (F5) counts as all.
- **GL atlas texture** (entities, hand overlays, particles, destroy and portal overlays, pistons, falling blocks): each draw site calls `anim_lazy::use_gl_name` / `use_gl_all`
  / `use_gl_mask` before its `glBindTexture` (fire and portal by name, block particles by their sprite names, the rare rest: all).
- **The context's copies** (GUI, held block, items atlas): written when `Ctx::bind_atlas_sprite` / `atlas_sprite_uv` is asked the coordinates of that sprite name; the compass
  and the clock (`special_sprites`) likewise.
One thread-local `Hub` (the frame each destination holds per slot) because the draw sites sit deep in entity / hand / particle code. **Rejected:** a mesher report from
`block_renderer` (the SOD-3/4 agent edits it); a launcher row now (35 touch points in `ext_options` / the launcher, which others are editing).

**Evidence** (RTX 4060 Ti, Vulkan, `tools/scripts/anim_check.py`: the scene runs with live animation, `MC_ANIM_RUN` hashes each finished frame; eager and lazy lists must be equal).
Identical over 200 frames: `anim_blocks7`, `anim_away`, `anim_mix`, `anim_hud`, `anim_hand_clock`, `anim_hand_portal`, `anim_blockparts`, `anim_hd128*`, `view_water`, `view_fire`,
`portal_full`, `portal_overlay`, `hud_anim_a3`, `part_break`, `part_mine`, `ents_items` (Vulkan and GL), and over 30 frames 157 of 159 swept scenes (the other two, `anvil_rework_*`,
differ eager vs eager too: a nondeterministic scene). GL `anim_hud` is nondeterministic by +-1 in the sky for the same reason. `check_anim.py` (an independent copy of vanilla's tick,
live game) says `ANIM OK 60 ticks` with the lazy uploads on. Bytes per frame and main-thread ms, eager -> lazy, medians of 5 rounds: vanilla in view 19 115 -> 9 557 B (0.341 -> 0.332),
out of view 19 115 -> 0 (0.325 -> 0.325); HD 128 in view 458 752 -> 229 376 (0.626 -> 0.405), out of view -> 0 (0.602 -> 0.324); HD 256 in view 1 835 008 -> 917 504 (1.749 -> 0.697),
out of view -> 0 (1.727 -> 0.324). So: a bandwidth win with vanilla textures (no CPU change), a large CPU win with HD packs: default on (user rule). The mesher scan costs 2.2 % of a
compile (9 us a section). Tests: `anim_lazy::tests`, `render_world::tests::the_first_pass_brings_the_sprites...`, `mesh_bench::animated_sprite_sets_match_a_brute_force_scan`
(5 299 sections, all 7 animated block sprites seen, the grid scan equals a brute force).
**Open:** pistons, falling blocks and the destroy overlay write every sprite when drawn (rare, not in a scene); an animated sprite in a section that is in view keeps the whole
section's sprite set (a section is 16^3 blocks).
