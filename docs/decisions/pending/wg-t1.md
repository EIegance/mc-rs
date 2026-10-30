# WG-T1: gizmos + curves (decisions, 2026-10-30)

Spec: docs/extensions/worldgen/DESIGN-TOOLS.md section 3 (WG-T1). Code: `crates/world-studio/src/gizmo.rs`, `gradient.rs`,
`curve_ui.rs`, hooks in `view3d.rs` / `builder.rs` / `main.rs`; config key `smooth` in `mc-worldgen-config/src/shaping.rs`.

1. **Smooth = new key `smooth` on `height_curve`**, default false, skipped while false (old documents and hashes unchanged, pinned by a
   test). Monotone cubic = Fritsch-Carlson / PCHIP tangents (weighted harmonic mean, end points take their segment's slope), flat beyond
   the ends, one `eval_points` used by the runtime (`mc-core` calls `HeightCurve::eval`), the validator and the Studio plot.
   No `ENGINE_VERSION` / `mc_update::COMPAT` bump (plan section 0: new keys only). A pack with `smooth: true` is refused by an older
   build (deny_unknown_fields), like every new key.
2. **Y curves keep the 0.95 slope limit on the real cubic**: for a smooth y curve the validator uses the exact maximum of each segment's
   derivative (`segment_max_slope`), so a cubic steeper than its straight segment is reported at that point (and drawn red).
3. **Handles live in the Biome builder tab (the biome in the test bed) and in the 3D caves x-ray (the carver picked with the new
   "Show handles in 3D" button on the Caves page, or last edited).** Handles are rebuilt from the document every frame; a drag only pins
   the handle under the pointer. Edits are `Op::Set` of the parent object (so a key that is absent, like `base_height`, can be written
   and the undo key stays the same for the whole drag).
4. **Mapping choices that are approximations**: base height arrow = 17 blocks per unit of `base_height` (the vanilla row stretch), the
   variation arrow is a drawing scale (20 blocks per unit, the real relief depends on the noise), carver `size` = 4 blocks per unit for
   the small kinds (tunnel radii, range <= 10) else 1 block per unit. Blend ring = test-bed disc radius + `blend_radius`.
5. **Not in this slice (left for later)**: Alt-modifier variants (peak / smoothness on the base / terrace arrow): peak got its own arrow
   and terrace smoothness stays a panel number; cliff `threshold`; noise-curve points in the world (a noise curve has no position, it
   stays in the plot); box / slider-plane handles for cave `scale` / `threshold`; the path tool and sphere-on-tunnel (needs T3 path
   stamps); graph-node handles (T2); a ghost heightfield while dragging (the handle follows at frame rate, the preview regenerates every
   150 ms and on release); pan of the curve plot (zoom is Ctrl + wheel); the gradient widget serves surface rules now and `fade_y` later.
6. **WG-INTERIOR** had not landed: `gizmo::interior_handles` is the empty hook (D0 / D1 / H handles join the biome's list there).
7. Ground height under the biome handles is measured from the generated area (the top solid block at the middle column); until the
   area is loaded the handles stand at the sea level + 2.
