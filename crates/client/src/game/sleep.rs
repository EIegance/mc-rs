//! Sleeping in a bed (D176): `BedBlock.use` through mc-core (the checks, the sleeping pose, the occupied flag), the sleep timer, the
//! night skipped when the only player has slept 100 ticks (`ServerWorld.canSkipNight` / `wakeSleepingPlayers`, which the sandbox's
//! world cannot run: the body is not one of its players), waking up (`PlayerMovementActionPacket` 3 -> `wakeUp(false, true, true)`:
//! the bed becomes the spawn point), and the body's view change on either end.

use super::*;

/// `ServerWorld.tick()`'s `canSkipNight()` -> `wakeSleepingPlayers()` for the one player: asleep for 100 ticks (`isSleepingLongEnough`),
/// so the day time goes to the next morning, the weather clears and the player wakes (`wakeUp(false, false, true)`: the bed becomes
/// the spawn point). The sandbox's body is not one of the world's players, so the world's own check cannot see it. True if it ran.
pub(super) fn skip_night_if_due(w: &mut World, b: &mut PlayerEntity) -> bool {
    if !(b.living.sleeping && b.sleeping_time >= 100) {
        return false;
    }
    let t = w.day_time + 24000;
    w.day_time = t - t % 24000;
    w.weather.rain_time = 0;
    w.weather.raining = false;
    w.weather.thunder_time = 0;
    w.weather.thundering = false;
    w.player_wake_up(b, false, false, true);
    true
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

    /// The text of the messages `BedBlock.use` sends (`ServerPlayerEntity.addMessage(key)`; en_US).
    pub(super) fn bed_message(key: &str) -> &'static str {
        match key {
            "tile.bed.noSleep" => "You can sleep only at night",
            "tile.bed.notSafe" => "You may not rest now, there are monsters nearby",
            "tile.bed.occupied" => "This bed is occupied",
            _ => "",
        }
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
            vehicles::to_client_view(b);
        }
        self.pos = (b.base.x, b.base.y, b.base.z);
        self.prev = self.pos;
        self.walk = WalkClient::default();
        self.mining.stop();
    }

    /// `ServerWorld.tick()`'s `canSkipNight()` for the one player (see [`skip_night_if_due`]).
    pub(super) fn skip_night(&mut self) {
        if self.body.as_ref().is_some_and(|b| b.living.sleeping) && self.with_body(|w, b, _m| skip_night_if_due(w, b)) == Some(true) {
            self.sleep_transition();
        }
    }

    /// The sleep screen's "Leave Bed" (Escape): `PlayerMovementActionPacket(player, 3)` -> `wakeUp(false, true, true)`.
    pub fn wake_up(&mut self) {
        if !self.sleeping() {
            return;
        }
        self.with_body(|w, b, _m| w.player_wake_up(b, false, true, true));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::survival;
    use mc_core::chunk::Chunk;

    /// A stone plateau (y 0..=63) over 9 x 9 chunks around the origin: the surface is y 64.
    fn plateau() -> World {
        let mut w = World::new(true);
        let mut blocks = vec![0u8; 16 * 16 * 256];
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..64 {
                    blocks[bx << 11 | bz << 7 | y] = 1;
                }
            }
        }
        for cx in -4..=4 {
            for cz in -4..=4 {
                w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
            }
        }
        w.spawn_point = (8, 63, 8);
        w
    }

    /// A bed (foot at z 10, head at z 11) and a body standing next to it.
    fn bed_scene() -> (World, Box<PlayerEntity>) {
        let mut w = plateau();
        w.set_block_with_metadata(8, 64, 10, 26, 0, 3);
        w.set_block_with_metadata(8, 64, 11, 26, 8, 3);
        let mut b = survival::make_body(&mut w, "Player", (8, 63, 8), false);
        survival::place(&mut b, 8.5, 64.0, 8.5, 0.0, 0.0);
        b.spawn_protection_ticks = 0;
        (w, b)
    }

    /// In daylight the bed refuses ("You can sleep only at night"): nothing changes. At night the body lies down: the 0.2 box, the
    /// occupied flag on the head, the bed remembered.
    #[test]
    fn a_bed_is_slept_in_at_night_only() {
        let (mut w, mut b) = bed_scene();
        w.ambient_darkness = 0;
        w.bed_use(8, 64, 10, &mut b);
        assert!(!b.living.sleeping);
        w.ambient_darkness = 5;
        w.bed_use(8, 64, 10, &mut b);
        assert!(b.living.sleeping, "asleep");
        assert_eq!((b.base.width, b.base.height, b.base.eye_height), (0.2, 0.2, 0.2));
        assert!(b.sleeping_pos.is_some());
        assert_ne!(w.get_block_metadata(8, 64, 11) & 4, 0, "the head is occupied");
        // (a second player cannot take it: this one is in it already)
        assert!(!skip_night_if_due(&mut w, &mut b), "not asleep long enough yet");
    }

    /// After 100 ticks of sleep the night is skipped: the day time is the next morning (24000 a day), the rain stops, the body wakes
    /// beside the bed and the bed is its spawn point.
    #[test]
    fn a_hundred_ticks_of_sleep_skip_the_night() {
        let (mut w, mut b) = bed_scene();
        w.ambient_darkness = 5;
        w.day_time = 14000;
        w.weather.raining = true;
        w.weather.rain_time = 500;
        w.bed_use(8, 64, 10, &mut b);
        b.sleeping_time = 99;
        assert!(!skip_night_if_due(&mut w, &mut b));
        b.sleeping_time = 100;
        assert!(skip_night_if_due(&mut w, &mut b));
        assert_eq!(w.day_time, 24000);
        assert!(!w.weather.raining && w.weather.rain_time == 0);
        assert!(!b.living.sleeping);
        assert_eq!((b.base.width, b.base.height), (0.6, 1.8));
        assert_eq!(b.spawn_point, b.sleeping_pos);
        assert_eq!(w.get_block_metadata(8, 64, 11) & 4, 0, "the head is free again");
    }

    /// The text of the messages `BedBlock.use` sends.
    #[test]
    fn bed_messages() {
        assert_eq!(Game::bed_message("tile.bed.noSleep"), "You can sleep only at night");
        assert_eq!(Game::bed_message("tile.bed.notSafe"), "You may not rest now, there are monsters nearby");
        assert_eq!(Game::bed_message("tile.bed.occupied"), "This bed is occupied");
    }
}
