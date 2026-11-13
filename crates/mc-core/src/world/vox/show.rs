//! VOX shows (alpha 2, package E4, `vox_village_life`): the activity byte (metadata index 18) the client animates, the held item at work.
//! E0 wrote the schedule's part of the activity; E4 adds the held items and the event activities (`docs/extensions/villagers/ALPHA2.md` E4).

use super::*;
use crate::vox_ext::types::act;

/// The activity the schedule sets for a goal phase when the villager is at its place; `IDLE` otherwise.
pub fn phase_activity(phase: u8) -> u8 {
    match phase {
        super::schedule::PHASE_WORK => act::WORK,
        super::schedule::PHASE_GATHER => act::GATHER,
        super::schedule::PHASE_MEAL => act::MEAL,
        super::schedule::PHASE_SLEEP => act::SLEEP,
        _ => act::IDLE,
    }
}

/// What the schedule may write over `cur`: the schedule owns 0..=5 (idle .. sit); the event activities (6..=11) are set and cleared by their own code.
pub fn schedule_activity(cur: u8, next: u8) -> u8 {
    if cur > act::SIT {
        cur
    } else {
        next
    }
}

/// Sets a villager's activity from the schedule (a write only when it changes, so the shared record is not copied every tick).
pub(in crate::world) fn set_activity(ax: &mut AnimalCtx, next: u8) {
    let Some(v) = ax.vil.vox.as_deref() else { return };
    let want = schedule_activity(v.activity, next);
    if want != v.activity {
        super::schedule::vox_mut(ax).activity = want;
    }
}

/// Sets an event activity ([`act::MOURN`] .. [`act::SURRENDER`], or [`act::IDLE`] to clear it): the owner of the event calls this.
#[allow(dead_code)] // (E4 and E1 call it)
pub(in crate::world) fn set_event_activity(ax: &mut AnimalCtx, next: u8) {
    if ax.vil.vox.as_deref().is_some_and(|v| v.activity != next) {
        super::schedule::vox_mut(ax).activity = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schedule_never_overwrites_an_event_activity() {
        assert_eq!(schedule_activity(act::MOURN, act::WORK), act::MOURN);
        assert_eq!(schedule_activity(act::CELEBRATE, act::IDLE), act::CELEBRATE);
        assert_eq!(schedule_activity(act::WORK, act::GATHER), act::GATHER);
        assert_eq!(schedule_activity(act::SIT, act::IDLE), act::IDLE);
        assert_eq!(phase_activity(super::super::schedule::PHASE_SLEEP), act::SLEEP);
        assert_eq!(phase_activity(super::super::schedule::PHASE_PATROL), act::IDLE);
    }
}
