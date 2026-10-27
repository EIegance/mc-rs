## D-pending: PT9-STAIRS slab shading fix on stairs (`slab_shading_fix`, same option, no new row)

**Finding.** The option already covered upside-down stairs of every facing: `hangs_from_above` (VK-S) reads the cell under a top slab or an
upside-down stair, so the black band under a ceiling / eave of upside-down stairs is gone with the option on (scene `stairfix_wall`: 1.9 % of the
pixels change, the black band under the eave is lit). The user's picture (`.gib/playtest/stair-shading-2026-10-27.png`) is most likely the option
off (default off) plus vanilla's own concave-corner AO of a recess; its world is not available, so the exact face is not reproduced.

**What is new.** With the option on, a stair cell (normal or upside-down, every stair id, render type 10) also takes the light of a slab or stair
beside it on its open sides. Vanilla stores light 0 in a slab or stair cell (opacity 255) and reads it as a wall, so a stair set into a wall whose front
cell is a slab or another stair, a stair ring, a stair next to a slab are black. Open sides: the side the half slab leaves free (above; below when
upside down), the front and both flanks; not the back (the side of the step: `meta & 3` 0 east, 1 west, 2 south, 3 north), which is solid over the
full height. The neighbour passes its `half_block_light` on (its own cell and, if it hangs, the cell under it), one step deep, never this rule again
(no chains: a stair does not see through two half blocks). Slab cells read exactly as before. Off: `light_color_direct` is vanilla's read.

**Alternatives.** (a) Read all four flanks including the back: rejected, the back face is solid. (b) Recurse through chains of half blocks:
rejected, light would leak along stair builds (roofs) far from any opening. (c) Change the AO / corner rule of stairs: rejected, the AO of a recess
is vanilla's look and the same for full blocks. (d) Only the neighbour's own cell without its hang rule: rejected, a top slab in front of a stair then
stayed black.

**Left / open.** The reads reach up to two cells beyond the block meshed (the light cache and the view slice cover this; a light change two cells
away from a stair remeshes the section as any light change does). Scenes `stairfix_*` (world `stairs`, golden dir made by
`tools/scripts/pt9_stairs_shots.py`, Rust-only); pictures in `docs/reports/vk-choices/pt9-stairs/` (git-ignored) and `.gib/pt9-stairs/`.
