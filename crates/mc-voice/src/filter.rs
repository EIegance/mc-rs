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

/// A DC-blocking high-pass (`y = x - x1 + R y1`, about 38 Hz at 48 kHz): a microphone with an offset would otherwise start a talk spurt with a
/// step. It starts from the first sample it sees, so the offset does not ring in at the start.
#[derive(Clone, Copy, Debug, Default)]
pub struct DcBlock {
    x1: f32,
    y1: f32,
    started: bool,
}

const DC_R: f32 = 0.995;

impl DcBlock {
    pub fn new() -> Self {
        DcBlock::default()
    }

    pub fn process(&mut self, x: f32) -> f32 {
        if !self.started {
            self.started = true;
            self.x1 = x;
        }
        let y = x - self.x1 + DC_R * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }

    pub fn reset(&mut self) {
        *self = DcBlock::default();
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
    fn the_dc_blocker_removes_an_offset_without_a_step_and_keeps_the_voice() {
        let mut d = DcBlock::new();
        let sig: Vec<f32> = (0..9600).map(|i| 0.3 + 0.2 * (2.0 * std::f32::consts::PI * 300.0 * i as f32 / 48_000.0).sin()).collect();
        let out: Vec<f32> = sig.iter().map(|x| d.process(*x)).collect();
        assert!(out[0].abs() < 0.01, "no step at the start: {}", out[0]);
        let mean: f32 = out[4800..].iter().sum::<f32>() / 4800.0;
        assert!(mean.abs() < 0.002, "{mean}");
        let peak = out[4800..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.2).abs() < 0.02, "the tone passes: {peak}");
    }

    #[test]
    fn a_cutoff_near_nyquist_is_a_bypass() {
        assert_eq!(coefficient(22_000.0, 48_000.0), 1.0);
        let mut f = OnePole::new();
        assert_eq!(f.process(0.7, 1.0), 0.7);
    }
}
