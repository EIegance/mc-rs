//! VOICE, the client side (`docs/extensions/voice/PLAN.md`; **not vanilla**, an extension): the microphone, the capture chain of `mc-voice` (resample,
//! gain, optional RNNoise, push-to-talk / voice activation, optional AGC, Opus), the receive chain (jitter buffer, decoder) and the streaming voices of the
//! sound mixer under the Voice volume category. V1 had the **mic test**, which loops your own voice through the pipeline; V2 adds the network: a server
//! that runs voice sends a `MCRS|Voice` Hello ([`net`]), the engine builds a `mc_voice::link::Link` (UDP with the automatic TCP fallback), sends the
//! microphone while the push-to-talk key (V) is held and plays the other players' voices at their places in the world.
//!
//! With `voice_enabled` off, or with nothing to do (no mic test and no session on the server), this module opens no microphone, starts no thread and
//! costs one settings lookup per frame. Nothing here records or stores audio.

mod engine;
mod mic;
pub mod net;

use crate::settings_store;
use crate::Ctx;
use mc_voice::capture::CaptureConfig;
use mc_voice::gate::{GateConfig, Mode};

/// The push-to-talk key in `GameOptions::keys` (the eighteenth binding, after the orbit camera key), its name in options.txt and the LWJGL code
/// of V. The orbit camera key (F4) and Inventory Sorting's Deposit key (G) moved away from V (user 2026-11-03): V is push-to-talk only.
pub const KEY_INDEX: usize = 17;
pub const KEY_NAME: &str = "key.voice";
pub const DEFAULT_KEY: i32 = 47;

/// The registry keys of the voice settings that have no typed view: the store holds their words.
pub const KEYS: [&str; 10] =
    ["voice_enabled", "voice_mode", "voice_mic_device", "voice_activation_db", "voice_mic_gain", "voice_denoise", "voice_agc", "voice_bitrate", "voice_mic_test", "voice_lan"];

/// The voice settings now.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub enabled: bool,
    pub mode: Mode,
    /// `voice_mic_device`: 1 is the first device of the system's list; `None` the system default.
    pub device: Option<usize>,
    pub activation_db: f32,
    /// The microphone gain as a factor (100 % = 1).
    pub gain: f32,
    pub denoise: bool,
    pub agc: bool,
    pub bitrate: i32,
    pub mic_test: bool,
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
            device: word("voice_mic_device").parse::<usize>().ok().filter(|n| *n >= 1),
            activation_db: num("voice_activation_db"),
            gain: num("voice_mic_gain") / 100.0,
            denoise: on("voice_denoise"),
            agc: on("voice_agc"),
            bitrate: word("voice_bitrate").parse::<i32>().unwrap_or(24) * 1000,
            mic_test: on("voice_mic_test"),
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
    match w.and_then(|w| w.parse::<usize>().ok()) {
        Some(n) if n >= 1 => match mic::input_device_names().get(n - 1) {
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

/// The live state of the engine for the settings screens (V3 draws the meter from it): `(level in dBFS, the gate is open)`.
#[allow(dead_code)]
pub fn status() -> Option<(f32, bool)> {
    engine::HOST.lock().unwrap().as_ref().map(|e| (e.shared.level_db(), e.shared.talking()))
}

/// Once a frame from the main loop: starts the engine while the mic test is on (and `voice_enabled`), stops it when it is not, and hands it the
/// push-to-talk key and the settings. With the feature off this is one settings lookup.
pub fn frame(ctx: &Ctx, world: Option<std::collections::HashMap<i32, engine::Place>>, no_screen: bool) {
    static FIRST: std::sync::Once = std::sync::Once::new();
    FIRST.call_once(|| {
        // the mic test never survives a restart: a microphone must not open by itself
        settings_store::with(|s| {
            if s.effective("voice_mic_test", &|_| None).is_some_and(|w| w == "on") {
                s.set("voice_mic_test", None);
            }
        });
    });
    let s = Settings::current();
    // (the engine runs for the mic test, or while the server of the game connection has a voice session for this client)
    let want = s.enabled && (s.mic_test || net::has_session());
    let mut host = engine::HOST.lock().unwrap();
    if !want {
        if host.is_some() {
            *host = None;
        }
        return;
    }
    // (push-to-talk in the world needs no screen open, so typing a V in the chat does not talk; the mic test's screen is open on purpose)
    let key_down = ctx.keys_down.contains(&ctx.options.keys[KEY_INDEX].code) && (no_screen || s.mic_test);
    if host.is_none() {
        let mixer = crate::sound::with(|e| e.voice_mixer()).flatten();
        *host = Some(engine::Engine::start(s.clone(), mixer));
    }
    if let Some(e) = host.as_ref() {
        e.shared.set(s, key_down, crate::sound::with(|e| e.voice_gain()).unwrap_or(1.0));
        e.shared.set_places(world.unwrap_or_default());
    }
}

/// The speaking indicator (minimal): top left, a green line per player heard now and one for yourself while you transmit, and a note while the voice
/// runs over the game connection. Nothing is drawn when nobody talks and UDP works.
pub fn draw_indicator(ctx: &mut Ctx) {
    let lines: Vec<(String, i32)> = {
        let host = engine::HOST.lock().unwrap();
        let Some(e) = host.as_ref() else { return };
        let mut v = Vec::new();
        if e.shared.transmitting() {
            v.push(("\u{a7}a)) \u{a7}fYou".to_string(), -1));
        }
        for eid in e.shared.heard() {
            v.push((format!("\u{a7}a)) \u{a7}f{}", e.shared.name_of(eid).unwrap_or_else(|| "?".to_string())), -1));
        }
        if e.shared.transport().0 == 3 {
            v.push(("Voice: TCP fallback".to_string(), 0xAAAAAA));
        }
        v
    };
    for (i, (text, color)) in lines.iter().enumerate() {
        crate::gui::draw_string(ctx, text, 4, 4 + 10 * i as i32, *color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
    }

    #[test]
    fn the_defaults_are_the_registrys_push_to_talk_on_default_microphone_24_kbit() {
        let s = Settings::from_words(&|_| None);
        assert_eq!(
            s,
            Settings {
                enabled: true,
                mode: Mode::PushToTalk,
                device: None,
                activation_db: -50.0,
                gain: 1.0,
                denoise: false,
                agc: false,
                bitrate: 24_000,
                mic_test: false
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
        ]));
        assert_eq!((s.mode, s.device, s.activation_db, s.gain), (Mode::Activation, Some(3), -30.0, 2.5));
        assert!(!s.denoise && s.agc && s.mic_test);
        assert_eq!(s.bitrate, 48_000);
        let s = Settings::from_words(&words(&[("voice_mode", "shouting"), ("voice_mic_device", "99"), ("voice_activation_db", "loud"), ("voice_bitrate", "1000"), ("voice_mic_gain", "401")]));
        assert_eq!((s.mode, s.device, s.activation_db, s.bitrate, s.gain), (Mode::PushToTalk, None, -50.0, 24_000, 1.0));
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
    fn the_push_to_talk_key_is_v_and_the_eighteenth_binding() {
        let dir = std::env::temp_dir().join(format!("mcr-voice-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let o = crate::options::GameOptions::new(&dir);
        assert_eq!((o.keys[KEY_INDEX].name, o.keys[KEY_INDEX].code), (KEY_NAME, 47));
        assert_eq!(KEY_INDEX, crate::orbit_cam::KEY_INDEX + 1);
    }
}
