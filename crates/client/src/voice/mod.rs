//! VOICE, the client side (`docs/extensions/voice/PLAN.md`; **not vanilla**, an extension): the microphone, the capture chain of `mc-voice` (resample,
//! gain, optional RNNoise, push-to-talk / voice activation, optional AGC, Opus), the receive chain (jitter buffer, decoder) and the streaming voices of the
//! sound mixer under the Voice volume category. V1 had the **mic test**, which loops your own voice through the pipeline; V2 adds the network: a server
//! that runs voice sends a `MCRS|Voice` Hello ([`net`]), the engine builds a `mc_voice::link::Link` (UDP with the automatic TCP fallback), sends the
//! microphone while the push-to-talk key (V) is held and plays the other players' voices at their places in the world.
//!
//! With `voice_enabled` off, or with nothing to do (no mic test and no session on the server), this module opens no microphone, starts no thread and
//! costs one settings lookup per frame. Nothing here records or stores audio.

mod engine;
pub mod icons;
mod mic;
pub mod net;
pub mod players;
pub mod screen;

use crate::settings_store;
use crate::Ctx;
use icons::{HeadIcon, HudMic};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use mc_voice::capture::CaptureConfig;
use mc_voice::gate::{GateConfig, Mode};

/// The push-to-talk key in `GameOptions::keys` (the eighteenth binding, after the orbit camera key), its name in options.txt and the LWJGL code
/// of V. The orbit camera key (F4) and Inventory Sorting's Deposit key (G) moved away from V (user 2026-11-03): V is push-to-talk only.
pub const KEY_INDEX: usize = 17;
pub const KEY_NAME: &str = "key.voice";
pub const DEFAULT_KEY: i32 = 47;

/// The whisper key (V4, hold it to talk to the players within eight blocks) and the key that opens the Voice Chat screen: the nineteenth and twentieth
/// bindings, between push-to-talk and Inventory Sorting's keys. **Neither has a default** (user 2026-11-03 for the whisper key; the screen key has none either, as
/// every free key is somebody's habit): code 0 is "None", shown so in Controls, and acts as nothing.
pub const WHISPER_KEY_INDEX: usize = 18;
pub const WHISPER_KEY_NAME: &str = "key.voicewhisper";
pub const SCREEN_KEY_INDEX: usize = 19;
pub const SCREEN_KEY_NAME: &str = "key.voicescreen";
pub const NO_KEY: i32 = 0;

/// Whether Escape unbinds this key in Controls (the voice keys without a default).
pub fn unbindable(name: &str) -> bool {
    name == WHISPER_KEY_NAME || name == SCREEN_KEY_NAME
}

/// The text of a voice key's button in Controls: "None" for an unbound key.
pub fn key_text(code: i32, shown: String) -> String {
    if code == NO_KEY {
        "None".to_string()
    } else {
        shown
    }
}

/// The registry keys of the voice settings that have no typed view: the store holds their words.
pub const KEYS: &[&str] = &[
    "voice_enabled",
    "voice_mode",
    "voice_mic_device",
    "voice_activation_db",
    "voice_mic_gain",
    "voice_denoise",
    "voice_agc",
    "voice_bitrate",
    "voice_mic_test",
    "voice_lan",
    "voice_icons",
    "voice_hud",
];

/// The voice settings now.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub enabled: bool,
    pub mode: Mode,
    /// `voice_mic_device`: the device by its saved name when one is on file for the word, else by position (1 is the first of the system's list),
    /// else the system default.
    pub device: mic::DeviceSel,
    pub activation_db: f32,
    /// The microphone gain as a factor (100 % = 1).
    pub gain: f32,
    pub denoise: bool,
    pub agc: bool,
    pub bitrate: i32,
    pub mic_test: bool,
    /// `voice_icons`: the speaker beside names (heads and the player list).
    pub icons: bool,
    /// `voice_hud`: the microphone icon and the list of who talks.
    pub hud: bool,
}

impl Settings {
    /// From a function that answers the word of a key (`None`: the default); a word the registry row does not accept is the default.
    pub fn from_words(get: &dyn Fn(&str) -> Option<String>) -> Settings {
        let word = |key: &str| -> String {
            let row = mc_settings::setting(key).expect("a registry row");
            get(key).filter(|w| row.accepts(w)).unwrap_or_else(|| row.default_value(false, false).unwrap_or("").to_string())
        };
        let on = |key: &str| word(key) == "on";
        let num = |key: &str| word(key).parse::<f32>().unwrap_or(0.0);
        Settings {
            enabled: on("voice_enabled"),
            mode: Mode::parse(&word("voice_mode")).unwrap_or(Mode::PushToTalk),
            device: device_for(&word("voice_mic_device"), saved_mic_name().as_ref()),
            activation_db: num("voice_activation_db"),
            gain: num("voice_mic_gain") / 100.0,
            denoise: on("voice_denoise"),
            agc: on("voice_agc"),
            bitrate: word("voice_bitrate").parse::<i32>().unwrap_or(24) * 1000,
            mic_test: on("voice_mic_test"),
            icons: on("voice_icons"),
            hud: on("voice_hud"),
        }
    }

    /// The settings as the store has them now (`MC_OPT_<KEY>` overrides first).
    pub fn current() -> Settings {
        settings_store::with(|s| Settings::from_words(&|k| s.effective(k, &|name| std::env::var(name).ok())))
    }

    /// The capture chain's configuration for a microphone at `device_rate`.
    pub fn capture_config(&self, device_rate: u32) -> CaptureConfig {
        CaptureConfig {
            device_rate,
            gain: self.gain,
            denoise: self.denoise,
            agc: self.agc,
            bitrate: self.bitrate,
            gate: GateConfig { mode: self.mode, activation_db: self.activation_db, ..GateConfig::default() },
        }
    }
}

/// The device a `voice_mic_device` word means. The word is a position in the system's list, which a new webcam or a driver update reorders; the
/// name the Voice screen saved beside it (`saved` = `(word, name)`) is what really identifies the device, so it wins while the word is the one it
/// was saved for (a word edited by hand or by the launcher is taken as the position it says).
pub fn device_for(word: &str, saved: Option<&(String, String)>) -> mic::DeviceSel {
    match word.parse::<usize>() {
        Ok(n) if n >= 1 => match saved {
            Some((w, name)) if w == word && !name.is_empty() => mic::DeviceSel::Named(name.clone()),
            _ => mic::DeviceSel::Index(n),
        },
        _ => mic::DeviceSel::Default,
    }
}

/// `(word, device name)` of the microphone as the Voice screen last chose it (`voice-mic.txt` in the game folder).
static MIC_NAME: Mutex<Option<(String, String)>> = Mutex::new(None);
static MIC_FILE: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);

fn saved_mic_name() -> Option<(String, String)> {
    MIC_NAME.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Reads the saved microphone name (once, at start).
fn load_mic_name(dir: &std::path::Path) {
    let file = dir.join("voice-mic.txt");
    let saved = std::fs::read_to_string(&file).ok().and_then(|t| t.lines().next().and_then(|l| l.split_once('\t').map(|(w, n)| (w.to_string(), n.to_string()))));
    *MIC_NAME.lock().unwrap_or_else(|e| e.into_inner()) = saved;
    *MIC_FILE.lock().unwrap_or_else(|e| e.into_inner()) = Some(file);
}

/// The Voice screen chose the microphone `word`: remembers the name of the device at that position so the choice survives a reordered list.
pub fn remember_mic_choice(word: &str) {
    let name = word.parse::<usize>().ok().filter(|n| *n >= 1).and_then(|n| mic::input_device_names().get(n - 1).cloned());
    let saved = name.map(|n| (word.to_string(), n));
    *MIC_NAME.lock().unwrap_or_else(|e| e.into_inner()) = saved.clone();
    if let Some(file) = MIC_FILE.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        let _ = match &saved {
            Some((w, n)) => std::fs::write(&file, format!("{w}\t{n}\n")),
            None => std::fs::remove_file(&file).or(Ok(())),
        };
    }
}

/// `(key, word)` of every voice key as the settings screens show it: the store's word, else the default.
pub fn words() -> Vec<(String, String)> {
    KEYS.iter()
        .map(|&k| {
            let row = mc_settings::setting(k).expect("a registry row");
            let word = settings_store::with(|s| s.effective(k, &|name| std::env::var(name).ok()));
            let word = word.filter(|w| row.accepts(w)).unwrap_or_else(|| row.default_value(false, false).unwrap_or("off").to_string());
            (k.to_string(), word)
        })
        .collect()
}

/// The text of the Microphone button for the word `w` of `voice_mic_device`: the device's name, cut to fit a button.
pub fn mic_label(w: Option<&str>) -> String {
    let saved = saved_mic_name().filter(|(sw, _)| Some(sw.as_str()) == w).map(|(_, n)| n);
    match w.and_then(|w| w.parse::<usize>().ok()) {
        Some(n) if n >= 1 => match saved.or_else(|| mic::input_device_names().get(n - 1).cloned()) {
            Some(name) => {
                let mut s: String = name.chars().take(18).collect();
                if name.chars().count() > 18 {
                    s.push_str("..");
                }
                s
            }
            None => format!("Device {n}"),
        },
        _ => "Default".to_string(),
    }
}

/// The live state of the engine for the Voice screen's meter: `(level in dBFS, the gate is open)`; `None` while no engine runs (no mic test, no session).
pub fn status() -> Option<(f32, bool)> {
    engine::HOST.lock().unwrap().as_ref().map(|e| (e.shared.level_db(), e.shared.talking()))
}

/// The transport of the voice session: `(code, round trip ms)`, code 0 none, 1 connecting, 2 UDP, 3 TCP fallback.
pub fn transport() -> (u8, u32) {
    engine::HOST.lock().unwrap().as_ref().map_or((0, 0), |e| e.shared.transport())
}

/// The "audio" section of the flight recorder (`crate::audio_stats`): the device, mixer and voice engine counters.
pub fn audio_report() -> String {
    // (try-locks: the report is part of a flight recorder save, which never waits for another thread's lock)
    let mixer = crate::sound::try_with(|e| e.voice_mixer()).flatten();
    let host = match engine::HOST.try_lock() {
        Ok(h) => h,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return String::from("== audio ==\n(the voice engine's lock was busy: not read)\n"),
    };
    crate::audio_stats::report(mixer.as_deref().map(|m| &m.stats), host.as_ref().map(|e| &e.shared.stats))
}

/// The engine tried to open the microphone and could not.
pub fn mic_failed() -> bool {
    engine::HOST.lock().unwrap().as_ref().is_some_and(|e| e.shared.mic_ok() == Some(false))
}

/// What the game tells the voice module once a frame about the server it is connected to.
#[derive(Clone, Debug, Default)]
pub struct WorldView {
    /// The tracked players by entity id (name and head), for the places of the voices.
    pub places: std::collections::HashMap<i32, engine::Place>,
    /// The names on the server's player list (this player's own left out).
    pub roster: Vec<String>,
    /// The server's address, the key of the volume and mute choices (`""`: none).
    pub server: String,
}

struct Roster {
    names: Vec<String>,
    /// A game on a server is open (the list is real, even if empty).
    known: bool,
}

static ROSTER: Mutex<Roster> = Mutex::new(Roster { names: Vec::new(), known: false });
/// `voice_icons` / `voice_hud` of the last frame (the render calls read these instead of the store).
static ICONS: AtomicBool = AtomicBool::new(false);
static HUD: AtomicBool = AtomicBool::new(false);

/// The players on the server now (without this player), for the Voice screen's Players tab.
pub fn roster() -> Vec<String> {
    ROSTER.lock().unwrap().names.clone()
}

/// Whether a game on a server is open (an empty [`roster`] then means nobody else is there).
pub fn roster_known() -> bool {
    ROSTER.lock().unwrap().known
}

/// The picture beside a player's name as it is now, whatever `voice_icons` says: red when this player muted them, green while they talk.
pub fn state_of(name: &str) -> Option<HeadIcon> {
    let host = engine::HOST.lock().unwrap();
    let e = host.as_ref()?;
    if e.shared.transport().0 == 0 {
        return None;
    }
    // (V4: a player the server says has no voice, or has turned it off, gets the grey icon while it is not talking)
    HeadIcon::with_off(e.shared.is_speaking(name), e.shared.is_muted(name), net::is_off(name))
}

/// The icon to draw beside a name above a head or in the player list: [`state_of`] with `voice_icons` on, else nothing. With voice off this is one
/// atomic read.
pub fn head_icon(name: &str) -> Option<HeadIcon> {
    if !ICONS.load(Ordering::Relaxed) {
        return None;
    }
    state_of(name)
}

/// The Voice screen has a text field (group name, password) in focus: the push-to-talk key is a letter then, not a microphone switch. The screen sets
/// it each frame it draws with a field in focus; `frame` reads and clears it.
static TYPING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// See [`TYPING`].
pub fn set_typing() {
    TYPING.store(true, Ordering::Relaxed);
}

/// Whether the push-to-talk and whisper keys may open the microphone: in the world with no screen open, or on the Voice screen for the mic test, and never
/// while a text field of that screen takes the typing.
fn keys_usable(no_screen: bool, mic_test: bool, typing: bool) -> bool {
    (no_screen || mic_test) && !typing
}

/// The window lost the focus or is hidden: a key held down will not be reported released, so the engine must not keep the microphone open for it.
pub fn release_keys() {
    let host = engine::HOST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = host.as_ref() {
        e.shared.release_keys();
    }
}

/// Whether the engine (and with it the microphone) should run: for the mic test, or while a voice session of the connection exists.
fn engine_wanted(s: &Settings, has_session: bool) -> bool {
    s.enabled && (s.mic_test || has_session)
}

/// The game connection ended (disconnect, kick, Save and Quit): the voice session is over and the microphone is released at once, not on the next frame
/// (only the mic test of the Voice screen keeps its engine, it is the player's own request).
pub fn end_session() {
    net::reset();
    if !Settings::current().mic_test {
        // (the engine's drop joins the voice thread, which can sit in a microphone open for seconds: never on the main thread, never under the lock)
        let old = engine::HOST.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(e) = old {
            engine::close_off_thread(e);
        }
    }
}

/// Once a frame from the main loop: starts the engine while the mic test is on (and `voice_enabled`), stops it when it is not, and hands it the
/// push-to-talk key, the settings and the listener's player choices. With the feature off this is one settings lookup.
///
/// `view` builds the game's view (every other player's place, the roster): it is called only when the sync is due, never on the frames in between
/// (V6 of the voice audit 1122: it walked the whole entity map every frame, voice on or off).
pub fn frame(ctx: &Ctx, view: impl FnOnce() -> Option<WorldView>, no_screen: bool) {
    // (the keys come from `key_event` at the moment of the key; the rest of this (settings, roster, places, the server's state) follows the game at
    // `SYNC_EVERY` of real time, not once per frame: 800 times a second was 800 clones and locks. A change of `no_screen` is not waited for.)
    thread_local! {
        static LAST_SYNC: std::cell::Cell<Option<(std::time::Instant, bool)>> = const { std::cell::Cell::new(None) };
    }
    let now = std::time::Instant::now();
    let due = sync_due(LAST_SYNC.get().map(|(t, ns)| (now.saturating_duration_since(t), ns)), no_screen);
    let Some(view) = view_when_due(due, view) else {
        return;
    };
    LAST_SYNC.set(Some((now, no_screen)));
    static FIRST: std::sync::Once = std::sync::Once::new();
    FIRST.call_once(|| {
        // the mic test never survives a restart: a microphone must not open by itself
        settings_store::with(|s| {
            if s.effective("voice_mic_test", &|_| None).is_some_and(|w| w == "on") {
                s.set("voice_mic_test", None);
            }
        });
        players::init(&ctx.game_dir);
        load_mic_name(&ctx.game_dir);
    });
    // (the server's address keys the player choices; the roster feeds the Players tab)
    let (places, roster, server) = match view() {
        Some(v) => (v.places, Some(v.roster), v.server),
        None => (Default::default(), None, String::new()),
    };
    players::set_server(&server);
    {
        let mut r = ROSTER.lock().unwrap();
        r.known = roster.is_some();
        let names = roster.unwrap_or_default();
        if r.names != names {
            r.names = names;
        }
    }
    let s = Settings::current();
    ICONS.store(s.enabled && s.icons, Ordering::Relaxed);
    HUD.store(s.enabled && s.hud, Ordering::Relaxed);
    // (V4: the server learns when this player turns voice off or on, so the others see the grey icon and it is not sent voice)
    if net::has_session() {
        net::sync_state(!s.enabled);
    }
    // (the engine runs for the mic test, or while the server of the game connection has a voice session for this client)
    let want = engine_wanted(&s, net::has_session());
    let mut host = engine::HOST.lock().unwrap();
    if !want {
        // (THREADS-AUDIT 2: the engine's drop joins the voice thread, which can sit in a microphone open for seconds; the lock is let go
        // first and the engine is closed off the frame thread)
        let old = host.take();
        drop(host);
        if let Some(e) = old {
            engine::close_off_thread(e);
        }
        return;
    }
    // (push-to-talk in the world needs no screen open, so typing a V into the chat does not talk; the mic test's screen is open on purpose)
    let usable = keys_usable(no_screen, s.mic_test, TYPING.swap(false, Ordering::Relaxed));
    let (key_down, whisper_down) = ptt_state(ctx, usable);
    if host.is_none() {
        let mixer = crate::sound::with(|e| e.voice_mixer()).flatten();
        *host = Some(engine::Engine::start(s.clone(), mixer));
    }
    if let Some(e) = host.as_ref() {
        e.shared.set(s, key_down, whisper_down, crate::sound::with(|e| e.voice_gain()).unwrap_or(1.0));
        // (the voices are placed by the game's players, once the session exists)
        e.shared.set_places(if net::has_session() { places } else { Default::default() });
        let generation = players::generation();
        if e.shared.prefs_generation() != generation {
            e.shared.set_prefs(generation, players::current_table());
        }
    }
}

/// How often the settings, roster and places are handed to the engine (the real time between two syncs; the key edges do not wait for it).
const SYNC_EVERY: std::time::Duration = std::time::Duration::from_millis(50);

/// Whether `frame` does its sync now: the last one (the time since it and its `no_screen`) is older than [`SYNC_EVERY`], or there was none, or
/// `no_screen` changed (a screen opening closes the push-to-talk gate at once).
/// CLI-CPU-SMALL: the view of the game (every entity walked, names cloned) is built only when the sync is due.
fn view_when_due<T>(due: bool, view: impl FnOnce() -> T) -> Option<T> {
    due.then(view)
}

fn sync_due(last: Option<(std::time::Duration, bool)>, no_screen: bool) -> bool {
    last.is_none_or(|(age, ns)| age >= SYNC_EVERY || ns != no_screen)
}

/// The push-to-talk key and the whisper key as the engine takes them: `(key_down, whisper_down)`. `usable`: no screen is open (typing a V into
/// the chat does not talk) or the mic test is on. The whisper key opens the microphone as push-to-talk does; with both held the whisper wins.
fn ptt_state(ctx: &Ctx, usable: bool) -> (bool, bool) {
    ptt_from(|index| {
        let code = ctx.options.keys[index].code;
        code != NO_KEY && ctx.keys_down.contains(&code)
    }, usable)
}

fn ptt_from(held: impl Fn(usize) -> bool, usable: bool) -> (bool, bool) {
    let whisper_down = held(WHISPER_KEY_INDEX) && usable;
    ((held(KEY_INDEX) || whisper_down) && usable, whisper_down)
}

/// From the window's key event, at the moment of the key (not at the next frame, which at 15-30 fps is up to 66 ms later and clips the first
/// syllable): hands the engine the push-to-talk and whisper state. `no_screen`: no screen is open. Nothing without a running engine (the
/// frame starts it, and sets the state then).
pub fn key_event(ctx: &Ctx, no_screen: bool) {
    let host = engine::HOST.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = host.as_ref() else { return };
    let usable = keys_usable(no_screen, Settings::current().mic_test, TYPING.load(Ordering::Relaxed));
    let (key_down, whisper_down) = ptt_state(ctx, usable);
    e.shared.set_keys(key_down, whisper_down);
}

/// The speaking indicator of the HUD (`voice_hud`), replacing V2's text lines: a microphone at the bottom left (grey while the gate is closed, green while
/// you transmit, yellow while connecting, red without a microphone; a note beside it for the TCP fallback), and at the top left a strip with the speaker
/// icon and the name of each player you hear. Nothing is drawn without a voice session. The caller hides it with F3.
pub fn draw_indicator(ctx: &mut Ctx, width: i32, height: i32) {
    if !HUD.load(Ordering::Relaxed) {
        return;
    }
    let own = ctx.local.name.clone();
    let (state, transport, names, whispering, group) = {
        let host = engine::HOST.lock().unwrap();
        let Some(e) = host.as_ref() else { return };
        let transport = e.shared.transport().0;
        let Some(state) = HudMic::of(transport, e.shared.mic_ok(), e.shared.transmitting()) else { return };
        let names: Vec<String> = e.shared.heard().iter().map(|eid| e.shared.name_of(*eid).unwrap_or_else(|| "?".to_string())).collect();
        // (V4: the members of this player's group, and who of them is talking now)
        let group = net::group().map(|g| {
            let rows: Vec<(String, bool)> = g
                .members
                .iter()
                .map(|eid| {
                    let n = e.shared.name_of(*eid).unwrap_or_else(|| "?".to_string());
                    let talking = e.shared.is_speaking(&n) || (n.eq_ignore_ascii_case(&own) && e.shared.transmitting());
                    (n, talking)
                })
                .collect();
            (g.name, g.kind, rows)
        });
        (state, transport, names, e.shared.whispering(), group)
    };
    let y = height - icons::SIZE - 4;
    icons::draw_mic(&mut ctx.tess, state, 4, y);
    if let Some(note) = state.note().or(if whispering { Some("Whispering") } else if transport == 3 { Some("Voice: TCP fallback") } else { None }) {
        let color = if transport == 3 && state.note().is_none() && !whispering { 0xFFAA00 } else { state.color() };
        crate::gui::draw_string(ctx, note, 4 + icons::SIZE + 4, y + 1, color);
    }
    if let Some((name, kind, rows)) = group {
        draw_group(ctx, width, &name, kind, &rows);
    }
    for (i, name) in names.iter().enumerate() {
        let row = 4 + (icons::SIZE + 2) * i as i32;
        let w = ctx.font.width(name);
        icons::strip(&mut ctx.tess, 3, row - 1, icons::SIZE + w + 8);
        icons::draw_head(&mut ctx.tess, HeadIcon::Speaking, 4, row);
        crate::gui::draw_string(ctx, name, 4 + icons::SIZE + 3, row + 1, 0xFFFFFF);
    }
}

/// Members of the group shown in the HUD list at most.
const GROUP_ROWS: usize = 8;

/// The group list at the top right (V4): a header line with the group's name and kind, then each member, a green speaker beside the one who talks.
fn draw_group(ctx: &mut Ctx, width: i32, name: &str, kind: mc_voice::control::GroupKind, rows: &[(String, bool)]) {
    let header = group_header(name, kind);
    let hw = ctx.font.width(&header);
    let x = width - 4 - hw;
    icons::strip(&mut ctx.tess, x - 2, 3, hw + 4);
    crate::gui::draw_string(ctx, &header, x, 4, 0xFFFFFF);
    for (i, (member, talking)) in rows.iter().take(GROUP_ROWS).enumerate() {
        let y = 4 + (icons::SIZE + 2) * (i as i32 + 1);
        let w = icons::SIZE + 3 + ctx.font.width(member);
        let x0 = width - 4 - w;
        icons::strip(&mut ctx.tess, x0 - 2, y - 1, w + 4);
        if *talking {
            icons::draw_head(&mut ctx.tess, HeadIcon::Speaking, x0, y);
        }
        crate::gui::draw_string(ctx, member, x0 + icons::SIZE + 3, y + 1, 0xFFFFFF);
    }
    if rows.len() > GROUP_ROWS {
        let y = 4 + (icons::SIZE + 2) * (GROUP_ROWS as i32 + 1);
        let more = format!("+{} more", rows.len() - GROUP_ROWS);
        let w = ctx.font.width(&more);
        crate::gui::draw_string(ctx, &more, width - 4 - w, y + 1, 0xAAAAAA);
    }
}

/// The header of the group list: the name and, for an isolated group, a note.
pub fn group_header(name: &str, kind: mc_voice::control::GroupKind) -> String {
    match kind {
        mc_voice::control::GroupKind::Normal => format!("Group: {name}"),
        mc_voice::control::GroupKind::Isolated => format!("Group: {name} (isolated)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CLI-CPU-SMALL: a frame between two syncs does not build the game's view; a due one builds it once and gets the same value as before.
    #[test]
    fn the_world_view_is_built_only_when_the_sync_is_due() {
        let built = std::cell::Cell::new(0);
        let view = || {
            built.set(built.get() + 1);
            Some(WorldView { places: Default::default(), roster: vec!["a".into()], server: "h:1".into() })
        };
        assert!(view_when_due(false, view).is_none());
        assert_eq!(built.get(), 0, "not due: nothing built");
        let v = view_when_due(true, view).expect("due").expect("a view");
        assert_eq!(built.get(), 1);
        assert_eq!((v.roster, v.server), (vec!["a".to_string()], "h:1".to_string()));
        assert!(!sync_due(Some((std::time::Duration::ZERO, true)), true), "(the gate itself is unchanged)");
    }

    /// Voice audit 2026-11-11 (1): the Mic Test plays the voice back to its owner and sends nothing to the server.
    #[test]
    fn the_mic_test_stays_local_and_speech_goes_to_the_server() {
        assert_eq!(engine::mic_frame_goes(true), (true, false));
        assert_eq!(engine::mic_frame_goes(false), (false, true));
    }

    /// Voice audit (1): a letter typed into the group name or password field is not a push-to-talk press; (2 of the rules of use): nothing changes without it.
    #[test]
    fn the_talk_keys_need_no_screen_or_the_mic_test_and_never_work_while_typing() {
        assert!(keys_usable(true, false, false) && keys_usable(false, true, false));
        assert!(!keys_usable(false, false, false), "a screen is open and there is no mic test");
        assert!(!keys_usable(true, false, true) && !keys_usable(false, true, true), "a text field takes the typing");
    }

    /// Voice audit (2): releasing the keys with no engine running does nothing (it must not panic on the title screen).
    #[test]
    fn releasing_the_keys_without_an_engine_is_harmless() {
        release_keys();
    }

    fn words<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
    }

    #[test]
    fn the_sync_follows_real_time_not_frames() {
        use std::time::Duration;
        let ms = Duration::from_millis;
        assert!(sync_due(None, true));
        // 800 fps: frames 1 ms apart do no sync
        assert!(!sync_due(Some((ms(1), true)), true));
        assert!(!sync_due(Some((ms(49), true)), true));
        // 15 fps: every frame does
        assert!(sync_due(Some((ms(66), true)), true));
        assert!(sync_due(Some((ms(50), true)), true));
        // a screen opening or closing is not waited for
        assert!(sync_due(Some((ms(1), true)), false));
    }

    #[test]
    fn push_to_talk_and_whisper_open_the_gate_only_without_a_screen() {
        let held = |down: &'static [usize]| move |i: usize| down.contains(&i);
        assert_eq!(ptt_from(held(&[KEY_INDEX]), true), (true, false));
        assert_eq!(ptt_from(held(&[KEY_INDEX]), false), (false, false));
        assert_eq!(ptt_from(held(&[WHISPER_KEY_INDEX]), true), (true, true));
        assert_eq!(ptt_from(held(&[KEY_INDEX, WHISPER_KEY_INDEX]), true), (true, true));
        assert_eq!(ptt_from(held(&[]), true), (false, false));
    }

    #[test]
    fn the_defaults_are_the_registrys_push_to_talk_on_default_microphone_24_kbit() {
        let s = Settings::from_words(&|_| None);
        assert_eq!(
            s,
            Settings {
                enabled: true,
                mode: Mode::PushToTalk,
                device: mic::DeviceSel::Default,
                activation_db: -50.0,
                gain: 1.0,
                denoise: false,
                agc: false,
                bitrate: 24_000,
                mic_test: false,
                icons: true,
                hud: true
            }
        );
    }

    #[test]
    fn words_are_read_and_nonsense_falls_back_to_the_default() {
        let s = Settings::from_words(&words(&[
            ("voice_mode", "activation"),
            ("voice_mic_device", "3"),
            ("voice_activation_db", "-30"),
            ("voice_mic_gain", "250"),
            ("voice_denoise", "off"),
            ("voice_agc", "on"),
            ("voice_bitrate", "48"),
            ("voice_mic_test", "on"),
            ("voice_icons", "off"),
        ]));
        assert_eq!((s.mode, s.device, s.activation_db, s.gain), (Mode::Activation, mic::DeviceSel::Index(3), -30.0, 2.5));
        assert!(!s.denoise && s.agc && s.mic_test && !s.icons && s.hud);
        assert_eq!(s.bitrate, 48_000);
        let s = Settings::from_words(&words(&[("voice_mode", "shouting"), ("voice_mic_device", "99"), ("voice_activation_db", "loud"), ("voice_bitrate", "1000"), ("voice_mic_gain", "401")]));
        assert_eq!((s.mode, s.device, s.activation_db, s.bitrate, s.gain), (Mode::PushToTalk, mic::DeviceSel::Default, -50.0, 24_000, 1.0));
    }

    #[test]
    fn a_saved_name_wins_for_its_own_word_only() {
        use mic::DeviceSel::*;
        let saved = ("3".to_string(), "USB Headset".to_string());
        assert_eq!(device_for("3", Some(&saved)), Named("USB Headset".into()));
        // the word was changed by hand or by the launcher: the position it says
        assert_eq!(device_for("2", Some(&saved)), Index(2));
        assert_eq!(device_for("3", None), Index(3));
        assert_eq!(device_for("default", Some(&saved)), Default);
    }

    #[test]
    fn the_capture_config_carries_the_settings() {
        let s = Settings::from_words(&words(&[("voice_mode", "activation"), ("voice_activation_db", "-42"), ("voice_mic_gain", "50")]));
        let c = s.capture_config(44_100);
        assert_eq!((c.device_rate, c.gain, c.bitrate), (44_100, 0.5, 24_000));
        assert_eq!((c.gate.mode, c.gate.activation_db), (Mode::Activation, -42.0));
    }

    #[test]
    fn every_key_of_the_module_is_a_registry_row_of_the_voice_page() {
        for k in KEYS {
            let row = mc_settings::setting(k).unwrap_or_else(|| panic!("{k}"));
            assert_eq!(row.page, mc_settings::PageId::VoiceChat, "{k}");
        }
        assert_eq!(KEYS.len(), mc_settings::SETTINGS.iter().filter(|s| s.page == mc_settings::PageId::VoiceChat).count());
    }

    #[test]
    fn the_microphone_label_is_default_for_an_unknown_word() {
        assert_eq!(mic_label(None), "Default");
        assert_eq!(mic_label(Some("default")), "Default");
    }

    #[test]
    fn the_whisper_and_screen_keys_have_no_default_and_clash_with_nothing() {
        let dir = std::env::temp_dir().join(format!("mcr-voice-keys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let o = crate::options::GameOptions::new(&dir);
        assert_eq!((o.keys[WHISPER_KEY_INDEX].name, o.keys[WHISPER_KEY_INDEX].code), (WHISPER_KEY_NAME, NO_KEY));
        assert_eq!((o.keys[SCREEN_KEY_INDEX].name, o.keys[SCREEN_KEY_INDEX].code), (SCREEN_KEY_NAME, NO_KEY));
        assert_eq!((WHISPER_KEY_INDEX, SCREEN_KEY_INDEX), (KEY_INDEX + 1, KEY_INDEX + 2));
        assert_eq!(crate::inv_sort::KEY_INDEX, SCREEN_KEY_INDEX + 1);
        // every default that is bound is unique (the unbound keys share the code 0, which is no key)
        let bound: Vec<(&str, i32)> = o.keys.iter().filter(|k| k.code != NO_KEY).map(|k| (k.name, k.code)).collect();
        for (i, a) in bound.iter().enumerate() {
            for b in &bound[i + 1..] {
                assert_ne!(a.1, b.1, "{} and {} are both key {}", a.0, b.0, a.1);
            }
        }
        // (three keys are unbound by default: the whisper key, the voice screen key and the ragdoll key)
        assert_eq!(bound.len(), o.keys.len() - 3);
        assert!(unbindable(WHISPER_KEY_NAME) && unbindable(SCREEN_KEY_NAME) && !unbindable(KEY_NAME) && !unbindable("key.jump"));
        assert_eq!(key_text(NO_KEY, "null".into()), "None");
        assert_eq!(key_text(47, "V".into()), "V");
        // a stored binding is read back, an unbound one stays unbound
        std::fs::write(dir.join("options.txt"), "key_key.voicewhisper:48\n").unwrap();
        let o = crate::options::GameOptions::new(&dir);
        assert_eq!(o.keys[WHISPER_KEY_INDEX].code, 48);
        assert_eq!(o.keys[SCREEN_KEY_INDEX].code, NO_KEY);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_group_header_names_the_kind() {
        use mc_voice::control::GroupKind;
        assert_eq!(group_header("Miners", GroupKind::Normal), "Group: Miners");
        assert_eq!(group_header("Miners", GroupKind::Isolated), "Group: Miners (isolated)");
    }

    #[test]
    fn the_push_to_talk_key_is_v_and_the_eighteenth_binding() {
        let dir = std::env::temp_dir().join(format!("mcr-voice-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let o = crate::options::GameOptions::new(&dir);
        assert_eq!((o.keys[KEY_INDEX].name, o.keys[KEY_INDEX].code), (KEY_NAME, 47));
        assert_eq!(KEY_INDEX, crate::orbit_cam::KEY_INDEX + 1);
    }
}
