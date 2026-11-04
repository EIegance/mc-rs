# Stained pane z-fighting (BP-11), 2026-11-04

- Cause: panes (1.6.4 mesh) are zero-thickness planes drawn as two coplanar quads (one per side) plus two coplanar quads for each top/bottom strip.
  Clear panes are cutout so it never showed; stained panes are in the translucent pass (blend, depth pre-pass), so the two quads flicker and double-blend.
- Fix: `block_renderer/stained_pane.rs` meshes id 202 as a modern 2 px pane (7/16..9/16): a face on each side of every arm, a cap on a closed end, one
  strip per cell on top/bottom. Id 102 (clear pane) and iron bars keep the vanilla mesh. Decision: with `bp_pane_post` off a pane with nothing beside it
  stays a full cross (4 arms), now thick.
- CTM: `connected_textures` (Video page, Live) default `off`; stained glass/panes join only at `glass` (blocks) / `glass+panes` (panes too). The code path
  was already right (tests); the user's build simply has the option off. Coordinator: ask whether to flip the default (the CTM look is the user's call).
