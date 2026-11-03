//! Automatic gain control (PLAN section 3): the level moves toward `-18 dBFS` with a fast attack (the gain falls in 10 ms when the voice is
//! too loud) and a slow release (it rises over 500 ms when the voice is quiet), never more than `+20 dB`, and never lifts silence.

use crate::{from_db, rms_db, FRAME_SAMPLES, SAMPLE_RATE};

pub const TARGET_DB: f32 = -18.0;
pub const MAX_GAIN_DB: f32 = 20.0;
pub const ATTACK_MS: f32 = 10.0;
pub const RELEASE_MS: f32 = 500.0;
/// Below this frame level the input is background and the gain holds (it does not climb to amplify the room).
pub const FLOOR_DB: f32 = -55.0;

pub struct Agc {
    gain_db: f32,
    attack: f32,
    release: f32,
}

impl Default for Agc {
    fn default() -> Self {
        Self::new()
    }
}

impl Agc {
    pub fn new() -> Self {
        let coef = |ms: f32| 1.0 - (-1.0 / (ms * 0.001 * SAMPLE_RATE as f32)).exp();
        Agc { gain_db: 0.0, attack: coef(ATTACK_MS), release: coef(RELEASE_MS) }
    }

    /// The gain now in dB.
    pub fn gain_db(&self) -> f32 {
        self.gain_db
    }

    /// Applies the gain to `frame` ([`FRAME_SAMPLES`] samples) in place.
    pub fn process(&mut self, frame: &mut [f32]) {
        debug_assert_eq!(frame.len(), FRAME_SAMPLES);
        let level = rms_db(frame);
        // the gain the frame asks for
        let wanted = if level < FLOOR_DB { self.gain_db.min(MAX_GAIN_DB) } else { (TARGET_DB - level).clamp(-MAX_GAIN_DB, MAX_GAIN_DB) };
        for s in frame.iter_mut() {
            let k = if wanted < self.gain_db { self.attack } else { self.release };
            self.gain_db += (wanted - self.gain_db) * k;
            *s = (*s * from_db(self.gain_db)).clamp(-1.0, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(level_db: f32, frames: usize, start: usize) -> Vec<f32> {
        let a = from_db(level_db) * std::f32::consts::SQRT_2;
        (start..start + frames * FRAME_SAMPLES).map(|i| (2.0 * std::f32::consts::PI * 300.0 * i as f32 / 48_000.0).sin() * a).collect()
    }

    fn run(agc: &mut Agc, x: &[f32]) -> Vec<f32> {
        let mut out = Vec::new();
        for f in x.chunks_exact(FRAME_SAMPLES) {
            let mut f = f.to_vec();
            agc.process(&mut f);
            out.extend(f);
        }
        out
    }

    #[test]
    fn a_quiet_voice_is_lifted_toward_the_target_slowly() {
        let mut agc = Agc::new();
        let out = run(&mut agc, &tone(-38.0, 150, 0));
        let at = |from: usize, frames: usize| rms_db(&out[from * FRAME_SAMPLES..(from + frames) * FRAME_SAMPLES]);
        // after 20 ms hardly lifted (release is 500 ms), after 3 s at the target
        assert!(at(0, 1) < -34.0, "{}", at(0, 1));
        assert!((at(140, 10) - TARGET_DB).abs() < 2.0, "{}", at(140, 10));
    }

    #[test]
    fn a_loud_voice_comes_down_fast_and_the_gain_is_capped() {
        let mut agc = Agc::new();
        run(&mut agc, &tone(-30.0, 200, 0));
        let g0 = agc.gain_db();
        assert!(g0 > 8.0 && g0 <= MAX_GAIN_DB);
        // a shout at -3 dBFS: within a few frames the output is back near the target (attack is 10 ms)
        let out = run(&mut agc, &tone(-3.0, 10, 0));
        assert!(rms_db(&out[5 * FRAME_SAMPLES..6 * FRAME_SAMPLES]) < -10.0, "{}", rms_db(&out[5 * FRAME_SAMPLES..6 * FRAME_SAMPLES]));
        // a very quiet voice never gets more than +20 dB
        let mut agc = Agc::new();
        run(&mut agc, &tone(-50.0, 400, 0));
        assert!(agc.gain_db() <= MAX_GAIN_DB + 1e-3);
    }

    #[test]
    fn silence_is_not_amplified() {
        let mut agc = Agc::new();
        let out = run(&mut agc, &vec![0.0005; FRAME_SAMPLES * 300]);
        assert_eq!(agc.gain_db(), 0.0);
        assert!(out.iter().all(|v| (*v - 0.0005).abs() < 1.0e-6));
    }
}
