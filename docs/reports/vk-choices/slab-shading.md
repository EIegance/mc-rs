# CROSSROADS slab-shading: the black band under a ceiling of slabs

**Question.** Vanilla 1.6.4 draws a black band along the walls under a ceiling of top slabs (your screenshot `slab-corner-shadow.png`; the original client
draws the same, see `*_vanilla.png`). Switch the fix on (`slab_shading_fix=on`), and for which renderer by default? Default now: `off` (vanilla look).

**Cause.** A slab cell has light opacity 255, so the light stored in it is 0; vanilla reads such a cell as the larger light of the cell above and the four
beside it. A bottom slab is open above (lit), a top slab is open below, which is never read: in a ceiling of slabs every slab cell reads 0, and the walls
beside it, the slabs' rim and their smooth-light corners go black.

**Options.** `off` vanilla. `on`: a top slab or an upside-down stair also reads the cell under it (per light type, larger value). Nothing else changes:
bottom slabs, double slabs, stairs the right way up, floors and every other block are pixel-identical (the two floor scenes show 0.000 % change).

**Pictures** (`.gib/vk-reports/vk-s/`; `<scene>_grid.png` is GL off | on over Vulkan off | on; single frames `<scene>_<renderer>_<off|on>.png`;
`<scene>_vanilla.png` the original's frame; regenerate with `python -I tools/scripts/vk_slab_shots.py`):

| scene | what it shows | pixels changed by `on` |
|---|---|---|
| `slabfix_ceiling` | corner of a slab ceiling, your screenshot's case | 52.4 % |
| `slabfix_ceiling_wall` | the same along a wall | 51.8 % |
| `slabfix_stairs` | a ceiling of upside-down stairs | 33.3 % |
| `slabfix_floor` | an ordinary slab floor in the open against a wall | 0.000 % |
| `slabfix_floor_room` | a slab floor in a closed lit room | 0.000 % |

GL with the option off is 0.000 % against the original in all five. The big pixel share is the whole ceiling taking the room's light (smoothly) once its
edge samples are no longer black, not only the band.

**Numbers.** One more light read per sampled hanging half block when on; nothing when off.

**Recommendation.** `on` wherever you want it (it is what the light of the open half says); keep `off` for the GL parity gate. Provisional until you decide
(launcher checkbox, in-game Rust Graphics > Lighting, `MC_GFX_SLAB_SHADING_FIX`).
