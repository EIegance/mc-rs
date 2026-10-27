# WG-C4: blend quality harness (decisions)

- Code: `crates/mc-core/examples/blend_quality/{main,harness}.rs` (CLI + all logic), `tests/blend_quality.rs` (small matrix + asserted
  thresholds, includes the harness by `#[path]`), `tools/scripts/blend_quality.py` (wrapper), `docs/ref/COMMANDS.md`. No blending code
  touched; reads only public API (`OverworldGenerator::generate_stages`, `BlendLink`, `WorldGenSetup`).
- Matrix: 3 seeds (12345, 987654321, 31337; the third replaced -4242424242, which is mostly ocean) x 7 configs (the 5 A3 presets, `sea+30` =
  vanilla with sea level 93, `mountains-x3` = more-mountains + `variation_mul` x3 + `height_sub` -1) x 4 shapes on a 24 x 18 chunk canvas
  (edge, corner = concave L, 6x6 island, ragged = checkerboard + 50 % scatter). `vanilla` is kept as a control (no zone, ratio 1.00).
- Old chunks are written straight from the vanilla generator (no population, `Chunk::from_blocks` + v0 stamp), saved to a temp world, the
  config is published on top: the real frontier/blend path (`BlendContext`) is what runs. 84 cases take ~75 s serial.
- Metrics measure the terrain+surface stage (floating blocks, 1-block gaps) and the carved chunk (caves). Trees/decoration are out (no
  population). Every metric is also computed for the same chunks without blending (the bracket in the tables).
- Definitions are mine: seam = adjacent column pair old/new; p95 excess = seam p95 minus the worse side's own p95; straight line = longest run
  of consecutive seam pairs that all change biome (top block) on one grid line; water wall = water surface minus ground of a dry neighbour;
  floating = solid component not connected to bedrock; 1-block gap = air with solid above and below and air beside; cave dead end = void cell
  below both surfaces whose neighbour across a chunk border is solid (share = dead / (dead + open)), compared with chunk borders inside one
  side. Score 100 - capped penalties (weights in `harness::score`); only for comparing runs.
- Thresholds (`THRESHOLDS`, from the 2026-10-27 matrix): seam p95 <= 3 (worst 2), seam max <= 45 and <= unblended + 2 (worst 39, natural cliffs
  of the old terrain), p95 excess <= 2 (1), straight biome line <= 16 (9), water jump <= 2 (0), water wall <= 4 (3), cost <= 2.0x (1.70),
  score >= 55 (67). CLI `--check` and the test use them (the test allows cost 3.0 because tests share the machine).
- Findings today (for C3 / tuning): (1) cave dead-end share at the seam is 55-91 % for `wild-caves` (29 % natural): carvers are not blended
  (C3); `dead_excess` is stored but not asserted (1.0) until C3 lands. (2) the top block differs on 20-35 % of seam pairs vs ~1 % inside
  (beach rule / dither at the grid line next to old chunks); costs up to 5 score points. (3) sea+30: the unblended 30-block water wall becomes
  a stepped ramp (tallest wall 3, ~45 % of band water pairs change level: terraces). (4) mountains: `band` columns with a neighbour step >= 9
  are 1-5 %, max 37; some cliffs remain inside the zone.
- Timing: second (warm) pass over the zone chunks, blended vs plain, one generator each; the first pass would count noise-table setup.
- PNGs: iso (old chunks brighter, frontier red) and top-down (3 panels). 168 files, ~12 MB under `U:/mcwt/reports/blend-quality/`.
