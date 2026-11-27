//! When the voice thread keeps the microphone open (VOICE-MIC-PTT, F7 of voice-sound-audit-1127): a Bluetooth headset switches to its low-quality
//! hands-free profile as soon as an input stream is open, so with push-to-talk the microphone is open only while the key is held, plus a short hang time
//! (quick repeated presses do not reopen it). Open mic (voice activation) and the mic test keep it open as before. A pure state machine: the engine
//! passes the time, the mode and the key, and opens or closes the device by the answer.

use mc_voice::gate::Mode;
use std::time::{Duration, Instant};

/// How long the microphone stays open after the push-to-talk key is released.
pub(crate) const HANG: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub(crate) struct MicHold {
    /// Push-to-talk, key up: the microphone is wanted until this moment.
    hang_until: Option<Instant>,
    /// The last step wanted the microphone open without a key (open mic, mic test): leaving that for push-to-talk starts the hang time.
    was_always: bool,
    was_down: bool,
}

/// One step's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Hold {
    /// The microphone should be open now.
    pub open: bool,
    /// The key went down in this step: a closed microphone is opened at once (a failed open's backoff does not apply to a new press).
    pub pressed: bool,
}

impl MicHold {
    /// `key_down`: push-to-talk or whisper held (already false with a screen open or after a focus loss). `mic_test`: the Voice screen's mic test is on
    /// (it shows the level, so it keeps the microphone open in either mode).
    pub(crate) fn step(&mut self, mode: Mode, mic_test: bool, key_down: bool, now: Instant) -> Hold {
        let pressed = key_down && !self.was_down;
        let released = !key_down && self.was_down;
        self.was_down = key_down;
        let always = mode == Mode::Activation || mic_test;
        let open = if always || key_down {
            self.hang_until = None;
            true
        } else {
            if released || self.was_always {
                self.hang_until = Some(now + HANG);
            }
            let open = self.hang_until.is_some_and(|t| now < t);
            if !open {
                self.hang_until = None;
            }
            open
        };
        self.was_always = always;
        Hold { open, pressed }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    /// The answers for `(ms, mode, mic_test, key)` steps from one base time.
    fn run(steps: &[(u64, Mode, bool, bool)]) -> Vec<Hold> {
        let t0 = Instant::now();
        let mut h = MicHold::default();
        steps.iter().map(|&(ms, m, t, k)| h.step(m, t, k, t0 + MS * ms as u32)).collect()
    }

    fn opens(h: &[Hold]) -> Vec<bool> {
        h.iter().map(|x| x.open).collect()
    }

    use Mode::{Activation as Act, PushToTalk as Ptt};

    #[test]
    fn push_to_talk_starts_closed_opens_on_the_press_and_closes_after_the_hang_time() {
        let h = run(&[(0, Ptt, false, false), (100, Ptt, false, true), (900, Ptt, false, true), (1000, Ptt, false, false), (2499, Ptt, false, false), (2500, Ptt, false, false), (3000, Ptt, false, false)]);
        assert_eq!(opens(&h), [false, true, true, true, true, false, false]);
        assert_eq!(h.iter().map(|x| x.pressed).collect::<Vec<_>>(), [false, true, false, false, false, false, false]);
    }

    #[test]
    fn a_second_press_inside_the_hang_time_keeps_the_microphone_open_and_restarts_the_hang() {
        let h = run(&[(0, Ptt, false, true), (100, Ptt, false, false), (800, Ptt, false, true), (900, Ptt, false, false), (2300, Ptt, false, false), (2400, Ptt, false, false), (2500, Ptt, false, false)]);
        // released at 100 and 900: the second hang runs to 2400
        assert_eq!(opens(&h), [true, true, true, true, true, false, false]);
    }

    #[test]
    fn open_mic_keeps_the_microphone_open_whatever_the_key_screen_or_focus() {
        let h = run(&[(0, Act, false, false), (5_000, Act, false, false), (60_000, Act, false, true), (120_000, Act, false, false)]);
        assert!(h.iter().all(|x| x.open));
    }

    #[test]
    fn the_mic_test_keeps_it_open_in_push_to_talk_too() {
        let h = run(&[(0, Ptt, true, false), (10_000, Ptt, true, false)]);
        assert!(h.iter().all(|x| x.open));
    }

    #[test]
    fn switching_from_open_mic_to_push_to_talk_closes_after_the_hang_time_and_back_opens_at_once() {
        let h = run(&[(0, Act, false, false), (100, Ptt, false, false), (1599, Ptt, false, false), (1600, Ptt, false, false), (2000, Act, false, false)]);
        assert_eq!(opens(&h), [true, true, true, false, true]);
    }

    #[test]
    fn leaving_the_mic_test_in_push_to_talk_closes_after_the_hang_time() {
        let h = run(&[(0, Ptt, true, false), (50, Ptt, false, false), (1549, Ptt, false, false), (1550, Ptt, false, false)]);
        assert_eq!(opens(&h), [true, true, true, false]);
    }

    /// A focus loss, a screen opening or the hidden window clear the key (`voice::release_keys`, `keys_usable`): that is a release like any other.
    #[test]
    fn losing_the_key_by_a_focus_loss_closes_the_microphone_after_the_hang_time() {
        let h = run(&[(0, Ptt, false, true), (5_000, Ptt, false, true), (5_001, Ptt, false, false), (6_000, Ptt, false, false), (6_501, Ptt, false, false)]);
        assert_eq!(opens(&h), [true, true, true, true, false]);
    }
}
