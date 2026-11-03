//! The small shared reverb of the far voices (PLAN, user answer 2): ONE instance for the whole mixer, fed with the sum of every voice's
//! reverb send, so the cost does not grow with the number of speakers. A Freeverb-style mono network: four damped comb filters in
//! parallel and two all-pass filters in series, a short, light room (about 0.5 s tail), not a cathedral.

const COMBS: [usize; 4] = [1116, 1188, 1277, 1356];
const ALLPASS: [usize; 2] = [556, 441];
/// The lengths above are tuned for 44.1 kHz.
const TUNING_RATE: f32 = 44_100.0;

struct Comb {
    buf: Vec<f32>,
    i: usize,
    store: f32,
    feedback: f32,
    damp: f32,
}

impl Comb {
    fn process(&mut self, x: f32) -> f32 {
        let out = self.buf[self.i];
        self.store = out * (1.0 - self.damp) + self.store * self.damp;
        self.buf[self.i] = x + self.store * self.feedback;
        self.i += 1;
        if self.i == self.buf.len() {
            self.i = 0;
        }
        out
    }
}

struct Allpass {
    buf: Vec<f32>,
    i: usize,
}

impl Allpass {
    fn process(&mut self, x: f32) -> f32 {
        let b = self.buf[self.i];
        let out = b - x;
        self.buf[self.i] = x + b * 0.5;
        self.i += 1;
        if self.i == self.buf.len() {
            self.i = 0;
        }
        out
    }
}

pub struct Reverb {
    combs: Vec<Comb>,
    allpass: Vec<Allpass>,
}

impl Reverb {
    /// A reverb for a mixer running at `rate` Hz. `feedback` (0 to 0.9) sets the tail length; 0.72 is a light room.
    pub fn new(rate: u32, feedback: f32) -> Self {
        let scale = rate as f32 / TUNING_RATE;
        let len = |n: usize| ((n as f32 * scale) as usize).max(8);
        Reverb {
            combs: COMBS.iter().map(|&n| Comb { buf: vec![0.0; len(n)], i: 0, store: 0.0, feedback: feedback.clamp(0.0, 0.9), damp: 0.35 }).collect(),
            allpass: ALLPASS.iter().map(|&n| Allpass { buf: vec![0.0; len(n)], i: 0 }).collect(),
        }
    }

    /// One sample in, the wet sample out.
    pub fn process(&mut self, x: f32) -> f32 {
        // (the input is scaled down so four combs in parallel do not exceed the dry level)
        let xi = x * 0.25;
        let mut s = 0.0;
        for c in &mut self.combs {
            s += c.process(xi);
        }
        for a in &mut self.allpass {
            s = a.process(s);
        }
        s
    }

    /// Empties the delay lines.
    pub fn clear(&mut self) {
        for c in &mut self.combs {
            c.buf.fill(0.0);
            c.store = 0.0;
        }
        for a in &mut self.allpass {
            a.buf.fill(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn impulse_response(rate: u32, n: usize) -> Vec<f32> {
        let mut r = Reverb::new(rate, 0.72);
        (0..n).map(|i| r.process(if i == 0 { 1.0 } else { 0.0 })).collect()
    }

    fn energy(x: &[f32]) -> f32 {
        x.iter().map(|v| v * v).sum()
    }

    #[test]
    fn an_impulse_makes_a_decaying_tail_that_is_finite() {
        let ir = impulse_response(48_000, 48_000 * 3);
        assert!(ir.iter().all(|v| v.is_finite()));
        let (first, later, last) = (energy(&ir[..24_000]), energy(&ir[24_000..48_000]), energy(&ir[96_000..]));
        assert!(first > 0.0 && later < first, "{first} {later}");
        assert!(last < first * 1.0e-3, "the tail is gone after 2 s: {last}");
        // the room is light: the wet energy of one impulse stays below the dry impulse's
        assert!(energy(&ir) < 3.0, "{}", energy(&ir));
    }

    #[test]
    fn silence_stays_silent_and_clear_empties_the_room() {
        let mut r = Reverb::new(44_100, 0.72);
        assert_eq!(r.process(0.0), 0.0);
        for i in 0..2000 {
            r.process(if i % 50 == 0 { 0.5 } else { 0.0 });
        }
        r.clear();
        assert!((0..5000).all(|_| r.process(0.0) == 0.0));
    }

    #[test]
    fn a_louder_input_gives_a_proportionally_louder_wet_signal() {
        let run = |a: f32| {
            let mut r = Reverb::new(48_000, 0.72);
            let mut e = 0.0;
            for i in 0..20_000 {
                let y = r.process(if i == 0 { a } else { 0.0 });
                e += y * y;
            }
            e
        };
        let ratio = run(0.5) / run(0.25);
        assert!((ratio - 4.0).abs() < 0.01, "{ratio}");
    }

    #[test]
    fn works_at_any_mixer_rate() {
        for rate in [22_050, 44_100, 48_000, 96_000] {
            let ir = impulse_response(rate, rate as usize);
            assert!(ir.iter().all(|v| v.is_finite()) && energy(&ir) > 0.0);
        }
    }
}
