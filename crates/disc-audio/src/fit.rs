//! LATHE-VIDEO: making the encoded disc fit the server's byte limit. The Vorbis quality goes down step by step, then the sound is mixed down to mono, until the
//! file is small enough; the disc keeps the best step that fits. (The rate stays 44.1 kHz: the server accepts nothing else the lathe makes.)

use super::AudioError;

/// How a disc was encoded: the step of the ladder and what it means.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub quality: f32,
    pub mono: bool,
}

/// The qualities tried below the wanted one.
const LADDER: [f32; 6] = [0.4, 0.3, 0.2, 0.1, 0.0, -0.1];

/// The steps from the best to the smallest: the wanted quality first, lower qualities, then (for stereo sound) the same qualities in mono.
pub fn ladder(quality: f32, stereo: bool) -> Vec<Step> {
    let mut qs = vec![quality];
    qs.extend(LADDER.iter().copied().filter(|q| *q < quality - 1e-6));
    let mut steps: Vec<Step> = qs.iter().map(|q| Step { quality: *q, mono: false }).collect();
    if stereo {
        steps.extend(qs.iter().map(|q| Step { quality: *q, mono: true }));
    }
    steps
}

/// The result of [`fit_to_size`].
#[derive(Clone, Debug, PartialEq)]
pub struct Fitted {
    pub ogg: Vec<u8>,
    pub step: Step,
    /// The step is not the first one: the disc was made smaller to fit.
    pub compressed: bool,
}

/// Encodes with the best step of `steps` whose result is at most `max_bytes`. The sizes fall along the ladder, so after the first step (kept when it fits) and the
/// last (refused with its size when it does not) a binary search finds the first step that fits: a long sound needs a handful of encodes, not all of them.
/// `encode` makes the file of one step; `cancelled` is asked between encodes.
pub fn fit_to_size(steps: &[Step], max_bytes: usize, encode: &mut dyn FnMut(Step) -> Result<Vec<u8>, AudioError>, cancelled: &dyn Fn() -> bool) -> Result<Fitted, AudioError> {
    assert!(!steps.is_empty());
    let first = encode(steps[0])?;
    if first.len() <= max_bytes {
        return Ok(Fitted { ogg: first, step: steps[0], compressed: false });
    }
    let last = steps.len() - 1;
    if last == 0 {
        return Err(AudioError::TooBig(first.len()));
    }
    if cancelled() {
        return Err(AudioError::Cancelled);
    }
    let smallest = encode(steps[last])?;
    if smallest.len() > max_bytes {
        return Err(AudioError::TooBig(smallest.len()));
    }
    let (mut lo, mut hi, mut best) = (0usize, last, smallest);
    while hi - lo > 1 {
        if cancelled() {
            return Err(AudioError::Cancelled);
        }
        let mid = (lo + hi) / 2;
        let bytes = encode(steps[mid])?;
        if bytes.len() <= max_bytes {
            hi = mid;
            best = bytes;
        } else {
            lo = mid;
        }
    }
    Ok(Fitted { ogg: best, step: steps[hi], compressed: true })
}

/// The mono mix of planar channels (the average).
pub fn to_mono(chans: &[Vec<f32>]) -> Vec<Vec<f32>> {
    if chans.len() <= 1 {
        return chans.to_vec();
    }
    let n = chans.len() as f32;
    let frames = chans[0].len();
    vec![(0..frames).map(|i| chans.iter().map(|c| c[i]).sum::<f32>() / n).collect()]
}

/// "Compressed to fit" with what was done, for the screen.
pub fn describe(step: Step) -> String {
    if step.mono {
        "Compressed to fit (mono)".into()
    } else {
        "Compressed to fit".into()
    }
}
