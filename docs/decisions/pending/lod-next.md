# lod-next: level morph (L6 gradual tiers), code only, not compiled (2026-11-17)

Design note: `docs/extensions/lod/MORPH.md`. Base: `lod-forest`.

- Picked L6 (the level hand-over line: a step in every frame, a pop when it moves) over L5 zoom detail (needs a zoom), L7 (load time) and L11's
  shading half (needs T3 bricks). User answer round 2: "morphing columns (T1)".
- T1 without the FORMAT step: the morph target is the parent's top as today's mip makes it (rounded up), computed from the child section + its up
  neighbour with `mip::reduce_group_level`. Tops slide **up** toward the coarser level; the fill plane later changes the target, not the mechanism.
- No new quad bits: the biome byte (0 since LK-4) carries `0xF0 | rise` and `0xE0 | bottom << 2 | top` (morph wall). A caller that tints by biome
  gets no morph on those faces; the shader reads any byte >= 0xE0 as "no biome" (biome ids 224..255 are not used by a tinted face today).
- Morph walls added (not in T1's text): two tops of equal height with different rises have no face between them; without the wall the lifted top
  shows a slit. Only the equal-height case is covered.
- Band start `0.5 + 16 sqrt(2) sel` instead of T1's fixed 0.50: a node beside finer land reaches one node diagonal beyond `ds / 2`.
- Guard 16..32 blocks outside the real chunks' square (T1 said 32..96): at render distance 32 / 2 px the switch circle passes 33 blocks from the
  square's corners; a wider guard would leave the diagonals unmorphed.
- No setting (V2-PLAN: no new switch for the look work); `MC_LOD_MORPH=0` for A/B. No FORMAT / SAMPLER_VERSION / COMPAT change; `UNIFORM_SIZE` + 32.
- Left for a builder: compile + tests, the lavapipe picture test (outline in MORPH.md), quad count and mesh time, the screenshots.
