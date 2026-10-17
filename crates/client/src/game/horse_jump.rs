//! The horse jump bar of the client's own player: `InputClientPlayerEntity.tickMovement`'s `horseJumpTimer` / `horseJumpSize` (the charge of
//! the bar that replaces the experience bar while the player rides a horse; holding the jump key charges it, letting go sends the jump,
//! `LocalClientPlayerEntity.startRidingJump` -> `PlayerMovementActionPacket(player, 6, (int)(size * 100))`).

/// `horseJumpTimer`, `horseJumpSize` and the jump key as the last tick saw it (`boolean var1 = this.input.jumping` before `input.tick()`).
#[derive(Clone, Copy, Debug, Default)]
pub struct HorseJump {
    timer: i32,
    size: f32,
    prev_jumping: bool,
}

impl HorseJump {
    /// `getRidingJumpProgress()`: the charge of the bar (0 to 1).
    pub fn size(&self) -> f32 {
        self.size
    }

    /// One tick of `tickMovement`'s horse part: `riding_horse` is `isRidingRideableMob()`, `jumping` this tick's `input.jumping`. Returns
    /// the jump power (`(int)(size * 100)`) of the `PlayerMovementActionPacket(6)` that `startRidingJump` sends this tick, if any.
    pub fn tick(&mut self, riding_horse: bool, jumping: bool) -> Option<i32> {
        let prev = std::mem::replace(&mut self.prev_jumping, jumping);
        if !riding_horse {
            self.size = 0.0;
            return None;
        }
        let mut send = None;
        if self.timer < 0 {
            self.timer += 1;
            if self.timer == 0 {
                self.size = 0.0;
            }
        }
        if prev && !jumping {
            self.timer = -10;
            send = Some((self.size * 100.0f32) as i32);
        } else if !prev && jumping {
            self.timer = 0;
            self.size = 0.0;
        } else if prev {
            self.timer += 1;
            if self.timer < 10 {
                self.size = self.timer as f32 * 0.1f32;
            } else {
                self.size = 0.8f32 + 2.0f32 / (self.timer - 9) as f32 * 0.1f32;
            }
        }
        send
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holding_the_key_charges_the_bar_in_tenths_then_creeps_up() {
        let mut j = HorseJump::default();
        // the press: the timer and the bar start at 0
        assert_eq!(j.tick(true, true), None);
        assert_eq!(j.size(), 0.0);
        let mut seen = Vec::new();
        for _ in 0..12 {
            assert_eq!(j.tick(true, true), None);
            seen.push(j.size());
        }
        // timer 1..9: n * 0.1; from 10: 0.8 + 2 / (n - 9) * 0.1
        for (i, s) in seen.iter().take(9).enumerate() {
            assert_eq!(*s, (i as i32 + 1) as f32 * 0.1f32);
        }
        assert_eq!(seen[9], 0.8f32 + 2.0f32 / 1.0f32 * 0.1f32);
        assert_eq!(seen[10], 0.8f32 + 2.0f32 / 2.0f32 * 0.1f32);
        assert_eq!(seen[11], 0.8f32 + 2.0f32 / 3.0f32 * 0.1f32);
    }

    #[test]
    fn letting_go_sends_the_power_and_blocks_a_new_charge_for_ten_ticks() {
        let mut j = HorseJump::default();
        j.tick(true, true);
        for _ in 0..4 {
            j.tick(true, true);
        }
        assert_eq!(j.size(), 4.0f32 * 0.1f32);
        // released: the packet carries (int)(0.4F * 100)
        assert_eq!(j.tick(true, false), Some((4.0f32 * 0.1f32 * 100.0f32) as i32));
        // the bar stays for the 10 ticks of the cooldown, then empties
        for _ in 0..9 {
            assert_eq!(j.tick(true, false), None);
            assert_eq!(j.size(), 4.0f32 * 0.1f32);
        }
        assert_eq!(j.tick(true, false), None);
        assert_eq!(j.size(), 0.0);
    }

    #[test]
    fn a_release_with_an_empty_bar_still_sends_a_zero_jump() {
        let mut j = HorseJump::default();
        j.tick(true, true);
        assert_eq!(j.tick(true, false), Some(0));
    }

    #[test]
    fn off_the_horse_the_bar_is_empty_and_nothing_is_sent() {
        let mut j = HorseJump::default();
        for _ in 0..6 {
            j.tick(true, true);
        }
        assert_eq!(j.size(), 5.0f32 * 0.1f32);
        // (dismounted with the key held: the bar is empty at once)
        assert_eq!(j.tick(false, true), None);
        assert_eq!(j.size(), 0.0);
        // (the key held since before the mount: the first riding tick sees no press, only a release or more holding)
        assert_eq!(j.tick(true, false), Some(0));
    }

    #[test]
    fn the_key_state_is_followed_off_the_horse_too() {
        let mut j = HorseJump::default();
        // pressed while walking, mounted while held: it counts as held
        j.tick(false, true);
        assert_eq!(j.tick(true, true), None);
        assert_eq!(j.size(), 0.1f32);
    }
}
