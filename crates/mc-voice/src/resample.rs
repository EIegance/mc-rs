//! A streaming mono resampler (windowed sinc, a table of phases with linear interpolation between them) from the device's rate to 48 kHz.
//! Most devices run at 48 kHz: [`Resampler::new`] then passes the samples through untouched (no copy cost beyond the push).

use std::f64::consts::PI;

/// Zero crossings on each side of the sinc: 8 means 16 taps per output sample.
const HALF_TAPS: usize = 8;
/// Phases in the table.
const PHASES: usize = 128;

pub struct Resampler {
    /// Input samples consumed per output sample (`in_rate / out_rate`).
    step: f64,
    pass: bool,
    /// Taps per phase: `table[phase * TAPS ..][..TAPS]`, with one extra phase at the end for the interpolation.
    table: Vec<f32>,
    /// The input history: the not yet consumed samples (and `TAPS - 1` before them).
    buf: Vec<f32>,
    /// Position of the next output sample in `buf`, in input samples (fractional).
    pos: f64,
}

const TAPS: usize = 2 * HALF_TAPS;

fn blackman_harris(x: f64) -> f64 {
    // x in [0, 1] across the window
    let a = [0.35875, 0.48829, 0.14128, 0.01168];
    a[0] - a[1] * (2.0 * PI * x).cos() + a[2] * (4.0 * PI * x).cos() - a[3] * (6.0 * PI * x).cos()
}

impl Resampler {
    pub fn new(in_rate: u32, out_rate: u32) -> Self {
        let step = in_rate as f64 / out_rate as f64;
        let pass = in_rate == out_rate;
        // the cutoff follows the lower of the two rates (a decimation must filter below the new Nyquist)
        let cutoff = (1.0 / step).min(1.0) * 0.95;
        let mut table = vec![0.0f32; (PHASES + 1) * TAPS];
        if !pass {
            for p in 0..=PHASES {
                let frac = p as f64 / PHASES as f64;
                let mut sum = 0.0;
                for t in 0..TAPS {
                    // tap t sits at input offset (t - (HALF_TAPS - 1)) - frac relative to the output point
                    let d = t as f64 - (HALF_TAPS as f64 - 1.0) - frac;
                    let sinc = if d.abs() < 1.0e-9 { cutoff } else { (PI * d * cutoff).sin() / (PI * d) };
                    let w = blackman_harris((d + HALF_TAPS as f64) / (2.0 * HALF_TAPS as f64));
                    let v = sinc * w;
                    table[p * TAPS + t] = v as f32;
                    sum += v;
                }
                // unity gain at DC for every phase
                for t in 0..TAPS {
                    table[p * TAPS + t] = (table[p * TAPS + t] as f64 / sum) as f32;
                }
            }
        }
        Resampler { step, pass, table, buf: vec![0.0; HALF_TAPS - 1], pos: (HALF_TAPS - 1) as f64 }
    }

    /// Appends the resampled `input` to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.pass {
            out.extend_from_slice(input);
            return;
        }
        self.buf.extend_from_slice(input);
        // an output point at `pos` needs inputs pos-(HALF_TAPS-1) ..= pos+HALF_TAPS
        while self.pos + HALF_TAPS as f64 + 1.0 <= self.buf.len() as f64 {
            let i = self.pos.floor() as usize;
            let frac = self.pos - i as f64;
            let ph = frac * PHASES as f64;
            let p0 = ph.floor() as usize;
            let w = (ph - p0 as f64) as f32;
            let base = i + 1 - HALF_TAPS;
            let (a, b) = (&self.table[p0 * TAPS..(p0 + 1) * TAPS], &self.table[(p0 + 1) * TAPS..(p0 + 2) * TAPS]);
            let mut acc = 0.0f32;
            for t in 0..TAPS {
                acc += self.buf[base + t] * (a[t] + (b[t] - a[t]) * w);
            }
            out.push(acc);
            self.pos += self.step;
        }
        // drop what no later output needs
        let keep_from = (self.pos.floor() as usize).saturating_sub(HALF_TAPS - 1);
        if keep_from > 0 {
            self.buf.drain(..keep_from);
            self.pos -= keep_from as f64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, hz: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (2.0 * std::f32::consts::PI * hz * i as f32 / rate as f32).sin() * 0.5).collect()
    }

    fn amp(x: &[f32]) -> f32 {
        let s: f32 = x.iter().map(|v| v * v).sum();
        (s / x.len() as f32).sqrt() * std::f32::consts::SQRT_2
    }

    #[test]
    fn equal_rates_pass_through() {
        let mut r = Resampler::new(48_000, 48_000);
        let x = sine(48_000, 440.0, 100);
        let mut out = Vec::new();
        r.process(&x, &mut out);
        assert_eq!(out, x);
    }

    #[test]
    fn from_44100_to_48000_keeps_the_pitch_and_the_level() {
        let mut r = Resampler::new(44_100, 48_000);
        let x = sine(44_100, 1000.0, 44_100);
        let mut out = Vec::new();
        // fed in odd chunks, as a device callback does
        for c in x.chunks(441) {
            r.process(c, &mut out);
        }
        // one second in is about one second out
        assert!((out.len() as i64 - 48_000).abs() < 16, "{}", out.len());
        let mid = &out[2000..out.len() - 2000];
        assert!((amp(mid) - 0.5).abs() < 0.02, "{}", amp(mid));
        // the pitch: count zero crossings (1000 Hz = 2000 per second)
        let zc = mid.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32;
        let hz = zc / (mid.len() as f32 / 48_000.0);
        assert!((hz - 1000.0).abs() < 8.0, "{hz}");
    }

    #[test]
    fn downsampling_filters_what_the_new_rate_cannot_hold() {
        // 96 kHz to 48 kHz: a 40 kHz tone is far above the new Nyquist (24 kHz) and must be strongly attenuated, a 1 kHz tone is not
        let go = |hz| {
            let mut r = Resampler::new(96_000, 48_000);
            let mut out = Vec::new();
            r.process(&sine(96_000, hz, 96_000), &mut out);
            amp(&out[1000..out.len() - 1000])
        };
        assert!(go(1000.0) > 0.45);
        assert!(go(40_000.0) < 0.05, "{}", go(40_000.0));
    }

    #[test]
    fn from_16000_to_48000_upsamples_to_three_times_the_length() {
        let mut r = Resampler::new(16_000, 48_000);
        let mut out = Vec::new();
        r.process(&sine(16_000, 500.0, 1600), &mut out);
        assert!((out.len() as i64 - 4800).abs() < 40, "{}", out.len());
    }
}
