//! Noise suppression: RNNoise (the pure-Rust port `nnnoiseless`) over a 20 ms frame (two 480-sample blocks). It also reports the
//! probability that the frame holds speech, which the gate can use beside the level.

use crate::FRAME_SAMPLES;
use nnnoiseless::DenoiseState;

const BLOCK: usize = DenoiseState::FRAME_SIZE;

pub struct Denoiser {
    st: Box<DenoiseState<'static>>,
    /// Frames processed since the state was cold (the first output is a fade-in artefact and is replaced by the input).
    warm: u32,
}

impl Default for Denoiser {
    fn default() -> Self {
        Self::new()
    }
}

impl Denoiser {
    pub fn new() -> Self {
        Denoiser { st: DenoiseState::new(), warm: 0 }
    }

    /// Whether the next frame's output can be trusted (the state saw at least one frame).
    pub fn is_warm(&self) -> bool {
        self.warm > 0
    }

    /// Cleans `frame` ([`FRAME_SAMPLES`] samples in `-1..1`) in place and returns the speech probability (0 to 1) of the frame.
    pub fn process(&mut self, frame: &mut [f32]) -> f32 {
        assert_eq!(frame.len(), FRAME_SAMPLES);
        debug_assert_eq!(FRAME_SAMPLES % BLOCK, 0);
        let mut inp = [0.0f32; BLOCK];
        let mut out = [0.0f32; BLOCK];
        let mut prob = 0.0;
        let blocks = FRAME_SAMPLES / BLOCK;
        for b in 0..blocks {
            let part = &mut frame[b * BLOCK..(b + 1) * BLOCK];
            // RNNoise works on 16 bit scaled floats
            for (d, s) in inp.iter_mut().zip(part.iter()) {
                *d = s * 32768.0;
            }
            prob += self.st.process_frame(&mut out, &inp);
            if self.warm == 0 && b == 0 {
                // (the very first block is a fade-in artefact: keep the input for it)
                continue;
            }
            for (d, s) in part.iter_mut().zip(out.iter()) {
                *d = (s / 32768.0).clamp(-1.0, 1.0);
            }
        }
        self.warm = self.warm.saturating_add(1);
        prob / blocks as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{rms_db, synth};

    /// A cheap deterministic noise (xorshift), uniform in -1..1.
    fn noise(n: usize, seed: u32, amp: f32) -> Vec<f32> {
        let mut x = seed;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x as f32 / u32::MAX as f32 * 2.0 - 1.0) * amp
            })
            .collect()
    }

    #[test]
    fn steady_noise_is_suppressed_and_speech_like_sound_is_kept_louder() {
        let mut d = Denoiser::new();
        let n = noise(FRAME_SAMPLES * 100, 1234, 0.05);
        let mut residual = 0.0;
        for (i, f) in n.chunks_exact(FRAME_SAMPLES).enumerate() {
            let mut f = f.to_vec();
            d.process(&mut f);
            if i >= 60 {
                residual = rms_db(&f);
            }
        }
        // white noise at about -31 dBFS rms is brought well down
        assert!(residual < rms_db(&n) - 10.0, "{residual} vs {}", rms_db(&n));

        // a voiced signal over the same noise: the output keeps most of the voice
        let mut d = Denoiser::new();
        let voice = synth::voice(0, FRAME_SAMPLES * 100, 1.0);
        let mixed: Vec<f32> = voice.iter().zip(n.iter()).map(|(v, n)| v + n).collect();
        let mut last = 0.0;
        for (i, f) in mixed.chunks_exact(FRAME_SAMPLES).enumerate() {
            let mut f = f.to_vec();
            d.process(&mut f);
            if i >= 60 {
                last = rms_db(&f);
            }
        }
        assert!(last > -45.0, "the voice is not wiped out: {last}");
        assert!(last > residual + 8.0, "voice {last} dB over residual noise {residual} dB");
    }

    #[test]
    fn the_first_frame_is_passed_through_and_nothing_is_nan() {
        let mut d = Denoiser::new();
        assert!(!d.is_warm());
        let src = synth::voice(0, FRAME_SAMPLES, 1.0);
        let mut f = src.clone();
        let p = d.process(&mut f);
        assert!(d.is_warm() && (0.0..=1.0).contains(&p));
        assert_eq!(&f[..480], &src[..480]);
        assert!(f.iter().all(|v| v.is_finite()));
    }
}
