//! F8, the cinematic (smooth) camera: `SmoothUtil` and the mouse smoothing of `GameRenderer.tick` / `updateCameraAndRender`.
//!
//! With `options.smoothCamera` on, the mouse motion of a frame is not applied to the camera: it is added to the totals of the tick, and each frame
//! the camera turns by the tick's smoothed motion times the part of the tick that passed since the last frame. At each tick the totals go through
//! two `SmoothUtil`s (one per axis) and start over.

/// `SmoothUtil`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SmoothUtil {
    actual_sum: f32,
    smoothed_sum: f32,
    movement_latency: f32,
}

impl SmoothUtil {
    pub fn smooth(&mut self, original: f32, smoother: f32) -> f32 {
        self.actual_sum += original;
        let mut v = (self.actual_sum - self.smoothed_sum) * smoother;
        self.movement_latency += (v - self.movement_latency) * 0.5f32;
        if v > 0.0 && v > self.movement_latency || v < 0.0 && v < self.movement_latency {
            v = self.movement_latency;
        }
        self.smoothed_sum += v;
        v
    }
}

/// The smoothing state of `GameRenderer` (`smoothUtilMouseX / Y`, `totalMouseDX / DY`, `smoothMouseDX / DY`, `lastTickDelta`).
#[derive(Clone, Copy, Debug, Default)]
pub struct SmoothCamera {
    x: SmoothUtil,
    y: SmoothUtil,
    total_dx: f32,
    total_dy: f32,
    smooth_dx: f32,
    smooth_dy: f32,
    last_tick_delta: f32,
}

impl SmoothCamera {
    /// A frame's mouse motion (already times the sensitivity factor) goes into the totals.
    pub fn add(&mut self, dx: f32, dy: f32) {
        self.total_dx += dx;
        self.total_dy += dy;
    }

    /// `GameRenderer.tick`: the totals of the tick are smoothed (`sensitivity_factor` = `s * s * s * 8` of the sensitivity curve).
    pub fn tick(&mut self, sensitivity_factor: f32) {
        self.smooth_dx = self.x.smooth(self.total_dx, 0.05f32 * sensitivity_factor);
        self.smooth_dy = self.y.smooth(self.total_dy, 0.05f32 * sensitivity_factor);
        self.last_tick_delta = 0.0;
        self.total_dx = 0.0;
        self.total_dy = 0.0;
    }

    /// The camera's turn of one frame at the partial tick `partial`: the smoothed motion times the time since the last frame.
    pub fn frame(&mut self, partial: f32) -> (f32, f32) {
        let d = partial - self.last_tick_delta;
        self.last_tick_delta = partial;
        (self.smooth_dx * d, self.smooth_dy * d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PARITY-CLIENT 7: `SmoothUtil.smooth` by hand (all values are exact in binary).
    #[test]
    fn smooth_util_follows_the_original() {
        let mut s = SmoothUtil::default();
        // actual 1, smoothed 0: 0.5; latency 0.25; 0.5 > 0.25 so it is capped to 0.25
        assert_eq!(s.smooth(1.0, 0.5), 0.25);
        // actual 1, smoothed 0.25: 0.375; latency 0.3125; capped to it
        assert_eq!(s.smooth(0.0, 0.5), 0.3125);
        // a motion the other way: actual -1, smoothed 0.5625: v = -0.78125; latency 0.3125 + (-1.09375) * 0.5 = -0.234375: v < latency: capped
        assert_eq!(s.smooth(-2.0, 0.5), -0.234375);
        // nothing moves: nothing turns
        let mut z = SmoothUtil::default();
        assert_eq!(z.smooth(0.0, 0.5), 0.0);
    }

    #[test]
    fn the_camera_turns_by_the_smoothed_motion_times_the_frame_part() {
        let mut c = SmoothCamera::default();
        // frames before any tick turn nothing
        c.add(8.0, 0.0);
        assert_eq!(c.frame(0.25), (0.0, 0.0));
        // the tick smooths the 8 (factor 5 -> smoother 0.25): v = 2, latency 1, capped to 1
        c.tick(5.0);
        // the first frame of the tick at 0.5 turns by 1 * 0.5, the next at 0.75 by 1 * 0.25
        assert_eq!(c.frame(0.5), (0.5, 0.0));
        assert_eq!(c.frame(0.75), (0.25, 0.0));
        // the totals restarted
        c.tick(5.0);
        assert!(c.frame(1.0).0 > 0.0, "the smoothing carries on after the motion stopped");
    }
}
