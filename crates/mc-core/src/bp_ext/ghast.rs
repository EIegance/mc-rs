//! `bp_ghast_aim`: a ghast's fireball flies at the middle of its target.
//!
//! 1.6.4 (`GhastEntity.java:110`): `var13 = target.boundingBox.minY + target.height / 2 - (y + height / 2)`, and the fireball is spawned at
//! `y + height / 2 + 0.5` (`:126`), so the shot passes 0.5 above the target's centre (over a player's head at close range).
//! Modern (`Ghast.GhastShootFireballGoal`): `dy = target.getY(0.5) - (0.5 + ghast.getY(0.5))`, the same spawn point.

use mc_backports::{Backports, Feature};

/// The vertical part of the fireball's acceleration vector: 1.6.4's `vanilla_dy` less the 0.5 of the spawn point when the fix is on.
pub fn fireball_dy(b: Backports, vanilla_dy: f64) -> f64 {
    if b.is(Feature::GhastAim) {
        vanilla_dy - 0.5
    } else {
        vanilla_dy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shot_leaves_the_spawn_point_towards_the_targets_middle() {
        // ghast at y 80 (height 4), a player at y 70 (height 1.8): the spawn point is y + height / 2 + 0.5
        let (gy, gh, ty, th) = (80.0f64, 4.0f32, 70.0f64, 1.8f32);
        let spawn_y = gy + (gh / 2.0f32) as f64 + 0.5;
        let centre = ty + (th / 2.0f32) as f64;
        let vanilla = ty + (th / 2.0f32) as f64 - (gy + (gh / 2.0f32) as f64);
        let on = fireball_dy(Backports::all(), vanilla);
        assert!((spawn_y + on - centre).abs() < 1e-9, "modern: the line from the spawn point ends at the centre");
        let off = fireball_dy(Backports::none(), vanilla);
        assert_eq!(off.to_bits(), vanilla.to_bits(), "off: 1.6.4's number untouched");
        assert!((spawn_y + off - centre - 0.5).abs() < 1e-9, "1.6.4 aims 0.5 above the centre");
        assert_eq!(fireball_dy(Backports::none().with(Feature::HoeSpeed, true), vanilla).to_bits(), vanilla.to_bits(), "another backport does not aim it");
    }
}
