//! LATHE-VIDEO: reading the sound of a file for the Disc Lathe: the container (Ogg, MP3, FLAC, WAV, MP4 / M4A / MOV, Matroska / WebM: symphonia demuxes it) and
//! the first audio track in it (AAC, MP3, Vorbis, FLAC, PCM through symphonia; Opus through `unsafe-libopus`, which symphonia 0.5 has no decoder for).
//! A video file is read for its sound only: the video packets are skipped, never decoded.

use super::{AudioError, Stage};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CodecParameters, DecoderOptions, CODEC_TYPE_NULL, CODEC_TYPE_OPUS};
use symphonia::core::errors::Error as SErr;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// The extensions of video containers (their sound is used).
pub const VIDEO_EXTS: [&str; 5] = ["mp4", "m4v", "mov", "mkv", "webm"];

/// The largest video file read: the demuxer skips the picture, so a film is fine (the plan's 200 MB is for sound files, which are read as a whole).
pub const MAX_VIDEO_BYTES: u64 = 16 << 30;

/// Whether a (lower case) extension is a video container's.
pub fn is_video_ext(ext: Option<&str>) -> bool {
    ext.is_some_and(|e| VIDEO_EXTS.contains(&e))
}

/// What a long job tells its caller, and how the caller stops it.
pub struct Hooks<'a> {
    /// The pipeline entered a step.
    pub stage: &'a mut dyn FnMut(Stage),
    /// While decoding: seconds of sound read so far and the track's length when the container says it.
    pub read: &'a mut dyn FnMut(f64, Option<f64>),
    /// Asked now and then; true stops the job with [`AudioError::Cancelled`].
    pub cancelled: &'a dyn Fn() -> bool,
}

/// Runs `f` with hooks that only report the steps (and never cancel).
pub fn quiet<R>(stage: &mut dyn FnMut(Stage), f: impl FnOnce(&mut Hooks) -> R) -> R {
    let mut read = |_: f64, _: Option<f64>| {};
    let never = || false;
    f(&mut Hooks { stage, read: &mut read, cancelled: &never })
}

/// One decoded block: interleaved samples.
pub struct Block<'a> {
    pub rate: u32,
    pub channels: usize,
    pub samples: &'a [f32],
}

/// Opus decoding (48 kHz, mono or stereo) of a track's packets.
struct OpusDec {
    st: *mut unsafe_libopus::OpusDecoder,
    channels: usize,
    /// Frames still to drop from the start (the encoder's delay).
    skip: usize,
    buf: Vec<f32>,
}

impl OpusDec {
    const RATE: u32 = 48_000;
    /// The longest Opus packet: 120 ms.
    const MAX_FRAMES: usize = 5760;

    fn new(p: &CodecParameters) -> Result<OpusDec, AudioError> {
        let (mut channels, mut skip) = (p.channels.map_or(2, |c| c.count()), 0usize);
        if let Some(h) = p.extra_data.as_deref().filter(|h| h.len() >= 19 && h.starts_with(b"OpusHead")) {
            channels = h[9] as usize;
            skip = u16::from_le_bytes([h[10], h[11]]) as usize;
            if h[18] != 0 && channels > 2 {
                return Err(AudioError::Codec("Opus with surround channels".into()));
            }
        }
        if !(1..=2).contains(&channels) {
            return Err(AudioError::Codec("Opus with surround channels".into()));
        }
        let mut err = 0i32;
        let st = unsafe { unsafe_libopus::opus_decoder_create(Self::RATE as i32, channels as i32, &mut err) };
        if err != unsafe_libopus::OPUS_OK || st.is_null() {
            return Err(AudioError::Codec("Opus".into()));
        }
        Ok(OpusDec { st, channels, skip, buf: vec![0.0; Self::MAX_FRAMES * channels] })
    }

    /// The channel count and the samples of one packet (after the start delay); `None` for a packet that does not decode.
    fn decode(&mut self, packet: &[u8]) -> Option<(usize, Vec<f32>)> {
        let n = unsafe { unsafe_libopus::opus_decode_float(self.st, packet.as_ptr(), packet.len() as i32, self.buf.as_mut_ptr(), Self::MAX_FRAMES as i32, 0) };
        if n < 0 {
            return None;
        }
        let n = n as usize;
        let drop = self.skip.min(n);
        self.skip -= drop;
        Some((self.channels, self.buf[drop * self.channels..n * self.channels].to_vec()))
    }
}

impl Drop for OpusDec {
    fn drop(&mut self) {
        unsafe { unsafe_libopus::opus_decoder_destroy(self.st) }
    }
}

enum Dec {
    Sym(Box<dyn symphonia::core::codecs::Decoder>),
    Opus(OpusDec),
}

/// The name of a codec for the player ("AC-3" is not known to symphonia: "an unknown codec").
fn codec_name(p: &CodecParameters) -> String {
    symphonia::default::get_codecs().get_codec(p.codec).map(|d| d.short_name.to_string()).unwrap_or_else(|| "an unknown codec".into())
}

/// The track's length in seconds, when the container says it.
fn track_length(p: &CodecParameters) -> Option<f64> {
    let n = p.n_frames?;
    let secs = match (p.time_base, p.sample_rate) {
        (Some(tb), _) => {
            let t = tb.calc_time(n);
            t.seconds as f64 + t.frac
        }
        (None, Some(r)) if r > 0 => n as f64 / r as f64,
        _ => return None,
    };
    (secs.is_finite() && secs > 0.0).then_some(secs)
}

/// The decoder loop over the first audio track that can be decoded: `sink` gets each decoded block (non-finite samples are 0) and returns false to stop. A stream
/// that changes its layout midway ends there; a damaged end keeps what decoded. A file with a picture but no sound is [`AudioError::NoAudioTrack`]; a track in
/// a codec nobody here decodes is [`AudioError::Codec`].
pub fn decode_blocks(source: Box<dyn MediaSource>, ext: Option<&str>, hooks: &mut Hooks, sink: &mut dyn FnMut(&Block) -> bool) -> Result<(), AudioError> {
    let unsupported = |e: SErr| AudioError::Unsupported(e.to_string());
    let mss = MediaSourceStream::new(source, Default::default());
    let mut hint = Hint::new();
    if let Some(e) = ext {
        hint.with_extension(e);
    }
    let probed = symphonia::default::get_probe().format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default()).map_err(unsupported)?;
    let mut format = probed.format;
    let candidates: Vec<(u32, CodecParameters)> = format.tracks().iter().filter(|t| t.codec_params.codec != CODEC_TYPE_NULL).map(|t| (t.id, t.codec_params.clone())).collect();
    if candidates.is_empty() {
        // (a track with a sample rate or channels that symphonia has no codec for: sound in a format nobody here knows)
        let unknown_sound = format.tracks().iter().any(|t| t.codec_params.sample_rate.is_some() || t.codec_params.channels.is_some() || t.codec_params.channel_layout.is_some());
        return Err(if format.tracks().is_empty() {
            AudioError::Empty
        } else if unknown_sound {
            AudioError::Codec("an unknown codec".into())
        } else {
            AudioError::NoAudioTrack
        });
    }
    let mut first_err = None;
    let mut chosen = None;
    for (id, params) in &candidates {
        let made = if params.codec == CODEC_TYPE_OPUS {
            OpusDec::new(params).map(Dec::Opus)
        } else {
            symphonia::default::get_codecs().make(params, &DecoderOptions::default()).map(Dec::Sym).map_err(|_| AudioError::Codec(codec_name(params)))
        };
        match made {
            Ok(d) => {
                chosen = Some((*id, params.clone(), d));
                break;
            }
            Err(e) => {
                first_err.get_or_insert(e);
            }
        }
    }
    let Some((track_id, params, mut decoder)) = chosen else {
        return Err(first_err.unwrap_or(AudioError::NoAudioTrack));
    };
    let total = track_length(&params);
    let mut rate = params.sample_rate.unwrap_or(0);
    let mut layout: Option<usize> = None;
    let mut bad_packets = 0;
    let mut frames = 0u64;
    let mut last_report = 0u64;
    loop {
        if (hooks.cancelled)() {
            return Err(AudioError::Cancelled);
        }
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SErr::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SErr::ResetRequired) => break,
            Err(e) => {
                if layout.is_none() {
                    return Err(unsupported(e));
                }
                // (a damaged end: keep what decoded)
                break;
            }
        };
        if packet.track_id() != track_id {
            continue;
        }
        let (n, block_rate, mut samples): (usize, u32, Vec<f32>) = match &mut decoder {
            Dec::Sym(d) => {
                let buf = match d.decode(&packet) {
                    Ok(b) => b,
                    Err(SErr::DecodeError(_)) => {
                        bad_packets += 1;
                        if bad_packets > 1000 {
                            return Err(AudioError::Unsupported("too many damaged packets".into()));
                        }
                        continue;
                    }
                    Err(SErr::IoError(_)) => break,
                    Err(e) => return Err(unsupported(e)),
                };
                let spec = *buf.spec();
                let mut sb = SampleBuffer::<f32>::new(buf.capacity() as u64, spec);
                sb.copy_interleaved_ref(buf);
                (spec.channels.count(), spec.rate, sb.samples().to_vec())
            }
            Dec::Opus(d) => match d.decode(&packet.data) {
                Some((ch, s)) => (ch, OpusDec::RATE, s),
                None => {
                    bad_packets += 1;
                    if bad_packets > 1000 {
                        return Err(AudioError::Unsupported("too many damaged packets".into()));
                    }
                    continue;
                }
            },
        };
        if n == 0 || block_rate == 0 || samples.is_empty() {
            continue;
        }
        if layout.is_none() {
            layout = Some(n);
            rate = block_rate;
        }
        if Some(n) != layout || block_rate != rate {
            // (a stream that changes its layout midway: the rest is not used)
            break;
        }
        for s in &mut samples {
            if !s.is_finite() {
                *s = 0.0;
            }
        }
        frames += (samples.len() / n) as u64;
        if frames - last_report >= rate as u64 / 4 {
            last_report = frames;
            (hooks.read)(frames as f64 / rate as f64, total);
        }
        if !sink(&Block { rate, channels: n, samples: &samples }) {
            break;
        }
    }
    Ok(())
}
