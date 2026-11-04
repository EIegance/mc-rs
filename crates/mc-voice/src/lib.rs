//! VOICE slice V1 (`docs/extensions/voice/PLAN.md`): the audio pipeline of proximity voice chat **without devices and without network**.
//! Everything here is plain data in, data out, so it is unit-tested and the CPU cost per 20 ms frame is measured by `voice_loopback`.
//!
//! - [`codec`]: Opus (48 kHz mono, 20 ms frames, VOIP, FEC, DTX) over `unsafe-libopus`.
//! - [`resample`], [`denoise`], [`agc`]: the capture chain from the device's samples to a clean 48 kHz frame.
//! - [`gate`]: push-to-talk / voice activation (the energy VAD with a hangover and the PTT release tail).
//! - [`capture`]: the whole transmit chain (`Capture`), one Opus packet per 20 ms while the gate is open.
//! - [`jitter`], [`stream`]: the receive side per speaker (ordered, adaptive buffer, FEC / concealment, then decoding).
//! - [`distance`], [`filter`], [`reverb`]: the distance model (conversational falloff plus the far "shout" tail with a low-pass and a light
//!   reverb send) and the cheap DSP it drives (one-pole low-pass, a small shared reverb).
//! - [`ring`]: the lock-free sample ring between the audio callbacks and the voice thread.
//! - [`synth`]: a speech-like test signal for the tests and the harness.
//! - V2, the network (`docs/extensions/voice/PLAN.md` section 2): [`wire`] (the AEAD datagram), [`control`] (the `MCRS|Voice` plugin channel), [`route`] (who hears
//!   whom), [`relay`] (the server's voice thread) and [`link`] (the client's UDP socket with the automatic TCP fallback).
//! - [`netsim`]: a seeded network simulator (loss, Gilbert-Elliott bursts, jitter, reorder, duplicates) for the tests and the loopback harness.
//!
//! Nothing in this crate records or stores audio.

// (the frames are a runtime-sized `Vec` slice everywhere; `as_chunks` would only change the spelling)
#![allow(clippy::chunks_exact_to_as_chunks)]

pub mod agc;
#[cfg(feature = "audio")]
pub mod capture;
#[cfg(feature = "audio")]
pub mod codec;
pub mod control;
#[cfg(feature = "audio")]
pub mod denoise;
pub mod distance;
pub mod filter;
pub mod gate;
pub mod group;
pub mod jitter;
pub mod link;
pub mod netsim;
pub mod relay;
pub mod resample;
pub mod reverb;
pub mod ring;
pub mod route;
#[cfg(feature = "audio")]
pub mod stream;
pub mod synth;
pub mod wire;

/// The codec's sample rate (the device side is resampled to it).
pub const SAMPLE_RATE: u32 = 48_000;
/// Samples of one Opus frame (20 ms at 48 kHz).
pub const FRAME_SAMPLES: usize = 960;
/// The length of a frame in milliseconds.
pub const FRAME_MS: u32 = 20;

/// dBFS of a linear amplitude (`-120` for silence).
pub fn to_db(amplitude: f32) -> f32 {
    if amplitude <= 1.0e-6 {
        -120.0
    } else {
        20.0 * amplitude.log10()
    }
}

/// The linear amplitude of a dB value.
pub fn from_db(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// The RMS level of `x` in dBFS.
pub fn rms_db(x: &[f32]) -> f32 {
    if x.is_empty() {
        return -120.0;
    }
    let s: f32 = x.iter().map(|v| v * v).sum();
    to_db((s / x.len() as f32).sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_conversions_round_trip() {
        assert!((to_db(1.0)).abs() < 1.0e-5);
        assert!((to_db(0.5) + 6.0206).abs() < 1.0e-3);
        assert!((from_db(-20.0) - 0.1).abs() < 1.0e-6);
        assert_eq!(to_db(0.0), -120.0);
        assert_eq!(rms_db(&[]), -120.0);
        assert!((rms_db(&[0.1; 100]) + 20.0).abs() < 1.0e-3);
    }
}
