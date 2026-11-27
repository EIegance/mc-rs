//! The voice thread: every 20 ms it drains the microphone ring into the capture chain, sends the packets it produces to the server (V2: the `Link` of
//! `mc-voice`, UDP with the automatic TCP fallback) and, for the **mic test**, to a speaker stream of our own; it takes the voice frames the link receives
//! into one speaker stream per speaker (jitter buffer and Opus decoder) and pushes the decoded speech into a streaming voice of the sound mixer at the
//! speaker's place. Nothing audio-related runs on the render thread; the game thread only hands over the settings, the key, the volume and the places of
//! the players once a frame.

use super::mic::{resolve_device, DeviceSel, MicInput, Resolved};
use super::mic_hold::MicHold;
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
    /// Debug counters (the flight recorder's audio section).
    pub stats: crate::audio_stats::EngineStats,
}

impl Shared {
    fn new(settings: Settings) -> Shared {
        Shared {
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
            stats: Default::default(),
        }
    }

    /// The voice thread ended (a normal stop or a panic): nothing is talking, sent, heard or connected any more, so no icon stays lit and the HUD does not
    /// claim a microphone (voice audit 2026-11-25 S7). Poisoned locks are cleared too.
    fn clear_live_state(&self) {
        use std::sync::PoisonError;
        self.talking.store(false, Ordering::Relaxed);
        self.transmitting.store(false, Ordering::Relaxed);
        self.whispering.store(false, Ordering::Relaxed);
        self.heard.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.speaking.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.transport.store(0, Ordering::Relaxed);
        self.rtt_ms.store(0, Ordering::Relaxed);
        self.mic_state.store(0, Ordering::Relaxed);
    }

    /// Push-to-talk and whisper are up (the window lost the focus: the key-up would never arrive).
    pub fn release_keys(&self) {
        self.key_down.store(false, Ordering::Relaxed);
        self.whisper_down.store(false, Ordering::Relaxed);
    }

    /// The keys alone (from the window's key event, `voice::key_event`): the game thread sets them at the moment of the key, the engine reads them each pass.
    pub fn set_keys(&self, key_down: bool, whisper_down: bool) {
        self.key_down.store(key_down, Ordering::Relaxed);
        self.whisper_down.store(whisper_down, Ordering::Relaxed);
    }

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

/// Where a frame of the microphone goes: `(played back locally, sent to the server)`. The Mic Test (`voice_mic_test`) is local only.
pub(crate) fn mic_frame_goes(mic_test: bool) -> (bool, bool) {
    (mic_test, !mic_test)
}

/// The most speakers (one decoder, jitter buffer and mixer stream each) the engine keeps at once.
const MAX_SPEAKERS: usize = 64;

/// Whether a voice from a speaker id the engine has no stream for yet may get one: the game knows the entity (a place or a name), or it is a group voice
/// (played centred), and the engine is not at its cap. A hostile server cannot make the client allocate without limit.
pub(crate) fn may_open_speaker(known_entity: bool, group_voice: bool, open_speakers: usize) -> bool {
    (known_entity || group_voice) && open_speakers < MAX_SPEAKERS
}

/// The one engine of the client (the game thread creates and drops it from `voice::frame`).
pub static HOST: Mutex<Option<Engine>> = Mutex::new(None);

impl Engine {
    pub fn start(settings: Settings, mixer: Option<Arc<Mixer>>) -> Engine {
        let shared = Arc::new(Shared::new(settings));
        crate::audio_stats::global().engine_starts.fetch_add(1, Ordering::Relaxed);
        let s2 = shared.clone();
        let thread = std::thread::Builder::new().name("voice".into()).spawn(move || {
            supervise(&s2, RESTART_DELAY, || run(s2.clone(), mixer.clone()));
        })
        .ok();
        Engine { shared, thread }
    }
}

/// How often the voice loop is started again after a panic before voice stays off for the session, and the wait before each start.
const MAX_RESTARTS: u32 = 3;
const RESTART_DELAY: Duration = Duration::from_secs(1);

/// Runs the voice loop `body` until it returns; a panic in it (a decoder, a parse) is caught, its state cleared and the loop started afresh (its
/// microphone, link and decoders are all local to `body`), at most [`MAX_RESTARTS`] times. Returns the panics seen.
fn supervise(shared: &Shared, delay: Duration, mut body: impl FnMut()) -> u32 {
    let mut panics = 0;
    loop {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&mut body));
        shared.clear_live_state();
        if r.is_ok() || shared.stop.load(Ordering::Relaxed) {
            return panics;
        }
        panics += 1;
        eprintln!("[voice] the voice thread panicked ({panics}): {}", if panics > MAX_RESTARTS { "voice stays off" } else { "starting it again" });
        crate::flight::event("voice", format_args!("voice thread panicked ({panics})"));
        if panics > MAX_RESTARTS {
            return panics;
        }
        std::thread::sleep(delay);
    }
}

/// Drops the engine on a detached "voice-close" thread: its drop joins the voice thread, which can be inside a microphone open (up to 10 s) or
/// a device close. (The engine runs in place when the thread cannot start.)
pub fn close_off_thread(e: Engine) {
    let slot = Arc::new(Mutex::new(Some(e)));
    let s2 = slot.clone();
    let started = std::thread::Builder::new().name("voice-close".into()).spawn(move || drop(s2.lock().ok().and_then(|mut g| g.take())));
    if started.is_err() {
        drop(slot.lock().ok().and_then(|mut g| g.take()));
    }
}

/// How long to wait before the next try to open the microphone after a failed one (THREADS-AUDIT 3: a stuck device was retried every 2 s).
pub fn next_open_delay(current: Duration) -> Duration {
    (current * 2).min(MAX_OPEN_DELAY)
}

const FIRST_OPEN_DELAY: Duration = Duration::from_secs(2);
const MAX_OPEN_DELAY: Duration = Duration::from_secs(60);
/// A microphone that ran this long before its stream died was a working one: the backoff starts afresh.
const STABLE_OPEN: Duration = Duration::from_secs(30);
/// How often the list of input devices is looked at while the microphone is missing or a stand-in for the chosen one.
const DEVICE_POLL: Duration = Duration::from_secs(5);

/// When the voice thread (re)opens the microphone: the backoff after failed opens, and the events that cut it short (another device chosen,
/// the stream died, the list of devices changed). No clock and no device of its own: the engine passes the time, so the rules are testable.
pub(crate) struct MicWatch {
    last_try: Option<Instant>,
    delay: Duration,
    /// The device of the last attempt.
    tried: Option<DeviceSel>,
    last_poll: Option<Instant>,
    known_devices: Option<Vec<String>>,
    /// When the open microphone was opened (cleared when it dies).
    opened_at: Option<Instant>,
    /// The last microphone died soon after it was opened (a device that opens and keeps erroring): its reopening backs off like a failed open does.
    flapping: bool,
}

impl MicWatch {
    pub(crate) fn new() -> MicWatch {
        MicWatch { last_try: None, delay: FIRST_OPEN_DELAY, tried: None, last_poll: None, known_devices: None, opened_at: None, flapping: false }
    }

    /// The device the settings ask for now: a different one than the last attempt's is tried at once, not after a minute of backoff.
    pub(crate) fn want(&mut self, device: &DeviceSel) {
        if self.tried.as_ref().is_some_and(|t| t != device) {
            self.last_try = None;
            self.delay = FIRST_OPEN_DELAY;
        }
    }

    /// Whether to open now: there is no microphone for the wanted device and the backoff has run out.
    pub(crate) fn due(&self, have_wanted_mic: bool, now: Instant) -> bool {
        !have_wanted_mic && self.last_try.is_none_or(|t| now.saturating_duration_since(t) > self.delay)
    }

    pub(crate) fn attempt(&mut self, device: &DeviceSel, now: Instant) {
        self.last_try = Some(now);
        self.tried = Some(device.clone());
    }

    pub(crate) fn failed(&mut self) {
        self.delay = next_open_delay(self.delay);
    }

    /// The microphone opened at `now`. The backoff is only forgotten if the last microphone did not die soon after its open (a device that opens and keeps
    /// erroring would else be reopened every 2 s for ever).
    pub(crate) fn opened(&mut self, now: Instant) {
        self.opened_at = Some(now);
        if !self.flapping {
            self.delay = FIRST_OPEN_DELAY;
        }
    }

    /// The open microphone's stream died (unplugged, or erroring): the next open comes after the first delay; when it also died soon after its open, 2 s, 4 s, ...
    /// up to 60 s like any failed open. One that ran for [`STABLE_OPEN`] first starts the backoff afresh.
    pub(crate) fn died(&mut self, now: Instant) {
        self.last_try = Some(now);
        let stable = self.opened_at.take().is_none_or(|t| now.saturating_duration_since(t) >= STABLE_OPEN);
        if stable {
            self.flapping = false;
            self.delay = FIRST_OPEN_DELAY;
        } else if self.flapping {
            self.delay = next_open_delay(self.delay);
        } else {
            self.flapping = true;
            self.delay = FIRST_OPEN_DELAY;
        }
    }

    /// Whether it is time to look at the device list again (every [`DEVICE_POLL`]).
    pub(crate) fn poll_due(&mut self, now: Instant) -> bool {
        if self.last_poll.is_none_or(|t| now.saturating_duration_since(t) >= DEVICE_POLL) {
            self.last_poll = Some(now);
            true
        } else {
            false
        }
    }

    /// The device list as it is now: a change (a headset plugged in) ends the backoff, a missing microphone is tried at once.
    pub(crate) fn devices_seen(&mut self, names: Vec<String>) {
        if self.known_devices.as_ref().is_some_and(|k| *k != names) {
            self.last_try = None;
            self.delay = FIRST_OPEN_DELAY;
        }
        self.known_devices = Some(names);
    }

    /// Tries the open at once, not after the backoff (the system default moved to another device).
    pub(crate) fn retry_now(&mut self) {
        self.last_try = None;
        self.delay = FIRST_OPEN_DELAY;
    }
}

/// Whether the open microphone is no longer the system default's: the player chose "Default" ("follows the system") and the OS now names another
/// device as the default (a headset plugged in, the default changed in the sound settings). `probed` is the default's name now.
pub(crate) fn default_moved(open_device: &DeviceSel, open_name: &str, probed: Option<&str>) -> bool {
    *open_device == DeviceSel::Default && probed.is_some_and(|p| p != open_name)
}

/// Work the voice loop must not wait for (a driver can take seconds to open or list devices: THREADS-AUDIT, V4 of the voice audit 1122): one job at a time
/// on a helper thread, its result polled from the loop. A job whose result nobody polls any more (the engine stopped) finishes and drops it.
pub(crate) struct Background<T> {
    rx: Option<std::sync::mpsc::Receiver<T>>,
}

impl<T: Send + 'static> Background<T> {
    pub(crate) fn new() -> Self {
        Background { rx: None }
    }

    pub(crate) fn busy(&self) -> bool {
        self.rx.is_some()
    }

    pub(crate) fn start(&mut self, work: impl FnOnce() -> T + Send + 'static) {
        let (tx, rx) = std::sync::mpsc::channel();
        match std::thread::Builder::new().name("voice-bg".into()).spawn(move || {
            let _ = tx.send(work());
        }) {
            Ok(_) => self.rx = Some(rx),
            Err(e) => eprintln!("[voice] cannot start a helper thread: {e}"),
        }
    }

    /// The result, once the job is done.
    pub(crate) fn poll(&mut self) -> Option<T> {
        let rx = self.rx.as_ref()?;
        match rx.try_recv() {
            Ok(v) => {
                self.rx = None;
                Some(v)
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.rx = None;
                None
            }
        }
    }
}

/// What a device probe found: the list (when asked for) and the system default's name (when asked for).
struct Probed {
    names: Option<Vec<String>>,
    default: Option<Option<String>>,
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        crate::audio_stats::global().engine_stops.fetch_add(1, Ordering::Relaxed);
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
    /// What the mixer's stream was last told (the place changes at 20 Hz, the pass runs at 200 Hz: an unchanged value is not sent again).
    sent: Option<StreamParams>,
}

/// Whether `new` differs from what the mixer was told last in a way that can be heard: another gain (1e-4), a head that moved (1/100 block), or a range.
pub fn params_moved(sent: Option<&StreamParams>, new: &StreamParams) -> bool {
    let Some(old) = sent else { return true };
    if (old.gain - new.gain).abs() > 1e-4 || old.range != new.range {
        return true;
    }
    match (old.pos, new.pos) {
        (None, None) => false,
        (Some(a), Some(b)) => a.iter().zip(b.iter()).any(|(x, y)| (x - y).abs() > 0.01),
        _ => true,
    }
}

/// Whether a decoded frame goes to the mixer. A concealed frame (a lost packet nothing could recover) is silence made up by the decoder: pushed, it
/// would be a step from the speech to zero; left out, the mixer's stream runs dry and fades the speech out (and in again with the next frame).
pub fn pushes(kind: FrameKind) -> bool {
    !matches!(kind, FrameKind::Silence | FrameKind::Concealed)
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
    let mut watch_mic = MicWatch::new();
    // (the microphone open and the device probes run on helper threads: a slow driver must not stop the voice loop's 20 ms clock and the link's pongs)
    let mut opening: Background<(DeviceSel, Result<MicInput, String>)> = Background::new();
    let mut probe: Background<Probed> = Background::new();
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
    let mut was_key = false;
    let mut hold = MicHold::default();
    let mut watch = AudioWatch::default();
    while !shared.stop.load(Ordering::Relaxed) {
        let pass = Instant::now();
        let mut s = shared.settings.lock().unwrap().clone();
        let key = shared.key_down.load(Ordering::Relaxed);
        let whisper = shared.whisper_down.load(Ordering::Relaxed);
        let now_ms = t0.elapsed().as_millis() as u64;
        // (the key's edges, for the flight recorder: a pop that lines up with one is not in the samples)
        if key != was_key {
            was_key = key;
            let c = if key { &shared.stats.ptt_presses } else { &shared.stats.ptt_releases };
            c.fetch_add(1, Ordering::Relaxed);
            crate::flight::event("voice", format_args!("key {} (mic open {}x, output streams {})", if key { "down" } else { "up" }, shared.stats.mic_opens.load(Ordering::Relaxed), mixer.as_ref().map_or(0, |m| m.stream_count())));
        }

        // (F7, Bluetooth: with push-to-talk the microphone is open only while the key is held and for a short hang time after it; open mic and the mic
        // test keep it open. A new press opens a closed microphone at once, whatever the backoff of an earlier failed open.)
        let held = hold.step(s.mode, s.mic_test, key, Instant::now());
        let want_open = held.open;
        if held.pressed && mic.is_none() {
            watch_mic.retry_now();
        }
        if !want_open && mic.is_some() {
            crate::flight::event("voice", format_args!("microphone closed (push-to-talk idle)"));
            mic = None;
            capture = None;
            shared.mic_state.store(0, Ordering::Relaxed);
            watch_mic.retry_now();
        }

        // the session of the game connection: a new Hello builds the link (the old one is dropped with its streams), no session drops it
        {
            let b = BRIDGE.lock().unwrap();
            if b.generation != link_gen {
                link_gen = b.generation;
                link = b.hello.as_ref().map(|(h, ip)| {
                    range = RangeParams::capped(h.range as f32, h.shout_range as f32, h.shout_range as f32);
                    whisper_range = RangeParams::whisper(h.whisper_range as f32);
                    Link::resume(h.clone(), *ip, now_ms, b.send_counter)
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

        // a microphone whose stream failed (unplugged, its driver went away) is dropped, and opened again after the first delay
        // (or delivers nothing at all for a while: a device unplugged on a driver that reports no error; audit S8)
        if mic.as_ref().is_some_and(|m| m.is_dead() || m.is_stalled()) {
            eprintln!("[voice] the microphone stream failed or went silent: reopening");
            crate::flight::event("voice", format_args!("microphone lost"));
            mic = None;
            capture = None;
            shared.mic_state.store(2, Ordering::Relaxed);
            watch_mic.died(Instant::now());
        }
        // (the list of devices, now and then, while the microphone is missing or only a stand-in for the chosen one: a plugged-in headset is
        // used at once, not after the backoff; and the name of the system default while "Default" is open: V3, a headset the OS made the default
        // is followed. The query runs on a helper thread, its answer is read here.)
        let now_i = Instant::now();
        let want_list = want_open && mic.as_ref().is_none_or(|m| m.fell_back);
        let want_default = mic.as_ref().is_some_and(|m| m.device == DeviceSel::Default);
        if (want_list || want_default) && !probe.busy() && watch_mic.poll_due(now_i) {
            probe.start(move || Probed { names: want_list.then(super::mic::input_device_names), default: want_default.then(super::mic::default_input_name) });
        }
        if let Some(p) = probe.poll() {
            if let Some(names) = p.names {
                if mic.as_ref().is_some_and(|m| m.fell_back && resolve_device(&s.device, &names) != Resolved::Missing) {
                    mic = None;
                    capture = None;
                }
                watch_mic.devices_seen(names);
            }
            if let Some(default) = p.default {
                if mic.as_ref().is_some_and(|m| default_moved(&m.device, &m.name, default.as_deref())) {
                    eprintln!("[voice] the system's default microphone changed to {}: reopening", default.as_deref().unwrap_or("?"));
                    crate::flight::event("voice", format_args!("default microphone changed: {}", default.as_deref().unwrap_or("?")));
                    mic = None;
                    capture = None;
                    watch_mic.retry_now();
                }
            }
        }
        // (the result of an open that ran on its helper thread)
        if let Some((_, result)) = opening.poll() {
            match result {
                Ok(m) => {
                    eprintln!("[voice] microphone: {} ({} Hz)", m.name, m.rate);
                    watch_mic.opened(Instant::now());
                    shared.mic_state.store(1, Ordering::Relaxed);
                    shared.stats.mic_opens.fetch_add(1, Ordering::Relaxed);
                    crate::flight::event("voice", format_args!("microphone opened: {} ({} Hz)", m.name, m.rate));
                    capture = Capture::new(s.capture_config(m.rate)).map_err(|e| eprintln!("[voice] cannot create the encoder: {e}")).ok();
                    mic = Some(m);
                }
                Err(e) => {
                    eprintln!("[voice] cannot open the microphone: {e}");
                    watch_mic.failed();
                    shared.mic_state.store(2, Ordering::Relaxed);
                }
            }
        }
        // (re)open the microphone when there is none or the device changed (never two opens at once: the loop goes on while one runs)
        watch_mic.want(&s.device);
        if want_open && !opening.busy() && watch_mic.due(mic.as_ref().is_some_and(|m| m.device == s.device), now_i) {
            watch_mic.attempt(&s.device, now_i);
            mic = None;
            capture = None;
            let device = s.device.clone();
            opening.start(move || {
                let r = MicInput::open(&device);
                (device, r)
            });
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
                match r.event {
                    mc_voice::gate::GateEvent::Start => {
                        shared.stats.gate_starts.fetch_add(1, Ordering::Relaxed);
                        crate::flight::event("voice", format_args!("gate opened (level {:.1} dB)", r.level_db));
                    }
                    mc_voice::gate::GateEvent::End => {
                        shared.stats.gate_ends.fetch_add(1, Ordering::Relaxed);
                        crate::flight::event("voice", format_args!("gate closed"));
                    }
                    _ => {}
                }
                if let Some(p) = r.packet {
                    shared.stats.packets.fetch_add(1, Ordering::Relaxed);
                    last_sent_ms = Some(now_ms);
                    // (V4: a whisper is a flag on the frame; the server relays it to the players within eight blocks)
                    let flags = if whisper { p.flags | FLAG_WHISPER } else { p.flags };
                    // (the Mic Test plays the voice back to its owner only: it never goes to the server, so nobody in range hears a test)
                    let (local, network) = mic_frame_goes(s.mic_test);
                    if local {
                        stream.push(p.seq, flags, &p.data, now_ms);
                    }
                    if network {
                        if let Some(l) = link.as_mut() {
                            l.send_mic(p.seq, flags, &p.data);
                        }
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
            // (taken out first: the parse runs outside the lock, so a panic in it cannot poison the bridge the game thread uses; audit S7)
            let frames = std::mem::take(&mut BRIDGE.lock().unwrap().tcp_in);
            for body in frames {
                l.on_tcp_voice(&body);
            }
            l.poll(now_ms);
            let control = l.take_control();
            let tcp = l.take_tcp_out();
            if !control.is_empty() || !tcp.is_empty() {
                let mut b = BRIDGE.lock().unwrap();
                b.control_out.extend(control);
                b.tcp_out.extend(tcp);
            }
            let incoming = l.take_incoming();
            let known = if incoming.is_empty() { HashMap::new() } else { shared.places.lock().unwrap().clone() };
            for v in incoming {
                // (a voice of an entity the game does not know, and that is no group voice, makes no decoder, and there are never more than MAX_SPEAKERS)
                if !speakers.contains_key(&v.speaker) && !may_open_speaker(known.contains_key(&v.speaker) || names.contains_key(&v.speaker), v.flags & FLAG_GROUP != 0, speakers.len()) {
                    continue;
                }
                let sp = match speakers.entry(v.speaker) {
                    std::collections::hash_map::Entry::Occupied(o) => o.into_mut(),
                    std::collections::hash_map::Entry::Vacant(slot) => {
                        // (no decoder: this voice is dropped, the loop goes on)
                        let Ok(decoder) = SpeakerStream::new() else { continue };
                        let ring = Ring::new(FRAME_SAMPLES * 16);
                        if let Some(m) = &mixer {
                            m.open_stream(v.speaker as i64, ring.clone(), StreamParams { gain: 0.0, pos: None, range });
                        }
                        let opened = StreamParams { gain: 0.0, pos: None, range };
                        slot.insert(Speaker { stream: decoder, ring, last_packet_ms: now_ms, group: false, whisper: false, sent: Some(opened) })
                    }
                };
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
            if pushes(kind) && out.len() < FRAME_SAMPLES * MAX_OUT_FRAMES {
                out.push(&pcm);
            }
            for (eid, sp) in speakers.iter_mut() {
                let kind = sp.stream.tick(t, &mut pcm);
                // (a voice of an entity the game does not know is dropped: it cannot be placed, unless it is a group voice, which is played centred)
                // (a muted player's voice is still decoded, so the stream stays in step, but nothing reaches the mixer)
                let name = name_for(*eid, &places, &names);
                let playable = places.contains_key(eid) || sp.group;
                if pushes(kind) && playable && name.is_none_or(|n| !pref_of(&prefs, n).muted) && sp.ring.len() < FRAME_SAMPLES * MAX_OUT_FRAMES {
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
            for (eid, sp) in speakers.iter_mut() {
                let r = if sp.whisper { whisper_range } else { range };
                let params = if sp.group { group_params(g, name_for(*eid, &places, &names), &prefs, r) } else { speaker_params(g, places.get(eid), &prefs, r) };
                if params_moved(sp.sent.as_ref(), &params) {
                    sp.sent = Some(params);
                    m.update_stream(*eid as i64, params);
                }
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
        // the send counter goes back to the bridge, so a rebuilt link (voice off and on, a restart of this thread) continues the session's counters
        // (the server keeps the session and its replay window; a restart at 0 would be all replays, and reuse nonces under the key)
        if let Some(l) = &link {
            let mut b = BRIDGE.lock().unwrap();
            if b.generation == link_gen {
                b.send_counter = l.send_counter();
            }
        }
        let took = pass.elapsed().as_millis() as u32;
        crate::audio_stats::MixerStats::max_u32(&shared.stats.loop_max_ms, took);
        if took > 30 {
            shared.stats.loop_slow.fetch_add(1, Ordering::Relaxed);
        }
        if let Some(m) = &mixer {
            watch.look(&m.stats, now_ms);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    if let Some(m) = &mixer {
        m.close_stream(MIC_TEST_KEY);
        for (eid, _) in speakers.drain() {
            m.close_stream(eid as i64);
        }
    }
}

/// Notices when the output side's counters moved (a late callback, an underrun, a step in the voice signal, a long wait for the mixer's lock) and
/// puts one line about it in the flight recorder's events, at most one per 200 ms, so a record shows what happened next to the key presses.
#[derive(Default)]
struct AudioWatch {
    seen: [u64; 5],
    last_ms: u64,
}

impl AudioWatch {
    fn look(&mut self, s: &crate::audio_stats::MixerStats, now_ms: u64) {
        use std::sync::atomic::Ordering::Relaxed;
        let cur = [s.cb_late.load(Relaxed) as u64, s.underrun_callbacks.load(Relaxed) as u64, s.voice_jumps.load(Relaxed) as u64, s.lock_waits_over_1ms.load(Relaxed) as u64, s.cb_slow.load(Relaxed) as u64];
        if cur == self.seen || now_ms < self.last_ms + 200 {
            return;
        }
        let d: Vec<u64> = cur.iter().zip(self.seen.iter()).map(|(c, p)| c - p).collect();
        self.seen = cur;
        self.last_ms = now_ms;
        crate::flight::event(
            "audio",
            format_args!(
                "late callbacks +{}, voice underrun callbacks +{}, voice steps over 0.1 +{} (largest {:.3}), mixer lock waits over 1 ms +{}, slow callbacks +{}",
                d[0],
                d[1],
                d[2],
                s.voice_jump_max_milli.load(Relaxed) as f32 / 1000.0,
                d[3],
                d[4]
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    /// Voice audit 2026-11-11 (7): only a known entity or a group voice gets a stream, and never past the cap.
    #[test]
    fn a_new_speaker_needs_a_known_entity_or_a_group_and_room() {
        assert!(super::may_open_speaker(true, false, 0) && super::may_open_speaker(false, true, 10));
        assert!(!super::may_open_speaker(false, false, 0), "an unknown entity's voice is dropped");
        assert!(super::may_open_speaker(true, false, super::MAX_SPEAKERS - 1));
        assert!(!super::may_open_speaker(true, true, super::MAX_SPEAKERS), "the cap");
    }

    use super::*;

    /// F6 of voice-sound-audit-1127: push-to-talk works only with this game's window focused (the keys come from the window's events, no global hotkey): the
    /// focus loss releases both keys, and the microphone then closes after the hang time. Open mic does not look at the keys, so it goes on sending.
    #[test]
    fn a_focus_loss_releases_push_to_talk_and_the_mic_then_closes_while_open_mic_stays_open() {
        use super::super::mic_hold::{MicHold, HANG};
        use mc_voice::gate::Mode;
        let shared = Shared::new(Settings::from_words(&|_| None));
        shared.set_keys(true, true);
        shared.release_keys();
        assert!(!shared.key_down.load(Ordering::Relaxed) && !shared.whisper_down.load(Ordering::Relaxed));
        let t0 = Instant::now();
        let (mut ptt, mut open_mic) = (MicHold::default(), MicHold::default());
        let (key_down, key_up) = (true, shared.key_down.load(Ordering::Relaxed));
        assert!(ptt.step(Mode::PushToTalk, false, key_down, t0).open && open_mic.step(Mode::Activation, false, key_down, t0).open);
        let later = t0 + HANG + Duration::from_millis(10);
        ptt.step(Mode::PushToTalk, false, key_up, t0);
        assert!(!ptt.step(Mode::PushToTalk, false, key_up, later).open, "push-to-talk: closed after the focus loss");
        assert!(open_mic.step(Mode::Activation, false, key_up, later).open, "open mic keeps the microphone (and the sending) with the window unfocused");
    }

    /// Voice audit 2026-11-25 S7: a panic in the voice loop is caught, the shared state is cleared (no stuck talking icon) and the loop starts again.
    #[test]
    fn a_panic_in_the_voice_loop_clears_the_live_state_and_starts_the_loop_again() {
        let shared = Shared::new(Settings::from_words(&|_| None));
        let light_up = || {
            shared.talking.store(true, Ordering::Relaxed);
            shared.transmitting.store(true, Ordering::Relaxed);
            shared.whispering.store(true, Ordering::Relaxed);
            shared.heard.lock().unwrap().push(7);
            shared.speaking.lock().unwrap().insert("bob".into());
            shared.transport.store(2, Ordering::Relaxed);
            shared.mic_state.store(1, Ordering::Relaxed);
        };
        let calls = std::sync::atomic::AtomicU32::new(0);
        let panics = supervise(&shared, Duration::ZERO, || {
            light_up();
            if calls.fetch_add(1, Ordering::Relaxed) == 0 {
                panic!("a decoder blew up");
            }
        });
        assert_eq!((panics, calls.load(Ordering::Relaxed)), (1, 2), "one panic, the loop ran again and ended normally");
        assert!(!shared.talking() && !shared.transmitting() && !shared.whispering(), "nothing stays lit");
        assert!(shared.heard().is_empty() && !shared.is_speaking("bob"));
        assert_eq!((shared.transport(), shared.mic_ok()), ((0, 0), None));
    }

    #[test]
    fn a_voice_loop_that_keeps_panicking_is_given_up_after_a_few_restarts() {
        let shared = Shared::new(Settings::from_words(&|_| None));
        let calls = std::sync::atomic::AtomicU32::new(0);
        let panics = supervise(&shared, Duration::ZERO, || {
            shared.transmitting.store(true, Ordering::Relaxed);
            calls.fetch_add(1, Ordering::Relaxed);
            panic!("always");
        });
        assert_eq!(panics, MAX_RESTARTS + 1);
        assert_eq!(calls.load(Ordering::Relaxed), MAX_RESTARTS + 1);
        assert!(!shared.transmitting(), "the mic indicator is off");
        // a stop during a panic ends the supervision at once (no restart)
        let shared = Shared::new(Settings::from_words(&|_| None));
        shared.stop.store(true, Ordering::Relaxed);
        let calls = std::sync::atomic::AtomicU32::new(0);
        supervise(&shared, Duration::ZERO, || {
            calls.fetch_add(1, Ordering::Relaxed);
            panic!("once")
        });
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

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

    #[test]
    fn the_mixer_is_told_only_what_moved() {
        let r = RangeParams::default();
        let base = StreamParams { gain: 1.0, pos: Some([10.0, 64.0, 3.0]), range: r };
        assert!(params_moved(None, &base), "nothing sent yet");
        assert!(!params_moved(Some(&base), &base));
        assert!(!params_moved(Some(&base), &StreamParams { gain: 1.00005, pos: Some([10.004, 64.0, 3.0]), range: r }), "below what can be heard");
        assert!(params_moved(Some(&base), &StreamParams { gain: 0.9, ..base }));
        assert!(params_moved(Some(&base), &StreamParams { pos: Some([10.0, 64.0, 3.5]), ..base }));
        assert!(params_moved(Some(&base), &StreamParams { pos: None, ..base }), "a speaker that left the table");
        assert!(params_moved(Some(&StreamParams { pos: None, ..base }), &base));
        assert!(params_moved(Some(&base), &StreamParams { range: RangeParams::whisper(4.0), ..base }));
        let centred = StreamParams { pos: None, ..base };
        assert!(!params_moved(Some(&centred), &centred));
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
        run_with(device_rate, mixer_rate, keys, total, &|k, n| mc_voice::synth::voice(k * n, n, 1.0).iter().map(|v| v + 0.15).collect())
    }

    /// [`run`] with any microphone: `mic(frame, samples per frame)`.
    fn run_with(device_rate: u32, mixer_rate: u32, keys: &[std::ops::Range<usize>], total: usize, mic: &dyn Fn(usize, usize) -> Vec<f32>) -> Vec<f32> {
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
            cap.push_samples(&mic(k, per_frame));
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
            out.extend(buf.iter().step_by(2).copied());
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

    /// Pressing the key with nothing to say (digital silence, or a quiet room on a microphone with a DC offset) is silence at the speakers: the
    /// press itself makes no sound (user 2026-11-05: "it pops just by pressing the push to talk button").
    #[test]
    fn pressing_the_key_with_nothing_to_say_makes_no_sound_through_the_whole_pipeline() {
        type Mic = dyn Fn(usize, usize) -> Vec<f32>;
        let mics: [(&str, &Mic); 3] = [
            ("silence", &|_, n| vec![0.0; n]),
            ("dc offset", &|_, n| vec![0.3; n]),
            ("room noise on an offset", &|k, n| (0..n).map(|i| 0.2 + 0.0006 * (((k * n + i) as f32 * 12.9898).sin() * 43758.547).fract()).collect()),
        ];
        for (dev, mix) in [(48_000u32, 48_000u32), (44_100, 48_000)] {
            for (name, mic) in &mics {
                let out = run_with(dev, mix, &[25..65, 110..150], 220, mic);
                let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                assert!(peak < 0.01, "{name} {dev}/{mix}: the key press is audible: peak {peak}");
                assert!(max_jump(&out) < 0.005, "{name} {dev}/{mix}: a step at the key: {}", max_jump(&out));
            }
        }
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

/// The running engine with a microphone that is not one, and the test thread as the audio callback: key presses open no device, restart no
/// stream and leave no step in the voice signal (the counters of `crate::audio_stats` say so).
#[cfg(test)]
mod ptt_tests {
    use super::super::mic::{set_null_mic, NullMic};
    use super::*;
    use std::sync::atomic::Ordering::Relaxed;

    #[test]
    fn key_presses_open_no_device_restart_no_stream_and_leave_no_step_in_the_output() {
        set_null_mic(Some(NullMic::Offset(0.3)));
        let mixer = Mixer::new(48_000);
        let mut settings = Settings::from_words(&|_| None);
        settings.enabled = true;
        settings.mic_test = true;
        let engine = Engine::start(settings.clone(), Some(mixer.clone()));
        let presses = [300u64..700, 1200..1500, 1900..2000];
        let st = &engine.shared.stats;
        let mut out: Vec<f32> = Vec::new();
        let mut buf = vec![0.0f32; 480 * 2];
        // One 10 ms audio callback of the test thread (the mixer is pulled from here, like a device would).
        let mut pump = |out: &mut Vec<f32>| {
            mixer.fill(&mut buf);
            out.extend(buf.iter().step_by(2));
        };
        // The voice thread sees the key by polling its level, so on a loaded machine (the test runs beside others) a short press can fall
        // between two of its passes. The test therefore never changes the key before the engine has seen the last edge (and, for a release,
        // has opened the gate for the press): each press is held for at least its nominal time, and the counts below do not depend on the load.
        let wait_for = |out: &mut Vec<f32>, pump: &mut dyn FnMut(&mut Vec<f32>), what: &str, cond: &dyn Fn() -> bool| {
            let w0 = Instant::now();
            while !cond() {
                assert!(w0.elapsed() < Duration::from_secs(10), "the voice thread never saw: {what}");
                pump(out);
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let (mut down, mut n_press) = (false, 0u32);
        let t0 = Instant::now();
        let mut next = t0;
        loop {
            let ms = t0.elapsed().as_millis() as u64;
            if ms > 3000 {
                break;
            }
            let want = presses.iter().any(|r| r.contains(&ms));
            if want != down {
                if want {
                    wait_for(&mut out, &mut pump, "the release", &|| st.ptt_releases.load(Relaxed) == n_press && st.gate_ends.load(Relaxed) == n_press);
                    n_press += 1;
                } else {
                    wait_for(&mut out, &mut pump, "the press", &|| st.ptt_presses.load(Relaxed) == n_press && st.gate_starts.load(Relaxed) == n_press);
                }
                down = want;
            }
            engine.shared.set(settings.clone(), want, false, 1.0);
            pump(&mut out);
            next += Duration::from_millis(10);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        // the last release and the end of the last spurt
        engine.shared.set(settings.clone(), false, false, 1.0);
        wait_for(&mut out, &mut pump, "the last release", &|| st.ptt_presses.load(Relaxed) == n_press && st.ptt_releases.load(Relaxed) == n_press && st.gate_ends.load(Relaxed) == n_press);
        let (opens, presses_seen, releases) = (st.mic_opens.load(Relaxed), st.ptt_presses.load(Relaxed), st.ptt_releases.load(Relaxed));
        let (starts, ends) = (st.gate_starts.load(Relaxed), st.gate_ends.load(Relaxed));
        let ms = &mixer.stats;
        let streams = (ms.stream_opens.load(Relaxed), ms.stream_replaced.load(Relaxed), ms.stream_closes.load(Relaxed));
        drop(engine);
        set_null_mic(None);
        // the key was pressed three times; the microphone was opened once and the output stream was never touched
        assert_eq!((presses_seen, releases), (3, 3), "key edges seen");
        assert_eq!((starts, ends), (3, 3), "talk spurts");
        assert_eq!(opens, 1, "the microphone opens once per engine, not per key press");
        assert_eq!(streams, (1, 0, 0), "one stream, never reopened");
        assert!(out.windows(2).all(|w| (w[1] - w[0]).abs() < 0.05), "a step in the output across a key press");
        assert!(ms.voice_jump_max_milli.load(Relaxed) < 100, "voice signal step {}", ms.voice_jump_max_milli.load(Relaxed));
    }
}

#[cfg(test)]
mod open_delay_tests {
    use super::*;

    /// A fake clock: the engine's passes at `t0 + ms`.
    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    /// Runs the open policy over a fake backend: `open` says whether an attempt at that time succeeds; returns the times of the attempts.
    fn attempts(watch: &mut MicWatch, t0: Instant, device: &DeviceSel, until_ms: u64, mut open: impl FnMut(u64) -> bool, have: &mut bool) -> Vec<u64> {
        let mut tried = Vec::new();
        for ms in (0..until_ms).step_by(20) {
            let now = at(t0, ms);
            watch.want(device);
            if watch.due(*have, now) {
                watch.attempt(device, now);
                tried.push(ms);
                if open(ms) {
                    watch.opened(now);
                    *have = true;
                } else {
                    watch.failed();
                }
            }
        }
        tried
    }

    #[test]
    fn a_dead_stream_is_reopened_after_the_first_delay_and_backs_off_while_the_device_is_gone() {
        let t0 = Instant::now();
        let mut w = MicWatch::new();
        let dev = DeviceSel::Default;
        let mut have = false;
        // opens fine at the start
        assert_eq!(attempts(&mut w, t0, &dev, 100, |_| true, &mut have), [0]);
        // the headset goes away at 1 s: the engine drops the mic and starts the clock
        have = false;
        w.died(at(t0, 1000));
        // gone until 20 s: attempts 2 s after the death, then 4 s and 8 s later
        let mut tried = Vec::new();
        for ms in (1000..20_000).step_by(20) {
            let now = at(t0, ms);
            w.want(&dev);
            if w.due(have, now) {
                w.attempt(&dev, now);
                tried.push(ms);
                w.failed();
            }
        }
        assert_eq!(tried.len(), 3, "{tried:?}");
        assert!(tried[0] >= 3000 && tried[0] < 3100, "{tried:?}");
        assert!(tried.windows(2).all(|p| p[1] - p[0] >= 2000), "{tried:?}");
        // plugged in again: found by the next attempt
        let tried = attempts(&mut w, t0, &dev, 120_000, |ms| ms > 30_000, &mut have);
        assert!(have && !tried.is_empty());
    }

    #[test]
    fn choosing_another_device_or_plugging_one_in_ends_the_backoff() {
        let t0 = Instant::now();
        let mut w = MicWatch::new();
        let (a, b) = (DeviceSel::Named("A".into()), DeviceSel::Named("B".into()));
        // ten failed opens: the delay is at its 60 s cap
        for i in 0..10u64 {
            let now = at(t0, i * 100_000);
            w.want(&a);
            assert!(w.due(false, now));
            w.attempt(&a, now);
            w.failed();
        }
        let now = at(t0, 901_000);
        assert!(!w.due(false, now), "inside the 60 s backoff");
        // another device is chosen on the Voice screen: tried at once
        w.want(&b);
        assert!(w.due(false, now));
        w.attempt(&b, now);
        w.failed();
        // a changed device list also ends it
        let later = at(t0, 902_000);
        assert!(!w.due(false, later));
        w.devices_seen(vec!["X".into()]);
        assert!(!w.due(false, later), "the first list is only remembered");
        w.devices_seen(vec!["X".into(), "B".into()]);
        assert!(w.due(false, later));
    }

    #[test]
    fn a_default_microphone_follows_the_system_default_but_a_named_one_does_not() {
        // V3
        assert!(default_moved(&DeviceSel::Default, "Laptop Mic", Some("USB Headset")));
        assert!(!default_moved(&DeviceSel::Default, "USB Headset", Some("USB Headset")));
        assert!(!default_moved(&DeviceSel::Default, "Laptop Mic", None), "no default device, or a null microphone: nothing to follow");
        assert!(!default_moved(&DeviceSel::Named("Laptop Mic".into()), "Laptop Mic", Some("USB Headset")));
        assert!(!default_moved(&DeviceSel::Index(2), "Laptop Mic", Some("USB Headset")));
        // the reopen is not held back by a backoff
        let t0 = Instant::now();
        let mut w = MicWatch::new();
        w.attempt(&DeviceSel::Default, t0);
        w.failed();
        w.failed();
        assert!(!w.due(false, at(t0, 1000)));
        w.retry_now();
        assert!(w.due(false, at(t0, 1000)));
    }

    #[test]
    fn a_slow_job_does_not_block_the_loop_and_one_runs_at_a_time() {
        // V4: a microphone open that takes seconds in the driver runs on a helper thread; the loop only polls
        let mut bg: Background<u32> = Background::new();
        assert!(!bg.busy() && bg.poll().is_none());
        let t = Instant::now();
        bg.start(|| {
            std::thread::sleep(Duration::from_millis(300));
            7
        });
        assert!(t.elapsed() < Duration::from_millis(100), "start returns at once");
        assert!(bg.busy());
        assert!(bg.poll().is_none(), "not done yet: the loop goes on");
        let end = Instant::now() + Duration::from_secs(5);
        let mut got = None;
        while got.is_none() && Instant::now() < end {
            got = bg.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(got, Some(7));
        assert!(!bg.busy(), "free for the next job");
    }

    #[test]
    fn the_device_list_is_looked_at_every_few_seconds() {
        let t0 = Instant::now();
        let mut w = MicWatch::new();
        assert!(w.poll_due(t0));
        assert!(!w.poll_due(at(t0, 4000)));
        assert!(w.poll_due(at(t0, 5000)));
    }

    #[test]
    fn a_microphone_that_opens_and_keeps_erroring_backs_off_but_a_long_lived_one_starts_afresh() {
        let t0 = Instant::now();
        let mut w = MicWatch::new();
        let dev = DeviceSel::Default;
        // open, die at once, reopen when due: the waits are 2 s, 4 s, 8 s, 16 s, 32 s, then 60 s
        let mut now = t0;
        let mut waits = Vec::new();
        for _ in 0..8 {
            w.want(&dev);
            w.attempt(&dev, now);
            w.opened(now);
            let died = now + Duration::from_millis(100);
            w.died(died);
            let mut next = died;
            while !w.due(false, next) {
                next += Duration::from_millis(100);
            }
            waits.push((next - died).as_secs());
            now = next;
        }
        assert_eq!(waits, [2, 4, 8, 16, 32, 60, 60, 60], "{waits:?}");
        // it then runs for a minute: the next death starts the backoff afresh
        w.attempt(&dev, now);
        w.opened(now);
        let died = now + Duration::from_secs(61);
        w.died(died);
        assert!(!w.due(false, died + Duration::from_millis(1900)));
        assert!(w.due(false, died + Duration::from_millis(2100)));
    }

    #[test]
    fn a_failing_microphone_is_retried_ever_more_slowly_up_to_a_minute() {
        let mut d = FIRST_OPEN_DELAY;
        let mut seen = Vec::new();
        for _ in 0..8 {
            seen.push(d.as_secs());
            d = next_open_delay(d);
        }
        assert_eq!(seen, [2, 4, 8, 16, 32, 60, 60, 60]);
    }
}
