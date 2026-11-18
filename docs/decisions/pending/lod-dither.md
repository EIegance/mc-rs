# lod-dither: thin dither at the level lines, code only, not compiled (2026-11-17)

Design: `docs/extensions/lod/MORPH.md`, section "Thin dither". Base: `lod-next` (the level morph).

- Both levels are drawn in a band in front of each hand-over (fade copy + children, roles from the cull), split per pixel by an ordered dither; the
  band is `[0.87, 1.0] ds` (HARDENED T1's residual dither `e in [1, 1.15]`), Euclidean like the cull's accept rule, so `w = 1` exactly where the parent
  takes over and a fade copy enters with `w = 0`: no pop at either end.
- All quads of the two levels are dithered, not only the unflagged ones of BEST-LOD-TECH T1: the morph leaves rise-0 tops unflagged and the parent's tops
  carry its own rise, so "flagged only" would z-fight the coplanar tops or need new mesher bits. Where the morph has matched the tops both levels draw the
  same surface and the dither only swaps sub-pixel colours, so it is visible on walls, trunks and canopies only (the user's "walls/trees only").
- Pattern on the view direction (world azimuth / elevation cells of ~1 px), not the screen and not world positions: exact per-pixel complementarity (no
  holes) and no crawl under camera turns; world positions would make walls see-through mid-band (two fragments, two thresholds). Temporal patterns
  need TAAU, which the user's answer 6 excludes as a requirement.
- Role in `firstVertex` (`slot * 32 + role * 8`) instead of a new binding: no descriptor change; the CPU path pushes it in `Pc.info.w`.
- Seam: the morph's guard (16..32 blocks) on the weight, and fade copies only where the seam rule lets the node be accepted: no role changes within 32
  blocks of the real chunks.
- No setting row (V2-PLAN); `MC_LOD_DITHER=0` off for A/B, `=<px>` cell size. `Selection` gains `dither` (client: true). Uniform + 64 bytes (9712 of 9728:
  the stride has 16 bytes left). No FORMAT / COMPAT change.
- Left for a builder: compile + clippy + the tests, the outlined lavapipe picture test, cost (sections, GPU ms), the seam-framed shots of MORPH.md.
