//! Sleeping in a bed (D176), the client's side: the sleep timer, the sleep screen's "Leave Bed" (`PlayerMovementActionPacket` 3 ->
//! `wakeUp(false, true, true)`: the bed becomes the spawn point), and the body's view change on either end.

use super::*;

/// The client's view of a body (the eyes 1.62 above the feet) again, after the server's wake-up left it with the server's eye height.
fn to_client_view(p: &mut PlayerEntity) {
    let y = p.base.y;
    p.base.eye_height = 1.62;
    p.base.y = p.base.shape.min_y + p.base.eye_height as f64 - p.base.eye_height_sneak_offset as f64;
    // (`lastY` was the feet's one tick ago in the server's view: the eyes' now. The model, the line of a fishing rod and the camera of
    // a rider drew from the feet's `lastY` up to the eyes' `y`, the whole 1.62 each tick)
    p.living.last_y += p.base.y - y;
}

impl Game {
    /// The body is asleep (`isSleeping()`): the sleep screen is up.
    pub fn is_sleeping(&self) -> bool {
        self.body.as_ref().is_some_and(|b| b.living.sleeping)
    }

    /// `getSleepingTime()` of the body (the screen fade of `GameGui`).
    pub(super) fn sleeping_time(&self) -> i32 {
        self.body.as_ref().map_or(0, |b| b.sleeping_time)
    }

    /// The body went to sleep or woke up (by `BedBlock.use`, by the world's own wake-up in the morning, by the button): its view
    /// changes between the client's (the eyes 1.62 above the feet) and the pillow's, and the camera follows.
    pub(super) fn sleep_transition(&mut self) {
        let sleeping = self.sleeping();
        if sleeping == self.was_sleeping {
            return;
        }
        self.was_sleeping = sleeping;
        let Some(b) = self.body.as_mut() else { return };
        if !sleeping {
            // the server's wake-up left the feet at the bed's side with the server's eye height: the client's view again
            to_client_view(b);
        }
        self.pos = (b.base.x, b.base.y, b.base.z);
        self.prev = self.pos;
        self.walk = WalkClient::default();
    }

    /// The sleep screen's "Leave Bed" (Escape): `PlayerMovementActionPacket(player, 3)` -> `wakeUp(false, true, true)`.
    pub fn wake_up(&mut self) {
        if !self.sleeping() {
            return;
        }
        self.with_body(|w, b| w.player_wake_up(b, false, true, true));
        self.sleep_transition();
    }

    /// `GameGui.render`'s darkening while asleep: up to 220/255 black-blue over 100 ticks, back down in the 10 after waking.
    pub(super) fn render_sleep_fade(&self, ctx: &mut Ctx, width: i32, height: i32) {
        let time = self.sleeping_time();
        if time <= 0 {
            return;
        }
        unsafe {
            gl::Disable(gl::DEPTH_TEST);
            gl::Disable(gl::ALPHA_TEST);
        }
        let mut f = time as f32 / 100.0;
        if f > 1.0 {
            f = 1.0 - (time - 100) as f32 / 10.0;
        }
        let color = (((220.0 * f) as i32) << 24) | 1052704;
        unsafe { gl::Enable(gl::BLEND) };
        crate::gui::fill(&mut ctx.tess, 0, 0, width, height, color);
        unsafe {
            gl::Disable(gl::BLEND);
            gl::Enable(gl::ALPHA_TEST);
            gl::Enable(gl::DEPTH_TEST);
        }
    }
}

