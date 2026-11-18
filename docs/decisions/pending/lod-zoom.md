# lod-zoom (2026-11-17): L5 zoom detail, code only (not compiled, not run)

Design: `docs/extensions/lod/ZOOM.md`. Branch from `lod-next` 7af2f490b.

1. **Factor 1 at every normal FOV, including wider ones.** The user's answer is "2 px at the real FOV"; the brief says the picture must not change at
   the normal FOV. Vanilla's FOV option is 70..110, so the factor is clamped to >= 1 (FOV 90/110 and sprinting do not coarsen) and a dead band keeps
   it at exactly 1 up to a raw 1.25 (bow 1.225, water 1.213), with a linear ramp to 1.5 so the factor stays continuous.
2. **Resolution not included.** The reference stays 1080 rows (771.2 px): adding the real height would change the normal picture on every non-1080p
   screen. Open for the user (V2-PLAN Q1 option (a) text named the resolution too).
3. **The plan uses the narrower of the screen and target FOV** for factor and cone (not "max factor + wider cone" as first sketched): no replans during
   a glide in, nodes kept during a glide out. D1 said "target at once" for the press; this keeps that and adds the glide-out rule.
4. **No settings row**: it is the LOD extension's own detail rule (Q1 answer); `MC_LOD_ZOOM=0` is the dev A/B knob (V2-PLAN section 3 practice for
   `MC_LOD_*` knobs).
5. **No LRU** (D1's residency cache): out-of-cone and post-zoom extra sections are dropped at once (the brief: memory capped to the cone). A second
   zoom re-meshes from the store. Revisit with the `ttd` of a second zoom.
6. **Budget** `EXTRA_NODES` 2048 extra column nodes; over it the factor falls by half octaves (deterministic, pure, tested).
7. Unsure until compiled: the `#[cfg(feature = "vulkan")]` block in `game.rs` `render_world` (uses `fov`, `self.zoom`, `ctx.display_*` in scope);
   `ZoomState::target` carries `cfg_attr(not(vulkan), allow(dead_code))`; `DrawParams.proj[5]` assumed to be the unjittered-y GL `gluPerspective`
   scale (TAAU jitter only touches column 2 rows 0/1).
