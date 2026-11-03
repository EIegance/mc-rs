//! The transmit gate: push-to-talk (hold the key; the gate stays open for a short tail after the key is released so the last syllable is not
//! clipped) or voice activation (an energy VAD with a hangover, optionally AND the RNNoise speech probability). One call per 20 ms frame.

use crate::FRAME_MS;

/// How the microphone is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    PushToTalk,
    Activation,
}

impl Mode {
    /// The settings word (`ptt` / `activation`).
    pub fn parse(word: &str) -> Option<Mode> {
        match word {
            "ptt" => Some(Mode::PushToTalk),
            "activation" => Some(Mode::Activation),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GateConfig {
    pub mode: Mode,
    /// Activation threshold in dBFS (frame RMS), `-80..0`.
    pub activation_db: f32,
    /// Voice activation stays open this long after the last frame above the threshold (ms).
    pub hangover_ms: u32,
    /// Push-to-talk stays open this long after the key is released (ms).
    pub release_ms: u32,
    /// Activation also needs the RNNoise speech probability to reach `prob_threshold` (when the frame has one).
    pub use_prob: bool,
    pub prob_threshold: f32,
}

impl Default for GateConfig {
    fn default() -> Self {
        GateConfig { mode: Mode::PushToTalk, activation_db: -50.0, hangover_ms: 300, release_ms: 100, use_prob: true, prob_threshold: 0.5 }
    }
}

/// What one frame brings to the gate.
#[derive(Clone, Copy, Debug)]
pub struct GateInput {
    /// The push-to-talk key is down.
    pub key_down: bool,
    /// The player muted the microphone (or voice is off): nothing is sent whatever the mode.
    pub muted: bool,
    /// The frame's RMS level in dBFS.
    pub level_db: f32,
    /// The speech probability of RNNoise, when it ran.
    pub speech_prob: Option<f32>,
}

/// What the gate did with this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateEvent {
    /// Closed, nothing to send.
    Closed,
    /// Opened with this frame.
    Start,
    /// Open: send this frame.
    Open,
    /// Closed with this frame: the frame is the last one of the talk spurt (it is still sent, flagged as the end).
    End,
}

impl GateEvent {
    /// Whether the frame is sent.
    pub fn sends(self) -> bool {
        !matches!(self, GateEvent::Closed)
    }
}

pub struct Gate {
    cfg: GateConfig,
    open: bool,
    /// Milliseconds left of the tail (PTT) or hangover (activation).
    left_ms: u32,
}

impl Gate {
    pub fn new(cfg: GateConfig) -> Self {
        Gate { cfg, open: false, left_ms: 0 }
    }

    pub fn config(&self) -> GateConfig {
        self.cfg
    }

    pub fn set_config(&mut self, cfg: GateConfig) {
        if cfg.mode != self.cfg.mode {
            self.open = false;
            self.left_ms = 0;
        }
        self.cfg = cfg;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether the gate is open or about to open this frame because of the key (so the caller can warm the denoiser up before the first frame).
    pub fn key_wants_open(&self, key_down: bool) -> bool {
        self.cfg.mode == Mode::PushToTalk && key_down
    }

    pub fn update(&mut self, i: GateInput) -> GateEvent {
        if i.muted {
            let was = self.open;
            self.open = false;
            self.left_ms = 0;
            return if was { GateEvent::End } else { GateEvent::Closed };
        }
        let active = match self.cfg.mode {
            Mode::PushToTalk => i.key_down,
            Mode::Activation => i.level_db >= self.cfg.activation_db && (!self.cfg.use_prob || i.speech_prob.is_none_or(|p| p >= self.cfg.prob_threshold)),
        };
        let tail = match self.cfg.mode {
            Mode::PushToTalk => self.cfg.release_ms,
            Mode::Activation => self.cfg.hangover_ms,
        };
        if active {
            self.left_ms = tail;
            if self.open {
                GateEvent::Open
            } else {
                self.open = true;
                GateEvent::Start
            }
        } else if self.open {
            if self.left_ms > FRAME_MS {
                self.left_ms -= FRAME_MS;
                GateEvent::Open
            } else {
                self.left_ms = 0;
                self.open = false;
                GateEvent::End
            }
        } else {
            GateEvent::Closed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(key: bool, level: f32) -> GateInput {
        GateInput { key_down: key, muted: false, level_db: level, speech_prob: None }
    }

    fn ptt(release_ms: u32) -> Gate {
        Gate::new(GateConfig { mode: Mode::PushToTalk, release_ms, ..GateConfig::default() })
    }

    #[test]
    fn push_to_talk_opens_with_the_key_and_closes_after_the_tail() {
        let mut g = ptt(100);
        assert_eq!(g.update(frame(false, -20.0)), GateEvent::Closed, "loud room, key up: closed");
        assert_eq!(g.update(frame(true, -90.0)), GateEvent::Start, "the key opens it even in silence");
        assert_eq!(g.update(frame(true, -90.0)), GateEvent::Open);
        // released: 100 ms tail = 4 more frames sent (5 frames of 20 ms, the last is the End)
        let evs: Vec<_> = (0..6).map(|_| g.update(frame(false, -90.0))).collect();
        assert_eq!(evs, [GateEvent::Open, GateEvent::Open, GateEvent::Open, GateEvent::Open, GateEvent::End, GateEvent::Closed]);
        assert!(!g.is_open());
    }

    #[test]
    fn a_tap_shorter_than_the_tail_is_one_talk_spurt() {
        let mut g = ptt(100);
        assert_eq!(g.update(frame(true, -90.0)), GateEvent::Start);
        assert_eq!(g.update(frame(false, -90.0)), GateEvent::Open);
        // pressed again inside the tail: it never closed
        assert_eq!(g.update(frame(true, -90.0)), GateEvent::Open);
    }

    #[test]
    fn a_zero_tail_closes_on_the_frame_after_the_release() {
        let mut g = ptt(0);
        assert_eq!(g.update(frame(true, -90.0)), GateEvent::Start);
        assert_eq!(g.update(frame(false, -90.0)), GateEvent::End);
        assert_eq!(g.update(frame(false, -90.0)), GateEvent::Closed);
    }

    #[test]
    fn mute_closes_at_once_in_both_modes() {
        let mut g = ptt(300);
        g.update(frame(true, -90.0));
        let mut m = frame(true, -10.0);
        m.muted = true;
        assert_eq!(g.update(m), GateEvent::End);
        assert_eq!(g.update(m), GateEvent::Closed);
        let mut a = Gate::new(GateConfig { mode: Mode::Activation, ..GateConfig::default() });
        assert_eq!(a.update(frame(false, -20.0)), GateEvent::Start);
        assert_eq!(a.update(m), GateEvent::End);
    }

    #[test]
    fn activation_follows_the_threshold_with_a_hangover() {
        let mut g = Gate::new(GateConfig { mode: Mode::Activation, activation_db: -40.0, hangover_ms: 100, ..GateConfig::default() });
        assert_eq!(g.update(frame(true, -50.0)), GateEvent::Closed, "the key does nothing in activation mode");
        assert_eq!(g.update(frame(false, -30.0)), GateEvent::Start);
        assert_eq!(g.update(frame(false, -30.0)), GateEvent::Open);
        // quiet again: 4 hangover frames then End
        let evs: Vec<_> = (0..6).map(|_| g.update(frame(false, -60.0))).collect();
        assert_eq!(evs, [GateEvent::Open, GateEvent::Open, GateEvent::Open, GateEvent::Open, GateEvent::End, GateEvent::Closed]);
        // a loud frame inside the hangover renews it
        let mut g = Gate::new(GateConfig { mode: Mode::Activation, activation_db: -40.0, hangover_ms: 100, ..GateConfig::default() });
        g.update(frame(false, -30.0));
        for _ in 0..3 {
            g.update(frame(false, -60.0));
        }
        assert_eq!(g.update(frame(false, -30.0)), GateEvent::Open);
        for _ in 0..4 {
            assert_eq!(g.update(frame(false, -60.0)), GateEvent::Open);
        }
        assert_eq!(g.update(frame(false, -60.0)), GateEvent::End);
    }

    #[test]
    fn activation_can_require_the_speech_probability() {
        let mut g = Gate::new(GateConfig { mode: Mode::Activation, activation_db: -50.0, hangover_ms: 0, ..GateConfig::default() });
        let mut f = frame(false, -30.0);
        f.speech_prob = Some(0.1);
        assert_eq!(g.update(f), GateEvent::Closed, "loud but not speech (a door slam)");
        f.speech_prob = Some(0.9);
        assert_eq!(g.update(f), GateEvent::Start);
        f.speech_prob = None;
        assert_eq!(g.update(f), GateEvent::Open, "no probability available: the level decides");
        let mut g = Gate::new(GateConfig { mode: Mode::Activation, use_prob: false, ..GateConfig::default() });
        let mut f = frame(false, -30.0);
        f.speech_prob = Some(0.0);
        assert_eq!(g.update(f), GateEvent::Start);
    }

    #[test]
    fn switching_the_mode_closes_the_gate() {
        let mut g = ptt(100);
        g.update(frame(true, -90.0));
        assert!(g.is_open());
        g.set_config(GateConfig { mode: Mode::Activation, ..g.config() });
        assert!(!g.is_open());
        assert_eq!(Mode::parse("ptt"), Some(Mode::PushToTalk));
        assert_eq!(Mode::parse("activation"), Some(Mode::Activation));
        assert_eq!(Mode::parse("loud"), None);
    }
}
