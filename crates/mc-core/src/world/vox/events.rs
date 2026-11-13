//! VOX village events (alpha 2, package E4, `vox_village_life`): the director (funeral, promotion, feast, festival), the alarm bell.
//! E0 holds the hook signatures; the bodies are empty until E4 (`docs/extensions/villagers/ALPHA2.md` E4). Pure rules go in `vox_ext/events.rs`.

use super::super::ai::Navigation;
use super::*;

impl World {
    /// The village dawn slot (E4; runs when `vox_village_life` is on): picks at most one major event per day (funeral > promotion > feast > festival), sets the
    /// effect flags (`feast_until`, `extra_rare`, `last_feast`, ...).
    pub(in crate::world) fn vox_events_dawn(&mut self, _cfg: &std::sync::Arc<VoxConfig>, _vi: usize, _day: i64) {}

    /// A siege starts at the village (hook of `village_siege_tick`, vanilla village index): the alarm bell (also called by E4's own night check).
    pub(in crate::world) fn vox_events_alarm(&mut self, _arena_village: usize) {}

    /// The schedule override of an event (the alarm: bed early, run to the bell; the gather shows): `Some((PHASE_EVENT, bell))`. Called first in `vox_override_pick`.
    pub(in crate::world) fn vox_events_pick(&mut self, _cfg: &VoxConfig, _v: &VoxVillager, _ax: &AnimalCtx, _tod: i32) -> Option<(u8, (i32, i32, i32))> {
        None
    }

    /// The goal tick of `PHASE_EVENT` (`spot` and `timer` are the goal's scratch fields).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_event_tick(
        &mut self,
        _cfg: &VoxConfig,
        _e: &EntityBase,
        _l: &mut LivingBase,
        _nav: &mut Navigation,
        _ax: &mut AnimalCtx,
        _target: (i32, i32, i32),
        _spot: &mut Option<(i32, i32, i32)>,
        _timer: &mut i32,
    ) {
    }
}
