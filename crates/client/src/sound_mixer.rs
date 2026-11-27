//! The audio output of the client (D177): Ogg Vorbis decoding (lewton) and a small software mixer behind a `cpal` stream, in
//! place of paulscode's OpenAL library. The mixer reproduces what 1.6.4 asks of OpenAL: a source with a position and a
//! maximum distance (`ATTENUATION_LINEAR`: the gain falls linearly from 1 at the listener to 0 at the range), a pitch
//! (playback speed), a volume, and the listener's position and orientation; streams (music, records) play beside the
//! sound effects. Sound files stay the user's own (never committed).

use crate::sound::{Kind, Listener, NewVoice, Output, RecKey};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use crate::audio_stats::MixerStats;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// A decoded Ogg file: interleaved 16 bit samples.
pub struct Decoded {
    pub rate: u32,
    pub channels: usize,
    pub data: Vec<i16>,
}

/// Decodes an Ogg Vorbis file (`CodecJOrbis`).
pub fn decode_ogg(bytes: &[u8]) -> Result<Decoded, String> {
    let mut r = lewton::inside_ogg::OggStreamReader::new(std::io::Cursor::new(bytes)).map_err(|e| format!("{e:?}"))?;
    let channels = r.ident_hdr.audio_channels as usize;
    let rate = r.ident_hdr.audio_sample_rate;
    let mut data = Vec::new();
    while let Some(p) = r.read_dec_packet_itl().map_err(|e| format!("{e:?}"))? {
        data.extend_from_slice(&p);
    }
    Ok(Decoded { rate, channels: channels.max(1), data })
}

/// The samples of a voice: decoded whole (sound effects, music) or the window of a streamed record ([`crate::sound_stream`]).
pub enum Pcm {
    Mem(Arc<Decoded>),
    Stream(crate::sound_stream::RecordStream),
}

impl From<Arc<Decoded>> for Pcm {
    fn from(d: Arc<Decoded>) -> Pcm {
        Pcm::Mem(d)
    }
}

impl From<crate::sound_stream::RecordStream> for Pcm {
    fn from(s: crate::sound_stream::RecordStream) -> Pcm {
        Pcm::Stream(s)
    }
}

/// What the mix loop reads of a [`Pcm`] for one callback.
enum View<'a> {
    Mem(&'a Decoded),
    Win(std::sync::MutexGuard<'a, crate::sound_stream::Window>, usize),
}

impl View<'_> {
    /// `(the frame after the last one that can be read now, the file ends there)`.
    fn extent(&self) -> (usize, bool) {
        match self {
            View::Mem(d) => (d.data.len() / d.channels.max(1), true),
            View::Win(w, ch) => (w.base + w.data.len() / ch, w.done),
        }
    }

    /// The first frame that can be read.
    fn base(&self) -> usize {
        match self {
            View::Mem(_) => 0,
            View::Win(w, _) => w.base,
        }
    }

    fn at(&self, frame: usize, c: usize) -> f32 {
        let s = match self {
            View::Mem(d) => d.data[frame * d.channels + c.min(d.channels - 1)],
            View::Win(w, ch) => w.data[(frame - w.base) * ch + c.min(ch - 1)],
        };
        s as f32 * (1.0 / 32768.0)
    }
}

impl Pcm {
    fn rate(&self) -> u32 {
        match self {
            Pcm::Mem(d) => d.rate,
            Pcm::Stream(s) => s.rate(),
        }
    }

    fn channels(&self) -> usize {
        match self {
            Pcm::Mem(d) => d.channels,
            Pcm::Stream(s) => s.channels(),
        }
    }

    /// The length in frames, when it is known (a streamed file's is not until it has been decoded).
    fn known_frames(&self) -> Option<usize> {
        match self {
            Pcm::Mem(d) => Some(d.data.len() / d.channels.max(1)),
            Pcm::Stream(_) => None,
        }
    }

    fn view(&self) -> View<'_> {
        match self {
            Pcm::Mem(d) => View::Mem(d),
            Pcm::Stream(s) => View::Win(s.lock(), s.channels()),
        }
    }
}

struct Voice {
    /// A looping source of an entity: its key, and it starts over at its end.
    key: Option<i32>,
    kind: Kind,
    data: Pcm,
    /// The position in source frames.
    pos: f64,
    pitch: f32,
    gain: f32,
    spatial: Option<([f32; 3], f32)>,
    /// The gain per side that was last mixed (see [`RAMP_SECONDS`]); a voice starts at its target (`fresh`).
    cur: (f32, f32),
    fresh: bool,
    /// Stopped: the gain falls to 0 over the ramp, then the voice goes (a cut mid-waveform is a click).
    stopping: bool,
    /// JUKEBOX-MULTI: the jukebox a record stream belongs to (`None`: the one vanilla record stream, music, a sound effect).
    rec: Option<RecKey>,
    /// JUKEBOX-MULTI: a record beyond the nearest few is silent but goes on (its position advances, so it is in step when it comes near).
    muted: bool,
    /// VOICE-CAP: a priority sound effect (volume > 1 at the game), counted apart for its 28 cap.
    priority: bool,
}

impl Voice {
    fn new(key: Option<i32>, kind: Kind, data: impl Into<Pcm>, pitch: f32, gain: f32, spatial: Option<([f32; 3], f32)>) -> Self {
        Self { key, kind, data: data.into(), pos: 0.0, pitch, gain, spatial, cur: (0.0, 0.0), fresh: true, stopping: false, rec: None, muted: false, priority: false }
    }
}

/// The time a voice's gain takes to move over its whole range (0 to 1): a gain that jumps (a stop, the minecart's volume from one
/// tick to the next, a source moving) is a step in the output, which is a click (P7-2). OpenAL's sources do not step; this is the
/// smoothing of its mixer.
pub const RAMP_SECONDS: f32 = 0.02;

struct State {
    voices: Vec<Voice>,
    listener: Listener,
    /// Streams being decoded (they are "playing" for the music timer).
    pending: [bool; 3],
    /// Bumped by every stop of a kind: a stream whose decoding started before the stop is not played when it is ready (CUSTOM-ART: a disc ejected while it
    /// still decodes stays silent).
    stopped: [u32; 3],
    /// JUKEBOX-MULTI: the record streams being decoded, by jukebox, with the number of the request (a stream whose request was replaced or stopped is not played
    /// when it is ready), the counter of the requests, and the jukeboxes whose record is muted.
    rec_pending: HashMap<RecKey, u32>,
    rec_ctr: u32,
    rec_muted: HashSet<RecKey>,
    /// `SoundEngine.pause()`: the looping sources hold still.
    loops_paused: bool,
    /// VOICE: the streaming sources (other players' voices, the mic test) and the one small reverb they share.
    streams: Vec<StreamVoice>,
    reverb: Option<mc_voice::reverb::Reverb>,
    /// Frames the reverb still has to run after the last send (its tail).
    reverb_left: u32,
    /// Scratch buffers of the stream mix (kept so the audio callback does not allocate).
    stream_wet: Vec<f32>,
    stream_scratch: Vec<f32>,
    /// The output before the streams were mixed in, and the last sample of the voice signal alone (the step counters of [`MixerStats`]).
    stream_before: Vec<f32>,
    last_voice: [f32; 2],
    /// DIRECTIONAL-MUSIC: the record stream is positioned in 3D (a stereo record is mixed down to mono and panned by its direction); off, a
    /// stereo record plays as it is, with the distance gain only (OpenAL does not position a stereo buffer).
    directional_records: bool,
    /// SND-FIX S7: the looping sources whose file is still being read and decoded (by entity key): what they will start with, and the number of the
    /// request (a loop that was stopped or asked for again meanwhile is not started when the file is ready).
    loop_pending: HashMap<i32, LoopWait>,
    loop_ticket: u32,
}

/// A looping source waiting for its file (see [`State::loop_pending`]).
struct LoopWait {
    ticket: u32,
    pitch: f32,
    gain: f32,
    spatial: Option<([f32; 3], f32)>,
}

/// CLI-CPU-SMALL: the listener the game thread sets every frame, readable by the audio callback without either side taking a lock (a seqlock over
/// nine `f32` bit patterns: one writer at a time, the reader retries while a write is in flight). Before, `set_listener` took the mixer's state
/// lock, which the callback holds for the whole mix, so the frame thread waited for the mixer on random frames.
struct ListenerCell {
    seq: AtomicU32,
    v: [AtomicU32; 9],
}

impl ListenerCell {
    fn new(l: Listener) -> Self {
        let c = Self { seq: AtomicU32::new(0), v: Default::default() };
        c.store(l);
        c
    }

    fn store(&self, l: Listener) {
        let s = loop {
            let s = self.seq.load(Ordering::Relaxed);
            if s & 1 == 0 && self.seq.compare_exchange_weak(s, s.wrapping_add(1), Ordering::Acquire, Ordering::Relaxed).is_ok() {
                break s;
            }
            std::hint::spin_loop();
        };
        for (slot, x) in self.v.iter().zip(l.pos.iter().chain(l.at.iter()).chain(l.up.iter())) {
            slot.store(x.to_bits(), Ordering::Relaxed);
        }
        self.seq.store(s.wrapping_add(2), Ordering::Release);
    }

    /// The last stored listener; `None` when a write stayed in flight for a whole bounded spin (the caller keeps the one it had).
    fn load(&self) -> Option<Listener> {
        for _ in 0..256 {
            let s1 = self.seq.load(Ordering::Acquire);
            if s1 & 1 == 1 {
                std::hint::spin_loop();
                continue;
            }
            let mut f = [0.0f32; 9];
            for (x, slot) in f.iter_mut().zip(self.v.iter()) {
                *x = f32::from_bits(slot.load(Ordering::Relaxed));
            }
            std::sync::atomic::fence(Ordering::Acquire);
            if self.seq.load(Ordering::Relaxed) == s1 {
                return Some(Listener { pos: [f[0], f[1], f[2]], at: [f[3], f[4], f[5]], up: [f[6], f[7], f[8]] });
            }
        }
        None
    }
}

/// The sound effects playing (not loops, not fading out).
fn count_sfx(s: &State) -> usize {
    s.voices.iter().filter(|v| v.kind == Kind::Sfx && v.key.is_none() && !v.stopping).count()
}

/// VOICE-CAP: the priority sound effects in `s` (see [`count_sfx`]).
fn count_prio(s: &State) -> usize {
    s.voices.iter().filter(|v| v.kind == Kind::Sfx && v.key.is_none() && !v.stopping && v.priority).count()
}

/// CLI-CPU-SMALL: a voice the game thread started, waiting for the mixer to take it (see [`Mixer::incoming`]).
enum Incoming {
    /// A sound effect.
    Sfx(Voice),
}

/// The shared mixer: the audio callback and the game thread both reach it.
pub struct Mixer {
    state: Mutex<State>,
    /// CLI-CPU-SMALL: the listener (see [`ListenerCell`]); [`Mixer::fill`] reads it once at its top into `State::listener`.
    listener: ListenerCell,
    /// CLI-CPU-SMALL: voices the game thread started since the last time the state was locked. The state lock is held by the audio callback for a whole
    /// mix, so a new sound effect waits here (a lock that is never held for more than a push) and every locker of the state ([`Mixer::st`], so the
    /// callback first of all) takes the batch in before it looks at the voices: the order of events is the one the direct pushes had.
    incoming: Mutex<Vec<Incoming>>,
    /// The length of `incoming`, and how many of it are sound effects (checked without the lock).
    queued: AtomicUsize,
    queued_sfx: AtomicUsize,
    /// VOICE-CAP: the priority ones among the queued sound effects, and the priority count as of the last mix (see `sfx_cached`).
    queued_prio: AtomicUsize,
    prio_cached: AtomicUsize,
    /// The number of sound effects playing as of the end of the last mix ([`Output::sfx_voices`] when the state is busy).
    sfx_cached: AtomicUsize,
    /// The output device's sample rate (a device that was lost and opened again can have another one: [`Mixer::set_rate`]).
    rate: std::sync::atomic::AtomicU32,
    /// Counters for the flight recorder (see [`crate::audio_stats`]).
    pub stats: crate::audio_stats::MixerStats,
}

/// `Source.calculateGain` for `ATTENUATION_LINEAR` (OpenAL's `AL_LINEAR_DISTANCE_CLAMPED` with a reference distance of 0).
pub fn attenuation(distance: f32, range: f32) -> f32 {
    if distance <= 0.0 {
        1.0
    } else if distance >= range {
        0.0
    } else {
        1.0 - distance / range
    }
}

/// The left and right gain of a source at `rel` (the vector from the listener) for a listener facing `at` with `up`
/// (right = at x up).
pub fn pan_gains(rel: [f32; 3], at: [f32; 3], up: [f32; 3]) -> (f32, f32) {
    let right = [at[1] * up[2] - at[2] * up[1], at[2] * up[0] - at[0] * up[2], at[0] * up[1] - at[1] * up[0]];
    let len = (rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2]).sqrt();
    let p = if len > 1.0e-4 { ((rel[0] * right[0] + rel[1] * right[1] + rel[2] * right[2]) / len).clamp(-1.0, 1.0) } else { 0.0 };
    let a = (p + 1.0) * std::f32::consts::FRAC_PI_4;
    // OpenAL Soft pans a mono source with a constant-power law: straight ahead each side gets 1/sqrt(2), a source at the side
    // of the head gets 1 on that side and 0 on the other (a sqrt(2) on top made every positioned sound 3 dB too loud)
    (a.cos(), a.sin())
}

/// The left and right gain of a voice. No place: its gain on both sides. Placed: the linear distance gain times its gain, and the constant-power pan
/// of its direction; a stereo buffer is not positioned (OpenAL), unless `position_stereo` (DIRECTIONAL-MUSIC: the caller mixes it down to mono).
pub fn voice_gains(spatial: Option<([f32; 3], f32)>, gain: f32, channels: usize, position_stereo: bool, l: &Listener) -> (f32, f32) {
    match spatial {
        Some((p, range)) => {
            let rel = [p[0] - l.pos[0], p[1] - l.pos[1], p[2] - l.pos[2]];
            let d = (rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2]).sqrt();
            let a = attenuation(d, range) * gain;
            // OpenAL does not position a stereo buffer: it plays as it is, with the source's gain
            if channels >= 2 && !position_stereo {
                (a, a)
            } else {
                let (pl, pr) = pan_gains(rel, l.at, l.up);
                (a * pl, a * pr)
            }
        }
        None => (gain, gain),
    }
}

/// VOICE: a streaming source. The voice thread pushes decoded 48 kHz mono speech into `ring`; the output callback pulls it (silence on an
/// underrun, and it waits for [`STREAM_PRIME`] samples before it speaks again). The distance model gives the gain, a one-pole low-pass and a send to
/// the shared reverb (`mc_voice::distance`); a stream with no position plays centred at its gain (the mic test, a group voice).
struct StreamVoice {
    key: i64,
    ring: Arc<mc_voice::ring::Ring>,
    /// The category and per-player gain (not the distance).
    gain: f32,
    pos: Option<[f32; 3]>,
    range: mc_voice::distance::RangeParams,
    cur: (f32, f32),
    fresh: bool,
    /// The fraction of a source sample consumed (linear interpolation to the device rate).
    frac: f64,
    primed: bool,
    lp: mc_voice::filter::OnePole,
    lp_a: f32,
    /// The fade of the speech itself, 0 (silent) to 1: it rises over [`STREAM_FADE_IN_SECONDS`] when the stream plays and falls over
    /// [`STREAM_FADE_OUT_SECONDS`] when it ends or runs dry (see the mix loop).
    env: f32,
    /// The last sample played (held while `env` falls after an underrun).
    last_x: f32,
    stopping: bool,
    /// Underruns since the start (for the stats).
    underruns: u32,
}

/// The fade-in of a talk spurt (a stream that starts, or resumes after an underrun) and the fade-out of one that ends or runs dry.
pub const STREAM_FADE_IN_SECONDS: f32 = 0.008;
pub const STREAM_FADE_OUT_SECONDS: f32 = 0.006;

/// Samples in the ring before a stream starts or resumes (20 ms).
pub const STREAM_PRIME: usize = 960;

/// What the game thread sets on a stream each frame.
#[derive(Clone, Copy, Debug)]
pub struct StreamParams {
    /// `Voice category x Master x per-player volume`.
    pub gain: f32,
    /// The speaker's head, or `None` for a centred stream at full distance gain.
    pub pos: Option<[f32; 3]>,
    pub range: mc_voice::distance::RangeParams,
}

fn kind_index(k: Kind) -> usize {
    match k {
        Kind::Sfx => 0,
        Kind::Music => 1,
        Kind::Record => 2,
    }
}

impl Mixer {
    pub(crate) fn new(rate: u32) -> Arc<Self> {
        Arc::new(Self { listener: ListenerCell::new(Listener::default()), incoming: Mutex::new(Vec::new()), queued: AtomicUsize::new(0), queued_sfx: AtomicUsize::new(0), queued_prio: AtomicUsize::new(0), prio_cached: AtomicUsize::new(0), sfx_cached: AtomicUsize::new(0), state: Mutex::new(State { voices: Vec::new(), listener: Listener::default(), pending: [false; 3], stopped: [0; 3], rec_pending: HashMap::new(), rec_ctr: 0, rec_muted: HashSet::new(), loops_paused: false, streams: Vec::new(), reverb: None, reverb_left: 0, stream_wet: Vec::with_capacity(8192), stream_scratch: Vec::with_capacity(16_384), stream_before: Vec::with_capacity(16_384), last_voice: [0.0; 2], directional_records: false, loop_pending: HashMap::new(), loop_ticket: 0 }), rate: std::sync::atomic::AtomicU32::new(rate), stats: Default::default() })
    }

    /// The device the mixer plays to has another sample rate now (the default output was opened again): what depends on the rate is rebuilt.
    pub(crate) fn set_rate(&self, rate: u32) {
        if self.rate.swap(rate, Relaxed) != rate {
            let mut s = self.st();
            s.reverb = None;
            s.reverb_left = 0;
            for v in s.streams.iter_mut() {
                v.frac = 0.0;
            }
        }
    }

    /// The mixer's state. THREADS-AUDIT 9: a panic in the audio callback (or any holder) poisons the lock; the next sound call must not
    /// crash the game for it, so the state is taken as it was left.
    fn st(&self) -> std::sync::MutexGuard<'_, State> {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.take_incoming(&mut g);
        g
    }

    /// CLI-CPU-SMALL: the voices waiting in `incoming` join the state, in the order they were started.
    fn take_incoming(&self, s: &mut State) {
        if self.queued.load(Ordering::Acquire) == 0 {
            return;
        }
        let batch = {
            let mut q = self.incoming.lock().unwrap_or_else(|e| e.into_inner());
            self.queued.store(0, Ordering::Release);
            self.queued_sfx.store(0, Ordering::Release);
            self.queued_prio.store(0, Ordering::Release);
            std::mem::take(&mut *q)
        };
        for v in batch {
            match v {
                Incoming::Sfx(v) => {
                    s.pending[kind_index(v.kind)] = false;
                    s.voices.push(v);
                }
            }
        }
    }

    fn enqueue(&self, v: Incoming) {
        let mut q = self.incoming.lock().unwrap_or_else(|e| e.into_inner());
        if let Incoming::Sfx(voice) = &v {
            self.queued_sfx.fetch_add(1, Ordering::Release);
            if voice.priority {
                self.queued_prio.fetch_add(1, Ordering::Release);
            }
        }
        q.push(v);
        self.queued.store(q.len(), Ordering::Release);
    }

    /// The listener the game thread sets (lock-free, see [`ListenerCell`]).
    fn set_listener_now(&self, l: Listener) {
        self.listener.store(l);
    }

    /// VOICE-CAP: the priority sound effects playing (the count rules of [`Mixer::sfx_voice_count`]).
    fn priority_count(&self) -> usize {
        match self.state.try_lock() {
            Ok(mut g) => {
                self.take_incoming(&mut g);
                count_prio(&g)
            }
            Err(std::sync::TryLockError::Poisoned(e)) => {
                let mut g = e.into_inner();
                self.take_incoming(&mut g);
                count_prio(&g)
            }
            Err(std::sync::TryLockError::WouldBlock) => self.prio_cached.load(Ordering::Acquire) + self.queued_prio.load(Ordering::Acquire),
        }
    }

    /// The number of sound effects playing: exact when the state is free; while the audio callback is mixing, the count as of the end of its last
    /// mix plus the effects started since (the game thread does not wait for the mix; the count only decides whether a new sound is dropped).
    fn sfx_voice_count(&self) -> usize {
        match self.state.try_lock() {
            Ok(mut g) => {
                self.take_incoming(&mut g);
                count_sfx(&g)
            }
            Err(std::sync::TryLockError::Poisoned(e)) => {
                let mut g = e.into_inner();
                self.take_incoming(&mut g);
                count_sfx(&g)
            }
            Err(std::sync::TryLockError::WouldBlock) => self.sfx_cached.load(Ordering::Acquire) + self.queued_sfx.load(Ordering::Acquire),
        }
    }

    fn add(&self, kind: Kind, data: Arc<Decoded>, pitch: f32, gain: f32, spatial: Option<([f32; 3], f32)>) {
        self.add_sfx(kind, data, pitch, gain, spatial, false);
    }

    /// VOICE-CAP: [`Mixer::add`] with the priority flag of the sound.
    fn add_sfx(&self, kind: Kind, data: Arc<Decoded>, pitch: f32, gain: f32, spatial: Option<([f32; 3], f32)>, priority: bool) {
        let mut v = Voice::new(None, kind, data, pitch, gain, spatial);
        v.priority = priority;
        self.enqueue(Incoming::Sfx(v));
    }

    /// A stream that finished decoding: played from `start` seconds in (nothing when past its end), unless its kind was stopped since `gen`.
    #[allow(clippy::too_many_arguments)]
    fn add_stream(&self, kind: Kind, data: impl Into<Pcm>, pitch: f32, gain: f32, spatial: Option<([f32; 3], f32)>, start: f64, gen: u32) {
        let mut s = self.st();
        let k = kind_index(kind);
        if s.stopped[k] != gen {
            return;
        }
        s.pending[k] = false;
        let data = data.into();
        let pos = start * data.rate() as f64;
        if data.known_frames().is_some_and(|f| pos >= f as f64) {
            return;
        }
        let mut v = Voice::new(None, kind, data, pitch, gain, spatial);
        v.pos = pos;
        s.voices.push(v);
    }

    /// JUKEBOX-MULTI: a record is asked for at jukebox `key`: the one that played there fades out; the number to give back to [`Mixer::add_record_at`].
    fn request_record(&self, key: RecKey) -> u32 {
        let mut s = self.st();
        s.rec_ctr = s.rec_ctr.wrapping_add(1);
        let n = s.rec_ctr;
        for v in s.voices.iter_mut().filter(|v| v.rec == Some(key)) {
            v.stopping = true;
        }
        s.rec_pending.insert(key, n);
        n
    }

    /// JUKEBOX-MULTI: a record that finished decoding, played from `start` seconds in unless its request was replaced or stopped since.
    #[allow(clippy::too_many_arguments)]
    fn add_record_at(&self, key: RecKey, data: impl Into<Pcm>, pitch: f32, gain: f32, spatial: Option<([f32; 3], f32)>, start: f64, request: u32) {
        let mut s = self.st();
        if s.rec_pending.get(&key) != Some(&request) {
            return;
        }
        s.rec_pending.remove(&key);
        let data = data.into();
        let pos = start * data.rate() as f64;
        if data.known_frames().is_some_and(|f| pos >= f as f64) {
            return;
        }
        let mut v = Voice::new(None, Kind::Record, data, pitch, gain, spatial);
        v.pos = pos;
        v.rec = Some(key);
        v.muted = s.rec_muted.contains(&key);
        s.voices.push(v);
    }

    /// JUKEBOX-MULTI: the record of jukebox `key` stops (fades out); one still decoding is dropped.
    fn stop_record_at(&self, key: RecKey) {
        let mut s = self.st();
        s.rec_pending.remove(&key);
        s.rec_muted.remove(&key);
        for v in s.voices.iter_mut().filter(|v| v.rec == Some(key)) {
            v.stopping = true;
        }
    }

    /// JUKEBOX-MULTI: whether the record of jukebox `key` plays or is on its way.
    fn record_at_playing(&self, key: RecKey) -> bool {
        let s = self.st();
        s.rec_pending.contains_key(&key) || s.voices.iter().any(|v| v.rec == Some(key) && !v.stopping)
    }

    /// JUKEBOX-MULTI: silences (or restores) the record of jukebox `key`; it goes on in the background.
    fn mute_record_at(&self, key: RecKey, muted: bool) {
        let mut s = self.st();
        if muted {
            s.rec_muted.insert(key);
        } else {
            s.rec_muted.remove(&key);
        }
        for v in s.voices.iter_mut().filter(|v| v.rec == Some(key)) {
            v.muted = muted;
        }
    }

    fn set_record_gain_at(&self, key: RecKey, gain: f32) {
        for v in self.st().voices.iter_mut().filter(|v| v.rec == Some(key) && !v.stopping) {
            v.gain = gain;
        }
    }

    #[cfg(test)]
    fn add_loop(&self, key: i32, data: Arc<Decoded>, pitch: f32, gain: f32, spatial: Option<([f32; 3], f32)>) {
        Self::add_loop_locked(&mut self.st(), key, data, pitch, gain, spatial);
    }

    fn add_loop_locked(s: &mut State, key: i32, data: Arc<Decoded>, pitch: f32, gain: f32, spatial: Option<([f32; 3], f32)>) {
        // (the loop it replaces fades out beside it)
        for v in s.voices.iter_mut().filter(|v| v.key == Some(key)) {
            v.stopping = true;
        }
        s.voices.push(Voice::new(Some(key), Kind::Sfx, data, pitch, gain, spatial));
    }

    /// SND-FIX S7: a loop is asked for and its file is not ready: it is remembered (it counts as playing; gain, pitch and place changes reach it) and
    /// started by [`Mixer::finish_loop`]. Gives the request's number.
    fn begin_loop(&self, key: i32, pitch: f32, gain: f32, spatial: Option<([f32; 3], f32)>) -> u32 {
        let mut s = self.st();
        s.loop_ticket = s.loop_ticket.wrapping_add(1);
        let ticket = s.loop_ticket;
        s.loop_pending.insert(key, LoopWait { ticket, pitch, gain, spatial });
        ticket
    }

    /// The file of a waiting loop is ready: it starts, unless it was stopped or asked for again since.
    fn finish_loop(&self, key: i32, ticket: u32, data: Arc<Decoded>) {
        let mut s = self.st();
        if s.loop_pending.get(&key).is_some_and(|w| w.ticket == ticket) {
            if let Some(w) = s.loop_pending.remove(&key) {
                Self::add_loop_locked(&mut s, key, data, w.pitch, w.gain, w.spatial);
            }
        }
    }

    /// The file of a waiting loop could not be read: it is forgotten.
    fn cancel_loop(&self, key: i32, ticket: u32) {
        let mut s = self.st();
        if s.loop_pending.get(&key).is_some_and(|w| w.ticket == ticket) {
            s.loop_pending.remove(&key);
        }
    }

    /// VOICE: starts a stream of `key` that pulls from `ring` (a stream of the same key is replaced).
    pub fn open_stream(&self, key: i64, ring: Arc<mc_voice::ring::Ring>, p: StreamParams) {
        let mut s = self.st();
        self.stats.stream_opens.fetch_add(1, Relaxed);
        if s.streams.iter().any(|v| v.key == key) {
            self.stats.stream_replaced.fetch_add(1, Relaxed);
        }
        s.streams.retain(|v| v.key != key);
        s.streams.push(StreamVoice {
            key,
            ring,
            gain: p.gain,
            pos: p.pos,
            range: p.range,
            cur: (0.0, 0.0),
            fresh: true,
            frac: 0.0,
            primed: false,
            lp: mc_voice::filter::OnePole::new(),
            lp_a: 1.0,
            env: 0.0,
            last_x: 0.0,
            stopping: false,
            underruns: 0,
        });
    }

    /// VOICE: the gain, place and ranges of a stream (every frame for a moving speaker).
    pub fn update_stream(&self, key: i64, p: StreamParams) {
        if let Some(v) = self.st().streams.iter_mut().find(|v| v.key == key && !v.stopping) {
            if (v.gain - p.gain).abs() > 0.25 {
                self.stats.gain_jumps.fetch_add(1, Relaxed);
            }
            v.gain = p.gain;
            v.pos = p.pos;
            v.range = p.range;
        }
    }

    /// VOICE: fades a stream out and removes it.
    pub fn close_stream(&self, key: i64) {
        for v in self.st().streams.iter_mut().filter(|v| v.key == key) {
            if !v.stopping {
                self.stats.stream_closes.fetch_add(1, Relaxed);
            }
            v.stopping = true;
        }
    }

    /// VOICE: the streams playing (not counting the ones fading out).
    #[allow(dead_code)] // (the voice stats of V3)
    pub fn stream_count(&self) -> usize {
        self.st().streams.iter().filter(|v| !v.stopping).count()
    }

    /// VOICE: the underruns of the stream `key` so far.
    #[allow(dead_code)]
    pub fn stream_underruns(&self, key: i64) -> u32 {
        self.st().streams.iter().find(|v| v.key == key).map_or(0, |v| v.underruns)
    }

    /// The sample rate of the output device.
    #[allow(dead_code)]
    pub fn rate(&self) -> u32 {
        self.rate.load(Relaxed)
    }

    #[allow(clippy::chunks_exact_to_as_chunks)]
    /// VOICE: mixes the streams into `out` (interleaved L R) and runs the shared reverb on their sends.
    fn mix_streams(&self, st: &mut State, out: &mut [f32], max_move: f32) {
        if st.streams.is_empty() && st.reverb_left == 0 {
            st.last_voice = [0.0; 2];
            return;
        }
        let l = st.listener;
        let rate = self.rate() as f32;
        let step = mc_voice::SAMPLE_RATE as f64 / rate as f64;
        let env_up = 1.0 / (STREAM_FADE_IN_SECONDS * rate).max(1.0);
        let env_down = 1.0 / (STREAM_FADE_OUT_SECONDS * rate).max(1.0);
        let frames = out.len() / 2;
        let mut wet = std::mem::take(&mut st.stream_wet);
        let mut scratch = std::mem::take(&mut st.stream_scratch);
        wet.clear();
        wet.resize(frames, 0.0);
        let mut any_send = false;
        let mut dry = false;
        let mut before = std::mem::take(&mut st.stream_before);
        before.clear();
        before.extend_from_slice(out);
        st.streams.retain_mut(|v| {
            let (dist, rel) = match v.pos {
                Some(p) => {
                    let rel = [p[0] - l.pos[0], p[1] - l.pos[1], p[2] - l.pos[2]];
                    ((rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2]).sqrt(), Some(rel))
                }
                None => (0.0, None),
            };
            let sp = v.range.spatial(dist);
            let a = sp.gain * v.gain;
            let (mut gl, mut gr) = match rel {
                Some(rel) => {
                    let (pl, pr) = pan_gains(rel, l.at, l.up);
                    (a * pl, a * pr)
                }
                None => (a, a),
            };
            if v.stopping {
                gl = 0.0;
                gr = 0.0;
            }
            if v.fresh {
                v.cur = (gl, gr);
                v.fresh = false;
            }
            v.lp_a = match sp.cutoff_hz {
                Some(c) => mc_voice::filter::coefficient(c, rate),
                None => 1.0,
            };
            let send = if v.stopping { 0.0 } else { sp.reverb_send };
            any_send |= send > 0.0;
            let avail = v.ring.len();
            if !v.primed && avail >= STREAM_PRIME {
                v.primed = true;
            }
            scratch.clear();
            if v.primed {
                let need = ((frames as f64 * step + v.frac).ceil() as usize + 2).min(avail);
                scratch.extend((0..need).map(|i| v.ring.peek(i).unwrap_or(0.0)));
            }
            let (mut idx, mut frac) = (0usize, v.frac);
            for (n, f) in out.chunks_exact_mut(2).enumerate() {
                v.cur.0 += (gl - v.cur.0).clamp(-max_move, max_move);
                v.cur.1 += (gr - v.cur.1).clamp(-max_move, max_move);
                if v.stopping && v.cur == (0.0, 0.0) {
                    v.ring.skip(idx);
                    return false;
                }
                if v.primed && idx + 1 >= scratch.len() {
                    // ran dry mid block: the voice fades out below, and it stays silent until the ring holds a frame again
                    v.primed = false;
                    v.underruns += 1;
                    dry = true;
                }
                // The speech enters and leaves through `env`: a talk spurt starts from the middle of a waveform and ends the same way, and a
                // step to or from silence at full gain is the click of "voice chat pops when someone starts talking". On a dry ring the last
                // sample is held while the envelope falls (continuous, no step).
                let x = if v.primed {
                    let (s0, s1) = (scratch[idx], scratch[idx + 1]);
                    let x = v.lp.process(s0 + (s1 - s0) * frac as f32, v.lp_a);
                    v.last_x = x;
                    v.env = (v.env + env_up).min(1.0);
                    frac += step;
                    while frac >= 1.0 {
                        frac -= 1.0;
                        idx += 1;
                    }
                    x * v.env
                } else if v.env > 0.0 {
                    v.env = (v.env - env_down).max(0.0);
                    v.last_x * v.env
                } else {
                    // silent: the filter and the held sample start the next spurt clean
                    v.last_x = 0.0;
                    v.lp.reset();
                    continue;
                };
                f[0] += x * v.cur.0;
                f[1] += x * v.cur.1;
                wet[n] += x * (v.cur.0 + v.cur.1) * 0.5 * send;
            }
            v.ring.skip(idx);
            v.frac = frac;
            true
        });
        if any_send {
            st.reverb_left = self.rate() * 3;
        }
        if st.reverb_left > 0 {
            let rv = st.reverb.get_or_insert_with(|| mc_voice::reverb::Reverb::new(self.rate(), 0.72));
            for (f, x) in out.chunks_exact_mut(2).zip(wet.iter()) {
                let y = rv.process(*x);
                f[0] += y;
                f[1] += y;
            }
            st.reverb_left = st.reverb_left.saturating_sub(frames as u32);
            if st.reverb_left == 0 {
                rv.clear();
            }
        }
        st.stream_wet = wet;
        st.stream_scratch = scratch;
        // the voice signal alone (what the streams and their reverb added): its largest step is the click a listener hears
        let (mut worst, mut over) = (0.0f32, 0u32);
        let mut last = st.last_voice;
        for (f, b) in out.chunks_exact(2).zip(before.chunks_exact(2)) {
            let now = [f[0] - b[0], f[1] - b[1]];
            let step = (now[0] - last[0]).abs().max((now[1] - last[1]).abs());
            worst = worst.max(step);
            over += (step > 0.1) as u32;
            last = now;
        }
        st.last_voice = last;
        st.stream_before = before;
        let ms = &self.stats;
        MixerStats::max_u32(&ms.voice_jump_max_milli, (worst * 1000.0) as u32);
        if over > 0 {
            ms.voice_jumps.fetch_add(over, Relaxed);
            ms.voice_jump_at_ms.store(crate::audio_stats::now_ms().max(1), Relaxed);
        }
        if dry {
            ms.underrun_callbacks.fetch_add(1, Relaxed);
            ms.underrun_at_ms.store(crate::audio_stats::now_ms().max(1), Relaxed);
        }
    }

    /// Mixes `frames` stereo frames into `out` (interleaved L R).
    pub(crate) fn fill(&self, out: &mut [f32]) {
        out.fill(0.0);
        let waited = std::time::Instant::now();
        let mut s = self.st();
        let wait_us = waited.elapsed().as_micros().min(u32::MAX as u128) as u32;
        MixerStats::max_u32(&self.stats.lock_wait_max_us, wait_us);
        if wait_us > 1000 {
            self.stats.lock_waits_over_1ms.fetch_add(1, Relaxed);
        }
        let st = &mut *s;
        // (the listener the game thread set last, read once per mix; a write caught half way keeps the one of the last mix)
        if let Some(l) = self.listener.load() {
            st.listener = l;
        }
        let l = st.listener;
        let dev = self.rate() as f64;
        let loops_paused = st.loops_paused;
        let directional = st.directional_records;
        let max_move = 1.0 / (RAMP_SECONDS * self.rate() as f32).max(1.0);
        st.voices.retain_mut(|v| {
            if v.key.is_some() && loops_paused {
                return true;
            }
            // (DIRECTIONAL-MUSIC: a placed stereo record is one mono source at the jukebox)
            let downmix = directional && v.kind == Kind::Record && v.spatial.is_some() && v.data.channels() >= 2;
            let (gl, gr) = voice_gains(v.spatial, v.gain, v.data.channels(), downmix, &l);
            let (gl, gr) = if v.stopping || v.muted { (0.0, 0.0) } else { (gl, gr) };
            if v.fresh {
                v.cur = (gl, gr);
                v.fresh = false;
            }
            // (a streamed record: `frames` is what is decoded so far, `done` whether that is all of it)
            let view = v.data.view();
            let (frames, done) = view.extent();
            let base = view.base();
            let step = v.pitch as f64 * v.data.rate() as f64 / dev;
            #[allow(clippy::chunks_exact_to_as_chunks)]
            for f in out.chunks_exact_mut(2) {
                // the gains move toward their targets by at most 1 / ramp frames a frame
                v.cur.0 += (gl - v.cur.0).clamp(-max_move, max_move);
                v.cur.1 += (gr - v.cur.1).clamp(-max_move, max_move);
                if v.stopping && v.cur == (0.0, 0.0) {
                    return false;
                }
                if v.muted && v.cur == (0.0, 0.0) {
                    // (a muted record: only its place in the song moves on)
                    v.pos += step;
                    if v.pos as usize + 1 >= frames {
                        if done {
                            return false;
                        }
                        // (not decoded that far yet: it waits at the end of what is)
                        v.pos = (frames as f64 - 1.0).max(base as f64);
                    }
                    continue;
                }
                if v.key.is_some() && frames > 1 && v.pos >= (frames - 1) as f64 {
                    v.pos -= (frames - 1) as f64;
                }
                let i = (v.pos as usize).max(base);
                if i + 1 >= frames {
                    if done {
                        return false;
                    }
                    // (the decoding has not got there: silence, and the place in the song stays)
                    break;
                }
                let t = (v.pos - i as f64) as f32;
                let (sl, sr) = {
                    let l0 = view.at(i, 0);
                    let l1 = view.at(i + 1, 0);
                    let r0 = view.at(i, 1);
                    let r1 = view.at(i + 1, 1);
                    (l0 + (l1 - l0) * t, r0 + (r1 - r0) * t)
                };
                let (sl, sr) = if downmix {
                    let m = 0.5 * (sl + sr);
                    (m, m)
                } else {
                    (sl, sr)
                };
                f[0] += sl * v.cur.0;
                f[1] += sr * v.cur.1;
                v.pos += step;
            }
            if let Pcm::Stream(r) = &v.data {
                r.release(v.pos as usize);
            }
            true
        });
        self.mix_streams(st, out, max_move);
        self.sfx_cached.store(count_sfx(st), Ordering::Release);
        self.prio_cached.store(count_prio(st), Ordering::Release);
        for o in out.iter_mut() {
            *o = o.clamp(-1.0, 1.0);
        }
    }
}

/// The `cpal` output with the mixer behind it.
pub struct MixerOutput {
    mixer: Arc<Mixer>,
    root: PathBuf,
    /// The resource packs over the assets folder, the topmost first (`reload`).
    packs: Vec<PathBuf>,
    /// `vendor-private/backports` (BP-1): the files a name starting with [`crate::sound::BACKPORT_DIR`] is read from.
    backport_root: Option<PathBuf>,
    /// The decoded sound files (SND-FIX S7: read and decoded on a worker thread; a file that failed stays failed until the next `reload`).
    cache: Arc<Mutex<SfxCache>>,
    /// The audio thread ends when this is set (the output is dropped).
    quit: Arc<std::sync::atomic::AtomicBool>,
}

/// One entry of the sound file cache.
enum Slot {
    Ready(Arc<Decoded>),
    /// The file could not be read or decoded: not tried again until a `reload`.
    Failed,
    /// A worker reads it now; what waits for it.
    Loading(Vec<Waiter>),
}

/// A sound that waits for its file.
enum Waiter {
    Sfx { pitch: f32, gain: f32, spatial: Option<([f32; 3], f32)>, priority: bool },
    Loop { key: i32, ticket: u32 },
}

#[derive(Default)]
struct SfxCache {
    /// Bumped by `reload`: a worker that started before it drops its result.
    epoch: u32,
    map: HashMap<PathBuf, Slot>,
}

/// The answer of [`MixerOutput::lookup`].
enum Lookup {
    Ready(Arc<Decoded>),
    /// A worker has it (the sound starts when it is done).
    Queued,
    Failed,
}

fn lock_cache(c: &Mutex<SfxCache>) -> std::sync::MutexGuard<'_, SfxCache> {
    c.lock().unwrap_or_else(|e| e.into_inner())
}

/// A sound file of the voice: the backports' folder for a `backports/...` name, else [`read_sound`].
fn read_voice_file(root: &Path, packs: &[PathBuf], backport_root: Option<&Path>, rel: &str) -> Result<Vec<u8>, String> {
    match rel.strip_prefix(crate::sound::BACKPORT_DIR) {
        Some(path) => match backport_root {
            Some(root) => std::fs::read(root.join(path)).map_err(|e| e.to_string()),
            None => Err("no backports folder".to_string()),
        },
        None => read_sound(root, packs, rel),
    }
}

/// A sound file by its path under the assets folder (`sound/mob/pig/say1.ogg`): `Sounds.getSoundUrl` reads it through the
/// resource manager, so the first pack that has `assets/minecraft/<rel>` wins over the assets folder's own file.
pub fn read_sound(root: &Path, packs: &[PathBuf], rel: &str) -> Result<Vec<u8>, String> {
    let name = format!("assets/minecraft/{rel}");
    for p in packs {
        let mut pack = crate::resources::Pack::new(p);
        if let Some(b) = pack.read(&name) {
            return Ok(b);
        }
    }
    std::fs::read(root.join(rel)).map_err(|e| e.to_string())
}

/// How long the game waits for the audio device to open at start.
const OPEN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// The answer of the audio thread's device setup, waited for at most `limit`.
fn recv_open_answer(rx: &std::sync::mpsc::Receiver<Result<Arc<Mixer>, String>>, limit: std::time::Duration) -> Result<Arc<Mixer>, String> {
    match rx.recv_timeout(limit) {
        Ok(r) => r,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(format!("the audio device did not open within {} s", limit.as_secs())),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err("the audio thread ended".into()),
    }
}

impl MixerOutput {
    /// SND-FIX S7: the decoded file of a sound effect or a loop. A miss is read and decoded on a worker thread (the game thread never waits for a
    /// multi-second file), and `waiter` starts when it is done; a file that failed once is not tried again until `reload`.
    fn lookup(&self, file: &str, waiter: Waiter) -> Lookup {
        let path = self.root.join(file);
        let epoch = {
            let mut c = lock_cache(&self.cache);
            match c.map.get_mut(&path) {
                Some(Slot::Ready(d)) => return Lookup::Ready(d.clone()),
                Some(Slot::Failed) => return Lookup::Failed,
                Some(Slot::Loading(w)) => {
                    w.push(waiter);
                    return Lookup::Queued;
                }
                None => {}
            }
            c.map.insert(path.clone(), Slot::Loading(vec![waiter]));
            c.epoch
        };
        let (cache, mixer) = (self.cache.clone(), self.mixer.clone());
        let (root, packs, backport, rel) = (self.root.clone(), self.packs.clone(), self.backport_root.clone(), file.to_string());
        std::thread::spawn(move || {
            let r = read_voice_file(&root, &packs, backport.as_deref(), &rel).and_then(|b| decode_ogg(&b));
            let (data, err) = match r {
                Ok(d) => (Some(Arc::new(d)), None),
                Err(e) => (None, Some(e)),
            };
            let waiters = {
                let mut c = lock_cache(&cache);
                if c.epoch != epoch {
                    return;
                }
                let slot = data.as_ref().map_or(Slot::Failed, |d| Slot::Ready(d.clone()));
                match c.map.insert(path, slot) {
                    Some(Slot::Loading(w)) => w,
                    _ => Vec::new(),
                }
            };
            if let Some(e) = err {
                eprintln!("sound {rel}: {e}");
            }
            for w in waiters {
                match (w, &data) {
                    (Waiter::Sfx { pitch, gain, spatial, priority }, Some(d)) => mixer.add_sfx(Kind::Sfx, d.clone(), pitch, gain, spatial, priority),
                    (Waiter::Loop { key, ticket }, Some(d)) => mixer.finish_loop(key, ticket, d.clone()),
                    (Waiter::Loop { key, ticket }, None) => mixer.cancel_loop(key, ticket),
                    (Waiter::Sfx { .. }, None) => {}
                }
            }
        });
        Lookup::Queued
    }

    /// Opens the default output device; the stream lives on its own thread (it is not `Send`), which also opens the default device again when the
    /// stream fails (headphones unplugged, a dock left) or when the system's default output is another device now (a headset plugged in): the same
    /// [`Mixer`] plays on, so nothing that holds it (the voice engine) must be told. SND-FIX S4: with no device at the start (or one that is slow to
    /// answer) the mixer is there all the same and the thread opens the device when it can.
    pub fn open(root: &Path) -> Result<Self, String> {
        let (tx, rx) = std::sync::mpsc::channel::<Result<Arc<Mixer>, String>>();
        let mixer = Mixer::new(48_000);
        let quit = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (thread_mixer, thread_quit) = (mixer.clone(), quit.clone());
        std::thread::Builder::new()
            .name("audio".into())
            .spawn(move || {
                use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
                let mixer = thread_mixer;
                let dead = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let setup = || -> Result<(cpal::Stream, Option<String>), String> {
                    let host = cpal::default_host();
                    let device = host.default_output_device().ok_or("no audio output device")?;
                    let name = device.name().ok();
                    let cfg = device.default_output_config().map_err(|e| e.to_string())?;
                    let rate = cfg.sample_rate().0;
                    let channels = cfg.channels() as usize;
                    let format = cfg.sample_format();
                    let config: cpal::StreamConfig = cfg.into();
                    mixer.set_rate(rate);
                    let m = mixer.clone();
                    let dead2 = dead.clone();
                    let err = move |e| {
                        crate::audio_stats::global().out_errors.fetch_add(1, Relaxed);
                        eprintln!("audio stream error: {e}");
                        dead2.store(true, Relaxed);
                    };
                    let stream = match format {
                        cpal::SampleFormat::F32 => device.build_output_stream(&config, callback::<f32>(m, channels), err, None),
                        cpal::SampleFormat::I16 => device.build_output_stream(&config, callback::<i16>(m, channels), err, None),
                        cpal::SampleFormat::U16 => device.build_output_stream(&config, callback::<u16>(m, channels), err, None),
                        other => return Err(format!("unsupported sample format {other:?}")),
                    }
                    .map_err(|e| e.to_string())?;
                    stream.play().map_err(|e| e.to_string())?;
                    crate::audio_stats::global().out_opens.fetch_add(1, Relaxed);
                    mixer.stats.rate.store(rate, Relaxed);
                    Ok((stream, name))
                };
                let default_name = || cpal::default_host().default_output_device().and_then(|d| d.name().ok());
                let mut stream: Option<cpal::Stream> = None;
                let mut opened: Option<String> = None;
                let mut watch = OutputWatch::new();
                let mut poll = DevicePoll::new(std::time::Instant::now());
                let mut drain = Drain::new();
                match setup() {
                    Ok((s, name)) => {
                        stream = Some(s);
                        opened = name;
                        let _ = tx.send(Ok(mixer.clone()));
                    }
                    Err(e) => {
                        eprintln!("audio output: {e}");
                        watch.lost(std::time::Instant::now());
                        let _ = tx.send(Err(e));
                    }
                }
                drop(tx);
                while !thread_quit.load(Relaxed) {
                    let now = std::time::Instant::now();
                    if stream.is_some() {
                        if dead.load(Relaxed) {
                            eprintln!("audio output lost: opening the default device again");
                            crate::flight::event("audio", format_args!("output lost"));
                            stream = None;
                            watch.lost(now);
                            drain = Drain::new();
                        } else if poll.due(now) && device_changed(opened.as_deref(), default_name().as_deref()) {
                            eprintln!("audio output: the default device changed, opening it");
                            crate::flight::event("audio", format_args!("default output changed"));
                            stream = None;
                            watch = OutputWatch::new();
                            drain = Drain::new();
                        }
                    }
                    if stream.is_none() {
                        // (the game's sounds go on in time without a device: songs end, voices finish, nothing piles up)
                        drain.run(&mixer);
                        if watch.due(now) {
                            dead.store(false, Relaxed);
                            match setup() {
                                Ok((s, name)) => {
                                    crate::flight::event("audio", format_args!("output opened again"));
                                    watch.opened();
                                    stream = Some(s);
                                    opened = name;
                                    poll = DevicePoll::new(now);
                                }
                                Err(e) => {
                                    eprintln!("audio output: {e}");
                                    watch.failed(now);
                                }
                            }
                        }
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    } else {
                        std::thread::park_timeout(std::time::Duration::from_millis(250));
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        // THREADS-AUDIT 4: a driver that never answers must not keep the first frame away; the thread goes on trying
        if let Err(e) = recv_open_answer(&rx, OPEN_TIMEOUT) {
            eprintln!("sound: {e}; the audio output is opened as soon as there is a device");
        }
        Ok(Self { mixer, root: root.to_path_buf(), packs: Vec::new(), backport_root: None, cache: Default::default(), quit })
    }
}

impl Drop for MixerOutput {
    fn drop(&mut self) {
        self.quit.store(true, Relaxed);
    }
}

/// SND-FIX S3: whether the system's default output device is another one than the stream plays to (both names known).
pub(crate) fn device_changed(opened: Option<&str>, current: Option<&str>) -> bool {
    matches!((opened, current), (Some(a), Some(b)) if a != b)
}

/// SND-FIX S3: when the default output device is looked at again (every [`DevicePoll::EVERY`]; a fake clock in the tests).
pub(crate) struct DevicePoll {
    next: std::time::Instant,
}

impl DevicePoll {
    const EVERY: std::time::Duration = std::time::Duration::from_secs(2);

    pub(crate) fn new(now: std::time::Instant) -> DevicePoll {
        DevicePoll { next: now + Self::EVERY }
    }

    pub(crate) fn due(&mut self, now: std::time::Instant) -> bool {
        if now < self.next {
            return false;
        }
        self.next = now + Self::EVERY;
        true
    }
}

/// When the audio thread opens the output device again after it was lost (a fake clock in the tests).
pub(crate) struct OutputWatch {
    next_try: Option<std::time::Instant>,
    delay: std::time::Duration,
}

impl OutputWatch {
    const FIRST: std::time::Duration = std::time::Duration::from_secs(1);
    const MAX: std::time::Duration = std::time::Duration::from_secs(15);

    pub(crate) fn new() -> OutputWatch {
        OutputWatch { next_try: None, delay: Self::FIRST }
    }

    /// The stream failed: the first try is [`Self::FIRST`] later.
    pub(crate) fn lost(&mut self, now: std::time::Instant) {
        self.delay = Self::FIRST;
        self.next_try = Some(now + self.delay);
    }

    pub(crate) fn due(&self, now: std::time::Instant) -> bool {
        self.next_try.is_none_or(|t| now >= t)
    }

    pub(crate) fn failed(&mut self, now: std::time::Instant) {
        self.delay = (self.delay * 2).min(Self::MAX);
        self.next_try = Some(now + self.delay);
    }

    pub(crate) fn opened(&mut self) {
        self.delay = Self::FIRST;
        self.next_try = None;
    }
}

/// Plays the mixer into nothing at the pace of the clock while there is no output device.
struct Drain {
    last: std::time::Instant,
    scratch: Vec<f32>,
}

impl Drain {
    fn new() -> Drain {
        Drain { last: std::time::Instant::now(), scratch: Vec::new() }
    }

    fn run(&mut self, mixer: &Mixer) {
        let now = std::time::Instant::now();
        let frames = (now.duration_since(self.last).as_secs_f64() * mixer.rate() as f64) as usize;
        if frames < 256 {
            return;
        }
        self.last = now;
        let mut left = frames.min(mixer.rate() as usize / 2);
        while left > 0 {
            let n = left.min(2048);
            self.scratch.clear();
            self.scratch.resize(n * 2, 0.0);
            mixer.fill(&mut self.scratch);
            left -= n;
        }
    }
}

fn callback<T: cpal::SizedSample + cpal::FromSample<f32>>(mixer: Arc<Mixer>, channels: usize) -> impl FnMut(&mut [T], &cpal::OutputCallbackInfo) + Send + 'static {
    let mut scratch: Vec<f32> = Vec::new();
    let mut last_start: Option<std::time::Instant> = None;
    move |data: &mut [T], _| {
        let started = std::time::Instant::now();
        let frames = data.len() / channels;
        scratch.resize(frames * 2, 0.0);
        mixer.fill(&mut scratch);
        for (i, frame) in data.chunks_exact_mut(channels).enumerate() {
            let (l, r) = (scratch[i * 2], scratch[i * 2 + 1]);
            for (c, o) in frame.iter_mut().enumerate() {
                let v = match (channels, c) {
                    (1, _) => (l + r) * 0.5,
                    (_, 0) => l,
                    (_, 1) => r,
                    _ => 0.0,
                };
                *o = T::from_sample(v);
            }
        }
        // (the counters: how long this callback took, and how long after the one before it came, against the buffer's duration)
        let budget_us = (frames as u64 * 1_000_000 / mixer.rate().max(1) as u64) as u32;
        let took_us = started.elapsed().as_micros().min(u32::MAX as u128) as u32;
        let ms = &mixer.stats;
        ms.callbacks.fetch_add(1, Relaxed);
        ms.last_block.store(frames as u32, Relaxed);
        MixerStats::max_u32(&ms.cb_max_us, took_us);
        if took_us > budget_us / 2 {
            ms.cb_slow.fetch_add(1, Relaxed);
        }
        if let Some(prev) = last_start {
            let gap_us = started.duration_since(prev).as_micros().min(u32::MAX as u128) as u32;
            MixerStats::max_u32(&ms.cb_gap_max_us, gap_us);
            if gap_us > budget_us * 2 + 5000 {
                ms.cb_late.fetch_add(1, Relaxed);
                ms.cb_late_at_ms.store(crate::audio_stats::now_ms().max(1), Relaxed);
            }
        }
        last_start = Some(started);
    }
}

impl Output for MixerOutput {
    fn voice_mixer(&self) -> Option<Arc<Mixer>> {
        Some(self.mixer.clone())
    }
    fn cache_bytes(&self) -> usize {
        lock_cache(&self.cache).map.values().map(|d| if let Slot::Ready(d) = d { d.data.len() * 2 } else { 0 }).sum()
    }
    fn set_backport_root(&mut self, root: PathBuf) {
        self.backport_root = Some(root);
    }
    fn reload(&mut self, packs: Vec<PathBuf>) {
        {
            let mut s = self.mixer.st();
            // (SND-FIX S9: the voices fade out, not cut; a stream still decoding is not started after the reload)
            for v in s.voices.iter_mut() {
                v.stopping = true;
            }
            s.pending = Default::default();
            for g in s.stopped.iter_mut() {
                *g = g.wrapping_add(1);
            }
            s.rec_pending.clear();
            s.rec_muted.clear();
            s.loop_pending.clear();
        }
        {
            let mut c = lock_cache(&self.cache);
            c.epoch = c.epoch.wrapping_add(1);
            c.map.clear();
        }
        self.packs = packs;
    }
    fn play(&mut self, v: NewVoice) {
        let path = self.root.join(&v.file);
        match v.kind {
            Kind::Sfx => {
                if let Lookup::Ready(data) = self.lookup(&v.file, Waiter::Sfx { pitch: v.pitch, gain: v.gain, spatial: v.spatial, priority: v.priority }) {
                    self.mixer.add_sfx(v.kind, data, v.pitch, v.gain, v.spatial, v.priority);
                }
            }
            Kind::Record => {
                // a record: decoded in the background, a window of it at a time ([`crate::sound_stream`]), started when the first of it is ready
                let gen = {
                    let mut s = self.mixer.st();
                    s.pending[kind_index(v.kind)] = true;
                    s.stopped[kind_index(v.kind)]
                };
                let mixer = self.mixer.clone();
                let (root, packs, rel) = (self.root.clone(), self.packs.clone(), v.file.clone());
                let asked = std::time::Instant::now();
                std::thread::spawn(move || {
                    let r = read_sound(&root, &packs, &rel)
                        .and_then(|b| crate::sound_stream::run(b, v.start, asked, |stream, start| mixer.add_stream(v.kind, stream, v.pitch, v.gain, v.spatial, start, gen)));
                    if let Err(e) = r {
                        eprintln!("music {}: {e}", path.display());
                        mixer.st().pending[kind_index(v.kind)] = false;
                    }
                });
            }
            Kind::Music => {
                // a stream: decoded in the background, started when ready
                let gen = {
                    let mut s = self.mixer.st();
                    s.pending[kind_index(v.kind)] = true;
                    s.stopped[kind_index(v.kind)]
                };
                let mixer = self.mixer.clone();
                let (root, packs, rel) = (self.root.clone(), self.packs.clone(), v.file.clone());
                let asked = std::time::Instant::now();
                std::thread::spawn(move || match read_sound(&root, &packs, &rel).and_then(|b| decode_ogg(&b)) {
                    // (a stream that starts later than its start: the time the decoding took is skipped too)
                    Ok(d) => {
                        let start = if v.start > 0.0 { v.start + asked.elapsed().as_secs_f64() } else { 0.0 };
                        mixer.add_stream(v.kind, Arc::new(d), v.pitch, v.gain, v.spatial, start, gen)
                    }
                    Err(e) => {
                        eprintln!("music {}: {e}", path.display());
                        mixer.st().pending[kind_index(v.kind)] = false;
                    }
                });
            }
        }
    }

    fn playing(&self, kind: Kind) -> bool {
        let s = self.mixer.st();
        s.pending[kind_index(kind)] || s.voices.iter().any(|v| v.kind == kind && !v.stopping) || (kind == Kind::Record && !s.rec_pending.is_empty())
    }

    fn stop(&mut self, kind: Kind) {
        let mut s = self.mixer.st();
        for v in s.voices.iter_mut().filter(|v| v.kind == kind) {
            v.stopping = true;
        }
        if kind == Kind::Record {
            s.rec_pending.clear();
            s.rec_muted.clear();
        }
        s.pending[kind_index(kind)] = false;
        s.stopped[kind_index(kind)] = s.stopped[kind_index(kind)].wrapping_add(1);
    }

    fn set_gain(&mut self, kind: Kind, gain: f32) {
        for v in self.mixer.st().voices.iter_mut().filter(|v| v.kind == kind && !v.stopping) {
            v.gain = gain;
        }
    }

    fn set_listener(&mut self, l: Listener) {
        self.mixer.set_listener_now(l);
    }

    fn set_directional_records(&mut self, on: bool) {
        self.mixer.st().directional_records = on;
    }

    fn play_record_at(&mut self, key: RecKey, v: NewVoice) {
        let request = self.mixer.request_record(key);
        let mixer = self.mixer.clone();
        let (root, packs, rel) = (self.root.clone(), self.packs.clone(), v.file.clone());
        let asked = std::time::Instant::now();
        std::thread::spawn(move || {
            let r = read_sound(&root, &packs, &rel)
                .and_then(|b| crate::sound_stream::run(b, v.start, asked, |stream, start| mixer.add_record_at(key, stream, v.pitch, v.gain, v.spatial, start, request)));
            if let Err(e) = r {
                eprintln!("record {rel}: {e}");
                mixer.stop_record_at(key);
            }
        });
    }

    fn stop_record_at(&mut self, key: RecKey) {
        self.mixer.stop_record_at(key);
    }

    fn record_at_playing(&self, key: RecKey) -> bool {
        self.mixer.record_at_playing(key)
    }

    fn mute_record_at(&mut self, key: RecKey, muted: bool) {
        self.mixer.mute_record_at(key, muted);
    }

    fn set_record_gain_at(&mut self, key: RecKey, gain: f32) {
        self.mixer.set_record_gain_at(key, gain);
    }

    fn priority_voices(&self) -> usize {
        let playing = self.mixer.priority_count();
        // (a priority sound whose file is being decoded already holds its place in the cap)
        let waiting: usize = lock_cache(&self.cache).map.values().map(|s| if let Slot::Loading(w) = s { w.iter().filter(|w| matches!(w, Waiter::Sfx { priority: true, .. })).count() } else { 0 }).sum();
        playing + waiting
    }

    fn sfx_voices(&self) -> usize {
        let playing = self.mixer.sfx_voice_count();
        // (SND-FIX S7: a sound whose file is being decoded already holds its channel)
        let waiting: usize = lock_cache(&self.cache).map.values().map(|s| if let Slot::Loading(w) = s { w.iter().filter(|w| matches!(w, Waiter::Sfx { .. })).count() } else { 0 }).sum();
        playing + waiting
    }

    fn play_loop(&mut self, key: i32, v: NewVoice) {
        // (SND-FIX S7: a file that is not ready yet: the loop waits for it, and starts by itself)
        let ticket = self.mixer.begin_loop(key, v.pitch, v.gain, v.spatial);
        match self.lookup(&v.file, Waiter::Loop { key, ticket }) {
            Lookup::Ready(data) => self.mixer.finish_loop(key, ticket, data),
            Lookup::Failed => self.mixer.cancel_loop(key, ticket),
            Lookup::Queued => {}
        }
    }

    fn loop_playing(&self, key: i32) -> bool {
        let s = self.mixer.st();
        s.loop_pending.contains_key(&key) || s.voices.iter().any(|v| v.key == Some(key) && !v.stopping)
    }

    fn stop_loop(&mut self, key: i32) {
        let mut s = self.mixer.st();
        s.loop_pending.remove(&key);
        for v in s.voices.iter_mut().filter(|v| v.key == Some(key)) {
            v.stopping = true;
        }
    }

    fn set_loop_gain(&mut self, key: i32, gain: f32) {
        let mut s = self.mixer.st();
        if let Some(w) = s.loop_pending.get_mut(&key) {
            w.gain = gain;
        }
        for v in s.voices.iter_mut().filter(|v| v.key == Some(key) && !v.stopping) {
            v.gain = gain;
        }
    }

    fn set_loop_pitch(&mut self, key: i32, pitch: f32) {
        let mut s = self.mixer.st();
        if let Some(w) = s.loop_pending.get_mut(&key) {
            w.pitch = pitch;
        }
        for v in s.voices.iter_mut().filter(|v| v.key == Some(key) && !v.stopping) {
            v.pitch = pitch;
        }
    }

    fn set_loop_position(&mut self, key: i32, pos: [f32; 3]) {
        let mut s = self.mixer.st();
        if let Some((p, _)) = s.loop_pending.get_mut(&key).and_then(|w| w.spatial.as_mut()) {
            *p = pos;
        }
        for v in s.voices.iter_mut().filter(|v| v.key == Some(key) && !v.stopping) {
            if let Some((p, _)) = v.spatial.as_mut() {
                *p = pos;
            }
        }
    }

    fn pause_loops(&mut self, paused: bool) {
        self.mixer.st().loops_paused = paused;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_attenuation_reaches_zero_at_the_range() {
        assert_eq!(attenuation(0.0, 16.0), 1.0);
        assert_eq!(attenuation(8.0, 16.0), 0.5);
        assert_eq!(attenuation(16.0, 16.0), 0.0);
        assert_eq!(attenuation(40.0, 16.0), 0.0);
    }

    #[test]
    fn a_source_on_the_right_is_louder_on_the_right() {
        // the listener faces -z with up +y: right is +x ... at x up = (-z, 0, x) = (1, 0, 0) for at = (0, 0, -1)
        let (l, r) = pan_gains([5.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]);
        assert!(r > l);
        let (l, r) = pan_gains([0.0, 0.0, -5.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]);
        assert!((l - r).abs() < 1.0e-5);
        // constant power: straight ahead 1/sqrt(2) a side, hard right 1 on the right only
        assert!((l - std::f32::consts::FRAC_1_SQRT_2).abs() < 1.0e-5, "{l}");
        let (l, r) = pan_gains([5.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]);
        assert!(l.abs() < 1.0e-5 && (r - 1.0).abs() < 1.0e-5, "{l} {r}");
    }

    /// A positioned mono source in front of the listener is -3 dB a side (OpenAL Soft's pan law); a stereo buffer is not positioned.
    #[test]
    fn a_positioned_source_is_panned_by_a_constant_power_law_and_stereo_is_left_alone() {
        let m = Mixer::new(1000);
        m.set_listener_now(Listener { pos: [0.0; 3], at: [0.0, 0.0, -1.0], up: [0.0, 1.0, 0.0] });
        let mono = Arc::new(Decoded { rate: 1000, channels: 1, data: vec![16384; 100] });
        m.add(Kind::Sfx, mono, 1.0, 1.0, Some(([0.0, 0.0, -8.0], 16.0)));
        let mut out = vec![0.0f32; 2 * 10];
        m.fill(&mut out);
        let want = 0.5 * 0.5 * std::f32::consts::FRAC_1_SQRT_2;
        assert!((out[0] - want).abs() < 1.0e-3 && (out[1] - want).abs() < 1.0e-3, "{} {} vs {want}", out[0], out[1]);
        let stereo = Arc::new(Decoded { rate: 1000, channels: 2, data: (0..200).map(|i| if i % 2 == 0 { 16384 } else { 0 }).collect() });
        m.st().voices.clear();
        m.add(Kind::Sfx, stereo, 1.0, 1.0, Some(([8.0, 0.0, 0.0], 16.0)));
        let mut out = vec![0.0f32; 2 * 10];
        m.fill(&mut out);
        assert!((out[0] - 0.25).abs() < 1.0e-3 && out[1].abs() < 1.0e-6, "left only, at half gain: {} {}", out[0], out[1]);
    }

    fn facing_north() -> Listener {
        Listener { pos: [0.0; 3], at: [0.0, 0.0, -1.0], up: [0.0, 1.0, 0.0] }
    }

    /// DIRECTIONAL-MUSIC: a stereo record is panned by the side of the jukebox, falls off linearly to 64 blocks, and off it is the plain distance gain.
    #[test]
    fn a_directional_record_pans_by_direction_and_falls_off_to_64_blocks() {
        let l = facing_north();
        let at = |p: [f32; 3], dir: bool| voice_gains(Some((p, 64.0)), 1.0, 2, dir, &l);
        // right, left (listener faces -z: +x is right)
        let (gl, gr) = at([16.0, 0.0, 0.0], true);
        assert!((gr - 0.75).abs() < 1.0e-4 && gl.abs() < 1.0e-4, "{gl} {gr}");
        let (gl, gr) = at([-16.0, 0.0, 0.0], true);
        assert!((gl - 0.75).abs() < 1.0e-4 && gr.abs() < 1.0e-4, "{gl} {gr}");
        // ahead: centred, constant power; straight behind: centred too (the pan law has no front/back)
        let (gl, gr) = at([0.0, 0.0, -32.0], true);
        assert!((gl - gr).abs() < 1.0e-5 && (gl - 0.5 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1.0e-5, "{gl} {gr}");
        let (bl, br) = at([0.0, 0.0, 32.0], true);
        assert!((bl - gl).abs() < 1.0e-5 && (br - gr).abs() < 1.0e-5);
        // behind and to the left is on the left
        let (gl, gr) = at([-10.0, 0.0, 10.0], true);
        assert!(gl > gr, "{gl} {gr}");
        // falloff: linear to nothing at 64, nothing beyond; the power follows the distance gain
        for (d, g) in [(1.0f32, 0.984375f32), (16.0, 0.75), (32.0, 0.5), (48.0, 0.25), (64.0, 0.0), (100.0, 0.0)] {
            let (gl, gr) = at([0.0, 0.0, -d], true);
            let power = (gl * gl + gr * gr).sqrt();
            assert!((power - g).abs() < 1.0e-3, "d {d}: {power} vs {g}");
        }
        // a listener turned around swaps the sides: facing +z the east is on the left
        let back = Listener { at: [0.0, 0.0, 1.0], ..l };
        let (gl, gr) = voice_gains(Some(([16.0, 0.0, 0.0], 64.0)), 1.0, 2, true, &back);
        assert!(gl > gr, "{gl} {gr}");
        // the listener's own place counts: standing at the jukebox is centred at full gain
        let near = Listener { pos: [16.0, 0.0, 0.0], ..l };
        let (gl, gr) = voice_gains(Some(([16.0, 0.0, 0.0], 64.0)), 1.0, 2, true, &near);
        assert!((gl - gr).abs() < 1.0e-6 && gl > 0.0, "{gl} {gr}");
    }

    /// Off: a stereo record has the distance gain on both sides and no pan (today's behaviour), a mono one is panned either way, no place is flat.
    #[test]
    fn without_directional_music_a_stereo_record_is_unchanged() {
        let l = facing_north();
        assert_eq!(voice_gains(Some(([16.0, 0.0, 0.0], 64.0)), 0.5, 2, false, &l), (0.375, 0.375));
        assert_eq!(voice_gains(None, 0.4, 2, true, &l), (0.4, 0.4));
        let (gl, gr) = voice_gains(Some(([16.0, 0.0, 0.0], 64.0)), 0.5, 1, false, &l);
        assert_eq!((gl, gr), voice_gains(Some(([16.0, 0.0, 0.0], 64.0)), 0.5, 1, true, &l));
        assert!(gr > gl);
    }

    /// The mixer applies it to the record stream only, live: the same voice, the same place, mixed down and panned when the flag turns on and back to the plain
    /// stereo when it turns off, without the voice restarting.
    #[test]
    fn the_mixer_pans_a_placed_stereo_record_only_while_directional_music_is_on() {
        let mut o = output();
        o.mixer.set_listener_now(facing_north());
        // left channel loud, right silent: plain stereo keeps it on the left
        let rec = Arc::new(Decoded { rate: 48000, channels: 2, data: (0..2 * 48000).map(|i| if i % 2 == 0 { 16384 } else { 0 }).collect() });
        o.mixer.add(Kind::Record, rec, 1.0, 1.0, Some(([16.0, 0.0, 0.0], 64.0)));
        let block = |o: &MixerOutput| {
            let mut out = vec![0.0f32; 2 * 4];
            o.mixer.fill(&mut out);
            (out[6], out[7])
        };
        let (l0, r0) = block(&o);
        // (not positioned: 0.5 sample * 0.75 gain on the left, nothing on the right)
        assert!((l0 - 0.5 * 0.75).abs() < 1.0e-3 && r0.abs() < 1.0e-6, "{l0} {r0}");
        o.set_directional_records(true);
        let before = o.mixer.st().voices.iter().map(|v| (v.kind, v.spatial)).collect::<Vec<_>>();
        // (let the gain ramp settle: 20 ms)
        let mut out = vec![0.0f32; 2 * 2000];
        o.mixer.fill(&mut out);
        let (l1, r1) = block(&o);
        // mono 0.25, the jukebox hard right at 0.75: right only
        assert!(l1.abs() < 1.0e-3 && (r1 - 0.25 * 0.75).abs() < 1.0e-3, "the record moved to the right: {l1} {r1}");
        // the same voice (nothing restarted), the place kept
        let after = o.mixer.st().voices.iter().map(|v| (v.kind, v.spatial)).collect::<Vec<_>>();
        assert_eq!(before, after);
        assert_eq!(after, vec![(Kind::Record, Some(([16.0, 0.0, 0.0], 64.0)))]);
        o.set_directional_records(false);
        let mut out = vec![0.0f32; 2 * 2000];
        o.mixer.fill(&mut out);
        let (l2, r2) = block(&o);
        assert!((l2 - l0).abs() < 1.0e-3 && r2.abs() < 1.0e-3, "back to the plain stereo: {l2} {r2}");
        // a sound effect is never touched by it
        o.set_directional_records(true);
        let sfx = Arc::new(Decoded { rate: 48000, channels: 2, data: (0..2 * 48000).map(|i| if i % 2 == 0 { 16384 } else { 0 }).collect() });
        o.mixer.st().voices.clear();
        o.mixer.add(Kind::Sfx, sfx, 1.0, 1.0, Some(([16.0, 0.0, 0.0], 64.0)));
        let (l3, r3) = block(&o);
        assert!((l3 - 0.5 * 0.75).abs() < 1.0e-3 && r3.abs() < 1.0e-6, "{l3} {r3}");
    }

    #[test]
    fn the_mixer_plays_a_voice_to_its_end_and_pitch_speeds_it_up() {
        let m = Mixer::new(1000);
        let d = Arc::new(Decoded { rate: 1000, channels: 1, data: vec![16384; 100] });
        m.add(Kind::Sfx, d.clone(), 1.0, 1.0, None);
        m.add(Kind::Music, d, 2.0, 1.0, None);
        let mut out = vec![0.0f32; 2 * 30];
        m.fill(&mut out);
        assert!((out[0] - 1.0).abs() < 1.0e-3, "two voices of 0.5 add up: {}", out[0]);
        let mut out = vec![0.0f32; 2 * 30];
        m.fill(&mut out);
        // the double-speed voice (100 frames) ended after 50 output frames; the other still plays
        let mut out = vec![0.0f32; 2 * 30];
        m.fill(&mut out);
        assert!(m.st().voices.iter().all(|v| v.kind == Kind::Sfx));
    }

    #[test]
    fn a_loop_goes_round_and_holds_still_while_paused() {
        let m = Mixer::new(1000);
        let d = Arc::new(Decoded { rate: 1000, channels: 1, data: vec![16384; 100] });
        m.add_loop(7, d, 1.0, 1.0, None);
        let mut out = vec![0.0f32; 2 * 250];
        m.fill(&mut out);
        assert!(m.st().voices.iter().any(|v| v.key == Some(7)), "250 frames of a 100 frame loop: still there");
        assert!(out[2 * 240] > 0.4, "and still sounding at the end: {}", out[2 * 240]);
        m.st().loops_paused = true;
        let pos = m.st().voices[0].pos;
        let mut out = vec![0.0f32; 2 * 30];
        m.fill(&mut out);
        assert_eq!(m.st().voices[0].pos, pos);
        assert_eq!(out[0], 0.0);
    }

    /// A mixer behind the `Output` trait without a device, at 48 kHz.
    fn output() -> MixerOutput {
        MixerOutput { mixer: Mixer::new(48000), root: PathBuf::new(), packs: Vec::new(), backport_root: None, cache: Default::default(), quit: Default::default() }
    }

    pub(super) fn sine(amplitude: i16) -> Arc<Decoded> {
        let data = (0..48000).map(|i| ((i as f32 * 2.0 * std::f32::consts::PI * 440.0 / 48000.0).sin() * amplitude as f32) as i16).collect();
        Arc::new(Decoded { rate: 48000, channels: 1, data })
    }

    fn mix(o: &MixerOutput, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; 2 * frames];
        o.mixer.fill(&mut out);
        out.iter().step_by(2).copied().collect()
    }

    /// P7-2: the largest step between two neighbouring output samples.
    fn biggest_step(v: &[f32]) -> f32 {
        v.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
    }

    /// P7-2: a minecart's rolling loop that stops (it left the track) fades out instead of being cut mid-waveform: the output goes
    /// to 0 without a step, and the voice goes once it is silent.
    #[test]
    fn a_stopped_loop_fades_out_without_a_click() {
        let mut o = output();
        o.mixer.add_loop(3, sine(16384), 1.0, 1.0, None);
        let before = mix(&o, 1000);
        assert!(before.iter().any(|s| s.abs() > 0.4), "sounding");
        let natural = biggest_step(&before);
        assert!(o.loop_playing(3));
        o.stop_loop(3);
        assert!(!o.loop_playing(3), "a stopped loop is not playing, though it is still fading");
        let after = mix(&o, 2000);
        let mut all = before.clone();
        all.extend(&after);
        assert!(biggest_step(&all) <= natural * 1.01 + 1.0e-4, "no step at the stop: {} vs the waveform's own {natural}", biggest_step(&all));
        assert_eq!(*after.last().unwrap(), 0.0);
        assert!(o.mixer.st().voices.is_empty(), "removed once silent");
        // a constant level falls monotonically to 0 (the fade is linear: 20 ms)
        let mut o = output();
        o.mixer.add_loop(4, Arc::new(Decoded { rate: 48000, channels: 1, data: vec![16384; 48000] }), 1.0, 1.0, None);
        mix(&o, 100);
        o.stop_loop(4);
        let tail = mix(&o, 1500);
        assert!(tail.windows(2).all(|w| w[1] <= w[0] + 1.0e-6), "monotone");
        assert!(tail.windows(2).all(|w| (w[1] - w[0]).abs() < 0.001), "small steps");
        assert_eq!(*tail.last().unwrap(), 0.0);
        assert!(tail[0] > 0.49 && tail[0] < 0.5 + 1.0e-6, "starts where it was: {}", tail[0]);
    }

    /// P7-2: the loop's volume the game sets each tick (the cart's speed) is not a step either: 0.7 to 0 takes the ramp.
    #[test]
    fn a_volume_set_each_tick_is_ramped() {
        let mut o = output();
        o.mixer.add_loop(5, Arc::new(Decoded { rate: 48000, channels: 1, data: vec![16384; 48000] }), 1.0, 0.7, None);
        mix(&o, 10);
        o.set_loop_gain(5, 0.0);
        let down = mix(&o, 1500);
        assert!(biggest_step(&down) < 0.001 && *down.last().unwrap() == 0.0, "{}", biggest_step(&down));
        o.set_loop_gain(5, 0.7);
        let up = mix(&o, 1500);
        assert!(biggest_step(&up) < 0.001 && (up.last().unwrap() - 0.35).abs() < 1.0e-4);
        // a fresh voice starts at its gain (no fade-in swallowing a short sound's attack)
        let o = output();
        o.mixer.add(Kind::Sfx, Arc::new(Decoded { rate: 48000, channels: 1, data: vec![16384; 48000] }), 1.0, 1.0, None);
        assert!((mix(&o, 1)[0] - 0.5).abs() < 1.0e-6);
    }

    /// P7-2: a loop started under a key that plays already fades the old one out beside it; setting a loop's gain or position
    /// touches that loop only, and the sound effects counted are the one-shot ones.
    #[test]
    fn loops_are_addressed_by_their_key() {
        let dc = || Arc::new(Decoded { rate: 48000, channels: 1, data: vec![16384; 48000] });
        let mut o = output();
        o.mixer.add_loop(1, dc(), 1.0, 1.0, Some(([1.0, 0.0, 0.0], 16.0)));
        o.mixer.add_loop(2, dc(), 1.0, 1.0, Some(([2.0, 0.0, 0.0], 16.0)));
        o.mixer.add(Kind::Sfx, dc(), 1.0, 1.0, None);
        o.mixer.add(Kind::Sfx, dc(), 1.0, 1.0, None);
        o.mixer.add(Kind::Music, dc(), 1.0, 1.0, None);
        assert_eq!(o.sfx_voices(), 2);
        mix(&o, 10);
        o.set_loop_position(1, [5.0, 0.0, 0.0]);
        let at = |o: &MixerOutput, key: i32| o.mixer.st().voices.iter().find(|v| v.key == Some(key)).and_then(|v| v.spatial).unwrap().0;
        assert_eq!((at(&o, 1), at(&o, 2)), ([5.0, 0.0, 0.0], [2.0, 0.0, 0.0]));
        o.set_loop_gain(1, 0.0);
        o.set_loop_pitch(1, 2.0);
        let pitches: Vec<f32> = o.mixer.st().voices.iter().filter(|v| v.key.is_some()).map(|v| v.pitch).collect();
        assert_eq!(pitches, vec![2.0, 1.0]);
        let gains: Vec<f32> = o.mixer.st().voices.iter().filter(|v| v.key.is_some()).map(|v| v.gain).collect();
        assert_eq!(gains, vec![0.0, 1.0]);
        // the same key again: the old voice is stopping, the new one plays
        o.mixer.add_loop(2, dc(), 1.0, 1.0, None);
        assert!(o.loop_playing(2) && o.loop_playing(1));
        let n = o.mixer.st().voices.iter().filter(|v| v.key == Some(2) && v.stopping).count();
        assert_eq!(n, 1, "the loop it replaces fades out");
        mix(&o, 2000);
        assert_eq!(o.mixer.st().voices.iter().filter(|v| v.key == Some(2)).count(), 1);
    }

    /// P7-2: the music / record streams stop quietly too (`stop(kind)`), and a sound effect that is stopped is not counted any more.
    #[test]
    fn stopping_a_kind_fades_it() {
        let mut o = output();
        o.mixer.add(Kind::Record, Arc::new(Decoded { rate: 48000, channels: 1, data: vec![16384; 48000] }), 1.0, 1.0, None);
        mix(&o, 10);
        assert!(o.playing(Kind::Record));
        o.stop(Kind::Record);
        assert!(!o.playing(Kind::Record));
        let tail = mix(&o, 1500);
        assert!(biggest_step(&tail) < 0.001 && *tail.last().unwrap() == 0.0);
        assert!(o.mixer.st().voices.is_empty());
    }

    /// The user's own click sound decodes (skipped without the game assets).
    #[test]
    fn a_real_ogg_decodes() {
        let Some(root) = crate::sound::find_assets(Path::new("../../vendor-private/1.6.4/client.jar"), Path::new(".")) else { return };
        let bytes = std::fs::read(root.join("sound/random/click.ogg")).unwrap();
        let d = decode_ogg(&bytes).unwrap();
        assert!(d.rate >= 8000 && d.channels >= 1 && d.data.len() > 100);
        assert!(d.data.iter().any(|&s| s.abs() > 100), "not silence");
    }
    // ---- JUKEBOX-MULTI

    fn keyed(o: &MixerOutput, key: RecKey, data: Arc<Decoded>, start: f64) {
        let request = o.mixer.request_record(key);
        o.mixer.add_record_at(key, data, 1.0, 1.0, Some(([0.0, 0.0, 0.0], 64.0)), start, request);
    }

    /// Two jukeboxes play at once and are heard together; stopping one fades that one out and leaves the other.
    #[test]
    fn two_records_play_together_and_one_stops_alone() {
        let o = output();
        keyed(&o, (0, 64, 0), sine(8000), 0.0);
        keyed(&o, (5, 64, 0), sine(8000), 0.0);
        assert!(o.record_at_playing((0, 64, 0)) && o.record_at_playing((5, 64, 0)) && o.playing(Kind::Record));
        mix(&o, 2000);
        let both = mix(&o, 100);
        o.mixer.stop_record_at((0, 64, 0));
        assert!(!o.record_at_playing((0, 64, 0)) && o.record_at_playing((5, 64, 0)));
        mix(&o, 2000);
        assert_eq!(o.mixer.st().voices.len(), 1, "the stopped one is gone after its ramp");
        let one = mix(&o, 100);
        let peak = |v: &[f32]| v.iter().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!(peak(&both) > 1.7 * peak(&one), "two voices were louder than one ({} vs {})", peak(&both), peak(&one));
    }

    /// A record asked for again at a jukebox replaces the one there (which fades), and a decode that was replaced or stopped before it finished plays nothing.
    #[test]
    fn a_replaced_or_stopped_request_plays_nothing() {
        let o = output();
        let k = (1, 64, 1);
        let old = o.mixer.request_record(k);
        let new = o.mixer.request_record(k);
        o.mixer.add_record_at(k, sine(8000), 1.0, 1.0, None, 0.0, old);
        assert!(o.mixer.st().voices.is_empty(), "the old request was replaced");
        assert!(o.record_at_playing(k), "the new one is on its way");
        o.mixer.stop_record_at(k);
        o.mixer.add_record_at(k, sine(8000), 1.0, 1.0, None, 0.0, new);
        assert!(o.mixer.st().voices.is_empty() && !o.record_at_playing(k), "stopped while decoding: silent");
        // a playing one replaced by a new disc fades out beside the new voice
        keyed(&o, k, sine(8000), 0.0);
        keyed(&o, k, sine(8000), 0.0);
        let st = o.mixer.st();
        assert_eq!((st.voices.len(), st.voices.iter().filter(|v| v.stopping).count()), (2, 1));
    }

    /// A muted record is silent but moves on, so that it is in step when it sounds again; a record that starts after its jukebox was muted starts muted.
    #[test]
    fn a_muted_record_goes_on_silently() {
        let o = output();
        let k = (0, 64, 0);
        keyed(&o, k, sine(8000), 0.0);
        mix(&o, 2000);
        let audible = mix(&o, 200);
        assert!(audible.iter().any(|s| s.abs() > 0.01));
        o.mixer.mute_record_at(k, true);
        mix(&o, 2000);
        let pos_before = o.mixer.st().voices[0].pos;
        let silent = mix(&o, 2000);
        assert!(silent.iter().all(|s| s.abs() < 1.0e-6), "muted: silence");
        let pos_after = o.mixer.st().voices[0].pos;
        assert!((pos_after - pos_before - 2000.0).abs() < 1.5, "its place in the song moved on by the frames played ({pos_before} -> {pos_after})");
        o.mixer.mute_record_at(k, false);
        mix(&o, 2000);
        assert!(mix(&o, 200).iter().any(|s| s.abs() > 0.01), "audible again");
        // a record that starts for a muted jukebox is muted from its first frame
        let k2 = (9, 64, 9);
        o.mixer.mute_record_at(k2, true);
        o.mixer.st().rec_pending.insert(k2, 1);
        o.mixer.add_record_at(k2, sine(8000), 1.0, 1.0, None, 0.0, 1);
        assert!(o.mixer.st().voices.iter().any(|v| v.rec == Some(k2) && v.muted));
    }

    /// A muted record that reaches its end is dropped like any voice, and `stop(Kind::Record)` still ends every record, keyed ones too.
    #[test]
    fn stopping_the_record_kind_ends_the_keyed_streams_too() {
        let o = output();
        keyed(&o, (0, 64, 0), sine(8000), 0.0);
        keyed(&o, (1, 64, 0), Arc::new(Decoded { rate: 48000, channels: 1, data: vec![1000; 100] }), 0.0);
        o.mixer.mute_record_at((1, 64, 0), true);
        mix(&o, 3000);
        assert!(!o.record_at_playing((1, 64, 0)), "the muted short record ended while muted");
        let mut o = o;
        o.stop(Kind::Record);
        assert!(!o.playing(Kind::Record) && !o.record_at_playing((0, 64, 0)));
    }

}

/// RP1: a resource pack's sound replaces the assets folder's file of the same name (`Sounds.getSoundUrl` reads through the resource manager).
#[cfg(test)]
mod pack_tests {
    use super::*;

    fn zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = std::fs::File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(file);
        let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
        for (name, bytes) in entries {
            z.start_file(*name, opts).unwrap();
            std::io::Write::write_all(&mut z, bytes).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn the_topmost_pack_with_the_file_wins_over_the_assets_folder() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("assets");
        std::fs::create_dir_all(root.join("sound/random")).unwrap();
        std::fs::write(root.join("sound/random/click.ogg"), b"root-click").unwrap();
        std::fs::write(root.join("sound/random/pop.ogg"), b"root-pop").unwrap();
        let low = t.path().join("low.zip");
        zip(&low, &[("assets/minecraft/sound/random/click.ogg", b"low-click"), ("assets/minecraft/sound/random/pop.ogg", b"low-pop")]);
        let high = t.path().join("high");
        std::fs::create_dir_all(high.join("assets/minecraft/sound/random")).unwrap();
        std::fs::write(high.join("assets/minecraft/sound/random/click.ogg"), b"high-click").unwrap();
        // no packs: the assets folder
        assert_eq!(read_sound(&root, &[], "sound/random/click.ogg").unwrap(), b"root-click");
        // the packs, the topmost first
        let packs = vec![high.clone(), low.clone()];
        assert_eq!(read_sound(&root, &packs, "sound/random/click.ogg").unwrap(), b"high-click");
        assert_eq!(read_sound(&root, &packs, "sound/random/pop.ogg").unwrap(), b"low-pop", "a pack falls through to the one below");
        // a file only the folder has, and one nobody has
        std::fs::write(root.join("sound/random/only.ogg"), b"root-only").unwrap();
        assert_eq!(read_sound(&root, &packs, "sound/random/only.ogg").unwrap(), b"root-only");
        assert!(read_sound(&root, &packs, "sound/random/none.ogg").is_err());
    }
}

/// VOICE (V1): the streaming sources of the mixer.
#[cfg(test)]
#[allow(clippy::chunks_exact_to_as_chunks)]
mod stream_tests {
    use super::*;
    use mc_voice::distance::RangeParams;
    use mc_voice::ring::Ring;

    fn params(pos: Option<[f32; 3]>) -> StreamParams {
        StreamParams { gain: 1.0, pos, range: RangeParams::default() }
    }

    fn mixer_at_origin(rate: u32) -> Arc<Mixer> {
        let m = Mixer::new(rate);
        m.set_listener_now(Listener { pos: [0.0; 3], at: [0.0, 0.0, -1.0], up: [0.0, 1.0, 0.0] });
        m
    }

    fn fill(m: &Mixer, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0; frames * 2];
        m.fill(&mut out);
        out
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    #[test]
    fn a_centred_stream_plays_the_pushed_samples_and_goes_quiet_on_an_underrun() {
        let m = mixer_at_origin(48_000);
        let ring = Ring::new(8192);
        m.open_stream(7, ring.clone(), params(None));
        // not primed yet: nothing pushed, nothing heard
        assert!(fill(&m, 100).iter().all(|v| *v == 0.0));
        ring.push(&[0.5; 960]);
        let out = fill(&m, 480);
        // (the speech fades in over STREAM_FADE_IN_SECONDS, 384 frames here)
        assert!(out[2 * 400..].iter().all(|v| (*v - 0.5).abs() < 1.0e-5), "the samples come through at gain 1: {:?}", &out[2 * 400..2 * 400 + 4]);
        assert!(out[0].abs() < 0.01, "a stream starts from silence: {}", out[0]);
        assert_eq!(ring.len(), 960 - 480);
        // the rest plays, then the ring runs dry: the last sample fades out over STREAM_FADE_OUT_SECONDS (288 frames), one underrun
        let out = fill(&m, 1000);
        assert!(out[..2 * 478].iter().all(|v| (*v - 0.5).abs() < 1.0e-5));
        assert!(out[2 * 800..].iter().all(|v| *v == 0.0));
        assert_eq!(m.stream_underruns(7), 1);
        // a few samples are not enough to start again; a whole frame is
        ring.push(&[0.25; 100]);
        assert!(fill(&m, 100).iter().all(|v| *v == 0.0));
        ring.push(&[0.25; 900]);
        assert!(fill(&m, 200).iter().any(|v| *v != 0.0));
    }

    #[test]
    fn a_stream_plays_at_the_device_rate_by_interpolation() {
        // a 24 kHz device pulls two source samples per output frame
        let m = mixer_at_origin(24_000);
        let ring = Ring::new(8192);
        m.open_stream(1, ring.clone(), params(None));
        let ramp: Vec<f32> = (0..1920).map(|i| i as f32 / 4000.0).collect();
        ring.push(&ramp);
        let out = fill(&m, 480);
        for (n, f) in out.chunks_exact(2).enumerate().skip(200) {
            // (after the fade-in of the first 8 ms)
            assert!((f[0] - ramp[n * 2]).abs() < 1.0e-4, "frame {n}");
        }
        assert_eq!(ring.len(), 1920 - 960);
        // at 44.1 kHz the consumption is 48000/44100 per frame, with the fraction carried between blocks
        let m = mixer_at_origin(44_100);
        let ring = Ring::new(65536);
        m.open_stream(1, ring.clone(), params(None));
        ring.push(&vec![0.1; 48_000]);
        for _ in 0..100 {
            fill(&m, 441);
        }
        // 44100 output frames consume 48000 source samples (within the one the interpolation holds back)
        assert!(ring.len() <= 2, "{}", ring.len());
    }

    #[test]
    fn distance_sets_the_gain_and_the_side_and_nothing_is_heard_past_the_tail() {
        let heard = |pos: [f32; 3]| {
            let m = mixer_at_origin(48_000);
            let ring = Ring::new(8192);
            m.open_stream(1, ring.clone(), params(Some(pos)));
            ring.push(&[0.5; 4800]);
            let out = fill(&m, 2000);
            let (l, r): (Vec<f32>, Vec<f32>) = out.chunks_exact(2).skip(200).map(|f| (f[0], f[1])).unzip();
            (rms(&l), rms(&r))
        };
        let (l, r) = heard([0.0, 0.0, -2.0]);
        assert!((l - r).abs() < 1.0e-3 && l > 0.3, "straight ahead and close: {l} {r}");
        let (l, r) = heard([20.0, 0.0, 0.0]);
        assert!(r > l * 5.0, "to the right: {l} {r}");
        let (_, r24) = heard([24.0, 0.0, 0.0]);
        let (_, r2) = heard([2.0, 0.0, 0.0]);
        assert!(r24 < r2 && r24 > 0.2, "{r24} {r2}");
        // inside the shout tail it is still audible, past the end it is not
        let (_, r80) = heard([80.0, 0.0, 0.0]);
        assert!(r80 > 0.001 && r80 < r24, "{r80}");
        let (l, r) = heard([115.0, 0.0, 0.0]);
        assert!(l == 0.0 && r == 0.0, "{l} {r}");
    }

    #[test]
    fn a_far_voice_is_low_passed_and_gets_a_reverb_tail_but_a_near_one_does_not() {
        // alternating samples are the highest frequency the stream can hold
        let nyquist: Vec<f32> = (0..2400).map(|i| if i % 2 == 0 { 0.5 } else { -0.5 }).collect();
        let run = |dist: f32| {
            let m = mixer_at_origin(48_000);
            let ring = Ring::new(8192);
            m.open_stream(1, ring.clone(), params(Some([0.0, 0.0, -dist])));
            ring.push(&nyquist);
            let during = fill(&m, 2400);
            // the ring is empty now: a near voice is silent, a far one rings on in the reverb
            let after = fill(&m, 4800);
            (rms(&during[2000..]), rms(&after[2 * 400..]))
        };
        let (near_hf, near_tail) = run(10.0);
        let (far_hf, far_tail) = run(100.0);
        assert!(near_hf > 0.2, "{near_hf}");
        assert_eq!(near_tail, 0.0, "no reverb inside the conversational range");
        // gain(100) is 0.2 x (1 - 52/64)^2 = 0.0066 and the filter takes the top octave on top of it
        assert!(far_hf < near_hf * 0.01, "{far_hf} vs {near_hf}");
        assert!(far_tail > 0.0, "the far voice leaves a reverb tail: {far_tail}");
    }

    #[test]
    fn a_closed_stream_fades_out_and_is_removed_and_a_new_key_replaces_the_old() {
        let m = mixer_at_origin(48_000);
        let ring = Ring::new(8192);
        m.open_stream(3, ring.clone(), params(None));
        ring.push(&[0.5; 4000]);
        fill(&m, 100);
        assert_eq!(m.stream_count(), 1);
        m.close_stream(3);
        assert_eq!(m.stream_count(), 0);
        let out = fill(&m, 1500);
        // a fade of RAMP_SECONDS (20 ms = 960 frames) with no jump, then gone
        let left: Vec<f32> = out.chunks_exact(2).map(|f| f[0]).collect();
        let max_step = left.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(max_step < 0.02, "no click: {max_step}");
        assert!(m.st().streams.is_empty());
        m.open_stream(4, Ring::new(64), params(None));
        m.open_stream(4, Ring::new(64), params(None));
        assert_eq!(m.st().streams.len(), 1);
    }

    /// The largest step between two neighbouring samples of one channel.
    fn max_jump(out: &[f32]) -> f32 {
        let left: Vec<f32> = out.chunks_exact(2).map(|f| f[0]).collect();
        left.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
    }

    /// A talk spurt cut from the middle of a waveform: a DC offset plus a tone, the way a mic with an offset sounds when a key goes down.
    fn spurt(n: usize) -> Vec<f32> {
        (0..n).map(|i| 0.3 + 0.4 * (i as f32 * 0.07).sin()).collect()
    }

    #[test]
    fn a_talk_spurt_starts_and_ends_without_a_click_even_on_a_stream_that_was_idle() {
        for rate in [48_000u32, 44_100] {
            let m = mixer_at_origin(rate);
            let ring = Ring::new(16_384);
            m.open_stream(2, ring.clone(), params(None));
            fill(&m, 4_800);
            // spurt one: a full frame arrives in an open, silent stream
            ring.push(&spurt(960));
            let out = fill(&m, 2_000);
            let first = 20 * rate as usize / 1000;
            assert!(max_jump(&out[..2 * first]) < 0.05, "{rate}: start {}", max_jump(&out[..2 * first]));
            assert!(out[0].abs() < 0.01 && out[1].abs() < 0.01);
            // the ring ran dry at the end of the frame: no step there either
            assert!(max_jump(&out) < 0.1, "{rate}: end {}", max_jump(&out));
            assert!(out[2 * 1_900..].iter().all(|v| *v == 0.0), "silent again");
            // spurt two starts after an underrun, from a stale filter and last sample
            fill(&m, 3_000);
            ring.push(&spurt(1920));
            let out = fill(&m, 3_000);
            assert!(max_jump(&out[..2 * first]) < 0.05, "{rate}: restart {}", max_jump(&out[..2 * first]));
            assert!(max_jump(&out) < 0.1, "{rate}: restart end {}", max_jump(&out));
        }
    }

    #[test]
    fn a_stream_that_resumes_after_a_short_dry_spell_does_not_jump() {
        let m = mixer_at_origin(48_000);
        let ring = Ring::new(16_384);
        m.open_stream(2, ring.clone(), params(None));
        ring.push(&spurt(1920));
        let mut out = fill(&m, 1_000);
        out.extend(fill(&m, 1_200));
        ring.push(&spurt(960));
        out.extend(fill(&m, 1_500));
        assert!(max_jump(&out) < 0.1, "{}", max_jump(&out));
    }

    /// Virtual time: the voice thread pushes one 20 ms frame per tick, up to `late_max_ms` late (it sleeps 5 ms between looks), and the audio
    /// callback pulls `block` frames every `block` frames of the device clock. Returns the output and the stream's underruns.
    fn steady_speech(block: usize, late_max_ms: u32, frames_of_speech: usize) -> (Vec<f32>, u32) {
        let m = mixer_at_origin(48_000);
        let ring = Ring::new(16_384);
        m.open_stream(2, ring.clone(), params(None));
        let mut out = Vec::new();
        let mut pushed = 0usize;
        let mut tone = 0usize;
        let mut seed = 12345u32;
        let mut next_push = 0usize;
        let mut clock = 0usize;
        let total = (frames_of_speech + 10) * 960;
        let late = |seed: &mut u32| {
            *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            ((*seed >> 16) % (late_max_ms + 1)) as usize * 48
        };
        let mut due = late(&mut seed);
        while clock < total {
            while pushed < frames_of_speech && next_push + due <= clock + block {
                let frame: Vec<f32> = (0..960).map(|i| 0.4 * ((tone + i) as f32 * 0.05).sin()).collect();
                tone += 960;
                ring.push(&frame);
                pushed += 1;
                next_push += 960;
                due = late(&mut seed);
            }
            out.extend(fill(&m, block));
            clock += block;
        }
        (out, m.stream_underruns(2))
    }

    #[test]
    fn steady_speech_does_not_starve_the_stream_whatever_the_blocks_and_the_push_jitter() {
        let mut bad = Vec::new();
        for block in [128usize, 480, 960] {
            for late in [0u32, 2, 5] {
                let (out, underruns) = steady_speech(block, late, 150);
                eprintln!("[sim] block {block} late {late} ms: underruns {underruns}, max jump {}", max_jump(&out));
                if underruns > 3 {
                    bad.push(format!("block {block}, {late} ms late: {underruns} underruns"));
                }
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }

    #[test]
    fn many_streams_and_an_empty_mixer_do_not_crash_and_the_output_stays_in_range() {
        let m = mixer_at_origin(44_100);
        assert!(fill(&m, 256).iter().all(|v| *v == 0.0));
        let rings: Vec<_> = (0..12).map(|_| Ring::new(8192)).collect();
        for (i, r) in rings.iter().enumerate() {
            m.open_stream(i as i64, r.clone(), params(Some([i as f32 * 9.0, 0.0, -3.0])));
            r.push(&[0.9; 3000]);
        }
        for _ in 0..8 {
            assert!(fill(&m, 300).iter().all(|v| (-1.0..=1.0).contains(v)));
        }
    }

}

#[cfg(test)]
mod audit_tests {
    use super::tests::sine;
    use super::*;

    #[test]
    fn a_device_that_never_answers_gives_an_error_not_a_hang() {
        let (tx, rx) = std::sync::mpsc::channel::<Result<Arc<Mixer>, String>>();
        let t = std::time::Instant::now();
        let r = recv_open_answer(&rx, std::time::Duration::from_millis(100));
        assert!(matches!(&r, Err(m) if m.contains("did not open")), "{:?}", r.map(|_| ()));
        assert!(t.elapsed() < std::time::Duration::from_secs(5));
        drop(tx);
        assert!(matches!(recv_open_answer(&rx, std::time::Duration::from_secs(5)), Err(m) if m.contains("ended")));
    }

    /// CLI-CPU-SMALL: the lock-free listener hands over all nine numbers of one write, never a mix of two.
    #[test]
    fn the_listener_cell_round_trips_and_never_tears() {
        let c = Arc::new(ListenerCell::new(Listener::default()));
        let l = Listener { pos: [1.5, -2.0, 3.25], at: [0.0, 0.5, -1.0], up: [0.0, 1.0, 0.0] };
        c.store(l);
        assert_eq!(c.load(), Some(l));
        // (a uniform value first: the writer thread's first store may come after the reader's first look)
        c.store(Listener { pos: [0.0; 3], at: [0.0; 3], up: [0.0; 3] });
        let w = c.clone();
        let writer = std::thread::spawn(move || {
            for i in 0..20_000u32 {
                let x = i as f32;
                w.store(Listener { pos: [x; 3], at: [x; 3], up: [x; 3] });
            }
        });
        let mut seen = 0;
        while !writer.is_finished() {
            if let Some(l) = c.load() {
                assert!(l.pos.iter().chain(l.at.iter()).chain(l.up.iter()).all(|v| *v == l.pos[0]), "torn read {l:?}");
                seen += 1;
            }
        }
        writer.join().unwrap();
        assert!(seen > 0);
        assert_eq!(c.load().map(|l| l.pos[0]), Some(19_999.0));
    }

    /// CLI-CPU-SMALL: voices started through the queue mix to the same samples as voices pushed straight into the state.
    #[test]
    fn queued_voices_mix_the_same_as_direct_ones() {
        let l = Listener { pos: [0.0; 3], at: [0.0, 0.0, -1.0], up: [0.0, 1.0, 0.0] };
        let data = sine(8000);
        let spatial = Some(([4.0, 0.0, -2.0], 16.0));
        let queued = Mixer::new(48000);
        let direct = Mixer::new(48000);
        queued.set_listener_now(l);
        direct.set_listener_now(l);
        queued.add(Kind::Sfx, data.clone(), 1.0, 0.8, spatial);
        queued.add_loop(7, data.clone(), 1.25, 0.5, None);
        direct.st().voices.push(Voice::new(None, Kind::Sfx, data.clone(), 1.0, 0.8, spatial));
        direct.st().voices.push(Voice::new(Some(7), Kind::Sfx, data.clone(), 1.25, 0.5, None));
        assert_eq!(queued.sfx_voice_count(), 1);
        for _ in 0..4 {
            let (mut a, mut b) = (vec![0.0f32; 512], vec![0.0f32; 512]);
            queued.fill(&mut a);
            direct.fill(&mut b);
            assert_eq!(a, b);
            assert!(a.iter().any(|x| *x != 0.0));
        }
        // a second loop of the key replaces the first the same way
        queued.add_loop(7, data.clone(), 1.0, 0.5, None);
        direct.st().voices.iter_mut().filter(|v| v.key == Some(7)).for_each(|v| v.stopping = true);
        direct.st().voices.push(Voice::new(Some(7), Kind::Sfx, data, 1.0, 0.5, None));
        for _ in 0..4 {
            let (mut a, mut b) = (vec![0.0f32; 512], vec![0.0f32; 512]);
            queued.fill(&mut a);
            direct.fill(&mut b);
            assert_eq!(a, b);
        }
        assert_eq!(queued.st().voices.len(), direct.st().voices.len());
    }

    /// CLI-CPU-SMALL: the mix uses the listener set last before it (a sequence of sets and mixes pans each block by that listener).
    #[test]
    fn each_mix_uses_the_listener_set_last() {
        let m = Mixer::new(48000);
        let north = Listener { pos: [0.0; 3], at: [0.0, 0.0, -1.0], up: [0.0, 1.0, 0.0] };
        let south = Listener { at: [0.0, 0.0, 1.0], ..north };
        m.add(Kind::Sfx, sine(8000), 1.0, 1.0, Some(([5.0, 0.0, 0.0], 16.0)));
        // the energy of each side over the last 500 frames of a block of `frames` (the gains have settled by then)
        let tail = |m: &Mixer, frames: usize| {
            let mut out = vec![0.0f32; 2 * frames];
            m.fill(&mut out);
            let t = &out[out.len() - 1000..];
            let sum = |c: usize| t.iter().skip(c).step_by(2).map(|x| x * x).sum::<f32>();
            (sum(0), sum(1))
        };
        // the source is east: on the right of a listener facing north, on the left of one facing south
        m.set_listener_now(north);
        let (l, r) = tail(&m, 2000);
        assert!(r > 2.0 * l, "{l} {r}");
        m.set_listener_now(Listener { pos: [9.0; 3], ..south }); // (a set that the next set replaces before any mix)
        m.set_listener_now(south);
        let (l, r) = tail(&m, 4800);
        assert!(l > 2.0 * r, "{l} {r}");
    }

    #[test]
    fn a_poisoned_mixer_state_is_still_usable() {
        let m = Mixer::new(48_000);
        let m2 = m.clone();
        let _ = std::thread::spawn(move || {
            let _g = m2.state.lock().unwrap();
            panic!("a panic in the callback");
        })
        .join();
        assert!(m.state.is_poisoned());
        let mut buf = vec![0.0f32; 64];
        m.fill(&mut buf);
        assert!(m.st().voices.is_empty());
    }
}

#[cfg(test)]
mod record_stream_tests {
    use super::*;
    use std::time::{Duration, Instant};

    const KEY: RecKey = (0, 64, 0);

    fn voices(m: &Mixer) -> usize {
        m.st().voices.len()
    }

    /// MEDIA audit 1115 #5: a record streamed from a window mixes to exactly what the same record decoded whole does, to the last sample.
    #[test]
    fn a_streamed_record_mixes_the_same_as_a_decoded_one() {
        let bytes = crate::sound_stream::tests::test_ogg(44_100, 2, 3.0);
        let full = decode_ogg(&bytes).unwrap();
        let a = Mixer::new(44_100);
        let req = a.request_record(KEY);
        a.add_record_at(KEY, Arc::new(full), 1.0, 1.0, None, 0.0, req);
        let b = Mixer::new(44_100);
        let req = b.request_record(KEY);
        let (stream, mut prod) = crate::sound_stream::open(bytes, 0).unwrap();
        b.add_record_at(KEY, stream, 1.0, 1.0, None, 0.0, req);
        let (mut oa, mut ob) = (vec![0.0f32; 2048], vec![0.0f32; 2048]);
        let mut played = 0usize;
        let mut blocks = 0;
        while voices(&a) > 0 || voices(&b) > 0 {
            // (the producer stays a block ahead of the player, as the worker thread does)
            loop {
                let (end, done) = prod.extent();
                if done || end >= played + 2200 {
                    break;
                }
                prod.step(false);
            }
            a.fill(&mut oa);
            b.fill(&mut ob);
            assert!(oa == ob, "block {blocks} differs");
            played += 1024;
            blocks += 1;
            assert!(blocks < 400, "the record ends");
        }
        assert!(played > 2 * 44_100, "it played for its length ({played} frames)");
        assert_eq!(voices(&a), voices(&b));
    }

    /// A record whose decoding has not reached the playing position is silent there and holds its place (no skip), then goes on.
    #[test]
    fn a_streamed_record_waits_for_its_decoding() {
        let bytes = crate::sound_stream::tests::test_ogg(44_100, 1, 2.0);
        let m = Mixer::new(44_100);
        let req = m.request_record(KEY);
        let (stream, mut prod) = crate::sound_stream::open(bytes, 0).unwrap();
        m.add_record_at(KEY, stream, 1.0, 1.0, None, 0.0, req);
        let mut out = vec![0.0f32; 1024];
        m.fill(&mut out);
        assert!(out.iter().all(|x| *x == 0.0), "nothing decoded yet: silence");
        assert_eq!(voices(&m), 1, "the record waits");
        assert!(m.st().voices[0].pos < 1.0, "and stays at its start");
        while prod.step(false) {}
        m.fill(&mut out);
        assert!(out.iter().any(|x| x.abs() > 0.01), "decoded: it sounds");
    }

    /// A record that ended is gone from the mixer and lets its worker thread end.
    #[test]
    fn a_finished_record_closes_its_stream() {
        let bytes = crate::sound_stream::tests::test_ogg(44_100, 1, 1.0);
        let m = Mixer::new(44_100);
        let req = m.request_record(KEY);
        let (stream, mut prod) = crate::sound_stream::open(bytes, 0).unwrap();
        m.add_record_at(KEY, stream, 1.0, 1.0, None, 0.0, req);
        let mut out = vec![0.0f32; 2048];
        for _ in 0..40 {
            while prod.extent().0 < 3000 && !prod.extent().1 {
                prod.step(false);
            }
            m.fill(&mut out);
        }
        while prod.step(false) {}
        for _ in 0..40 {
            m.fill(&mut out);
        }
        assert_eq!(voices(&m), 0, "the record ended");
        assert!(!prod.step(true), "nothing more to decode");
    }

    /// MEDIA audit 1115 #2: the schedule of opening a lost output device again.
    #[test]
    fn a_lost_output_is_opened_again_after_a_second_and_backs_off_while_there_is_no_device() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut w = OutputWatch::new();
        w.lost(at(0));
        assert!(!w.due(at(900)) && w.due(at(1000)));
        w.failed(at(1000));
        assert!(!w.due(at(2900)) && w.due(at(3000)), "2 s after the first failed try");
        let mut now = 3000;
        for _ in 0..6 {
            w.failed(at(now));
            now += 15_000;
        }
        assert!(w.due(at(now)) && !w.due(at(now - 14_000)), "the wait is capped at 15 s");
        w.opened();
        w.lost(at(100_000));
        assert!(!w.due(at(100_500)) && w.due(at(101_000)), "a second loss starts over at one second");
    }

    /// A device that comes back with another sample rate: the mixer keeps its streams and voices and plays on at the new rate.
    #[test]
    fn a_new_device_rate_keeps_the_voice_streams_and_records() {
        let m = Mixer::new(48_000);
        let ring = mc_voice::ring::Ring::new(4800);
        m.open_stream(7, ring, StreamParams { gain: 1.0, pos: None, range: Default::default() });
        let req = m.request_record(KEY);
        m.add_record_at(KEY, Arc::new(Decoded { rate: 48_000, channels: 1, data: vec![1000; 48_000] }), 1.0, 1.0, None, 0.0, req);
        m.set_rate(44_100);
        assert_eq!(m.rate(), 44_100);
        assert_eq!((m.stream_count(), voices(&m)), (1, 1));
        let mut out = vec![0.0f32; 1024];
        m.fill(&mut out);
        assert!(out.iter().any(|x| *x != 0.0), "the record plays at the new rate");
    }

    // ---- SND-FIX (sound audit 1122)

    /// S3: the stream follows the system's default output device: another name is a change, an unknown one (no device, no name) is not; the poll is every 2 s.
    #[test]
    fn the_default_output_device_is_looked_at_every_two_seconds_and_a_new_name_is_a_change() {
        assert!(device_changed(Some("Speakers"), Some("Headset")));
        assert!(!device_changed(Some("Speakers"), Some("Speakers")));
        assert!(!device_changed(Some("Speakers"), None), "no default device at the moment: the stream plays on");
        assert!(!device_changed(None, Some("Headset")), "the opened device has no name: nothing to compare");
        let t0 = Instant::now();
        let mut p = DevicePoll::new(t0);
        assert!(!p.due(t0 + Duration::from_millis(1900)));
        assert!(p.due(t0 + Duration::from_millis(2000)));
        assert!(!p.due(t0 + Duration::from_millis(3900)) && p.due(t0 + Duration::from_millis(4000)));
    }

    /// S4: no output device (a VM has none): the output and its mixer are there all the same, so the voice chat has its mixer, and the audio thread ends
    /// with the output.
    #[test]
    fn an_output_without_a_device_still_has_a_mixer() {
        let o = MixerOutput::open(Path::new("no/such/assets")).expect("an output even without a device");
        assert!(o.voice_mixer().is_some());
        let quit = o.quit.clone();
        drop(o);
        assert!(quit.load(Relaxed), "the audio thread is told to end");
    }

    fn out_at(root: &Path) -> MixerOutput {
        MixerOutput { mixer: Mixer::new(48_000), root: root.to_path_buf(), packs: Vec::new(), backport_root: None, cache: Default::default(), quit: Default::default() }
    }

    fn sfx(file: &str) -> NewVoice {
        NewVoice { kind: Kind::Sfx, file: file.into(), pitch: 1.0, gain: 1.0, spatial: None, start: 0.0, priority: false }
    }

    fn wait_for(what: &str, f: impl Fn() -> bool) {
        for _ in 0..3000 {
            if f() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out: {what}");
    }

    fn test_ogg() -> Vec<u8> {
        let chans = vec![(0..4800).map(|i| 0.4 * ((i as f32) * 0.05).sin()).collect::<Vec<f32>>()];
        mc_disc_audio::encode_vorbis(&chans, 48_000, 0.3).expect("encodes")
    }

    fn voice_count(o: &MixerOutput) -> usize {
        o.mixer.st().voices.len()
    }

    /// S7: the first play of a file is read and decoded off the calling thread and starts when it is ready; the next play of it is at once.
    #[test]
    fn a_sound_effect_is_decoded_on_a_worker_and_the_second_play_is_at_once() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sound")).unwrap();
        std::fs::write(dir.path().join("sound/a.ogg"), test_ogg()).unwrap();
        let mut o = out_at(dir.path());
        o.play(sfx("sound/a.ogg"));
        assert_eq!(o.sfx_voices(), 1, "a sound that waits for its file holds its channel");
        wait_for("the first play", || voice_count(&o) == 1);
        o.play(sfx("sound/a.ogg"));
        assert_eq!(voice_count(&o), 2, "cached: no waiting");
    }

    /// S7: a file that cannot be decoded is read once; it stays failed (even if the file changes) until a reload.
    #[test]
    fn a_file_that_fails_is_not_read_again_until_a_reload() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sound")).unwrap();
        let file = dir.path().join("sound/bad.ogg");
        std::fs::write(&file, b"not an ogg").unwrap();
        let mut o = out_at(dir.path());
        o.play(sfx("sound/bad.ogg"));
        wait_for("the failure", || matches!(lock_cache(&o.cache).map.get(&dir.path().join("sound/bad.ogg")), Some(Slot::Failed)));
        // the file is good now, but the failure is remembered
        std::fs::write(&file, test_ogg()).unwrap();
        o.play(sfx("sound/bad.ogg"));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(voice_count(&o), 0);
        assert_eq!(o.sfx_voices(), 0, "nothing waits");
        o.reload(Vec::new());
        o.play(sfx("sound/bad.ogg"));
        wait_for("the file after the reload", || voice_count(&o) == 1);
    }

    /// S7: a loop whose file is not ready counts as playing, takes the gain it is given meanwhile, and does not start when it was stopped meanwhile.
    #[test]
    fn a_loop_waiting_for_its_file_follows_the_calls_and_a_stopped_one_never_starts() {
        let dir = tempfile::tempdir().unwrap();
        let mut o = out_at(dir.path());
        let m = o.mixer.clone();
        let t = m.begin_loop(5, 1.0, 0.5, Some(([0.0; 3], 16.0)));
        assert!(o.loop_playing(5));
        o.set_loop_gain(5, 0.25);
        o.set_loop_position(5, [1.0, 2.0, 3.0]);
        m.finish_loop(5, t, sine_pcm());
        assert!(o.loop_playing(5) && voice_count(&o) == 1);
        {
            let s = m.st();
            let v = &s.voices[0];
            assert_eq!((v.gain, v.spatial.unwrap().0), (0.25, [1.0, 2.0, 3.0]));
        }
        let t2 = m.begin_loop(6, 1.0, 1.0, None);
        o.stop_loop(6);
        assert!(!o.loop_playing(6));
        m.finish_loop(6, t2, sine_pcm());
        assert_eq!(voice_count(&o), 1, "the stopped loop did not start");
        // asked again meanwhile: only the newest request starts
        let a = m.begin_loop(7, 1.0, 1.0, None);
        let b = m.begin_loop(7, 1.0, 1.0, None);
        m.finish_loop(7, a, sine_pcm());
        assert_eq!(voice_count(&o), 1);
        m.finish_loop(7, b, sine_pcm());
        assert_eq!(voice_count(&o), 2);
        // a loop whose file is missing is forgotten
        let c = m.begin_loop(8, 1.0, 1.0, None);
        m.cancel_loop(8, c);
        assert!(!o.loop_playing(8));
        // a loop of a file that cannot be read never plays
        o.play_loop(9, sfx("sound/none.ogg"));
        wait_for("the failed loop is forgotten", || !o.loop_playing(9));
        assert_eq!(voice_count(&o), 2);
    }

    fn sine_pcm() -> Arc<Decoded> {
        Arc::new(Decoded { rate: 48_000, channels: 1, data: vec![1000; 4800] })
    }

    /// S9: a reload while a music track is still decoding: the track is not started after it; the voices fade out instead of being cut.
    #[test]
    fn a_reload_cancels_a_decoding_stream_and_fades_the_voices() {
        let mut o = out_at(Path::new(""));
        let gen = {
            let mut s = o.mixer.st();
            s.pending[kind_index(Kind::Music)] = true;
            s.stopped[kind_index(Kind::Music)]
        };
        o.mixer.add(Kind::Sfx, sine_pcm(), 1.0, 1.0, None);
        o.reload(Vec::new());
        assert!(!o.playing(Kind::Music), "no music is pending after the reload");
        o.mixer.add_stream(Kind::Music, sine_pcm(), 1.0, 1.0, None, 0.0, gen);
        assert!(!o.playing(Kind::Music) && !o.mixer.st().voices.iter().any(|v| v.kind == Kind::Music), "the track that was decoding is not started");
        assert!(o.mixer.st().voices.iter().all(|v| v.stopping), "the voice fades out");
        let mut out = vec![0.0f32; 2 * 4800];
        o.mixer.fill(&mut out);
        assert_eq!(voice_count(&o), 0, "and is gone after the ramp");
    }
}
