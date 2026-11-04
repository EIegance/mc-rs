//! The transmit chain, device samples in, Opus packets out (PLAN section 3): resample to 48 kHz, input gain, level, RNNoise, the gate
//! (push-to-talk / voice activation), AGC, Opus. One call of [`Capture::next_frame`] consumes one 20 ms frame. Frames the gate keeps closed cost
//! only the resampling and the level; in push-to-talk mode the denoiser sleeps until the key goes down (and is warmed with the frame before).

use crate::agc::Agc;
use crate::codec::{CodecError, VoiceEncoder, MAX_PACKET};
use crate::denoise::Denoiser;
use crate::filter::DcBlock;
use crate::gate::{Gate, GateConfig, GateEvent, GateInput, Mode};
use crate::jitter::FLAG_END;
use crate::resample::Resampler;
use crate::{rms_db, FRAME_SAMPLES};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptureConfig {
    /// The device's sample rate (mono samples are pushed at this rate).
    pub device_rate: u32,
    /// Input gain as a factor (`voice_mic_gain` 100 % = 1.0).
    pub gain: f32,
    pub denoise: bool,
    pub agc: bool,
    pub bitrate: i32,
    pub gate: GateConfig,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        CaptureConfig { device_rate: 48_000, gain: 1.0, denoise: false, agc: false, bitrate: 24_000, gate: GateConfig::default() }
    }
}

/// An encoded frame ready for the network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutPacket {
    pub seq: u32,
    pub flags: u8,
    pub data: Vec<u8>,
}

/// What one frame did.
#[derive(Clone, Debug)]
pub struct FrameReport {
    /// The level after the input gain, in dBFS (the meter of the Voice screen).
    pub level_db: f32,
    pub speech_prob: Option<f32>,
    pub event: GateEvent,
    /// The packet to send, when the gate let the frame through.
    pub packet: Option<OutPacket>,
}

/// The fade at the start and end of a talk spurt (5 ms): the gate cuts the microphone's waveform wherever it happens to be.
pub const FADE_SAMPLES: usize = 240;

pub struct Capture {
    cfg: CaptureConfig,
    dc: DcBlock,
    resampler: Resampler,
    pending: Vec<f32>,
    scratch: Vec<f32>,
    /// Made when noise suppression is on and dropped when it goes off: with it off (the default, user 2026-11-03) there is no RNNoise state and no CPU.
    denoiser: Option<Denoiser>,
    denoised_last: bool,
    prev: Vec<f32>,
    raw: Vec<f32>,
    /// Likewise only while Auto Gain is on.
    agc: Option<Agc>,
    gate: Gate,
    enc: VoiceEncoder,
    seq: u32,
}

impl Capture {
    pub fn new(cfg: CaptureConfig) -> Result<Self, CodecError> {
        Ok(Capture {
            cfg,
            dc: DcBlock::new(),
            resampler: Resampler::new(cfg.device_rate, crate::SAMPLE_RATE),
            pending: Vec::new(),
            scratch: Vec::new(),
            denoiser: cfg.denoise.then(Denoiser::new),
            denoised_last: false,
            prev: vec![0.0; FRAME_SAMPLES],
            raw: vec![0.0; FRAME_SAMPLES],
            agc: cfg.agc.then(Agc::new),
            gate: Gate::new(cfg.gate),
            enc: VoiceEncoder::new(cfg.bitrate)?,
            seq: 0,
        })
    }

    pub fn config(&self) -> CaptureConfig {
        self.cfg
    }

    /// Applies new settings on the fly (a changed device rate rebuilds the resampler and drops the samples waiting).
    pub fn set_config(&mut self, cfg: CaptureConfig) -> Result<(), CodecError> {
        if cfg.device_rate != self.cfg.device_rate {
            self.resampler = Resampler::new(cfg.device_rate, crate::SAMPLE_RATE);
            self.pending.clear();
            self.dc.reset();
        }
        if cfg.bitrate != self.cfg.bitrate {
            self.enc.set_bitrate(cfg.bitrate)?;
        }
        self.gate.set_config(cfg.gate);
        // (the optional stages are built when switched on and dropped when switched off)
        match (cfg.denoise, self.denoiser.is_some()) {
            (true, false) => {
                self.denoiser = Some(Denoiser::new());
                self.denoised_last = false;
            }
            (false, true) => self.denoiser = None,
            _ => {}
        }
        match (cfg.agc, self.agc.is_some()) {
            (true, false) => self.agc = Some(Agc::new()),
            (false, true) => self.agc = None,
            _ => {}
        }
        self.cfg = cfg;
        Ok(())
    }

    /// Mono samples from the device (at `device_rate`).
    pub fn push_samples(&mut self, mono: &[f32]) {
        self.resampler.process(mono, &mut self.pending);
    }

    /// Whole frames waiting.
    pub fn frames_ready(&self) -> usize {
        self.pending.len() / FRAME_SAMPLES
    }

    /// Drops everything waiting (the voice thread fell behind: latency matters more than the old audio).
    pub fn drop_backlog(&mut self, keep_frames: usize) {
        let keep = keep_frames * FRAME_SAMPLES;
        if self.pending.len() > keep {
            let cut = self.pending.len() - keep;
            self.pending.drain(..cut);
        }
    }

    /// Processes one frame if a whole one is waiting.
    pub fn next_frame(&mut self, key_down: bool, muted: bool) -> Option<FrameReport> {
        if self.pending.len() < FRAME_SAMPLES {
            return None;
        }
        self.scratch.clear();
        self.scratch.extend(self.pending.drain(..FRAME_SAMPLES));
        let mut frame = std::mem::take(&mut self.scratch);
        // (every frame, gate open or not, so the blocker is settled when a talk spurt starts)
        for s in frame.iter_mut() {
            *s = self.dc.process(*s);
        }
        if self.cfg.gain != 1.0 {
            for s in frame.iter_mut() {
                *s = (*s * self.cfg.gain).clamp(-1.0, 1.0);
            }
        }
        let level_db = rms_db(&frame);
        self.raw.copy_from_slice(&frame);

        // the denoiser runs when its answer matters: always in activation mode, in push-to-talk while the gate is open or the key just went down
        let wanted = self.cfg.denoise && !muted && (self.cfg.gate.mode == Mode::Activation || self.gate.is_open() || self.gate.key_wants_open(key_down));
        let mut prob = None;
        if let (true, Some(denoiser)) = (wanted, self.denoiser.as_mut()) {
            if !self.denoised_last {
                // (cold: let it see the frame before this one first)
                let mut warm = self.prev.clone();
                denoiser.process(&mut warm);
            }
            prob = Some(denoiser.process(&mut frame));
        }
        self.denoised_last = wanted;
        std::mem::swap(&mut self.prev, &mut self.raw);

        let event = self.gate.update(GateInput { key_down, muted, level_db, speech_prob: prob });
        let packet = if event.sends() {
            if let Some(agc) = self.agc.as_mut() {
                agc.process(&mut frame);
            }
            // a talk spurt starts and ends in silence: the encoder starts clean (its memory of the last spurt would overlap the new start)
            // and the first / last 5 ms of the spurt are faded
            if event == GateEvent::Start {
                let _ = self.enc.reset();
                for (i, s) in frame.iter_mut().take(FADE_SAMPLES).enumerate() {
                    *s *= i as f32 / FADE_SAMPLES as f32;
                }
            }
            if event == GateEvent::End {
                let n = frame.len();
                for (i, s) in frame[n - FADE_SAMPLES..].iter_mut().enumerate() {
                    *s *= 1.0 - (i + 1) as f32 / FADE_SAMPLES as f32;
                }
            }
            let mut buf = [0u8; MAX_PACKET];
            match self.enc.encode(&frame, &mut buf) {
                Ok(n) => {
                    let p = OutPacket { seq: self.seq, flags: if event == GateEvent::End { FLAG_END } else { 0 }, data: buf[..n].to_vec() };
                    self.seq = self.seq.wrapping_add(1);
                    Some(p)
                }
                Err(_) => None,
            }
        } else {
            None
        };
        self.scratch = frame;
        Some(FrameReport { level_db, speech_prob: prob, event, packet })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{Decode, VoiceDecoder};
    use crate::synth;
    use crate::gate::GateConfig;

    fn feed(c: &mut Capture, frames: usize, level: f32, start: usize) {
        c.push_samples(&synth::voice(start * FRAME_SAMPLES, frames * FRAME_SAMPLES, level));
    }

    fn cfg(mode: Mode) -> CaptureConfig {
        CaptureConfig { gate: GateConfig { mode, release_ms: 40, hangover_ms: 60, activation_db: -45.0, use_prob: false, ..GateConfig::default() }, ..CaptureConfig::default() }
    }

    #[test]
    fn push_to_talk_sends_only_while_the_key_is_down_plus_the_tail() {
        let mut c = Capture::new(cfg(Mode::PushToTalk)).unwrap();
        feed(&mut c, 30, 1.0, 0);
        let mut sent = Vec::new();
        let mut events = Vec::new();
        for i in 0..30 {
            let key = (10..20).contains(&i);
            let r = c.next_frame(key, false).unwrap();
            events.push(r.event);
            if let Some(p) = r.packet {
                sent.push((i, p));
            }
        }
        assert!(c.next_frame(false, false).is_none(), "one report per frame, none without samples");
        // key down on frames 10..20, 40 ms tail = frames 20 and 21 (the last flagged END)
        assert_eq!(sent.first().unwrap().0, 10);
        assert_eq!(sent.last().unwrap().0, 21);
        assert_eq!(sent.len(), 12);
        assert_eq!(events[10], GateEvent::Start);
        assert_eq!(sent.last().unwrap().1.flags, FLAG_END);
        // sequence numbers count packets
        assert!(sent.iter().enumerate().all(|(n, (_, p))| p.seq == n as u32));
    }

    #[test]
    fn muted_sends_nothing_even_with_the_key_down() {
        let mut c = Capture::new(cfg(Mode::PushToTalk)).unwrap();
        feed(&mut c, 10, 1.0, 0);
        for _ in 0..10 {
            let r = c.next_frame(true, true).unwrap();
            assert!(r.packet.is_none() && r.event == GateEvent::Closed);
        }
    }

    #[test]
    fn voice_activation_opens_on_speech_and_not_on_silence() {
        let mut c = Capture::new(cfg(Mode::Activation)).unwrap();
        c.push_samples(&vec![0.0; FRAME_SAMPLES * 10]);
        feed(&mut c, 10, 1.0, 0);
        c.push_samples(&vec![0.0; FRAME_SAMPLES * 10]);
        let mut sent = [0usize; 3];
        for i in 0..30 {
            let r = c.next_frame(false, false).unwrap();
            if r.packet.is_some() {
                sent[i / 10] += 1;
            }
        }
        assert_eq!(sent[0], 0, "silence is not sent");
        assert!(sent[1] >= 9, "speech is sent: {sent:?}");
        assert!(sent[2] <= 4, "only the hangover follows: {sent:?}");
    }

    #[test]
    fn a_44100_device_is_resampled_and_the_gain_applies() {
        let mut c = Capture::new(CaptureConfig { device_rate: 44_100, gain: 0.5, denoise: false, ..cfg(Mode::PushToTalk) }).unwrap();
        let sig: Vec<f32> = (0..44_100).map(|i| (2.0 * std::f32::consts::PI * 400.0 * i as f32 / 44_100.0).sin() * 0.6).collect();
        for chunk in sig.chunks(441) {
            c.push_samples(chunk);
        }
        assert!(c.frames_ready() >= 48, "{}", c.frames_ready());
        let r = c.next_frame(true, false).unwrap();
        let r = c.next_frame(true, false).unwrap_or(r);
        // 0.6 amplitude sine at gain 0.5 = 0.3 peak = -13.5 dBFS rms
        assert!((r.level_db + 13.5).abs() < 1.0, "{}", r.level_db);
    }

    #[test]
    fn what_is_sent_decodes_back_to_the_voice() {
        let mut c = Capture::new(CaptureConfig { denoise: false, ..cfg(Mode::PushToTalk) }).unwrap();
        feed(&mut c, 30, 1.0, 0);
        let mut dec = VoiceDecoder::new().unwrap();
        let mut out = Vec::new();
        for _ in 0..30 {
            if let Some(p) = c.next_frame(true, false).unwrap().packet {
                let mut pcm = [0.0; FRAME_SAMPLES];
                dec.decode(Decode::Packet(&p.data), &mut pcm).unwrap();
                out.extend_from_slice(&pcm);
            }
        }
        assert_eq!(out.len(), 30 * FRAME_SAMPLES);
        assert!(rms_db(&out[5 * FRAME_SAMPLES..]) > -25.0);
    }

    #[test]
    fn noise_suppression_and_auto_gain_are_off_by_default_and_cost_nothing_when_off() {
        let d = CaptureConfig::default();
        assert!(!d.denoise && !d.agc);
        let mut c = Capture::new(d).unwrap();
        assert!(c.denoiser.is_none() && c.agc.is_none(), "no RNNoise or AGC state is allocated");
        feed(&mut c, 10, 1.0, 0);
        for _ in 0..10 {
            let r = c.next_frame(true, false).unwrap();
            assert!(r.speech_prob.is_none());
        }
        assert!(c.denoiser.is_none() && c.agc.is_none());
        // switched on live they are built, switched off they are dropped again
        c.set_config(CaptureConfig { denoise: true, agc: true, ..d }).unwrap();
        assert!(c.denoiser.is_some() && c.agc.is_some());
        feed(&mut c, 4, 1.0, 10);
        assert!(c.next_frame(true, false).unwrap().speech_prob.is_some());
        c.set_config(d).unwrap();
        assert!(c.denoiser.is_none() && c.agc.is_none());
    }

    #[test]
    fn the_backlog_can_be_trimmed_and_the_config_changed_live() {
        let mut c = Capture::new(cfg(Mode::PushToTalk)).unwrap();
        feed(&mut c, 20, 1.0, 0);
        c.drop_backlog(3);
        assert_eq!(c.frames_ready(), 3);
        let mut n = c.config();
        n.bitrate = 48_000;
        n.agc = true;
        n.gate.mode = Mode::Activation;
        c.set_config(n).unwrap();
        assert_eq!(c.config().bitrate, 48_000);
        n.device_rate = 16_000;
        c.set_config(n).unwrap();
        assert_eq!(c.frames_ready(), 0, "a new device rate drops the old samples");
    }

    #[test]
    fn agc_lifts_a_quiet_voice_in_what_is_sent() {
        let run = |agc: bool| {
            let mut c = Capture::new(CaptureConfig { agc, denoise: false, ..cfg(Mode::PushToTalk) }).unwrap();
            feed(&mut c, 120, 0.02, 0);
            let mut dec = VoiceDecoder::new().unwrap();
            let mut out = Vec::new();
            for _ in 0..120 {
                if let Some(p) = c.next_frame(true, false).unwrap().packet {
                    let mut pcm = [0.0; FRAME_SAMPLES];
                    dec.decode(Decode::Packet(&p.data), &mut pcm).unwrap();
                    out.extend_from_slice(&pcm);
                }
            }
            rms_db(&out[100 * FRAME_SAMPLES..])
        };
        assert!(run(true) > run(false) + 8.0, "{} vs {}", run(true), run(false));
    }
}
