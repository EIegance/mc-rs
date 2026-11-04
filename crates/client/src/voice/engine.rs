//! The voice thread: every 20 ms it drains the microphone ring into the capture chain, sends the packets it produces to the server (V2: the `Link` of
//! `mc-voice`, UDP with the automatic TCP fallback) and, for the **mic test**, to a speaker stream of our own; it takes the voice frames the link receives
//! into one speaker stream per speaker (jitter buffer and Opus decoder) and pushes the decoded speech into a streaming voice of the sound mixer at the
//! speaker's place. Nothing audio-related runs on the render thread; the game thread only hands over the settings, the key, the volume and the places of
//! the players once a frame.

use super::mic::MicInput;
use super::net::BRIDGE;
use super::players::Pref;
use super::Settings;
use crate::sound_mixer::{Mixer, StreamParams};
use mc_voice::capture::Capture;
use mc_voice::distance::RangeParams;
use mc_voice::link::{Link, Transport};
use mc_voice::ring::Ring;
use mc_voice::stream::{FrameKind, SpeakerStream};
use mc_voice::wire::{FLAG_GROUP, FLAG_WHISPER};
use mc_voice::FRAME_SAMPLES;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The mixer key of the mic test's own stream.
pub const MIC_TEST_KEY: i64 = -1;

/// Frames of a stream the output ring may hold ahead of the mixer before the thread stops adding (a stalled output must not grow a lag).
const MAX_OUT_FRAMES: usize = 6;
/// A speaker with no packet for this long (and not talking any more) loses its stream.
const SPEAKER_IDLE_MS: u64 = 3_000;

/// A player the game knows: the name and the head.
pub type Place = (String, [f32; 3]);

/// What the game thread and the voice thread share.
pub struct Shared {
    stop: AtomicBool,
    key_down: AtomicBool,
    /// The whisper key is held (V4): the frames go out flagged as whispers.
    whisper_down: AtomicBool,
    /// Frames are going out as whispers now (the HUD says so).
    whispering: AtomicBool,
    /// The names of the players the server announced by entity id (a group voice can come from a player the game does not track).
    names: Mutex<HashMap<i32, String>>,
    settings: Mutex<Settings>,
    /// `Voice category x Master`, as `f32` bits.
    out_gain: AtomicU32,
    /// The level of the last frame in tenths of a dB.
    level_x10: AtomicI32,
    talking: AtomicBool,
    /// The players of the world by entity id, from the game thread (a voice from an entity not in it is not played).
    places: Mutex<HashMap<i32, Place>>,
    /// Entity ids heard in the last tick (the speaking indicator).
    heard: Mutex<Vec<i32>>,
    /// This client is sending voice to the server (the gate is open).
    transmitting: AtomicBool,
    /// 0 no session, 1 connecting, 2 UDP, 3 TCP fallback.
    transport: AtomicU8,
    rtt_ms: AtomicU32,
    /// The listener's choices for the players of this server (lower-case name -> volume and mute), with the generation of `voice::players` they are from.
    prefs: Mutex<HashMap<String, Pref>>,
    prefs_gen: AtomicU64,
    /// Lower-case names of the players heard in the last tick (the head and list icons).
    speaking: Mutex<HashSet<String>>,
    /// 0 the microphone was not tried yet, 1 it is open, 2 it could not be opened.
    mic_state: AtomicU8,
}

impl Shared {
    pub fn set(&self, s: Settings, key_down: bool, whisper_down: bool, out_gain: f32) {
        *self.settings.lock().unwrap() = s;
        self.key_down.store(key_down, Ordering::Relaxed);
        self.whisper_down.store(whisper_down, Ordering::Relaxed);
        self.out_gain.store(out_gain.to_bits(), Ordering::Relaxed);
    }

    /// The listener's choices (from `voice::players`); `generation` tells the next call whether it is needed.
    pub fn set_prefs(&self, generation: u64, prefs: HashMap<String, Pref>) {
        *self.prefs.lock().unwrap() = prefs;
        self.prefs_gen.store(generation, Ordering::Relaxed);
    }

    pub fn prefs_generation(&self) -> u64 {
        self.prefs_gen.load(Ordering::Relaxed)
    }

    /// Whether this listener muted the player (by name).
    pub fn is_muted(&self, name: &str) -> bool {
        pref_of(&self.prefs.lock().unwrap(), name).muted
    }

    /// Whether the player (by name) was heard talking in the last tick.
    pub fn is_speaking(&self, name: &str) -> bool {
        self.speaking.lock().unwrap().contains(&name.to_ascii_lowercase())
    }

    /// `Some(true)` the microphone is open, `Some(false)` it could not be opened, `None` not tried yet.
    pub fn mic_ok(&self) -> Option<bool> {
        match self.mic_state.load(Ordering::Relaxed) {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }

    pub fn set_places(&self, places: HashMap<i32, Place>) {
        *self.places.lock().unwrap() = places;
    }

    pub fn level_db(&self) -> f32 {
        self.level_x10.load(Ordering::Relaxed) as f32 / 10.0
    }

    pub fn talking(&self) -> bool {
        self.talking.load(Ordering::Relaxed)
    }

    pub fn transmitting(&self) -> bool {
        self.transmitting.load(Ordering::Relaxed)
    }

    /// This client is sending whispers now.
    pub fn whispering(&self) -> bool {
        self.whispering.load(Ordering::Relaxed)
    }

    /// The entity ids heard now.
    pub fn heard(&self) -> Vec<i32> {
        self.heard.lock().unwrap().clone()
    }

    /// `(transport, round trip ms)`: 0 none, 1 connecting, 2 UDP, 3 TCP fallback.
    pub fn transport(&self) -> (u8, u32) {
        (self.transport.load(Ordering::Relaxed), self.rtt_ms.load(Ordering::Relaxed))
    }

    pub fn name_of(&self, eid: i32) -> Option<String> {
        self.places.lock().unwrap().get(&eid).map(|p| p.0.clone()).or_else(|| self.names.lock().unwrap().get(&eid).cloned())
    }
}

pub struct Engine {
    pub shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// The one engine of the client (the game thread creates and drops it from `voice::frame`).
pub static HOST: Mutex<Option<Engine>> = Mutex::new(None);

impl Engine {
    pub fn start(settings: Settings, mixer: Option<Arc<Mixer>>) -> Engine {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            key_down: AtomicBool::new(false),
            whisper_down: AtomicBool::new(false),
            whispering: AtomicBool::new(false),
            names: Mutex::new(HashMap::new()),
            settings: Mutex::new(settings),
            out_gain: AtomicU32::new(1.0f32.to_bits()),
            level_x10: AtomicI32::new(-1200),
            talking: AtomicBool::new(false),
            places: Mutex::new(HashMap::new()),
            heard: Mutex::new(Vec::new()),
            transmitting: AtomicBool::new(false),
            transport: AtomicU8::new(0),
            rtt_ms: AtomicU32::new(0),
            prefs: Mutex::new(HashMap::new()),
            prefs_gen: AtomicU64::new(0),
            speaking: Mutex::new(HashSet::new()),
            mic_state: AtomicU8::new(0),
        });
        let s2 = shared.clone();
        let thread = std::thread::Builder::new().name("voice".into()).spawn(move || run(s2, mixer)).ok();
        Engine { shared, thread }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// One remote speaker as the listener plays it.
struct Speaker {
    stream: SpeakerStream,
    ring: Arc<Ring>,
    last_packet_ms: u64,
    /// The last frame came as a group voice (the speaker is out of the proximity range): played centred at full gain, wherever the speaker is.
    group: bool,
    /// The last frame was a whisper: the volume falls over the whisper range.
    whisper: bool,
}

/// The listener's choice for a player (by name); the default for a player not in the table.
pub fn pref_of(prefs: &HashMap<String, Pref>, name: &str) -> Pref {
    if prefs.is_empty() {
        return Pref::default();
    }
    prefs.get(&name.to_ascii_lowercase()).copied().unwrap_or_default()
}

/// The mixer parameters of a group voice (V4): centred, `base_gain x the player's volume`, a mute is silence. The player is known by name only
/// (`None`: no choices apply), as the speaker may be anywhere.
pub fn group_params(base_gain: f32, name: Option<&str>, prefs: &HashMap<String, Pref>, range: RangeParams) -> StreamParams {
    StreamParams { gain: name.map_or(Pref::default(), |n| pref_of(prefs, n)).gain(base_gain), pos: None, range }
}

/// The mixer parameters of a remote speaker's stream: at the speaker's head with `base_gain x the player's volume` (a mute is silence), or, for a
/// speaker the game does not know, silent and unplaced.
pub fn speaker_params(base_gain: f32, place: Option<&Place>, prefs: &HashMap<String, Pref>, range: RangeParams) -> StreamParams {
    match place {
        Some((name, head)) => StreamParams { gain: pref_of(prefs, name).gain(base_gain), pos: Some(*head), range },
        None => StreamParams { gain: 0.0, pos: None, range },
    }
}

/// The name of the speaker with this entity id: the game's own player of that id, else the one the server announced.
fn name_for<'a>(eid: i32, places: &'a HashMap<i32, Place>, names: &'a HashMap<i32, String>) -> Option<&'a str> {
    places.get(&eid).map(|p| p.0.as_str()).or_else(|| names.get(&eid).map(String::as_str))
}

fn run(shared: Arc<Shared>, mixer: Option<Arc<Mixer>>) {
    let t0 = Instant::now();
    let mut mic: Option<MicInput> = None;
    let mut capture: Option<Capture> = None;
    let mut last_open_try: Option<Instant> = None;
    let mut stream = match SpeakerStream::new() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[voice] cannot create the decoder: {e}");
            return;
        }
    };
    let out = Ring::new(FRAME_SAMPLES * 16);
    let mic_range = RangeParams::default();
    if let Some(m) = &mixer {
        m.open_stream(MIC_TEST_KEY, out.clone(), StreamParams { gain: 0.0, pos: None, range: mic_range });
    }
    let mut link: Option<Link> = None;
    let mut link_gen = u64::MAX;
    let mut range = RangeParams::default();
    let mut whisper_range = RangeParams::whisper(mc_voice::distance::WHISPER_RANGE);
    let mut names: HashMap<i32, String> = HashMap::new();
    let mut names_ver = u64::MAX;
    let mut speakers: HashMap<i32, Speaker> = HashMap::new();
    let mut ticks_done: u64 = 0;
    let mut scratch = vec![0.0f32; 4096];
    let mut pcm = [0.0f32; FRAME_SAMPLES];
    let mut sent_gain = f32::NAN;
    let mut last_sent_ms: Option<u64> = None;
    let mut prefs: HashMap<String, Pref> = HashMap::new();
    let mut prefs_gen = u64::MAX;
    while !shared.stop.load(Ordering::Relaxed) {
        let mut s = shared.settings.lock().unwrap().clone();
        let key = shared.key_down.load(Ordering::Relaxed);
        let whisper = shared.whisper_down.load(Ordering::Relaxed);
        let now_ms = t0.elapsed().as_millis() as u64;

        // the session of the game connection: a new Hello builds the link (the old one is dropped with its streams), no session drops it
        {
            let b = BRIDGE.lock().unwrap();
            if b.generation != link_gen {
                link_gen = b.generation;
                link = b.hello.as_ref().map(|(h, ip)| {
                    range = RangeParams::new(h.range as f32, h.shout_range as f32);
                    whisper_range = RangeParams::whisper(h.whisper_range as f32);
                    Link::new(h.clone(), *ip, now_ms)
                });
                for (eid, _) in speakers.drain() {
                    if let Some(m) = &mixer {
                        m.close_stream(eid as i64);
                    }
                }
            }
            // (V4: who the server says has voice, by entity id)
            if b.states_version != names_ver {
                names_ver = b.states_version;
                names = b.states.iter().map(|(e, (_, n))| (*e, n.clone())).collect();
                *shared.names.lock().unwrap() = names.clone();
            }
        }
        if let Some(l) = &link {
            // (the server's cap on the bitrate)
            s.bitrate = s.bitrate.min(l.hello.max_bitrate_kbps as i32 * 1000);
        }

        // (re)open the microphone when there is none or the device changed
        if mic.as_ref().is_none_or(|m| m.device != s.device) && last_open_try.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            last_open_try = Some(Instant::now());
            mic = None;
            capture = None;
            match MicInput::open(s.device) {
                Ok(m) => {
                    eprintln!("[voice] microphone: {} ({} Hz)", m.name, m.rate);
                    shared.mic_state.store(1, Ordering::Relaxed);
                    capture = Capture::new(s.capture_config(m.rate)).map_err(|e| eprintln!("[voice] cannot create the encoder: {e}")).ok();
                    mic = Some(m);
                }
                Err(e) => {
                    eprintln!("[voice] cannot open the microphone: {e}");
                    shared.mic_state.store(2, Ordering::Relaxed);
                }
            }
        }
        if let (Some(m), Some(c)) = (&mic, &mut capture) {
            let cfg = s.capture_config(m.rate);
            if c.config() != cfg {
                let _ = c.set_config(cfg);
            }
            loop {
                let n = m.ring.pop(&mut scratch);
                if n == 0 {
                    break;
                }
                c.push_samples(&scratch[..n]);
            }
            // a thread that fell behind drops the old audio: the latency of a voice matters more than a lost syllable
            if c.frames_ready() > 8 {
                c.drop_backlog(2);
            }
            while let Some(r) = c.next_frame(key, false) {
                shared.level_x10.store((r.level_db.max(-120.0) * 10.0) as i32, Ordering::Relaxed);
                if let Some(p) = r.packet {
                    last_sent_ms = Some(now_ms);
                    // (V4: a whisper is a flag on the frame; the server relays it to the players within eight blocks)
                    let flags = if whisper { p.flags | FLAG_WHISPER } else { p.flags };
                    if s.mic_test {
                        stream.push(p.seq, flags, &p.data, now_ms);
                    }
                    if let Some(l) = link.as_mut() {
                        l.send_mic(p.seq, flags, &p.data);
                    }
                }
            }
        }
        // (the speaking indicator of this client: a frame went out in the last 150 ms)
        let sending = last_sent_ms.is_some_and(|t| now_ms.saturating_sub(t) < 150) && link.is_some();
        shared.transmitting.store(sending, Ordering::Relaxed);
        shared.whispering.store(sending && whisper, Ordering::Relaxed);

        // the network: the link reads its socket, the bridge carries the fallback's frames and the control messages to and from the connection
        if let Some(l) = link.as_mut() {
            {
                let mut b = BRIDGE.lock().unwrap();
                for body in std::mem::take(&mut b.tcp_in) {
                    l.on_tcp_voice(&body);
                }
            }
            l.poll(now_ms);
            let control = l.take_control();
            let tcp = l.take_tcp_out();
            if !control.is_empty() || !tcp.is_empty() {
                let mut b = BRIDGE.lock().unwrap();
                b.control_out.extend(control);
                b.tcp_out.extend(tcp);
            }
            for v in l.take_incoming() {
                let sp = speakers.entry(v.speaker).or_insert_with(|| {
                    let ring = Ring::new(FRAME_SAMPLES * 16);
                    if let Some(m) = &mixer {
                        m.open_stream(v.speaker as i64, ring.clone(), StreamParams { gain: 0.0, pos: None, range });
                    }
                    Speaker { stream: SpeakerStream::new().expect("a decoder"), ring, last_packet_ms: now_ms, group: false, whisper: false }
                });
                sp.last_packet_ms = now_ms;
                sp.group = v.flags & FLAG_GROUP != 0;
                sp.whisper = v.flags & FLAG_WHISPER != 0;
                sp.stream.push(v.seq, v.flags, &v.data, now_ms);
            }
            let (code, rtt) = match l.transport() {
                Transport::Connecting => (1, 0),
                Transport::Udp => (2, l.rtt_ms().unwrap_or(0)),
                Transport::Tcp => (3, 0),
            };
            shared.transport.store(code, Ordering::Relaxed);
            shared.rtt_ms.store(rtt, Ordering::Relaxed);
        } else {
            shared.transport.store(0, Ordering::Relaxed);
        }

        // the receive side: one frame per 20 ms of the clock, however late the thread woke up
        let places = shared.places.lock().unwrap().clone();
        if prefs_gen != shared.prefs_generation() {
            prefs_gen = shared.prefs_generation();
            prefs = shared.prefs.lock().unwrap().clone();
        }
        while ticks_done * 20 <= now_ms {
            let t = ticks_done * 20;
            let kind = stream.tick(t, &mut pcm);
            ticks_done += 1;
            shared.talking.store(stream.is_talking(), Ordering::Relaxed);
            if kind != FrameKind::Silence && out.len() < FRAME_SAMPLES * MAX_OUT_FRAMES {
                out.push(&pcm);
            }
            for (eid, sp) in speakers.iter_mut() {
                let kind = sp.stream.tick(t, &mut pcm);
                // (a voice of an entity the game does not know is dropped: it cannot be placed, unless it is a group voice, which is played centred)
                // (a muted player's voice is still decoded, so the stream stays in step, but nothing reaches the mixer)
                let name = name_for(*eid, &places, &names);
                let playable = places.contains_key(eid) || sp.group;
                if kind != FrameKind::Silence && playable && name.is_none_or(|n| !pref_of(&prefs, n).muted) && sp.ring.len() < FRAME_SAMPLES * MAX_OUT_FRAMES {
                    sp.ring.push(&pcm);
                }
            }
        }
        // the mixer: gain once, and every speaker's place
        if let Some(m) = &mixer {
            let g = f32::from_bits(shared.out_gain.load(Ordering::Relaxed));
            if g != sent_gain {
                sent_gain = g;
                m.update_stream(MIC_TEST_KEY, StreamParams { gain: g, pos: None, range: mic_range });
            }
            for (eid, sp) in speakers.iter() {
                let r = if sp.whisper { whisper_range } else { range };
                let params = if sp.group { group_params(g, name_for(*eid, &places, &names), &prefs, r) } else { speaker_params(g, places.get(eid), &prefs, r) };
                m.update_stream(*eid as i64, params);
            }
        }
        // who is talking, and who went quiet for good
        let mut heard = Vec::new();
        let mut speaking = HashSet::new();
        speakers.retain(|eid, sp| {
            if sp.stream.is_talking() {
                // (a muted player is not listed as talking: you do not hear them)
                if let Some(name) = name_for(*eid, &places, &names).filter(|n| (places.contains_key(eid) || sp.group) && !pref_of(&prefs, n).muted) {
                    heard.push(*eid);
                    speaking.insert(name.to_ascii_lowercase());
                }
                return true;
            }
            if now_ms.saturating_sub(sp.last_packet_ms) > SPEAKER_IDLE_MS {
                if let Some(m) = &mixer {
                    m.close_stream(*eid as i64);
                }
                return false;
            }
            true
        });
        *shared.heard.lock().unwrap() = heard;
        *shared.speaking.lock().unwrap() = speaking;
        std::thread::sleep(Duration::from_millis(5));
    }
    if let Some(m) = &mixer {
        m.close_stream(MIC_TEST_KEY);
        for (eid, _) in speakers.drain() {
            m.close_stream(eid as i64);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(entries: &[(&str, u32, bool)]) -> HashMap<String, Pref> {
        entries.iter().map(|(n, v, m)| (n.to_string(), Pref { volume: *v, muted: *m })).collect()
    }

    /// The loudness (RMS) one speaker is heard at through a real mixer: the stream gets the params the engine would give, plays a steady tone.
    fn loudness(place: Option<Place>, prefs: &HashMap<String, Pref>) -> f32 {
        let mixer = Mixer::new(48_000);
        let ring = Ring::new(16_384);
        let range = RangeParams::default();
        mixer.open_stream(5, ring.clone(), speaker_params(1.0, place.as_ref(), prefs, range));
        ring.push(&[0.25; 12_000]);
        let mut out = vec![0.0f32; 2 * 6_000];
        mixer.fill(&mut out);
        let tail = &out[2 * 4_000..];
        (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt()
    }

    fn at(name: &str) -> Option<Place> {
        Some((name.to_string(), [0.0, 0.0, -3.0]))
    }

    #[test]
    fn a_players_volume_scales_what_the_mixer_plays() {
        let base = loudness(at("Steve"), &table(&[]));
        assert!(base > 0.01, "{base}");
        let half = loudness(at("Steve"), &table(&[("steve", 50, false)]));
        let double = loudness(at("Steve"), &table(&[("steve", 200, false)]));
        assert!((half / base - 0.5).abs() < 0.02, "{half} {base}");
        assert!((double / base - 2.0).abs() < 0.05, "{double} {base}");
        // another player's choice does not touch this one; the name is matched without regard to case
        assert!((loudness(at("Steve"), &table(&[("alex", 0, false)])) / base - 1.0).abs() < 0.01);
        assert!((loudness(at("STEVE"), &table(&[("steve", 50, false)])) / base - 0.5).abs() < 0.02);
    }

    #[test]
    fn a_muted_player_is_silent_in_the_mixer_whatever_the_volume() {
        assert_eq!(loudness(at("Steve"), &table(&[("steve", 100, true)])), 0.0);
        assert_eq!(loudness(at("Steve"), &table(&[("steve", 200, true)])), 0.0);
        assert_eq!(loudness(at("Steve"), &table(&[("steve", 0, false)])), 0.0);
    }

    /// The loudness of a group voice through a real mixer.
    fn group_loudness(name: Option<&str>, prefs: &HashMap<String, Pref>) -> f32 {
        let mixer = Mixer::new(48_000);
        let ring = Ring::new(16_384);
        mixer.open_stream(5, ring.clone(), group_params(1.0, name, prefs, RangeParams::default()));
        ring.push(&[0.25; 12_000]);
        let mut out = vec![0.0f32; 2 * 6_000];
        mixer.fill(&mut out);
        let tail = &out[2 * 4_000..];
        (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt()
    }

    #[test]
    fn a_group_voice_is_centred_at_full_gain_wherever_the_speaker_is_and_obeys_the_players_choices() {
        let p = group_params(1.0, Some("Steve"), &table(&[]), RangeParams::default());
        assert_eq!((p.gain, p.pos), (1.0, None));
        let base = group_loudness(Some("Steve"), &table(&[]));
        assert!(base > 0.01, "{base}");
        // a voice in the world 3 blocks away is not louder than a group voice at any distance
        assert!(loudness(at("Steve"), &table(&[])) <= base + 0.001);
        assert!((group_loudness(Some("Steve"), &table(&[("steve", 50, false)])) / base - 0.5).abs() < 0.02);
        assert_eq!(group_loudness(Some("Steve"), &table(&[("steve", 100, true)])), 0.0, "muted");
        // a speaker of unknown name has the default choices
        assert!((group_loudness(None, &table(&[("steve", 0, false)])) / base - 1.0).abs() < 0.01);
    }

    #[test]
    fn a_speakers_name_comes_from_the_game_first_and_the_server_second() {
        let mut places = HashMap::new();
        places.insert(1, ("Alice".to_string(), [0.0; 3]));
        let mut names = HashMap::new();
        names.insert(1, "AliceServer".to_string());
        names.insert(2, "Bob".to_string());
        assert_eq!(name_for(1, &places, &names), Some("Alice"));
        assert_eq!(name_for(2, &places, &names), Some("Bob"));
        assert_eq!(name_for(3, &places, &names), None);
    }

    #[test]
    fn a_speaker_the_game_does_not_know_is_silent_and_unplaced() {
        let p = speaker_params(1.0, None, &table(&[]), RangeParams::default());
        assert_eq!((p.gain, p.pos), (0.0, None));
        assert_eq!(loudness(None, &table(&[])), 0.0);
    }

    #[test]
    fn the_choice_for_a_name_defaults_when_the_table_is_empty_or_lacks_it() {
        assert_eq!(pref_of(&table(&[]), "Steve"), Pref::default());
        assert_eq!(pref_of(&table(&[("alex", 10, true)]), "Steve"), Pref::default());
        assert_eq!(pref_of(&table(&[("alex", 10, true)]), "ALEX"), Pref { volume: 10, muted: true });
    }
}

/// The whole voice path of a talk spurt, from a microphone with a DC offset to the mixer's output: no click at the start or the end of a spurt.
#[cfg(test)]
mod pop_tests {
    use super::*;
    use mc_voice::capture::{Capture, CaptureConfig};
    use mc_voice::gate::{GateConfig, Mode};

    /// The left channel of the mixer for a push-to-talk mic that is held down on `keys` (frame ranges), on an open stream that stays open.
    fn run(device_rate: u32, mixer_rate: u32, keys: &[std::ops::Range<usize>], total: usize) -> Vec<f32> {
        let cfg = CaptureConfig { device_rate, gate: GateConfig { mode: Mode::PushToTalk, release_ms: 100, ..GateConfig::default() }, ..CaptureConfig::default() };
        let mut cap = Capture::new(cfg).unwrap();
        let mut stream = SpeakerStream::new().unwrap();
        let mixer = Mixer::new(mixer_rate);
        let ring = Ring::new(FRAME_SAMPLES * 16);
        mixer.open_stream(1, ring.clone(), StreamParams { gain: 1.0, pos: None, range: RangeParams::default() });
        let per_frame = (device_rate / 50) as usize;
        let mut out = Vec::new();
        let mut pcm = [0.0f32; FRAME_SAMPLES];
        for k in 0..total {
            // the mic: a voice on a 0.15 DC offset, always running; the key decides what is sent
            let mic: Vec<f32> = mc_voice::synth::voice(k * per_frame, per_frame, 1.0).iter().map(|v| v + 0.15).collect();
            cap.push_samples(&mic);
            let key = keys.iter().any(|r| r.contains(&k));
            let now = k as u64 * 20;
            while let Some(r) = cap.next_frame(key, false) {
                if let Some(p) = r.packet {
                    stream.push(p.seq, p.flags, &p.data, now);
                }
            }
            if stream.tick(now, &mut pcm) != FrameKind::Silence {
                ring.push(&pcm);
            }
            let frames = mixer_rate as usize / 50;
            let mut buf = vec![0.0f32; frames * 2];
            mixer.fill(&mut buf);
            out.extend(buf.chunks_exact(2).map(|f| f[0]));
        }
        out
    }

    fn max_jump(x: &[f32]) -> f32 {
        x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
    }

    /// The starts and ends of the sound in `out`: a start is the first sample above the floor after at least 100 ms of silence.
    fn edges(out: &[f32], rate: usize) -> (Vec<usize>, Vec<usize>) {
        let (mut starts, mut ends) = (Vec::new(), Vec::new());
        let mut quiet = rate;
        let mut last = None;
        for (i, v) in out.iter().enumerate() {
            if v.abs() > 1.0e-6 {
                if quiet >= rate / 10 {
                    starts.push(i);
                }
                quiet = 0;
                last = Some(i);
            } else {
                quiet += 1;
                if quiet == rate / 10 {
                    ends.extend(last);
                }
            }
        }
        (starts, ends)
    }

    #[test]
    fn a_talk_spurt_starts_and_ends_without_a_click_through_the_whole_pipeline() {
        for (dev, mix) in [(48_000u32, 48_000u32), (44_100, 48_000), (48_000, 44_100)] {
            let out = run(dev, mix, &[25..65, 110..150], 220);
            let rate = mix as usize;
            let (starts, ends) = edges(&out, rate);
            assert_eq!(starts.len(), 2, "{dev}/{mix}: two spurts {starts:?}");
            assert_eq!(ends.len(), 2, "{dev}/{mix}: {ends:?}");
            let w = rate / 50;
            for &s in &starts {
                assert!(out[s].abs() < 0.01, "{dev}/{mix}: starts from silence: {}", out[s]);
                let j = max_jump(&out[s..s + w]);
                assert!(j < 0.08, "{dev}/{mix}: click at the start: {j}");
            }
            for &e in &ends {
                let j = max_jump(&out[e - w..=e]);
                assert!(j < 0.08, "{dev}/{mix}: click at the end: {j}");
            }
        }
    }
}
