//! `bp_arrow_momentum`: an arrow keeps the shooter's own movement (user answer 8: arrows only, no other projectile).
//!
//! 1.6.4 already scales the damage with the arrow's speed (`ArrowEntity.tick`: `ceil(sqrt(vx^2 + vy^2 + vz^2) * damage)`, plus `nextInt(dmg / 2 + 2)`
//! for a critical), and the damage code here is not touched. What is missing is the start velocity: `new ArrowEntity(world, shooter, speed)` ignores
//! how the shooter moves. Modern (1.21.7 `Projectile.shootFromRotation`): after the aimed, spread-and-scaled velocity is set, the shooter's
//! known movement is added: `delta.add(m.x, shooter.onGround() ? 0.0 : m.y, m.z)`. So a shot while sprinting forward is faster (and hits harder
//! through `ceil(speed * damage)`), one while running backwards slower, and a falling or jumping shooter adds the vertical speed.
//!
//! The server has no velocity for a player (the client moves itself), so the movement is the position change over the player's last tick
//! (`prev_x - x`: `World.tickEntity` sets `prev` before every tick of the entity), in blocks per tick like an arrow's velocity.

use mc_backports::{Backports, Feature};

/// A component this large in one tick is a teleport (a portal, `/tp`, a respawn: the falling speed tops out at 3.92), not a movement.
const TELEPORT: f64 = 4.0;

/// The velocity to add to a new arrow: `(0, 0, 0)` with the switch off, or when the shooter was moved by more than a tick of walking, falling or
/// flying could. `on_ground` drops the vertical part, as modern does.
pub fn momentum(b: Backports, prev: (f64, f64, f64), now: (f64, f64, f64), on_ground: bool) -> (f64, f64, f64) {
    if !b.is(Feature::ArrowMomentum) {
        return (0.0, 0.0, 0.0);
    }
    let (dx, dy, dz) = (now.0 - prev.0, now.1 - prev.1, now.2 - prev.2);
    if dx.abs() > TELEPORT || dy.abs() > TELEPORT || dz.abs() > TELEPORT {
        return (0.0, 0.0, 0.0);
    }
    (dx, if on_ground { 0.0 } else { dy }, dz)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shooters_tick_of_movement_is_added_and_the_ground_keeps_y_out() {
        let on = Backports::all();
        assert_eq!(momentum(on, (0.0, 64.0, 0.0), (0.2, 64.0, -0.1), true), (0.2, 0.0, -0.1));
        assert_eq!(momentum(on, (0.0, 64.0, 0.0), (0.0, 64.42, 0.0), true), (0.0, 0.0, 0.0), "a jump's first tick from the ground: modern adds no y");
        assert_eq!(momentum(on, (0.0, 64.0, 0.0), (0.0, 63.5, 0.0), false), (0.0, -0.5, 0.0), "falling adds its speed");
    }

    #[test]
    fn off_or_a_teleport_adds_nothing() {
        assert_eq!(momentum(Backports::none(), (0.0, 64.0, 0.0), (0.3, 64.0, 0.0), true), (0.0, 0.0, 0.0));
        assert_eq!(momentum(Backports::none().with(Feature::Tempt, true), (0.0, 64.0, 0.0), (0.3, 64.0, 0.0), true), (0.0, 0.0, 0.0));
        assert_eq!(momentum(Backports::all(), (0.0, 64.0, 0.0), (100.0, 64.0, 0.0), false), (0.0, 0.0, 0.0), "a teleport is no movement");
    }
}
