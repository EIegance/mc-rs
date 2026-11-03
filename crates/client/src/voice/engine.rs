//! The voice thread: every 20 ms it drains the microphone ring into the capture chain, feeds the packets it produces to a speaker stream of our own
//! (the **mic test** loopback; V2 sends them to the server instead) and pushes the decoded speech into a streaming voice of the sound mixer.
//! Nothing audio-related runs on the render thread; the game thread only hands over the settings, the key and the volume once a frame.

use super::mic::MicInput;
use super::Settings;
use crate::sound_mixer::{Mixer, StreamParams};
use mc_voice::capture::Capture;
use mc_voice::distance::RangeParams;
use mc_voice::ring::Ring;
use mc_voice::stream::SpeakerStream;
use mc_voice::FRAME_SAMPLES;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The mixer key of the mic test's own stream.
pub const MIC_TEST_KEY: i64 = -1;

/// Frames of the loopback the output ring may hold ahead of the mixer before the thread stops adding (a stalled output must not grow a lag).
const MAX_OUT_FRAMES: usize = 6;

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
}

impl Shared {
    pub fn set(&self, s: Settings, key_down: bool, out_gain: f32) {
        *self.settings.lock().unwrap() = s;
        self.key_down.store(key_down, Ordering::Relaxed);
        self.out_gain.store(out_gain.to_bits(), Ordering::Relaxed);
    }

    pub fn level_db(&self) -> f32 {
        self.level_x10.load(Ordering::Relaxed) as f32 / 10.0
    }

    pub fn talking(&self) -> bool {
        self.talking.load(Ordering::Relaxed)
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
    let range = RangeParams::default();
    if let Some(m) = &mixer {
        m.open_stream(MIC_TEST_KEY, out.clone(), StreamParams { gain: 0.0, pos: None, range });
    }
    let mut ticks_done: u64 = 0;
    let mut scratch = vec![0.0f32; 4096];
    let mut pcm = [0.0f32; FRAME_SAMPLES];
    let mut sent_gain = f32::NAN;
    while !shared.stop.load(Ordering::Relaxed) {
        let s = shared.settings.lock().unwrap().clone();
        let key = shared.key_down.load(Ordering::Relaxed);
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
        let now_ms = t0.elapsed().as_millis() as u64;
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
                    stream.push(p.seq, p.flags, &p.data, now_ms);
                }
            }
        }
        // the receive side: one frame per 20 ms of the clock, however late the thread woke up
        while ticks_done * 20 <= now_ms {
            let kind = stream.tick(ticks_done * 20, &mut pcm);
            ticks_done += 1;
            shared.talking.store(stream.is_talking(), Ordering::Relaxed);
            if kind != mc_voice::stream::FrameKind::Silence && out.len() < FRAME_SAMPLES * MAX_OUT_FRAMES {
                out.push(&pcm);
            }
        }
        if let Some(m) = &mixer {
            let g = f32::from_bits(shared.out_gain.load(Ordering::Relaxed));
            if g != sent_gain {
                sent_gain = g;
                m.update_stream(MIC_TEST_KEY, StreamParams { gain: g, pos: None, range });
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    if let Some(m) = &mixer {
        m.close_stream(MIC_TEST_KEY);
    }
}
