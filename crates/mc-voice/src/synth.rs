//! A speech-like test signal: a 180 Hz voiced tone with harmonics and a syllable-rate amplitude wobble, in talk spurts with pauses. It is
//! what the unit tests and `voice_loopback` use when no WAV file is given.

/// `n` samples of the voiced tone from sample `start`, at amplitude `level` (1.0 is about -8 dBFS peak).
pub fn voice(start: usize, n: usize, level: f32) -> Vec<f32> {
    (start..start + n)
        .map(|i| {
            let t = i as f32 / 48_000.0;
            let env = 0.6 + 0.4 * (2.0 * std::f32::consts::PI * 3.0 * t).sin();
            let mut s = 0.0;
            for (k, a) in [(1.0, 1.0), (2.0, 0.5), (3.0, 0.3), (5.0, 0.15)] {
                s += a * (2.0 * std::f32::consts::PI * 180.0 * k * t).sin();
            }
            s * env * level * 0.4
        })
        .collect()
}

/// `frames` frames of 20 ms of talk spurts (1.2 s on, 0.4 s off) as `(samples, key_down per frame)`.
pub fn speech(frames: usize) -> (Vec<f32>, Vec<bool>) {
    let v = voice(0, frames * crate::FRAME_SAMPLES, 1.0);
    let key: Vec<bool> = (0..frames).map(|f| (f % 80) < 60).collect();
    let samples = v.iter().enumerate().map(|(i, s)| if key[i / crate::FRAME_SAMPLES] { *s } else { 0.0 }).collect();
    (samples, key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signal_is_loud_enough_and_the_pauses_are_silent() {
        let (x, key) = speech(160);
        assert_eq!(x.len(), 160 * crate::FRAME_SAMPLES);
        assert_eq!(key.iter().filter(|k| **k).count(), 120);
        assert!(crate::rms_db(&x[..960 * 10]) > -20.0);
        assert!(x[960 * 70..960 * 78].iter().all(|v| *v == 0.0));
        assert!(x.iter().all(|v| v.abs() < 1.0));
    }
}
