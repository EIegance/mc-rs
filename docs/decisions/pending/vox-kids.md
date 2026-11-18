# VOX children K1-K3 (branch `vox-kids`, 2026-11-17)

Design: `vox-children-design.md` (coordinator report) with the user's answers of 2026-11-17. Code-only slice: written without a build;
`preland.py --quick` still to run.

- **Aging (K1).** `growth.baby-ticks` default 48000 -> 54000 (the full pace = 45 min). Every 20 ticks (staggered by entity id) the
  child's vanilla `Age` is pulled back by `20 - g`; `g` = fed `13 + village 0..7` (unfed 0 % +3 / <25 % +1, happiness 50/75 +1/+2,
  no missing link +1, guarded +1), hungry (1 missed meal) 10 = the 90-min pace, starving (2 missed) 0. Food weighs most: the worst
  fed child (13) outgrows the best hungry one (10). The rate is runtime (`VoxVillager::kid_grow`, `kid_vill`), rebuilt at the dawn,
  after the meal and once after a load. Dropped from the design table: own bed (children sleep in the parents' bed), the cleric
  bit and the threat factor (`vox-threats` is not on this base); "guarded" replaces them.
- **Missed meals** live in `flags_prev` bits 14-15 (saved already; an adult's dawn overwrites `flags_prev`). A child that never sat
  a meal (newborn, older world) counts as fed at its first dawn; a newborn is born with the Food flag (the parents paid).
- **Children had no meal before** (the child pick never reaches PHASE_MEAL): K1 adds one, every 100 ticks of the meal window until
  fed: own pocket, the chest at the bell, then an adult within 8 blocks that keeps its own ration after giving. No walk (the
  visible part is the hungry child waiting at its bed next day).
- **Grow-up hold**: at age -1 the child stays -2/-1 while a 0.6 x 1.8 box at its feet meets a block.
- **Bed fix**: under `vox-village-work` a birth needs more free beds within `breed.bed-radius` than children there.
- **Trade (K2)**: only at grow-up (a villager whose runtime `kid_grow` is still set): need = food link missing 6 (a food role it
  lacks 2), no guards 4, other missing trade 2, no mason 1, Consul 0; ties and the all-zero case go to the nearest free station.
  Not saved: a reload between grow-up and the claim (same tick) falls back to the nearest station. Shadowing unchanged except the
  held token; the 1-child-per-worker cap was not built.
- **Play (K3)**: new beat kinds 20-26 (`vox_ext::kids`), ticked by `kids_play.rs`; rounds of 3 hops: hide and seek 1/3 (doors
  facing away from the bell), chickens 1/4 (not penned: a fence/gate/wall within 8 in all four directions), else tag (1 in 4 is
  "it" each hop); snow (snowy biome, snow layer, snow block below) turns tag/chickens into a swing + `snowballpoof`. Bed jumping in
  the first 600 ticks of the child's day; a hungry child waits at the bed with the MOURN pose. Cap 8 per place and hop, hop
  stagger 0-10 ticks. Rain, the dusk send-off and the night stay with the alpha-3 code.
