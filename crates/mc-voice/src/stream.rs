//! One speaker as the listener sees it: a jitter buffer feeding an Opus decoder. Every 20 ms tick yields one frame of 48 kHz mono PCM (or
//! silence), plus what kind of frame it was for the stats and the "is talking" icon.

use crate::codec::{CodecError, Decode, VoiceDecoder};
use crate::jitter::{JitterBuffer, JitterStats, Next, Packet};
use crate::FRAME_SAMPLES;

/// What a tick produced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameKind {
    /// A decoded packet.
    Voice,
    /// A lost frame recovered from the next packet's FEC data.
    Recovered,
    /// A concealed frame.
    Concealed,
    /// Nothing: the speaker is not talking, or the buffer is filling.
    Silence,
}

pub struct SpeakerStream {
    jb: JitterBuffer,
    dec: VoiceDecoder,
    /// The jitter buffer's spurt count at the last decode: a new spurt starts the decoder clean.
    spurts_seen: u64,
    /// Packets that did not decode (counted, then treated as a concealed frame).
    pub decode_errors: u64,
}

impl SpeakerStream {
    pub fn new() -> Result<Self, CodecError> {
        Ok(SpeakerStream { jb: JitterBuffer::new(), dec: VoiceDecoder::new()?, spurts_seen: 0, decode_errors: 0 })
    }

    /// A packet from the network (`seq`, the flags byte and the Opus payload).
    pub fn push(&mut self, seq: u32, flags: u8, data: &[u8], now_ms: u64) {
        self.jb.push(Packet { seq, flags, data: data.to_vec() }, now_ms);
    }

    /// The next 20 ms frame into `out` ([`FRAME_SAMPLES`] samples).
    pub fn tick(&mut self, now_ms: u64, out: &mut [f32]) -> FrameKind {
        debug_assert_eq!(out.len(), FRAME_SAMPLES);
        let (what, kind) = match self.jb.pop(now_ms) {
            Next::Play(d) => (Some((d, 0)), FrameKind::Voice),
            Next::Recover(d) => (Some((d, 1)), FrameKind::Recovered),
            Next::Conceal => (Some((Vec::new(), 2)), FrameKind::Concealed),
            Next::Silence => (None, FrameKind::Silence),
        };
        let Some((data, mode)) = what else {
            out.fill(0.0);
            return kind;
        };
        if self.jb.stats.spurts != self.spurts_seen {
            // (a new talk spurt: the decoder still holds the end of the last one, and decoding against it makes the click of a stream start)
            self.spurts_seen = self.jb.stats.spurts;
            let _ = self.dec.reset();
        }
        let decode = match mode {
            0 => Decode::Packet(&data),
            1 => Decode::Fec(&data),
            _ => Decode::Conceal,
        };
        if self.dec.decode(decode, out).is_err() {
            self.decode_errors += 1;
            // (the decoder zeroed the frame; the next ones conceal from its state)
            return FrameKind::Concealed;
        }
        // (a frame "recovered" from a packet that carried no FEC data comes out silent: it is a concealed one)
        if mode == 1 && out.iter().all(|v| *v == 0.0) {
            return FrameKind::Concealed;
        }
        kind
    }

    /// The speaker is in a talk spurt now (for the speaker icon).
    pub fn is_talking(&self) -> bool {
        self.jb.is_active()
    }

    pub fn stats(&self) -> JitterStats {
        self.jb.stats
    }

    /// The wire sequence number of the last frame played from a packet (or recovered from the next one).
    pub fn last_seq(&self) -> u32 {
        self.jb.last_seq
    }

    pub fn target_ms(&self) -> u64 {
        self.jb.target_ms()
    }

    pub fn buffered_ms(&self) -> u64 {
        self.jb.buffered_ms()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::VoiceEncoder;
    use crate::synth;
    use crate::jitter::FLAG_END;
    use crate::rms_db;

    /// Encodes `frames` of the test voice into `(seq, flags, packet)`; the last carries the END flag.
    fn talk(frames: usize, first_seq: u32) -> Vec<(u32, u8, Vec<u8>)> {
        let mut enc = VoiceEncoder::new(32_000).unwrap();
        let sig = synth::voice(0, frames * FRAME_SAMPLES, 1.0);
        sig.chunks_exact(FRAME_SAMPLES)
            .enumerate()
            .map(|(i, f)| (first_seq + i as u32, if i + 1 == frames { FLAG_END } else { 0 }, enc.encode_vec(f).unwrap()))
            .collect()
    }

    fn play(packets: &[(u32, u8, Vec<u8>)], lose: &[u32], ticks: u64) -> (Vec<FrameKind>, Vec<f32>, SpeakerStream) {
        let mut s = SpeakerStream::new().unwrap();
        let mut kinds = Vec::new();
        let mut pcm = Vec::new();
        let mut frame = [0.0; FRAME_SAMPLES];
        for k in 0..ticks {
            let now = k * 20;
            for (seq, flags, d) in packets {
                if *seq as u64 == k && !lose.contains(seq) {
                    s.push(*seq, *flags, d, now);
                }
            }
            kinds.push(s.tick(now, &mut frame));
            pcm.extend_from_slice(&frame);
        }
        (kinds, pcm, s)
    }

    /// Holding the key with nothing to say, for a second and a half: the listener hears silence (user 2026-11-05: "it pops just by pressing the
    /// push to talk button"). Before the fix the encoder's DTX keep-alives decoded to full scale after 200 ms.
    #[test]
    fn a_spurt_of_silence_or_of_room_noise_plays_as_silence() {
        for (name, level) in [("zero", 0.0f32), ("dc offset", 0.3), ("room noise", 0.0006)] {
            for dtx in [false, true] {
                let mut enc = VoiceEncoder::new(24_000).unwrap();
                enc.set_dtx(dtx);
                let frames = 75usize;
                let packets: Vec<(u32, u8, Vec<u8>)> = (0..frames)
                    .map(|i| {
                        let f: Vec<f32> = (0..FRAME_SAMPLES).map(|j| if level == 0.0006 { level * (((i * FRAME_SAMPLES + j) as f32 * 12.9898).sin() * 43758.547).fract() } else { level }).collect();
                        (i as u32, if i + 1 == frames { FLAG_END } else { 0 }, enc.encode_vec(&f).unwrap())
                    })
                    .collect();
                let (_, pcm, _) = play(&packets, &[], frames as u64 + 10);
                // (a DC offset is a legitimate first frame of a spurt; after the encoder settles, nothing is left of it)
                let loud = pcm.chunks_exact(FRAME_SAMPLES).enumerate().skip(6).filter(|(_, c)| c.iter().any(|v| v.abs() > 0.01)).map(|(i, _)| i).collect::<Vec<_>>();
                assert!(loud.is_empty(), "{name}, dtx {dtx}: loud frames {loud:?}");
            }
        }
    }

    /// Speech, a pause longer than DTX waits for, speech again (a talker who holds the key): both halves are heard, the pause is silent.
    #[test]
    fn speech_after_a_pause_with_the_key_held_is_heard_without_a_burst() {
        for dtx in [false, true] {
            let mut enc = VoiceEncoder::new(24_000).unwrap();
            enc.set_dtx(dtx);
            let sig = synth::voice(0, 20 * FRAME_SAMPLES, 1.0);
            let mut frames: Vec<Vec<f32>> = sig.chunks_exact(FRAME_SAMPLES).map(|c| c.to_vec()).collect();
            frames.extend((0..40).map(|_| vec![0.0; FRAME_SAMPLES]));
            frames.extend(sig.chunks_exact(FRAME_SAMPLES).map(|c| c.to_vec()));
            let n = frames.len();
            let packets: Vec<(u32, u8, Vec<u8>)> = frames.iter().enumerate().map(|(i, f)| (i as u32, if i + 1 == n { FLAG_END } else { 0 }, enc.encode_vec(f).unwrap())).collect();
            let (_, pcm, _) = play(&packets, &[], n as u64 + 10);
            let rms = |a: usize, b: usize| rms_db(&pcm[a * FRAME_SAMPLES..b * FRAME_SAMPLES]);
            assert!(pcm.iter().all(|v| v.abs() < 0.99), "dtx {dtx}: full scale output");
            assert!(rms(8, 20) > -30.0, "dtx {dtx}: first half {}", rms(8, 20));
            assert!(rms(26, 56) < -60.0, "dtx {dtx}: the pause {}", rms(26, 56));
            assert!(rms(68, 80) > -30.0, "dtx {dtx}: second half {}", rms(68, 80));
        }
    }

    #[test]
    fn a_clean_talk_spurt_decodes_to_loud_audio_then_silence() {
        let p = talk(40, 0);
        let (kinds, pcm, s) = play(&p, &[], 60);
        assert_eq!(kinds.iter().filter(|k| **k == FrameKind::Voice).count(), 40);
        assert!(kinds.iter().all(|k| *k != FrameKind::Concealed && *k != FrameKind::Recovered));
        let voiced = &pcm[10 * FRAME_SAMPLES..38 * FRAME_SAMPLES];
        assert!(rms_db(voiced) > -25.0, "{}", rms_db(voiced));
        // after the END flag: exact silence
        assert!(pcm[48 * FRAME_SAMPLES..].iter().all(|v| *v == 0.0));
        assert!(!s.is_talking());
    }

    #[test]
    fn lost_packets_still_produce_audio_through_fec_and_concealment() {
        let p = talk(60, 0);
        let (kinds, pcm, s) = play(&p, &[20, 21, 22, 40], 80);
        assert!(kinds.contains(&FrameKind::Recovered) && kinds.contains(&FrameKind::Concealed));
        assert_eq!(s.decode_errors, 0);
        // no dropout longer than 3 frames inside the spurt: every 5-frame window has energy
        for w in 6..55usize {
            let win = &pcm[w * FRAME_SAMPLES..(w + 5) * FRAME_SAMPLES];
            assert!(rms_db(win) > -40.0, "window {w}: {}", rms_db(win));
        }
    }

    #[test]
    fn a_corrupt_packet_does_not_crash_and_counts_an_error_or_decodes_to_noise() {
        let mut s = SpeakerStream::new().unwrap();
        let mut frame = [0.0; FRAME_SAMPLES];
        for i in 0..6u32 {
            s.push(i, 0, &[0xFF, 0xFE, 0x01, 0x02, 0x03, 0x04], i as u64 * 20);
        }
        for k in 0..8 {
            s.tick(k * 20, &mut frame);
            assert!(frame.iter().all(|v| v.is_finite()));
        }
        // an empty payload is invalid too
        s.push(100, 0, &[], 500);
        s.tick(520, &mut frame);
    }

    #[test]
    fn a_silent_stream_stays_silent() {
        let mut s = SpeakerStream::new().unwrap();
        let mut frame = [1.0; FRAME_SAMPLES];
        assert_eq!(s.tick(0, &mut frame), FrameKind::Silence);
        assert!(frame.iter().all(|v| *v == 0.0));
        assert!(!s.is_talking());
    }
}
