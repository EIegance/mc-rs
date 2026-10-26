## D-pending: DMD-2 - Dynamic Mob Difficulty attaches speed / damage / follow range to a mob's target

**What.** `mc_core::world::dmd` (`dmd_reconcile`, `dmd_apply`), `dmd_ext::{mob_index, melee_scaled, new_ai, SPEED_UUID, DAMAGE_UUID,
FOLLOW_UUID}`, `DmdMobState { mob, applied, arrow_bonus }` (Copy) in `PathMob.dmd` (None until the first tick with the extension on, only
for the 11 kinds of `MOBS`). The three modifiers are in `AttrMod::serialized`'s NOT_SAVED list (never in NBT).
Reconcile points: new AI `animal_server_tick_ai` before and after `target_selector_tick` (state travels in `AnimalCtx.dmd`); old AI
`old_ai_tick` at the top, after `old_find_target`, and when the walk target is dropped. Key = `(target id, level after level.cap, epoch)`;
`None` for a target that is not a live, non-creative (`abilities.invulnerable`), non-exempt player. Skeleton arrows: `damage *= 1 + bonus`
after the power line, only when the bonus is not 0 (`skeleton_ranged_attack` gets `Option<f64>`).

**Choices.**
- A modifier is only touched when its amount changes (`set_modifier`): same amount = same list, no `speed_dirty`, so a switch between two
  players of the same level costs no Packet 44 and a level-0 target never adds, removes or flags anything.
- Damage: zombie, wither skeleton, spider, cave spider, silverfish, pigman, blaze, enderman (`attack_damage` melee). Follow range: the five
  new-AI kinds only (old AI ignores followRange; its per-player range is DMD-4). Speed: all 11. Skeleton (bow) gets no damage modifier, only
  the arrow bonus.
- A mob keeps hunting a creative target in 1.6.4 (`TrackTargetGoal.shouldContinue` does not check it); it carries no bonus meanwhile (key None).
- The attribute packet follows the tracker's own cadence: a bonus found in a mob's first tick rides in its spawn packets, a later change goes
  out within the tracker interval (3 ticks), never as an extra packet when nothing changed.
- `DmdWorld` lower-cases `exempt.players` itself (the commands of DMD-3 may pass mixed case).

**Evidence.** `world::dmd` unit tests (kind table, per-kind modifiers, zero never added, dirty flag only on change, mobs list, arrow bonus,
NOT_SAVED, UUID text); `tests/dmd_attach.rs` (11 synthetic-world tests: same-tick apply with exact curve values and the scaled hit, level 0 /
exempt = no modifier and the same attribute packets as extension off, target switch + loss, level change mid-fight, config reload epoch, kinds
not scaled, extension off keeps `dmd` None, old AI silverfish + externally set spider target, NBT, skeleton arrow bits); off-gate
`dmd_offgate_{zombieattack,skeleton,creeper}.rs` (default config, level-0 players) and `dmd_offgate_mobs.rs` (cave spider and the three crowd
soaks with the probe players exempt, and with every curve starting at level 10000) match the existing goldens byte for byte. With the default
config the cave spider and crowd runs differ from the golden once the probe players earn levels, as designed.
