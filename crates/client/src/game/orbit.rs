//! ORBIT-CAM, the game's side (`orbit_cam.rs` has the maths and the settings): the state, the toggle, the frame step and the checks that end it.
//!
//! The view is the F5 behind view with other angles: while it is on `perspective` is 1 (so the body is drawn, the hand and the fishing line
//! act as in F5), the camera's matrix is `transform_camera` with the orbit's angles, and its distance is the orbit's, cut by the same eight
//! rays as F5's (`camera_clip_distance`). Client side only: the server sees the player standing still where it was, facing as it did.
//!
//! What ends it: the key again, the setting turned off, death, a dimension change, sleeping, leaving the world. A screen does not end it
//! (the world behind the pause menu or the inventory stays in the orbit view; the key does nothing while a screen is open, and the mouse and
//! the wheel only reach the game with none). Closing the screen returns to the orbit view because it never left.

use super::*;
use crate::orbit_cam::{self, Orbit};

impl Game {
    /// The orbit view is on.
    pub fn orbit_active(&self) -> bool {
        self.orbit.is_some()
    }

    /// The orbit key was pressed with no screen open: starts the view, or ends it. Does nothing outside a server game, for a dead or sleeping
    /// player, or with the setting off.
    pub fn toggle_orbit(&mut self) {
        if self.orbit.is_some() {
            self.end_orbit();
            return;
        }
        let p = orbit_cam::params();
        if !p.enabled || self.remote.is_none() || self.is_dead() || self.sleeping() {
            return;
        }
        let Some(dimension) = self.world.as_ref().map(|w| w.dimension) else { return };
        self.orbit = Some(Orbit::start(self.yaw, self.pitch, &p));
        self.orbit_saved_perspective = self.perspective;
        self.perspective = 1;
        self.orbit_dimension = dimension;
        self.orbit_clock = None;
    }

    /// Back to the normal view (the perspective F5 had chosen comes back).
    pub fn end_orbit(&mut self) {
        if self.orbit.take().is_some() {
            self.perspective = self.orbit_saved_perspective;
            self.orbit_clock = None;
        }
    }

    /// Whether the view must end now (see [`must_end`]).
    fn orbit_must_end(&self, enabled: bool) -> bool {
        must_end(enabled, self.is_dead(), self.sleeping(), self.body.is_some(), self.world.as_ref().map(|w| w.dimension), self.orbit_dimension)
    }

    /// Once a tick: the checks that end the view, so a death or a dimension change does not wait for a frame.
    pub(super) fn orbit_tick(&mut self) {
        if self.orbit.is_some() && self.orbit_must_end(orbit_cam::params().enabled) {
            self.end_orbit();
        }
    }

    /// Once a frame, before the camera is set up: the springs move by the frame's real time, and the camera's distance is settled against
    /// the walls (`camera_clip_distance` from the orbit's angles).
    pub(super) fn orbit_frame(&mut self, cam: (f64, f64, f64)) {
        if self.orbit.is_none() {
            return;
        }
        let p = orbit_cam::params();
        if self.orbit_must_end(p.enabled) {
            self.end_orbit();
            return;
        }
        let now = std::time::Instant::now();
        let dt = self.orbit_clock.replace(now).map_or(0.0, |t| now.duration_since(t).as_secs_f32().min(0.1));
        let Some(o) = self.orbit.as_mut() else { return };
        o.step(dt, &p);
        let ((yaw, pitch), free, prev) = (o.angles(), o.dist.x, o.shown);
        // (a ray that leaves the loaded chunks panics in the world, as the pick's does: the camera then keeps to the F5 distance)
        let clip = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.camera_clip_distance(cam, yaw, pitch, free as f64))).map_or(free.min(4.0), |d| d as f32);
        if let Some(o) = self.orbit.as_mut() {
            o.shown = Some(orbit_cam::settle_distance(prev.unwrap_or(free.min(clip)), free, clip, dt));
        }
    }

    /// The distance the orbit camera sits at this frame (None: the view is off, or has not had its first frame).
    pub(super) fn orbit_distance(&self) -> Option<f64> {
        self.orbit.as_ref().and_then(|o| o.shown).map(f64::from)
    }

    /// The multiplier of the world's field of view while the orbit view is on.
    pub(super) fn orbit_fov_multiplier(&self) -> Option<f32> {
        self.orbit.as_ref().map(|o| o.fov_multiplier(&orbit_cam::params()))
    }

    /// The angles the camera looks along: the orbit's, else the player's.
    pub(super) fn view_angles(&self) -> (f32, f32) {
        self.orbit.as_ref().map_or((self.yaw, self.pitch), |o| o.view_angles())
    }
}

/// Whether the orbit view must end: the setting is off, the player died or sleeps, there is no body or world, or the world is another
/// dimension than the one the view started in.
pub(super) fn must_end(enabled: bool, dead: bool, sleeping: bool, has_body: bool, dimension: Option<i32>, started_in: i32) -> bool {
    !enabled || dead || sleeping || !has_body || dimension != Some(started_in)
}

#[cfg(test)]
mod tests {
    use super::super::third_person::clip_distance;
    use super::*;

    /// A world with a stone wall at x = 12 (cells 12 to 13, y 60 to 80), the open air before it.
    fn world_with_a_wall() -> World {
        let mut w = World::new(true);
        for cx in -1..=1 {
            for cz in -1..=1 {
                w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
            }
        }
        for y in 60..80 {
            for z in 0..16 {
                w.set_block_with_metadata(12, y, z, 1, 0, 3);
            }
        }
        w
    }

    #[test]
    fn the_camera_is_cut_by_a_wall_so_nothing_behind_it_shows() {
        let mut w = world_with_a_wall();
        let cam = (8.5, 66.0, 8.5);
        // yaw 90 looks along -x: the camera sits on the +x side of the eye, 3.5 blocks from the wall's face
        let (yaw, pitch) = (90.0f32, 0.0f32);
        assert_eq!(clip_distance(&mut w, cam, yaw, pitch, 2.0), 2.0, "nothing within 2 blocks");
        let cut = clip_distance(&mut w, cam, yaw, pitch, 16.0);
        assert!(cut > 3.3 && cut < 3.7, "the wall is 3.5 blocks away, got {cut}");
        // from the other side of the player the way is free
        assert_eq!(clip_distance(&mut w, cam, 270.0, pitch, 5.0), 5.0);
        // a camera high above (pitch 85 down): over the top of the wall, the full distance
        assert_eq!(clip_distance(&mut w, (8.5, 70.0, 8.5), yaw, 85.0, 6.0), 6.0);
        // the distance the frame draws is the cut one at once, and eases back out when the wall is gone
        let shown = orbit_cam::settle_distance(8.0, 8.0, cut as f32, 0.016);
        assert!(shown < 3.7, "{shown}");
        let later = orbit_cam::settle_distance(shown, 8.0, f32::INFINITY, 0.016);
        assert!(later > shown && later < 8.0);
    }

    #[test]
    fn a_camera_inside_a_block_is_pulled_in_to_the_player() {
        let mut w = world_with_a_wall();
        // the eye in the wall itself: every ray starts inside stone
        let d = clip_distance(&mut w, (12.5, 66.0, 8.5), 90.0, 0.0, 8.0);
        assert!(d < 1.0, "{d}");
    }

    #[test]
    fn the_view_ends_on_death_a_dimension_change_sleep_a_missing_world_or_the_setting() {
        assert!(!must_end(true, false, false, true, Some(0), 0));
        assert!(must_end(false, false, false, true, Some(0), 0), "the setting is off");
        assert!(must_end(true, true, false, true, Some(0), 0), "dead");
        assert!(must_end(true, false, true, true, Some(0), 0), "asleep");
        assert!(must_end(true, false, false, false, Some(0), 0), "no body");
        assert!(must_end(true, false, false, true, None, 0), "no world (a disconnect)");
        assert!(must_end(true, false, false, true, Some(-1), 0), "the Nether");
        assert!(!must_end(true, false, false, true, Some(-1), -1));
    }
}
