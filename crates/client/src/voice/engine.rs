//! The voice thread: every 20 ms it drains the microphone ring into the capture chain, sends the packets it produces to the server (V2: the `Link` of
//! `mc-voice`, UDP with the automatic TCP fallback) and, for the **mic test**, to a speaker stream of our own; it takes the voice frames the link receives
//! into one speaker stream per speaker (jitter buffer and Opus decoder) and pushes the decoded speech into a streaming voice of the sound mixer at the
//! speaker's place. Nothing audio-related runs on the render thread; the game thread only hands over the settings, the key, the volume and the places of
//! the players once a frame.

use super::mic::MicInput;
use super::net::BRIDGE;
use super::Settings;
use crate::sound_mixer::{Mixer, StreamParams};
use mc_voice::capture::Capture;
use mc_voice::distance::RangeParams;
use mc_voice::link::{Link, Transport};
use mc_voice::ring::Ring;
use mc_voice::stream::{FrameKind, SpeakerStream};
use mc_voice::FRAME_SAMPLES;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU8, Ordering};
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
}

impl Shared {
    pub fn set(&self, s: Settings, key_down: bool, out_gain: f32) {
        *self.settings.lock().unwrap() = s;
        self.key_down.store(key_down, Ordering::Relaxed);
        self.out_gain.store(out_gain.to_bits(), Ordering::Relaxed);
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

    /// The entity ids heard now.
    pub fn heard(&self) -> Vec<i32> {
        self.heard.lock().unwrap().clone()
    }

    /// `(transport, round trip ms)`: 0 none, 1 connecting, 2 UDP, 3 TCP fallback.
    pub fn transport(&self) -> (u8, u32) {
        (self.transport.load(Ordering::Relaxed), self.rtt_ms.load(Ordering::Relaxed))
    }

    pub fn name_of(&self, eid: i32) -> Option<String> {
        self.places.lock().unwrap().get(&eid).map(|p| p.0.clone())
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
            settings: Mutex::new(settings),
            out_gain: AtomicU32::new(1.0f32.to_bits()),
            level_x10: AtomicI32::new(-1200),
            talking: AtomicBool::new(false),
            places: Mutex::new(HashMap::new()),
            heard: Mutex::new(Vec::new()),
            transmitting: AtomicBool::new(false),
            transport: AtomicU8::new(0),
            rtt_ms: AtomicU32::new(0),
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
    let mut speakers: HashMap<i32, Speaker> = HashMap::new();
    let mut ticks_done: u64 = 0;
    let mut scratch = vec![0.0f32; 4096];
    let mut pcm = [0.0f32; FRAME_SAMPLES];
    let mut sent_gain = f32::NAN;
    let mut last_sent_ms: Option<u64> = None;
    while !shared.stop.load(Ordering::Relaxed) {
        let mut s = shared.settings.lock().unwrap().clone();
        let key = shared.key_down.load(Ordering::Relaxed);
        let now_ms = t0.elapsed().as_millis() as u64;

        // the session of the game connection: a new Hello builds the link (the old one is dropped with its streams), no session drops it
        {
            let b = BRIDGE.lock().unwrap();
            if b.generation != link_gen {
                link_gen = b.generation;
                link = b.hello.as_ref().map(|(h, ip)| {
                    range = RangeParams::new(h.range as f32, h.shout_range as f32);
                    Link::new(h.clone(), *ip, now_ms)
                });
                for (eid, _) in speakers.drain() {
                    if let Some(m) = &mixer {
                        m.close_stream(eid as i64);
                    }
                }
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
                    capture = Capture::new(s.capture_config(m.rate)).map_err(|e| eprintln!("[voice] cannot create the encoder: {e}")).ok();
                    mic = Some(m);
                }
                Err(e) => eprintln!("[voice] cannot open the microphone: {e}"),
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
                    if s.mic_test {
                        stream.push(p.seq, p.flags, &p.data, now_ms);
                    }
                    if let Some(l) = link.as_mut() {
                        l.send_mic(p.seq, p.flags, &p.data);
                    }
                }
            }
        }
        // (the speaking indicator of this client: a frame went out in the last 150 ms)
        shared.transmitting.store(last_sent_ms.is_some_and(|t| now_ms.saturating_sub(t) < 150) && link.is_some(), Ordering::Relaxed);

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
                    Speaker { stream: SpeakerStream::new().expect("a decoder"), ring, last_packet_ms: now_ms }
                });
                sp.last_packet_ms = now_ms;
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
                // (a voice of an entity the game does not know is dropped: it cannot be placed)
                if kind != FrameKind::Silence && places.contains_key(eid) && sp.ring.len() < FRAME_SAMPLES * MAX_OUT_FRAMES {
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
            for eid in speakers.keys() {
                let (gain, pos) = match places.get(eid) {
                    Some((_, p)) => (g, Some(*p)),
                    None => (0.0, None),
                };
                m.update_stream(*eid as i64, StreamParams { gain, pos, range });
            }
        }
        // who is talking, and who went quiet for good
        let mut heard = Vec::new();
        speakers.retain(|eid, sp| {
            if sp.stream.is_talking() {
                heard.push(*eid);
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
        std::thread::sleep(Duration::from_millis(5));
    }
    if let Some(m) = &mixer {
        m.close_stream(MIC_TEST_KEY);
        for (eid, _) in speakers.drain() {
            m.close_stream(eid as i64);
        }
    }
}
