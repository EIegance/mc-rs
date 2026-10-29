//! `bp_rod_pull`: reeling a fishing rod in pulls a hooked player as well as a hooked animal.
//!
//! 1.6.4 (`FishingBobberEntity.retrieve`): the hooked entity's velocity gets `d * 0.1` plus a lift of `sqrt(|d|) * 0.08`, `d` = thrower - hook. A
//! mob moves with that, but a player is moved by its client, and the server never marks the player's velocity as changed (no packet 28), so a
//! hooked player stays put. Modern (1.21.7 `FishingHook.pullEntity`): `entity.setDeltaMovement(entity.getDeltaMovement().add((owner - hook) * 0.1))`, no
//! lift. With the switch on a hooked entity gets modern's pull, and a hooked player's velocity goes to its client (the entity's `damaged` flag,
//! 1.6.4's `velocityChanged`: `sendPacketToTrackersAndSelf(EntityVelocity)`). Whether a player can be hooked at all stays 1.6.4's: the bobber
//! hooks what `takeDamage(thrown, 0)` accepts, so a server without `pvp` never hooks one.

use mc_backports::{Backports, Feature};

/// The velocity change of a hooked entity for the vector `(dx, dy, dz)` from the hook to the thrower: 1.6.4's (with its lift) while the switch is off,
/// modern's `vector * 0.1` when on.
pub fn pull(b: Backports, dx: f64, dy: f64, dz: f64, vanilla_lift: f64) -> (f64, f64, f64) {
    let k = 0.1;
    if b.is(Feature::RodPull) {
        (dx * k, dy * k, dz * k)
    } else {
        (dx * k, dy * k + vanilla_lift, dz * k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modern_pulls_a_tenth_of_the_way_with_no_lift() {
        let (x, y, z) = pull(Backports::all(), 5.0, 2.0, -10.0, 0.4);
        assert_eq!((x, y, z), (0.5, 0.2, -1.0));
    }

    #[test]
    fn off_keeps_the_lift_of_1_6_4() {
        let (x, y, z) = pull(Backports::none(), 5.0, 2.0, -10.0, 0.4);
        assert_eq!((x, y, z), (0.5, 0.2 + 0.4, -1.0));
        assert_eq!(pull(Backports::none().with(Feature::Tempt, true), 1.0, 1.0, 1.0, 0.1).1, 0.1 + 0.1, "another switch does not change it");
    }
}
