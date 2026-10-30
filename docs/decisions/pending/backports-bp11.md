# Backports wither roses (PLAN item 27, id 204): choices made

Spec: PLAN.md item 27, the v0.6.22 playtest note, bp9/bp10 base. Setting `bp_wither_rose` (New Blocks, default on). (The brief called it BP-11; the plan calls the slice BP-12.)

- **Effect strength**: Wither II for 40 ticks (`bp_ext::blocks::ROSE_EFFECT = (1, 40)`), as the brief asked. Modern gives Wither I (amplifier 0); one constant to change.
- **Who is hurt**: any living mob or player that stands in the cell (the block-collision hook, server only, applied at the next entity tick); not in peaceful, not
  a creative player; the wither refuses all effects already (`mob_add_effect`). The wither skeleton is not special-cased (1.6.4 has no immunity for it).
- **Kill hook**: `living_die` (mobs). Credit = the blow's attacker if it is a wither, else the mob's `attacker` (last hurt by). Rose placed in the mob's cell if
  mob griefing is on, the cell is air and the soil is right; otherwise the item drops at the mob (modern does the same). Players killed by a wither leave
  no rose (modern does; skipped, player death has its own path).
- **Soil**: grass, dirt, farmland, netherrack, soul sand (the brief's list; modern also podzol/mycelium/moss, not in 1.6.4 or not asked). No light rule.
  It breaks (drops itself) when the soil goes: added to the neighbour-changed plant list. No random tick.
- **Flower pot**: supported. Pot metadata 12 (1.6.4 uses 0..=11); renderer, pick and drop know it; the pot refuses the item with the switch off.
- **Texture**: manifest has `bp_wither_rose.png` from 1.21.7 (file not on this PC yet: `backport_assets.py` fetches it). Without it the name is an alias of vanilla
  `flower_rose` (bp9 rule: no tinted stand-in sprite, the atlas stays the vanilla one); manifest fallback fixed from `flower` (no such sprite) to `flower_rose`.
- **Recipe**: shapeless 1 wither rose -> 1 ink sac (black dye), in the 3x3 and the 2x2 grid.
- **Creative**: after the rose in Decorations and in the search tab.
- **Extra fix**: ids 201 and 204 added to the explosion/ray-trace default-shape list (`RAY_DEFAULT_SHAPE`); stained glass (201) would have hit the "ray tracing
  through block not ported" panic there.
- Not done: bees, composting; no in-window look (no local build).
