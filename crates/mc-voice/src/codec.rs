//! Opus for voice: 48 kHz mono, 20 ms frames, `VOIP` mode, in-band FEC on, DTX off (PLAN section 3; see the decoder for why). A thin safe wrapper over
//! `unsafe-libopus` (libopus 1.3.1 transpiled to Rust, so no C toolchain is needed on any platform).

use crate::{FRAME_SAMPLES, SAMPLE_RATE};
#[allow(clippy::unsafe_removed_from_name)]
use unsafe_libopus as opus;

/// The largest packet the wrapper will produce (a 48 kbit/s frame is 120 bytes; libopus caps a packet at 1275).
pub const MAX_PACKET: usize = 400;

/// An Opus error code (the negative number libopus returned).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodecError(pub i32);

impl std::fmt::Display for CodecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "opus error {}", self.0)
    }
}

impl std::error::Error for CodecError {}

/// The Opus encoder of the microphone.
pub struct VoiceEncoder {
    st: *mut opus::OpusEncoder,
    bitrate: i32,
}

// The state is owned by this value alone and libopus keeps no thread-local data.
unsafe impl Send for VoiceEncoder {}

impl VoiceEncoder {
    /// An encoder at `bitrate` bit/s (16 000 to 64 000 makes sense for voice).
    pub fn new(bitrate: i32) -> Result<Self, CodecError> {
        let mut err = 0i32;
        let st = unsafe { opus::opus_encoder_create(SAMPLE_RATE as i32, 1, opus::OPUS_APPLICATION_VOIP, &mut err) };
        if err != opus::OPUS_OK || st.is_null() {
            return Err(CodecError(err));
        }
        let mut e = VoiceEncoder { st, bitrate };
        unsafe {
            opus::opus_encoder_ctl!(e.st, opus::OPUS_SET_SIGNAL_REQUEST, opus::OPUS_SIGNAL_VOICE);
            opus::opus_encoder_ctl!(e.st, opus::OPUS_SET_VBR_REQUEST, 1);
            opus::opus_encoder_ctl!(e.st, opus::OPUS_SET_INBAND_FEC_REQUEST, 1);
            // (FEC only spends bits when the encoder expects loss: 10 % is the usual internet guess)
            opus::opus_encoder_ctl!(e.st, opus::OPUS_SET_PACKET_LOSS_PERC_REQUEST, 10);
            // (DTX off, user 2026-11-05: with it on a silent microphone makes 1-byte packets after 200 ms, which this libopus decodes to full-scale
            // noise - the "pop with nothing said". Silence costs about 3 kbit/s as ordinary packets; the decoder also copes with old senders' DTX)
            opus::opus_encoder_ctl!(e.st, opus::OPUS_SET_DTX_REQUEST, 0);
            // (a lower complexity keeps the weak client light; voice does not gain much above 5)
            opus::opus_encoder_ctl!(e.st, opus::OPUS_SET_COMPLEXITY_REQUEST, 5);
        }
        e.set_bitrate(bitrate)?;
        Ok(e)
    }

    /// DTX on or off (off is the default; senders of older builds had it on - for the tests of the receiving side).
    #[cfg(test)]
    pub fn set_dtx(&mut self, on: bool) {
        unsafe { opus::opus_encoder_ctl!(self.st, opus::OPUS_SET_DTX_REQUEST, on as i32) };
    }

    /// Changes the target bitrate (bit/s) on the fly.
    pub fn set_bitrate(&mut self, bitrate: i32) -> Result<(), CodecError> {
        let r = unsafe { opus::opus_encoder_ctl!(self.st, opus::OPUS_SET_BITRATE_REQUEST, bitrate.clamp(6_000, 128_000)) };
        if r == opus::OPUS_OK {
            self.bitrate = bitrate;
            Ok(())
        } else {
            Err(CodecError(r))
        }
    }

    /// Forgets the signal so far (a new encoder at the same bitrate): the frame after a gap in the stream must not overlap with the frame
    /// before it, or the receiver hears the old tail against the new start as a click.
    pub fn reset(&mut self) -> Result<(), CodecError> {
        *self = VoiceEncoder::new(self.bitrate)?;
        Ok(())
    }

    /// Encodes one frame of [`FRAME_SAMPLES`] samples into `out` and returns the packet length.
    pub fn encode(&mut self, pcm: &[f32], out: &mut [u8]) -> Result<usize, CodecError> {
        assert_eq!(pcm.len(), FRAME_SAMPLES, "an Opus frame is 20 ms");
        let n = unsafe { opus::opus_encode_float(self.st, pcm.as_ptr(), FRAME_SAMPLES as i32, out.as_mut_ptr(), out.len().min(MAX_PACKET) as i32) };
        if n < 0 {
            Err(CodecError(n))
        } else {
            Ok(n as usize)
        }
    }

    /// Encodes into a fresh vector.
    pub fn encode_vec(&mut self, pcm: &[f32]) -> Result<Vec<u8>, CodecError> {
        let mut buf = [0u8; MAX_PACKET];
        let n = self.encode(pcm, &mut buf)?;
        Ok(buf[..n].to_vec())
    }
}

impl Drop for VoiceEncoder {
    fn drop(&mut self) {
        unsafe { opus::opus_encoder_destroy(self.st) }
    }
}

/// What a decode call should do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decode<'a> {
    /// The packet of this frame.
    Packet(&'a [u8]),
    /// The packet of this frame is lost and the NEXT packet is here: recover it from the in-band FEC data of `next` (when `next` carries
    /// none, libopus conceals the frame instead).
    Fec(&'a [u8]),
    /// The packet is lost and nothing follows yet: packet loss concealment from the decoder's state.
    Conceal,
}

/// The Opus decoder of one speaker.
pub struct VoiceDecoder {
    st: *mut opus::OpusDecoder,
    /// The frames before were silence we made up (a DTX keep-alive or a concealed frame): the next real packet starts a clean decoder.
    gap: bool,
}

unsafe impl Send for VoiceDecoder {}

impl VoiceDecoder {
    pub fn new() -> Result<Self, CodecError> {
        let mut err = 0i32;
        let st = unsafe { opus::opus_decoder_create(SAMPLE_RATE as i32, 1, &mut err) };
        if err != opus::OPUS_OK || st.is_null() {
            return Err(CodecError(err));
        }
        Ok(VoiceDecoder { st, gap: false })
    }

    /// Forgets the speaker so far (a new decoder): the first frame of a talk spurt must not be decoded against the end of the last one.
    pub fn reset(&mut self) -> Result<(), CodecError> {
        *self = VoiceDecoder::new()?;
        Ok(())
    }

    /// Decodes (or recovers, or conceals) one frame into `out` ([`FRAME_SAMPLES`] samples).
    ///
    /// **libopus' own concealment is not used**: in this build a DTX keep-alive (a 1-byte packet) and a lost frame (`Conceal`, or `Fec` of a packet without
    /// FEC data) come out as full-scale constant output (measured: every sample 1.0), a loud pop and a buzz. Those frames are silence here, and the
    /// first real packet after them starts a fresh decoder (the silence before it is what the encoder's memory holds too). A decoded frame that is
    /// all full scale is silence as well, whatever made it.
    pub fn decode(&mut self, what: Decode<'_>, out: &mut [f32]) -> Result<(), CodecError> {
        assert_eq!(out.len(), FRAME_SAMPLES);
        match what {
            Decode::Packet(p) if is_dtx(p) => {
                out.fill(0.0);
                self.gap = true;
                return Ok(());
            }
            Decode::Conceal => {
                out.fill(0.0);
                self.gap = true;
                return Ok(());
            }
            Decode::Fec(_) if self.gap => {
                out.fill(0.0);
                return Ok(());
            }
            Decode::Packet(_) if self.gap => {
                *self = VoiceDecoder::new()?;
            }
            _ => {}
        }
        let r = self.decode_raw(what, out);
        if out.iter().all(|v| v.abs() >= 0.99) {
            out.fill(0.0);
            self.gap = true;
        }
        r
    }

    fn decode_raw(&mut self, what: Decode<'_>, out: &mut [f32]) -> Result<(), CodecError> {
        let (ptr, len, fec) = match what {
            Decode::Packet(p) => (p.as_ptr(), p.len() as i32, 0),
            Decode::Fec(p) => (p.as_ptr(), p.len() as i32, 1),
            Decode::Conceal => (std::ptr::null(), 0, 0),
        };
        let n = unsafe { opus::opus_decode_float(self.st, ptr, len, out.as_mut_ptr(), FRAME_SAMPLES as i32, fec) };
        if n < 0 {
            out.fill(0.0);
            Err(CodecError(n))
        } else if n as usize != FRAME_SAMPLES {
            out[n as usize..].fill(0.0);
            Ok(())
        } else {
            Ok(())
        }
    }
}

impl Drop for VoiceDecoder {
    fn drop(&mut self) {
        unsafe { opus::opus_decoder_destroy(self.st) }
    }
}

/// Whether a packet is a DTX keep-alive (the encoder sends 1 or 2 bytes when the input is silent).
pub fn is_dtx(packet: &[u8]) -> bool {
    packet.len() <= 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{rms_db, FRAME_SAMPLES};

    /// A talk spurt starts with a new encoder and a new decoder (a key press, on the voice thread): measure what that costs.
    #[test]
    fn making_a_codec_at_the_start_of_a_spurt_is_cheap() {
        let mut worst = std::time::Duration::ZERO;
        let mut total = std::time::Duration::ZERO;
        for _ in 0..30 {
            let t = std::time::Instant::now();
            let mut e = VoiceEncoder::new(24_000).unwrap();
            let mut d = VoiceDecoder::new().unwrap();
            e.reset().unwrap();
            d.reset().unwrap();
            let dt = t.elapsed();
            total += dt;
            worst = worst.max(dt);
        }
        eprintln!("[codec-cost] new encoder + new decoder + reset both: average {:?}, worst {:?}", total / 30, worst);
        assert!(worst < std::time::Duration::from_millis(50), "{worst:?}");
    }

    /// The cross-correlation based SNR of a decoded signal against the input, searching a small lag window (Opus has a look-ahead delay).
    fn best_corr(a: &[f32], b: &[f32]) -> f32 {
        let mut best = 0.0f32;
        for lag in 0..400usize {
            if a.len() <= lag {
                break;
            }
            let (mut ab, mut aa, mut bb) = (0.0f64, 0.0f64, 0.0f64);
            for i in 0..a.len() - lag {
                let (x, y) = (a[i] as f64, b[i + lag] as f64);
                ab += x * y;
                aa += x * x;
                bb += y * y;
            }
            let c = (ab / (aa.sqrt() * bb.sqrt() + 1e-12)) as f32;
            if c > best {
                best = c;
            }
        }
        best
    }

    #[test]
    fn a_voice_signal_survives_an_encode_decode_round_trip() {
        let mut enc = VoiceEncoder::new(24_000).unwrap();
        let mut dec = VoiceDecoder::new().unwrap();
        let sig = crate::synth::voice(0, FRAME_SAMPLES * 50, 1.0);
        let mut out = Vec::new();
        let mut bytes = 0;
        for f in sig.chunks_exact(FRAME_SAMPLES) {
            let p = enc.encode_vec(f).unwrap();
            assert!(!p.is_empty() && p.len() < MAX_PACKET);
            bytes += p.len();
            let mut pcm = [0.0; FRAME_SAMPLES];
            dec.decode(Decode::Packet(&p), &mut pcm).unwrap();
            out.extend_from_slice(&pcm);
        }
        // skip the first 10 frames (the encoder settles) and compare shapes
        let skip = FRAME_SAMPLES * 10;
        let c = best_corr(&sig[skip..], &out[skip..]);
        assert!(c > 0.9, "correlation {c}");
        assert!((rms_db(&out[skip..]) - rms_db(&sig[skip..])).abs() < 3.0);
        // 24 kbit/s is 60 bytes a frame; allow VBR slack
        let per = bytes as f32 / 50.0;
        assert!(per > 20.0 && per < 90.0, "{per} bytes a frame");
    }

    #[test]
    fn silence_is_sent_as_ordinary_small_packets_not_dtx_keepalives() {
        let mut enc = VoiceEncoder::new(24_000).unwrap();
        let silence = [0.0f32; FRAME_SAMPLES];
        for i in 0..60 {
            let p = enc.encode_vec(&silence).unwrap();
            assert!(!is_dtx(&p), "frame {i}: a {} byte packet", p.len());
        }
    }

    /// The pop of the bug report: a talker holding the key with nothing to say. With DTX on, the encoder's 1-byte keep-alives decoded to full scale.
    #[test]
    fn a_silent_microphone_decodes_to_silence_from_every_kind_of_sender() {
        for dtx in [false, true] {
            let mut enc = VoiceEncoder::new(24_000).unwrap();
            enc.set_dtx(dtx);
            let mut dec = VoiceDecoder::new().unwrap();
            let mut pcm = [0.0f32; FRAME_SAMPLES];
            for i in 0..60 {
                let p = enc.encode_vec(&[0.0f32; FRAME_SAMPLES]).unwrap();
                dec.decode(Decode::Packet(&p), &mut pcm).unwrap();
                assert!(pcm.iter().all(|v| v.abs() < 0.001), "dtx {dtx}, frame {i} ({} bytes): peak {}", p.len(), pcm.iter().fold(0.0f32, |m, v| m.max(v.abs())));
            }
            // speech after the silence decodes (a fresh decoder after the keep-alives)
            let sig = crate::synth::voice(0, FRAME_SAMPLES * 20, 1.0);
            let mut out = Vec::new();
            for f in sig.chunks_exact(FRAME_SAMPLES) {
                let p = enc.encode_vec(f).unwrap();
                dec.decode(Decode::Packet(&p), &mut pcm).unwrap();
                out.extend_from_slice(&pcm);
            }
            let tail = &out[FRAME_SAMPLES * 8..];
            assert!(rms_db(tail) > -30.0 && tail.iter().all(|v| v.abs() < 0.99), "dtx {dtx}: speech after silence: {} dB", rms_db(tail));
        }
    }

    #[test]
    fn a_lost_frame_with_nothing_to_recover_it_from_is_silence_never_full_scale() {
        let mut enc = VoiceEncoder::new(32_000).unwrap();
        let mut dec = VoiceDecoder::new().unwrap();
        let sig = crate::synth::voice(0, FRAME_SAMPLES * 30, 1.0);
        let mut pcm = [0.0f32; FRAME_SAMPLES];
        for f in sig.chunks_exact(FRAME_SAMPLES).take(20) {
            let p = enc.encode_vec(f).unwrap();
            dec.decode(Decode::Packet(&p), &mut pcm).unwrap();
        }
        for _ in 0..4 {
            dec.decode(Decode::Conceal, &mut pcm).unwrap();
            assert!(pcm.iter().all(|v| *v == 0.0));
        }
        // and the stream goes on with the next real packet
        let p = enc.encode_vec(&sig[20 * FRAME_SAMPLES..21 * FRAME_SAMPLES]).unwrap();
        dec.decode(Decode::Packet(&p), &mut pcm).unwrap();
        assert!(pcm.iter().all(|v| v.abs() < 0.99));
    }

    #[test]
    fn a_lost_frame_is_concealed_or_recovered_from_the_next_packet() {
        let mut enc = VoiceEncoder::new(32_000).unwrap();
        let mut dec = VoiceDecoder::new().unwrap();
        let sig = crate::synth::voice(0, FRAME_SAMPLES * 30, 1.0);
        let packets: Vec<Vec<u8>> = sig.chunks_exact(FRAME_SAMPLES).map(|f| enc.encode_vec(f).unwrap()).collect();
        let mut pcm = [0.0; FRAME_SAMPLES];
        for p in &packets[..20] {
            dec.decode(Decode::Packet(p), &mut pcm).unwrap();
        }
        // frame 20 is lost: FEC from packet 21 gives a frame with energy, then 21 itself decodes
        dec.decode(Decode::Fec(&packets[21]), &mut pcm).unwrap();
        let peak = pcm.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak < 0.99, "the recovered frame is not full scale noise: {peak}");
        assert!(best_corr(&sig[20 * FRAME_SAMPLES..21 * FRAME_SAMPLES], &pcm) > 0.7, "the recovered frame is the lost one");
        dec.decode(Decode::Packet(&packets[21]), &mut pcm).unwrap();
        // frame 22 is lost and nothing follows: silence (libopus' own concealment is full scale noise in this build)
        dec.decode(Decode::Conceal, &mut pcm).unwrap();
        assert!(pcm.iter().all(|v| v.is_finite() && v.abs() < 0.99));
    }

    #[test]
    fn the_bitrate_changes_the_packet_size() {
        let sig = crate::synth::voice(0, FRAME_SAMPLES * 40, 1.0);
        let size = |rate| {
            let mut enc = VoiceEncoder::new(rate).unwrap();
            sig.chunks_exact(FRAME_SAMPLES).skip(5).map(|f| enc.encode_vec(f).unwrap().len()).sum::<usize>()
        };
        // (the first five frames are skipped inside the closure for both; the sums are over the same 35 frames)
        assert!(size(48_000) > size(16_000));
    }
}
