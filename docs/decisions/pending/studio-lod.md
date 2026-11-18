# studio-lod (World Studio, 2026-11-16)

- **LOD off by default** (`ViewLook::default().far_lod = false`). One shared look: the "3D look" menu belongs to the main view; the biome builder and
  the Structures bed copy it every frame (`View3d::set_shared_look`), so one switch applies in every tab. The cave x-ray stays each view's own.
  The saved UI state got `lookv=2`; a look saved before (version < 2) had the old default `lod=1` written into it, so its `lod=` is ignored once
  and every user starts with the far terrain off. From then on a saved `lod=` is the user's choice.
- **Builder areas**: Bed and Slice maximum = `gen3d::MAX_N` (48 chunks per side), defaults unchanged (13 / 8). The radius slider max is n/2 as
  before (24 chunks at 48); `radius=` of the spec clamps to 24. Regeneration time at 48: see the report (measured with
  `mc-world-studio --regen-bench out.txt --sizes 48`, a new option of the bench).
- **New biome opens its editor**: the Surface page's editor is titled "Biome editor" (own fold state `sec-surface-biomes`); every "new biome" button
  selects the new biome, forces the section open, scrolls to it and focuses its Name field (`vertical::focus_new_biome`). Loot tables, entity
  variants and stamps already select what they make; the structures page has no "new" button of its own. No change there.
- **Wheel over a zooming view only zooms** (`wheel::take`): 3D views, seed map, model preview, sculpt window. The curve plot zooms with
  Ctrl + wheel only, so only Ctrl + wheel is taken there; the plain wheel still scrolls the page past the plot.
- **New from preset / Import preset** (biome editor, both pages): sources are the open pack's biomes, the custom biomes of other saved packs and the
  biomes of the built-in presets. Decision (coordinator, user: "all the biomes you made"): other packs ARE included. Studio has no fixed packs
  folder (config packs are saved through a file dialog), so "the other saved packs" are the `*.json` / `*.mcwg` files in the folders of the recent
  packs and of the open pack (at most 200 files; unreadable files skipped; the open file itself is the "This pack" group; rescanned every 10 s while a
  picker is open). A registry name cannot contain a space, so the copy is named `<source>_copy` (made unique) with the title `<Source title> copy`.
  Import keeps id / name / title; `decorator.biome` follows the id. What the target pack lacks (a custom block, a texture) is copied as it is; the
  Problems list shows it.
