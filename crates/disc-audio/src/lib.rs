//! CUSTOM-ART discs (`docs/extensions/custom-art/PLAN.md` section 6, "Audio"; not vanilla): what the Disc Lathe does with the sound file a player picks, on that
//! player's PC, before anything is uploaded. The server and the other clients never see the original file; they only get the canonical result: **Ogg Vorbis,
//! 44.1 kHz, mono or stereo**, at most the server's longest disc (`ca-max-disc-secs`, 6 minutes by default) and its byte limit.
//!
//! The steps ([`process`]): decode (symphonia: Ogg Vorbis, MP3, FLAC, WAV, AAC/M4A; decoding stops at the length limit, a 2-hour file is never decoded whole),
//! down-mix (more than two channels -> stereo), resample to 44.1 kHz (windowed sinc), loudness normalisation (EBU R128 integrated loudness to -16 LUFS, never more
//! than +12 dB, the peak kept under -1 dBFS), a 2 s fade-out when the sound was cut at the limit, and Vorbis encoding (libvorbis aoTuV, quality 0.4: about 1 MB a
//! minute in stereo; a file over the byte limit is encoded again at quality 0, then refused). Everything is deterministic: the same input gives the same bytes.

mod demux;
mod fit;

pub use demux::{is_video_ext, Hooks, MAX_VIDEO_BYTES, VIDEO_EXTS};
pub use fit::{describe, fit_to_size, ladder, to_mono, Fitted, Step};

use demux::Block;
use std::fmt;
use std::num::{NonZeroU32, NonZeroU8};
use std::path::Path;

/// The rate of every disc.
pub const RATE: u32 = 44_100;
/// The largest input file read (the plan's 200 MB).
pub const MAX_INPUT_BYTES: u64 = 200 << 20;
/// The loudness a normalised disc has, LUFS.
pub const TARGET_LUFS: f64 = -16.0;
/// The most gain normalisation adds, dB.
pub const MAX_GAIN_DB: f64 = 12.0;
/// The highest sample after normalisation (-1 dBFS).
pub const PEAK_LIMIT: f32 = 0.891;
/// The fade-out of a sound cut at the limit, seconds.
pub const FADE_SECS: f64 = 2.0;

/// What the pipeline should do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// The longest disc, seconds (the server's `Hello`); a longer sound is cut there.
    pub max_secs: u32,
    /// The largest result, bytes (the server's `Hello`).
    pub max_bytes: usize,
    /// Loudness normalisation (the Disc Lathe's "Normalise loudness", on).
    pub normalise: bool,
    /// The Vorbis quality, -0.1..=1.0.
    pub quality: f32,
}

impl Default for Options {
    fn default() -> Self {
        Options { max_secs: 360, max_bytes: 12 << 20, normalise: true, quality: 0.4 }
    }
}

/// Why a sound could not be made into a disc.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioError {
    /// The file could not be read.
    Io(String),
    /// Over [`MAX_INPUT_BYTES`].
    InputTooBig,
    /// Not a sound file this decoder knows, or a damaged one.
    Unsupported(String),
    /// No sound in it.
    Empty,
    /// A video (or other container) with no sound track.
    NoAudioTrack,
    /// The sound is in a codec that nothing here decodes (the name).
    Codec(String),
    /// The encoded disc is over the byte limit even at the lowest quality and in mono.
    TooBig(usize),
    /// The player cancelled.
    Cancelled,
    /// The encoder failed.
    Encode(String),
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AudioError::Io(e) => write!(f, "cannot read the file ({e})"),
            AudioError::InputTooBig => write!(f, "the file is over 200 MB"),
            AudioError::Unsupported(_) => write!(f, "not a sound or video file the Disc Lathe can read"),
            AudioError::Empty => write!(f, "the file has no sound"),
            AudioError::NoAudioTrack => write!(f, "the video has no sound track the Disc Lathe can read"),
            AudioError::Codec(c) => write!(f, "cannot read this sound format ({c})"),
            AudioError::TooBig(n) => write!(f, "the disc would be {:.1} MB even compressed, over the server's limit: choose a shorter part", *n as f64 / (1 << 20) as f64),
            AudioError::Cancelled => write!(f, "cancelled"),
            AudioError::Encode(e) => write!(f, "encoding failed ({e})"),
        }
    }
}

impl std::error::Error for AudioError {}

/// Decoded sound: one `Vec` per channel.
#[derive(Clone, Debug, PartialEq)]
pub struct Pcm {
    pub rate: u32,
    pub channels: Vec<Vec<f32>>,
    /// Decoding stopped at the length limit (the file is longer).
    pub cut: bool,
}

impl Pcm {
    pub fn frames(&self) -> usize {
        self.channels.first().map_or(0, Vec::len)
    }

    pub fn seconds(&self) -> f64 {
        if self.rate == 0 {
            0.0
        } else {
            self.frames() as f64 / self.rate as f64
        }
    }
}

/// The finished disc.
#[derive(Clone, Debug, PartialEq)]
pub struct Disc {
    /// The Ogg Vorbis file (what is uploaded and hashed).
    pub ogg: Vec<u8>,
    /// The length in whole seconds (rounded, at least 1): the `Seconds` of the item and of the upload.
    pub seconds: u32,
    /// The exact length.
    pub length: f64,
    pub channels: u8,
    /// The sound was longer than the limit and was cut (with a fade-out).
    pub cut: bool,
    /// The gain normalisation applied, dB.
    pub gain_db: f64,
    /// How it was encoded.
    pub step: Step,
    /// It was made smaller than the wanted quality to fit the byte limit (lower quality, then mono).
    pub compressed: bool,
}

/// Progress of [`process`], for the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Decoding,
    Resampling,
    Normalising,
    Encoding,
}

/// The whole pipeline over a file on disk (the extension is the decoder's hint; a video file's sound is used).
pub fn process_file(path: &Path, opts: &Options, progress: &mut dyn FnMut(Stage)) -> Result<Disc, AudioError> {
    let (file, ext) = open_input(path)?;
    demux::quiet(progress, |h| {
        (h.stage)(Stage::Decoding);
        let pcm = decode_part(Box::new(file), ext.as_deref(), 0, opts.max_secs, h)?;
        finish(pcm, opts, None, h)
    })
}

fn open_input(path: &Path) -> Result<(std::fs::File, Option<String>), AudioError> {
    let len = std::fs::metadata(path).map_err(|e| AudioError::Io(e.to_string()))?.len();
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    // (a video's picture is skipped, not read into memory: it may be a film)
    if len > if is_video_ext(ext.as_deref()) { MAX_VIDEO_BYTES } else { MAX_INPUT_BYTES } {
        return Err(AudioError::InputTooBig);
    }
    let file = std::fs::File::open(path).map_err(|e| AudioError::Io(e.to_string()))?;
    Ok((file, ext))
}

/// LATHE-UI: the pipeline over the part `start..end` (seconds of the file) of a file on disk. Only the part is resampled, levelled and encoded (the decoder reads
/// up to `end`); a part longer than `opts.max_secs` is cut there with the usual fade-out, and a part that begins or ends inside the sound gets a 10 ms fade at that
/// edge (no click).
pub fn process_file_range(path: &Path, opts: &Options, range: (f64, f64), progress: &mut dyn FnMut(Stage)) -> Result<Disc, AudioError> {
    demux::quiet(progress, |h| process_file_range_with(path, opts, range, h))
}

/// [`process_file_range`] with a progress and a cancel (LATHE-VIDEO: it runs on a worker thread of the screen).
pub fn process_file_range_with(path: &Path, opts: &Options, range: (f64, f64), hooks: &mut Hooks) -> Result<Disc, AudioError> {
    let (file, ext) = open_input(path)?;
    (hooks.stage)(Stage::Decoding);
    let (skip, take) = range_decode_secs(range);
    let pcm = decode_part(Box::new(file), ext.as_deref(), skip, take, hooks)?;
    // (the part before `skip` was not kept: the range counts from there)
    finish(pcm, opts, Some((range.0 - skip as f64, range.1 - skip as f64)), hooks)
}

/// [`process_file_range`] over bytes in memory.
pub fn process_range(bytes: Vec<u8>, ext: Option<&str>, opts: &Options, range: (f64, f64), progress: &mut dyn FnMut(Stage)) -> Result<Disc, AudioError> {
    if bytes.len() as u64 > MAX_INPUT_BYTES {
        return Err(AudioError::InputTooBig);
    }
    demux::quiet(progress, |h| {
        (h.stage)(Stage::Decoding);
        let (skip, take) = range_decode_secs(range);
        let pcm = decode_part(Box::new(std::io::Cursor::new(bytes)), ext, skip, take, h)?;
        finish(pcm, opts, Some((range.0 - skip as f64, range.1 - skip as f64)), h)
    })
}

/// What the decoder keeps for a range `start..end`: `(skip, take)`, the whole seconds before the range that are dropped (all but one second of lead-in, so
/// a long file's late part is not held in memory) and the seconds kept from there (to a second past the end: the resampler's context and the "sound goes on"
/// test).
fn range_decode_secs(range: (f64, f64)) -> (u32, u32) {
    let end = (range.1.max(0.0).ceil() as u32).saturating_add(1).clamp(1, ANALYSE_MAX_SECS + 1);
    let skip = (range.0.max(0.0).floor() as u32).saturating_sub(1).min(end - 1);
    (skip, end - skip)
}

/// The edge fade of a crop, seconds.
pub const EDGE_FADE_SECS: f64 = 0.01;

/// The whole pipeline over bytes in memory.
pub fn process(bytes: Vec<u8>, ext: Option<&str>, opts: &Options, progress: &mut dyn FnMut(Stage)) -> Result<Disc, AudioError> {
    if bytes.len() as u64 > MAX_INPUT_BYTES {
        return Err(AudioError::InputTooBig);
    }
    demux::quiet(progress, |h| {
        (h.stage)(Stage::Decoding);
        let pcm = decode_part(Box::new(std::io::Cursor::new(bytes)), ext, 0, opts.max_secs, h)?;
        finish(pcm, opts, None, h)
    })
}

fn finish(mut pcm: Pcm, opts: &Options, crop: Option<(f64, f64)>, hooks: &mut Hooks) -> Result<Disc, AudioError> {
    if pcm.frames() == 0 {
        return Err(AudioError::Empty);
    }
    let mut cut = pcm.cut;
    // the part to keep (in source frames); the sound goes on after it when the decoder had more
    let (mut fade_in, mut fade_end) = (false, false);
    let mut over = false;
    if let Some((start, end)) = crop {
        let total = pcm.frames();
        let a = ((start.max(0.0) * pcm.rate as f64).floor() as usize).min(total.saturating_sub(1));
        let b = ((end.max(0.0) * pcm.rate as f64).ceil() as usize).clamp(a + 1, total);
        // (a part that starts at the file's very start has nothing before it; one cut out of a dropped lead-in always has)
        fade_in = a > 0;
        fade_end = b < total;
        over = (b - a) as f64 / pcm.rate as f64 > opts.max_secs as f64;
        for c in &mut pcm.channels {
            c.truncate(b);
            c.drain(..a);
        }
        cut = false;
    }
    (hooks.stage)(Stage::Resampling);
    let mut chans = downmix(pcm.channels);
    if pcm.rate != RATE {
        chans = chans.iter().map(|c| resample(c, pcm.rate, RATE)).collect();
    }
    // (the cut is exact after resampling: at most max_secs)
    let max_frames = opts.max_secs as usize * RATE as usize;
    for c in &mut chans {
        c.truncate(max_frames);
    }
    if chans[0].is_empty() {
        return Err(AudioError::Empty);
    }
    if (hooks.cancelled)() {
        return Err(AudioError::Cancelled);
    }
    if over {
        cut = true;
    }
    let edge = (EDGE_FADE_SECS * RATE as f64) as usize;
    if fade_in {
        fade_in_frames(&mut chans, edge);
    }
    if cut {
        fade_out(&mut chans, (FADE_SECS * RATE as f64) as usize);
    } else if fade_end {
        fade_out(&mut chans, edge);
    }
    (hooks.stage)(Stage::Normalising);
    let gain_db = if opts.normalise { normalise(&mut chans, RATE) } else { 0.0 };
    clamp(&mut chans);
    (hooks.stage)(Stage::Encoding);
    let mono = to_mono(&chans);
    let steps = ladder(opts.quality, chans.len() > 1);
    let cancelled = hooks.cancelled;
    let fitted = fit_to_size(&steps, opts.max_bytes, &mut |step| encode_vorbis_with(if step.mono { &mono } else { &chans }, RATE, step.quality, cancelled), cancelled)?;
    let length = chans[0].len() as f64 / RATE as f64;
    let channels = if fitted.step.mono { 1 } else { chans.len() as u8 };
    Ok(Disc { ogg: fitted.ogg, seconds: (length.round() as u32).max(1), length, channels, cut, gain_db, step: fitted.step, compressed: fitted.compressed })
}

/// Decodes the first audio track of a file, at most `max_secs` seconds (more is not decoded: `cut`).
pub fn decode(source: Box<dyn symphonia::core::io::MediaSource>, ext: Option<&str>, max_secs: u32) -> Result<Pcm, AudioError> {
    demux::quiet(&mut |_| {}, |h| decode_part(source, ext, 0, max_secs, h))
}

/// [`decode`] for the part of the sound from `skip_secs` on (what comes before is dropped as it is decoded), at most `max_secs` seconds of it.
fn decode_part(source: Box<dyn symphonia::core::io::MediaSource>, ext: Option<&str>, skip_secs: u32, max_secs: u32, hooks: &mut Hooks) -> Result<Pcm, AudioError> {
    let mut channels: Vec<Vec<f32>> = Vec::new();
    let mut cut = false;
    let mut rate = 0;
    // frames still to drop from the front
    let mut skip_left: Option<usize> = None;
    let mut ring: Vec<Vec<f32>> = Vec::new();
    demux::decode_blocks(source, ext, hooks, &mut |b: &Block| {
        if channels.is_empty() {
            channels = vec![Vec::new(); b.channels];
            rate = b.rate;
        }
        let n = b.channels;
        let skip = skip_left.get_or_insert(skip_secs as usize * rate as usize);
        let drop = (*skip).min(b.samples.len() / n);
        *skip -= drop;
        // (what is dropped is not lost for good: the last second of it stands in when the range starts past the end of the sound)
        if drop > 0 {
            if ring.is_empty() {
                ring = vec![Vec::new(); n];
            }
            for frame in b.samples[..drop * n].chunks_exact(n) {
                for (c, s) in ring.iter_mut().zip(frame) {
                    c.push(*s);
                }
            }
            let keep = rate as usize;
            if ring[0].len() > 2 * keep {
                for c in &mut ring {
                    c.drain(..c.len() - keep);
                }
            }
        }
        for frame in b.samples[drop * n..].chunks_exact(n) {
            for (c, s) in channels.iter_mut().zip(frame) {
                c.push(*s);
            }
        }
        // a little over the limit, so the resampler has the samples round the cut
        let limit = (max_secs as u64 * rate as u64 + rate as u64 / 10) as usize;
        if channels[0].len() >= limit {
            for c in &mut channels {
                c.truncate(limit);
            }
            cut = true;
            return false;
        }
        true
    })?;
    if channels.first().is_none_or(Vec::is_empty) && !ring.is_empty() {
        let keep = rate as usize;
        for c in &mut ring {
            let from = c.len().saturating_sub(keep);
            c.drain(..from);
        }
        channels = ring;
    }
    if channels.is_empty() || channels[0].is_empty() {
        return Err(AudioError::Empty);
    }
    Ok(Pcm { rate, channels, cut })
}

/// More than two channels -> stereo (the even channels to the left, the odd to the right, averaged); mono and stereo stay.
pub fn downmix(channels: Vec<Vec<f32>>) -> Vec<Vec<f32>> {
    if channels.len() <= 2 {
        return channels;
    }
    let frames = channels[0].len();
    let mut out = vec![vec![0.0f32; frames]; 2];
    let counts = [channels.len().div_ceil(2) as f32, (channels.len() / 2) as f32];
    for (i, c) in channels.iter().enumerate() {
        let side = i % 2;
        for (o, s) in out[side].iter_mut().zip(c) {
            *o += *s / counts[side];
        }
    }
    out
}

/// Half the width of the resampling filter, in input samples at the lower rate.
const SINC_HALF: usize = 16;

/// The fractional positions the resampling filter is tabulated for.
const PHASES: usize = 1024;

/// Band-limited resampling of one channel from `from` to `to` Hz: a Blackman-windowed sinc, cut off at 95 % of the lower Nyquist rate, tabulated for
/// [`PHASES`] fractional positions (each row normalised, so a constant level stays the same).
pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() || from == 0 || to == 0 {
        return input.to_vec();
    }
    let ratio = to as f64 / from as f64;
    let out_len = ((input.len() as f64) * ratio).round() as usize;
    // the filter's scale: below 1 when going down (it widens to keep the output band-limited)
    let scale = ratio.min(1.0) * 0.95;
    let half = (SINC_HALF as f64 / scale).ceil() as usize;
    let taps = 2 * half;
    // row p, tap j: the weight of input sample `centre - half + 1 + j` for an output at `centre + p / PHASES`
    let mut table = vec![0.0f32; (PHASES + 1) * taps];
    let mut w = vec![0.0f64; taps];
    for p in 0..=PHASES {
        let frac = p as f64 / PHASES as f64;
        let mut sum = 0.0f64;
        for (j, wj) in w.iter_mut().enumerate() {
            let x = frac + half as f64 - 1.0 - j as f64;
            *wj = window(x / half as f64) * sinc(x * scale);
            sum += *wj;
        }
        for (r, wj) in table[p * taps..(p + 1) * taps].iter_mut().zip(&w) {
            *r = (wj / sum) as f32;
        }
    }
    let mut out = Vec::with_capacity(out_len);
    let n = input.len() as isize;
    for k in 0..out_len {
        let t = k as f64 / ratio;
        let centre = t.floor() as isize;
        let p = ((t - centre as f64) * PHASES as f64).round() as usize;
        let row = &table[p * taps..(p + 1) * taps];
        let first = centre - half as isize + 1;
        let mut acc = 0.0f32;
        if first >= 0 && first + taps as isize <= n {
            let src = &input[first as usize..first as usize + taps];
            for (a, b) in src.iter().zip(row) {
                acc += a * b;
            }
        } else {
            for (j, wt) in row.iter().enumerate() {
                let i = first + j as isize;
                if (0..n).contains(&i) {
                    acc += input[i as usize] * wt;
                }
            }
        }
        out.push(acc);
    }
    out
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        let p = std::f64::consts::PI * x;
        p.sin() / p
    }
}

/// Blackman window over -1..=1.
fn window(x: f64) -> f64 {
    if x.abs() >= 1.0 {
        return 0.0;
    }
    let a = std::f64::consts::PI * (x + 1.0);
    0.42 - 0.5 * a.cos() + 0.08 * (2.0 * a).cos()
}

/// A linear fade to silence over the last `frames`.
pub fn fade_out(chans: &mut [Vec<f32>], frames: usize) {
    for c in chans {
        let n = c.len();
        let f = frames.min(n);
        for i in 0..f {
            c[n - f + i] *= 1.0 - (i + 1) as f32 / f as f32;
        }
    }
}

/// A linear fade up from silence over the first `frames`.
pub fn fade_in_frames(chans: &mut [Vec<f32>], frames: usize) {
    for c in chans {
        let f = frames.min(c.len());
        for (i, s) in c.iter_mut().take(f).enumerate() {
            *s *= (i + 1) as f32 / f as f32;
        }
    }
}

/// The integrated loudness (EBU R128), LUFS; `None` for silence.
pub fn loudness(chans: &[Vec<f32>], rate: u32) -> Option<f64> {
    let n = chans.len() as u32;
    let mut m = ebur128::EbuR128::new(n, rate, ebur128::Mode::I).ok()?;
    let refs: Vec<&[f32]> = chans.iter().map(Vec::as_slice).collect();
    m.add_frames_planar_f32(&refs).ok()?;
    let l = m.loudness_global().ok()?;
    l.is_finite().then_some(l)
}

/// Brings the sound to [`TARGET_LUFS`] (at most [`MAX_GAIN_DB`] up), then down as far as the peak needs to stay under [`PEAK_LIMIT`]. Returns the gain, dB.
pub fn normalise(chans: &mut [Vec<f32>], rate: u32) -> f64 {
    let Some(l) = loudness(chans, rate) else { return 0.0 };
    let mut gain_db = (TARGET_LUFS - l).min(MAX_GAIN_DB);
    let peak = chans.iter().flat_map(|c| c.iter()).fold(0.0f32, |m, s| m.max(s.abs())) as f64;
    if peak > 0.0 {
        let peak_db = 20.0 * (PEAK_LIMIT as f64 / peak).log10();
        gain_db = gain_db.min(peak_db);
    }
    let g = 10f64.powf(gain_db / 20.0) as f32;
    for c in chans.iter_mut() {
        for s in c.iter_mut() {
            *s *= g;
        }
    }
    gain_db
}

fn clamp(chans: &mut [Vec<f32>]) {
    for c in chans {
        for s in c.iter_mut() {
            *s = s.clamp(-1.0, 1.0);
        }
    }
}

/// The serial number of the Ogg stream: fixed, so the same sound gives the same bytes (and the same hash: a re-upload is free).
const OGG_SERIAL: i32 = 0x4d43_5253;

/// Encodes planar samples as Ogg Vorbis.
pub fn encode_vorbis(chans: &[Vec<f32>], rate: u32, quality: f32) -> Result<Vec<u8>, AudioError> {
    encode_vorbis_with(chans, rate, quality, &|| false)
}

/// [`encode_vorbis`] that stops with [`AudioError::Cancelled`] when `cancelled` says so (asked every few blocks).
pub fn encode_vorbis_with(chans: &[Vec<f32>], rate: u32, quality: f32, cancelled: &dyn Fn() -> bool) -> Result<Vec<u8>, AudioError> {
    use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoderBuilder};
    let enc = |e: vorbis_rs::VorbisError| AudioError::Encode(e.to_string());
    let rate_nz = NonZeroU32::new(rate).ok_or(AudioError::Empty)?;
    let n = NonZeroU8::new(chans.len() as u8).ok_or(AudioError::Empty)?;
    let mut out = Vec::new();
    {
        let mut builder = VorbisEncoderBuilder::new_with_serial(rate_nz, n, &mut out, OGG_SERIAL);
        builder.bitrate_management_strategy(VorbisBitrateManagementStrategy::QualityVbr { target_quality: quality.clamp(-0.1, 1.0) });
        let mut encoder = builder.build().map_err(enc)?;
        let frames = chans[0].len();
        let mut at = 0;
        while at < frames {
            if (at / 4096) % 64 == 0 && cancelled() {
                return Err(AudioError::Cancelled);
            }
            let end = (at + 4096).min(frames);
            let block: Vec<&[f32]> = chans.iter().map(|c| &c[at..end]).collect();
            encoder.encode_audio_block(&block).map_err(enc)?;
            at = end;
        }
        encoder.finish().map_err(enc)?;
    }
    Ok(out)
}

/// Decodes an Ogg Vorbis file with lewton (what the clients and the server use): rate, channels, interleaved samples.
pub fn decode_ogg(bytes: &[u8]) -> Result<(u32, usize, Vec<i16>), String> {
    let mut r = lewton::inside_ogg::OggStreamReader::new(std::io::Cursor::new(bytes)).map_err(|e| format!("{e:?}"))?;
    let channels = r.ident_hdr.audio_channels as usize;
    let rate = r.ident_hdr.audio_sample_rate;
    let mut data = Vec::new();
    while let Some(p) = r.read_dec_packet_itl().map_err(|e| format!("{e:?}"))? {
        data.extend_from_slice(&p);
    }
    Ok((rate, channels, data))
}

// ---------------------------------------------------------------------------------------------------------------- the waveform (LATHE-UI)

/// The longest file the waveform reads, seconds (a longer file shows its first three hours: a film).
pub const ANALYSE_MAX_SECS: u32 = 10_800;
/// One peak value covers this many seconds of the sound.
pub const PEAK_SECS: f64 = 0.01;

/// What the Disc Lathe shows of a file: its length and the loudest sample of every [`PEAK_SECS`] (0..=1, over all channels). The sound itself is not kept
/// (a three-hour file would be about 2 GB decoded): the chosen part is decoded again when it is previewed or written.
#[derive(Clone, Debug, PartialEq)]
pub struct Waveform {
    /// The length read, seconds.
    pub length: f64,
    /// The file is longer than [`ANALYSE_MAX_SECS`].
    pub truncated: bool,
    pub peaks: Vec<f32>,
}

impl Waveform {
    /// `n` columns for the stretch `from..to` (seconds): the loudest peak of each column's share, 0..=1. A stretch past the end is silent.
    pub fn columns(&self, from: f64, to: f64, n: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; n];
        if n == 0 || to <= from || self.peaks.is_empty() {
            return out;
        }
        let per = (to - from) / n as f64;
        for (i, o) in out.iter_mut().enumerate() {
            let a = ((from + per * i as f64) / PEAK_SECS).floor().max(0.0) as usize;
            let b = (((from + per * (i + 1) as f64) / PEAK_SECS).ceil().max(0.0) as usize).max(a + 1).min(self.peaks.len());
            if a < b {
                *o = self.peaks[a..b].iter().fold(0.0f32, |m, p| m.max(*p));
            }
        }
        out
    }
}

/// The peaks of a stream of decoded blocks.
struct Peaker {
    rate: u32,
    per: usize,
    left: usize,
    cur: f32,
    frames: u64,
    peaks: Vec<f32>,
}

/// The waveform of a file on disk (decoded at most [`ANALYSE_MAX_SECS`] seconds, block by block).
pub fn analyse_file(path: &Path) -> Result<Waveform, AudioError> {
    demux::quiet(&mut |_| {}, |h| analyse_file_with(path, h))
}

/// [`analyse_file`] with a progress and a cancel (LATHE-VIDEO: a film's sound takes a while).
pub fn analyse_file_with(path: &Path, hooks: &mut Hooks) -> Result<Waveform, AudioError> {
    let (file, ext) = open_input(path)?;
    analyse(Box::new(file), ext.as_deref(), hooks)
}

/// The waveform of bytes in memory.
pub fn analyse_bytes(bytes: Vec<u8>, ext: Option<&str>) -> Result<Waveform, AudioError> {
    if bytes.len() as u64 > MAX_INPUT_BYTES {
        return Err(AudioError::InputTooBig);
    }
    demux::quiet(&mut |_| {}, |h| analyse(Box::new(std::io::Cursor::new(bytes)), ext, h))
}

fn analyse(source: Box<dyn symphonia::core::io::MediaSource>, ext: Option<&str>, hooks: &mut Hooks) -> Result<Waveform, AudioError> {
    let mut p = Peaker { rate: 0, per: 0, left: 0, cur: 0.0, frames: 0, peaks: Vec::new() };
    let mut truncated = false;
    demux::decode_blocks(source, ext, hooks, &mut |b: &Block| {
        let (rate, n, samples) = (b.rate, b.channels, b.samples);
        if p.rate == 0 {
            p.rate = rate;
            p.per = ((rate as f64 * PEAK_SECS).round() as usize).max(1);
            p.left = p.per;
        }
        for frame in samples.chunks_exact(n) {
            p.cur = frame.iter().fold(p.cur, |m, s| m.max(s.abs()));
            p.frames += 1;
            p.left -= 1;
            if p.left == 0 {
                p.peaks.push(p.cur.min(1.0));
                p.cur = 0.0;
                p.left = p.per;
            }
        }
        if p.frames >= ANALYSE_MAX_SECS as u64 * rate as u64 {
            truncated = true;
            return false;
        }
        true
    })?;
    if p.frames == 0 {
        return Err(AudioError::Empty);
    }
    if p.left != p.per {
        p.peaks.push(p.cur.min(1.0));
    }
    Ok(Waveform { length: p.frames as f64 / p.rate as f64, truncated, peaks: p.peaks })
}

// ---------------------------------------------------------------------------------------------------------------- the selected range (LATHE-UI)

/// The shortest range the lathe keeps, seconds.
pub const MIN_RANGE_SECS: f64 = 1.0;

/// The range a file starts with: from the beginning, as long as the disc may be.
pub fn initial_range(length: f64, max_secs: f64) -> (f64, f64) {
    (0.0, length.min(max_secs).max(0.0))
}

/// The range after the start handle was dragged to `t`: inside the file, at least [`MIN_RANGE_SECS`] (or the whole file if it is shorter) before the end, and
/// no more than `max_secs` before it (the handle stops where the range would be too long for the disc).
pub fn move_start(range: (f64, f64), t: f64, length: f64, max_secs: f64) -> (f64, f64) {
    let (_, end) = clamp_range(range, length, max_secs);
    let min = MIN_RANGE_SECS.min(end);
    let lo = (end - max_secs).max(0.0);
    let hi = (end - min).max(lo);
    (t.clamp(lo, hi), end)
}

/// The range after the end handle was dragged to `t`: at least [`MIN_RANGE_SECS`] after the start, inside the file, and no more than `max_secs` after the start.
pub fn move_end(range: (f64, f64), t: f64, length: f64, max_secs: f64) -> (f64, f64) {
    let (start, _) = clamp_range(range, length, max_secs);
    let lo = (start + MIN_RANGE_SECS).min(length);
    let hi = (start + max_secs).min(length).max(lo);
    (start, t.clamp(lo, hi))
}

/// The range after the whole window was dragged so that it starts at `t` (the same length, kept inside the file).
pub fn move_window(range: (f64, f64), t: f64, length: f64) -> (f64, f64) {
    let len = (range.1 - range.0).clamp(0.0, length.max(0.0));
    let start = t.clamp(0.0, (length - len).max(0.0));
    (start, start + len)
}

/// A range made valid: inside `0..length`, start before end, not longer than `max_secs` (the end gives way).
pub fn clamp_range(range: (f64, f64), length: f64, max_secs: f64) -> (f64, f64) {
    let start = range.0.clamp(0.0, length.max(0.0));
    let end = range.1.clamp(start, length.max(0.0)).min(start + max_secs);
    (start, end)
}

/// Whether the range fits a disc of at most `max_secs` and lies inside the file.
pub fn range_fits(range: (f64, f64), length: f64, max_secs: f64) -> bool {
    range.0 >= 0.0 && range.1 <= length + 1e-9 && range.1 > range.0 && range.1 - range.0 <= max_secs + 1e-9
}

/// "m:ss.t" (tenths).
pub fn mmss_tenths(secs: f64) -> String {
    let tenths = (secs.max(0.0) * 10.0).round() as u64;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

/// "m:ss".
pub fn mmss(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod video_tests;
