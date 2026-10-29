//! The audio output of the client (D177): Ogg Vorbis decoding (lewton) and a small software mixer behind a `cpal` stream, in
//! place of paulscode's OpenAL library. The mixer reproduces what 1.6.4 asks of OpenAL: a source with a position and a
//! maximum distance (`ATTENUATION_LINEAR`: the gain falls linearly from 1 at the listener to 0 at the range), a pitch
//! (playback speed), a volume, and the listener's position and orientation; streams (music, records) play beside the
//! sound effects. Sound files stay the user's own (never committed).

use crate::sound::{Kind, Listener, NewVoice, Output};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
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

struct Voice {
    /// A looping source of an entity: its key, and it starts over at its end.
    key: Option<i32>,
    kind: Kind,
    data: Arc<Decoded>,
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
}

impl Voice {
    fn new(key: Option<i32>, kind: Kind, data: Arc<Decoded>, pitch: f32, gain: f32, spatial: Option<([f32; 3], f32)>) -> Self {
        Self { key, kind, data, pos: 0.0, pitch, gain, spatial, cur: (0.0, 0.0), fresh: true, stopping: false }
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
    /// `SoundEngine.pause()`: the looping sources hold still.
    loops_paused: bool,
}

/// The shared mixer: the audio callback and the game thread both reach it.
pub struct Mixer {
    state: Mutex<State>,
    rate: u32,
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

fn kind_index(k: Kind) -> usize {
    match k {
        Kind::Sfx => 0,
        Kind::Music => 1,
        Kind::Record => 2,
    }
}

impl Mixer {
    fn new(rate: u32) -> Arc<Self> {
        Arc::new(Self { state: Mutex::new(State { voices: Vec::new(), listener: Listener::default(), pending: [false; 3], loops_paused: false }), rate })
    }

    fn add(&self, kind: Kind, data: Arc<Decoded>, pitch: f32, gain: f32, spatial: Option<([f32; 3], f32)>) {
        let mut s = self.state.lock().unwrap();
        s.pending[kind_index(kind)] = false;
        s.voices.push(Voice::new(None, kind, data, pitch, gain, spatial));
    }

    fn add_loop(&self, key: i32, data: Arc<Decoded>, pitch: f32, gain: f32, spatial: Option<([f32; 3], f32)>) {
        let mut s = self.state.lock().unwrap();
        // (the loop it replaces fades out beside it)
        for v in s.voices.iter_mut().filter(|v| v.key == Some(key)) {
            v.stopping = true;
        }
        s.voices.push(Voice::new(Some(key), Kind::Sfx, data, pitch, gain, spatial));
    }

    /// Mixes `frames` stereo frames into `out` (interleaved L R).
    fn fill(&self, out: &mut [f32]) {
        out.fill(0.0);
        let mut s = self.state.lock().unwrap();
        let st = &mut *s;
        let l = st.listener;
        let dev = self.rate as f64;
        let loops_paused = st.loops_paused;
        let max_move = 1.0 / (RAMP_SECONDS * self.rate as f32).max(1.0);
        st.voices.retain_mut(|v| {
            if v.key.is_some() && loops_paused {
                return true;
            }
            let (gl, gr) = match v.spatial {
                Some((p, range)) => {
                    let rel = [p[0] - l.pos[0], p[1] - l.pos[1], p[2] - l.pos[2]];
                    let d = (rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2]).sqrt();
                    let a = attenuation(d, range) * v.gain;
                    // OpenAL does not position a stereo buffer: it plays as it is, with the source's gain
                    if v.data.channels >= 2 {
                        (a, a)
                    } else {
                        let (pl, pr) = pan_gains(rel, l.at, l.up);
                        (a * pl, a * pr)
                    }
                }
                None => (v.gain, v.gain),
            };
            let (gl, gr) = if v.stopping { (0.0, 0.0) } else { (gl, gr) };
            if v.fresh {
                v.cur = (gl, gr);
                v.fresh = false;
            }
            let ch = v.data.channels;
            let frames = v.data.data.len() / ch;
            let step = v.pitch as f64 * v.data.rate as f64 / dev;
            #[allow(clippy::chunks_exact_to_as_chunks)]
            for f in out.chunks_exact_mut(2) {
                // the gains move toward their targets by at most 1 / ramp frames a frame
                v.cur.0 += (gl - v.cur.0).clamp(-max_move, max_move);
                v.cur.1 += (gr - v.cur.1).clamp(-max_move, max_move);
                if v.stopping && v.cur == (0.0, 0.0) {
                    return false;
                }
                if v.key.is_some() && frames > 1 && v.pos >= (frames - 1) as f64 {
                    v.pos -= (frames - 1) as f64;
                }
                let i = v.pos as usize;
                if i + 1 >= frames {
                    return false;
                }
                let t = (v.pos - i as f64) as f32;
                let at = |frame: usize, c: usize| v.data.data[frame * ch + c.min(ch - 1)] as f32 * (1.0 / 32768.0);
                let (sl, sr) = {
                    let l0 = at(i, 0);
                    let l1 = at(i + 1, 0);
                    let r0 = at(i, 1);
                    let r1 = at(i + 1, 1);
                    (l0 + (l1 - l0) * t, r0 + (r1 - r0) * t)
                };
                f[0] += sl * v.cur.0;
                f[1] += sr * v.cur.1;
                v.pos += step;
            }
            true
        });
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
    cache: HashMap<PathBuf, Arc<Decoded>>,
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

impl MixerOutput {
    /// A sound file of the voice: the backports' folder for a `backports/...` name, else [`read_sound`].
    fn read(&self, rel: &str) -> Result<Vec<u8>, String> {
        match rel.strip_prefix(crate::sound::BACKPORT_DIR) {
            Some(path) => match &self.backport_root {
                Some(root) => std::fs::read(root.join(path)).map_err(|e| e.to_string()),
                None => Err("no backports folder".to_string()),
            },
            None => read_sound(&self.root, &self.packs, rel),
        }
    }

    /// Opens the default output device; the stream lives on its own thread (it is not `Send`).
    pub fn open(root: &Path) -> Result<Self, String> {
        let (tx, rx) = std::sync::mpsc::channel::<Result<Arc<Mixer>, String>>();
        std::thread::Builder::new()
            .name("audio".into())
            .spawn(move || {
                use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
                let setup = || -> Result<(Arc<Mixer>, cpal::Stream), String> {
                    let host = cpal::default_host();
                    let device = host.default_output_device().ok_or("no audio output device")?;
                    let cfg = device.default_output_config().map_err(|e| e.to_string())?;
                    let rate = cfg.sample_rate().0;
                    let channels = cfg.channels() as usize;
                    let format = cfg.sample_format();
                    let config: cpal::StreamConfig = cfg.into();
                    let mixer = Mixer::new(rate);
                    let m = mixer.clone();
                    let err = |e| eprintln!("audio stream error: {e}");
                    let stream = match format {
                        cpal::SampleFormat::F32 => device.build_output_stream(&config, callback::<f32>(m, channels), err, None),
                        cpal::SampleFormat::I16 => device.build_output_stream(&config, callback::<i16>(m, channels), err, None),
                        cpal::SampleFormat::U16 => device.build_output_stream(&config, callback::<u16>(m, channels), err, None),
                        other => return Err(format!("unsupported sample format {other:?}")),
                    }
                    .map_err(|e| e.to_string())?;
                    stream.play().map_err(|e| e.to_string())?;
                    Ok((mixer, stream))
                };
                match setup() {
                    Ok((mixer, stream)) => {
                        let _ = tx.send(Ok(mixer));
                        let _keep = stream;
                        loop {
                            std::thread::park();
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e));
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        let mixer = rx.recv().map_err(|e| e.to_string())??;
        Ok(Self { mixer, root: root.to_path_buf(), packs: Vec::new(), backport_root: None, cache: HashMap::new() })
    }
}

fn callback<T: cpal::SizedSample + cpal::FromSample<f32>>(mixer: Arc<Mixer>, channels: usize) -> impl FnMut(&mut [T], &cpal::OutputCallbackInfo) + Send + 'static {
    let mut scratch: Vec<f32> = Vec::new();
    move |data: &mut [T], _| {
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
    }
}

impl Output for MixerOutput {
    fn cache_bytes(&self) -> usize {
        self.cache.values().map(|d| d.data.len() * 2).sum()
    }
    fn set_backport_root(&mut self, root: PathBuf) {
        self.backport_root = Some(root);
    }
    fn reload(&mut self, packs: Vec<PathBuf>) {
        {
            let mut s = self.mixer.state.lock().unwrap();
            s.voices.clear();
            s.pending = Default::default();
        }
        self.cache.clear();
        self.packs = packs;
    }
    fn play(&mut self, v: NewVoice) {
        let path = self.root.join(&v.file);
        match v.kind {
            Kind::Sfx => {
                let data = match self.cache.get(&path) {
                    Some(d) => d.clone(),
                    None => match self.read(&v.file).and_then(|b| decode_ogg(&b)) {
                        Ok(d) => {
                            let d = Arc::new(d);
                            self.cache.insert(path, d.clone());
                            d
                        }
                        Err(e) => {
                            eprintln!("sound {}: {e}", v.file);
                            return;
                        }
                    },
                };
                self.mixer.add(v.kind, data, v.pitch, v.gain, v.spatial);
            }
            Kind::Music | Kind::Record => {
                // a stream: decoded in the background, started when ready
                self.mixer.state.lock().unwrap().pending[kind_index(v.kind)] = true;
                let mixer = self.mixer.clone();
                let (root, packs, rel) = (self.root.clone(), self.packs.clone(), v.file.clone());
                std::thread::spawn(move || match read_sound(&root, &packs, &rel).and_then(|b| decode_ogg(&b)) {
                    Ok(d) => mixer.add(v.kind, Arc::new(d), v.pitch, v.gain, v.spatial),
                    Err(e) => {
                        eprintln!("music {}: {e}", path.display());
                        mixer.state.lock().unwrap().pending[kind_index(v.kind)] = false;
                    }
                });
            }
        }
    }

    fn playing(&self, kind: Kind) -> bool {
        let s = self.mixer.state.lock().unwrap();
        s.pending[kind_index(kind)] || s.voices.iter().any(|v| v.kind == kind && !v.stopping)
    }

    fn stop(&mut self, kind: Kind) {
        let mut s = self.mixer.state.lock().unwrap();
        for v in s.voices.iter_mut().filter(|v| v.kind == kind) {
            v.stopping = true;
        }
        s.pending[kind_index(kind)] = false;
    }

    fn set_gain(&mut self, kind: Kind, gain: f32) {
        for v in self.mixer.state.lock().unwrap().voices.iter_mut().filter(|v| v.kind == kind && !v.stopping) {
            v.gain = gain;
        }
    }

    fn set_listener(&mut self, l: Listener) {
        self.mixer.state.lock().unwrap().listener = l;
    }

    fn sfx_voices(&self) -> usize {
        self.mixer.state.lock().unwrap().voices.iter().filter(|v| v.kind == Kind::Sfx && v.key.is_none() && !v.stopping).count()
    }

    fn play_loop(&mut self, key: i32, v: NewVoice) {
        let path = self.root.join(&v.file);
        let data = match self.cache.get(&path) {
            Some(d) => d.clone(),
            None => match read_sound(&self.root, &self.packs, &v.file).and_then(|b| decode_ogg(&b)) {
                Ok(d) => {
                    let d = Arc::new(d);
                    self.cache.insert(path, d.clone());
                    d
                }
                Err(e) => {
                    eprintln!("sound {}: {e}", v.file);
                    return;
                }
            },
        };
        self.mixer.add_loop(key, data, v.pitch, v.gain, v.spatial);
    }

    fn loop_playing(&self, key: i32) -> bool {
        self.mixer.state.lock().unwrap().voices.iter().any(|v| v.key == Some(key) && !v.stopping)
    }

    fn stop_loop(&mut self, key: i32) {
        for v in self.mixer.state.lock().unwrap().voices.iter_mut().filter(|v| v.key == Some(key)) {
            v.stopping = true;
        }
    }

    fn set_loop_gain(&mut self, key: i32, gain: f32) {
        for v in self.mixer.state.lock().unwrap().voices.iter_mut().filter(|v| v.key == Some(key) && !v.stopping) {
            v.gain = gain;
        }
    }

    fn set_loop_pitch(&mut self, key: i32, pitch: f32) {
        for v in self.mixer.state.lock().unwrap().voices.iter_mut().filter(|v| v.key == Some(key) && !v.stopping) {
            v.pitch = pitch;
        }
    }

    fn set_loop_position(&mut self, key: i32, pos: [f32; 3]) {
        for v in self.mixer.state.lock().unwrap().voices.iter_mut().filter(|v| v.key == Some(key) && !v.stopping) {
            if let Some((p, _)) = v.spatial.as_mut() {
                *p = pos;
            }
        }
    }

    fn pause_loops(&mut self, paused: bool) {
        self.mixer.state.lock().unwrap().loops_paused = paused;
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
        m.state.lock().unwrap().listener = Listener { pos: [0.0; 3], at: [0.0, 0.0, -1.0], up: [0.0, 1.0, 0.0] };
        let mono = Arc::new(Decoded { rate: 1000, channels: 1, data: vec![16384; 100] });
        m.add(Kind::Sfx, mono, 1.0, 1.0, Some(([0.0, 0.0, -8.0], 16.0)));
        let mut out = vec![0.0f32; 2 * 10];
        m.fill(&mut out);
        let want = 0.5 * 0.5 * std::f32::consts::FRAC_1_SQRT_2;
        assert!((out[0] - want).abs() < 1.0e-3 && (out[1] - want).abs() < 1.0e-3, "{} {} vs {want}", out[0], out[1]);
        let stereo = Arc::new(Decoded { rate: 1000, channels: 2, data: (0..200).map(|i| if i % 2 == 0 { 16384 } else { 0 }).collect() });
        m.state.lock().unwrap().voices.clear();
        m.add(Kind::Sfx, stereo, 1.0, 1.0, Some(([8.0, 0.0, 0.0], 16.0)));
        let mut out = vec![0.0f32; 2 * 10];
        m.fill(&mut out);
        assert!((out[0] - 0.25).abs() < 1.0e-3 && out[1].abs() < 1.0e-6, "left only, at half gain: {} {}", out[0], out[1]);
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
        assert!(m.state.lock().unwrap().voices.iter().all(|v| v.kind == Kind::Sfx));
    }

    #[test]
    fn a_loop_goes_round_and_holds_still_while_paused() {
        let m = Mixer::new(1000);
        let d = Arc::new(Decoded { rate: 1000, channels: 1, data: vec![16384; 100] });
        m.add_loop(7, d, 1.0, 1.0, None);
        let mut out = vec![0.0f32; 2 * 250];
        m.fill(&mut out);
        assert!(m.state.lock().unwrap().voices.iter().any(|v| v.key == Some(7)), "250 frames of a 100 frame loop: still there");
        assert!(out[2 * 240] > 0.4, "and still sounding at the end: {}", out[2 * 240]);
        m.state.lock().unwrap().loops_paused = true;
        let pos = m.state.lock().unwrap().voices[0].pos;
        let mut out = vec![0.0f32; 2 * 30];
        m.fill(&mut out);
        assert_eq!(m.state.lock().unwrap().voices[0].pos, pos);
        assert_eq!(out[0], 0.0);
    }

    /// A mixer behind the `Output` trait without a device, at 48 kHz.
    fn output() -> MixerOutput {
        MixerOutput { mixer: Mixer::new(48000), root: PathBuf::new(), packs: Vec::new(), backport_root: None, cache: HashMap::new() }
    }

    fn sine(amplitude: i16) -> Arc<Decoded> {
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
        assert!(o.mixer.state.lock().unwrap().voices.is_empty(), "removed once silent");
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
        let at = |o: &MixerOutput, key: i32| o.mixer.state.lock().unwrap().voices.iter().find(|v| v.key == Some(key)).and_then(|v| v.spatial).unwrap().0;
        assert_eq!((at(&o, 1), at(&o, 2)), ([5.0, 0.0, 0.0], [2.0, 0.0, 0.0]));
        o.set_loop_gain(1, 0.0);
        o.set_loop_pitch(1, 2.0);
        let pitches: Vec<f32> = o.mixer.state.lock().unwrap().voices.iter().filter(|v| v.key.is_some()).map(|v| v.pitch).collect();
        assert_eq!(pitches, vec![2.0, 1.0]);
        let gains: Vec<f32> = o.mixer.state.lock().unwrap().voices.iter().filter(|v| v.key.is_some()).map(|v| v.gain).collect();
        assert_eq!(gains, vec![0.0, 1.0]);
        // the same key again: the old voice is stopping, the new one plays
        o.mixer.add_loop(2, dc(), 1.0, 1.0, None);
        assert!(o.loop_playing(2) && o.loop_playing(1));
        let n = o.mixer.state.lock().unwrap().voices.iter().filter(|v| v.key == Some(2) && v.stopping).count();
        assert_eq!(n, 1, "the loop it replaces fades out");
        mix(&o, 2000);
        assert_eq!(o.mixer.state.lock().unwrap().voices.iter().filter(|v| v.key == Some(2)).count(), 1);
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
        assert!(o.mixer.state.lock().unwrap().voices.is_empty());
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
