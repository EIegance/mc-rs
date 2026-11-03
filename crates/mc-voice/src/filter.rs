//! The only per-voice filter of the distance effect: a one-pole low-pass (6 dB per octave, two multiplies a sample). It is cheap enough
//! for every far voice on a weak machine; the coefficient follows the distance (see [`crate::distance`]).

/// The one-pole coefficient `a` for a cutoff in Hz at `rate`: `y += a * (x - y)`. `a = 1` passes everything.
pub fn coefficient(cutoff_hz: f32, rate: f32) -> f32 {
    if cutoff_hz >= rate * 0.45 {
        return 1.0;
    }
    1.0 - (-2.0 * std::f32::consts::PI * cutoff_hz.max(1.0) / rate).exp()
}

/// The magnitude of the one-pole's response at `freq_hz` (for tests and the Voice screen's graph).
pub fn response(cutoff_hz: f32, freq_hz: f32, rate: f32) -> f32 {
    let a = coefficient(cutoff_hz, rate);
    // H(z) = a / (1 - (1 - a) z^-1)
    let w = 2.0 * std::f32::consts::PI * freq_hz / rate;
    let (re, im) = (1.0 - (1.0 - a) * w.cos(), (1.0 - a) * w.sin());
    a / (re * re + im * im).sqrt()
}

/// A one-pole low-pass.
#[derive(Clone, Copy, Debug, Default)]
pub struct OnePole {
    y: f32,
}

impl OnePole {
    pub fn new() -> Self {
        OnePole { y: 0.0 }
    }

    pub fn process(&mut self, x: f32, a: f32) -> f32 {
        self.y += a * (x - self.y);
        self.y
    }

    pub fn reset(&mut self) {
        self.y = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gain_at(cutoff: f32, hz: f32) -> f32 {
        let rate = 48_000.0;
        let a = coefficient(cutoff, rate);
        let mut f = OnePole::new();
        let n = 48_000;
        let mut peak = 0.0f32;
        for i in 0..n {
            let y = f.process((2.0 * std::f32::consts::PI * hz * i as f32 / rate).sin(), a);
            if i > n / 2 {
                peak = peak.max(y.abs());
            }
        }
        peak
    }

    #[test]
    fn the_cutoff_is_three_decibels_down_and_dc_passes() {
        let r = response(2000.0, 2000.0, 48_000.0);
        assert!((r - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.03, "{r}");
        assert!((response(2000.0, 20.0, 48_000.0) - 1.0).abs() < 0.01);
        // an octave above the cutoff: about -7 dB
        let o = response(2000.0, 4000.0, 48_000.0);
        assert!(o > 0.4 && o < 0.5, "{o}");
    }

    #[test]
    fn the_running_filter_matches_the_response() {
        for (fc, hz) in [(1000.0, 300.0), (1000.0, 1000.0), (1000.0, 8000.0), (4000.0, 6000.0)] {
            let want = response(fc, hz, 48_000.0);
            let got = gain_at(fc, hz);
            assert!((got - want).abs() < 0.03, "fc {fc} hz {hz}: {got} vs {want}");
        }
    }

    #[test]
    fn a_cutoff_near_nyquist_is_a_bypass() {
        assert_eq!(coefficient(22_000.0, 48_000.0), 1.0);
        let mut f = OnePole::new();
        assert_eq!(f.process(0.7, 1.0), 0.7);
    }
}
