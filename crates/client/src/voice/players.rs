//! What the listener decided about other players' voices (VOICE V3): a volume of 0 to 200 % and a mute for each player name, per server, in
//! `voice-players.json` of the game directory. The listener's own choices never leave the client (a mute is not visible to the muted): the voice engine
//! applies them where it hands a speaker's voice to the mixer. Only a deviation is stored (100 % and not muted is the absence of an entry), names are
//! compared without regard to case (a Minecraft name is unique that way), and a file that is not ours (or is damaged) is read as empty and replaced at the
//! next change.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

pub const FILE_NAME: &str = "voice-players.json";
/// The most a player's voice can be turned up to (percent), and the step of the slider.
pub const MAX_VOLUME: u32 = 200;
pub const VOLUME_STEP: u32 = 5;
const FORMAT: u32 = 1;

/// One player's voice as this listener hears it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pref {
    /// Percent, 0 to [`MAX_VOLUME`].
    pub volume: u32,
    pub muted: bool,
}

impl Default for Pref {
    fn default() -> Pref {
        Pref { volume: 100, muted: false }
    }
}

impl Pref {
    /// The gain the mixer stream of this player's voice gets from the base gain (`Voice category x Master`): muted is silent.
    pub fn gain(self, base: f32) -> f32 {
        if self.muted {
            0.0
        } else {
            base * self.volume.min(MAX_VOLUME) as f32 / 100.0
        }
    }

    /// The text of the volume button's label: `Volume: 150%`, `Volume: 0%`.
    pub fn volume_text(self) -> String {
        format!("{}%", self.volume)
    }
}

/// The choices of all servers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prefs {
    /// server key -> lower-case player name -> choice (deviations only).
    servers: BTreeMap<String, BTreeMap<String, Pref>>,
}

impl Prefs {
    pub fn get(&self, server: &str, name: &str) -> Pref {
        self.servers.get(server).and_then(|m| m.get(&name.to_ascii_lowercase())).copied().unwrap_or_default()
    }

    /// Stores the choice for a player; the default choice removes the entry (and the server's table when it is the last).
    pub fn set(&mut self, server: &str, name: &str, pref: Pref) {
        let pref = Pref { volume: pref.volume.min(MAX_VOLUME), ..pref };
        let key = name.to_ascii_lowercase();
        if pref == Pref::default() {
            if let Some(m) = self.servers.get_mut(server) {
                m.remove(&key);
                if m.is_empty() {
                    self.servers.remove(server);
                }
            }
        } else {
            self.servers.entry(server.to_string()).or_default().insert(key, pref);
        }
    }

    /// The table of one server (lower-case name -> choice), for the voice engine.
    pub fn for_server(&self, server: &str) -> HashMap<String, Pref> {
        self.servers.get(server).map(|m| m.iter().map(|(k, v)| (k.clone(), *v)).collect()).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        let servers: serde_json::Map<String, serde_json::Value> = self
            .servers
            .iter()
            .map(|(server, players)| {
                let players: serde_json::Map<String, serde_json::Value> =
                    players.iter().map(|(name, p)| (name.clone(), serde_json::json!({ "volume": p.volume, "muted": p.muted }))).collect();
                (server.clone(), serde_json::Value::Object(players))
            })
            .collect();
        serde_json::to_string_pretty(&serde_json::json!({ "format": FORMAT, "servers": servers })).unwrap_or_default() + "\n"
    }

    /// Reads a file's text: whatever is not understood is left out, a file of a newer format or no JSON at all is empty.
    pub fn from_json(text: &str) -> Prefs {
        let mut out = Prefs::default();
        let Ok(serde_json::Value::Object(root)) = serde_json::from_str::<serde_json::Value>(text) else { return out };
        if root.get("format").and_then(|f| f.as_u64()).is_none_or(|f| f as u32 > FORMAT) {
            return out;
        }
        let Some(serde_json::Value::Object(servers)) = root.get("servers") else { return out };
        for (server, players) in servers {
            let Some(players) = players.as_object() else { continue };
            for (name, p) in players {
                let volume = p.get("volume").and_then(|v| v.as_u64()).map_or(100, |v| v.min(MAX_VOLUME as u64) as u32);
                let muted = p.get("muted").and_then(|m| m.as_bool()).unwrap_or(false);
                out.set(server, name, Pref { volume, muted });
            }
        }
        out
    }

    /// COMPAT audit 1116 (9): whether a file's text is one this build must not overwrite: a newer `format`, or text that is no JSON object at all
    /// (an empty file is fine). `from_json` reads such a file as empty, and the next mute would have replaced it.
    pub fn is_foreign(text: &str) -> bool {
        if text.trim().is_empty() {
            return false;
        }
        match serde_json::from_str::<serde_json::Value>(text) {
            Ok(serde_json::Value::Object(root)) => root.get("format").and_then(|f| f.as_u64()).is_none_or(|f| f as u32 > FORMAT),
            _ => true,
        }
    }

    #[cfg(test)]
    pub fn load(path: &Path) -> Prefs {
        std::fs::read_to_string(path).map(|t| Prefs::from_json(&t)).unwrap_or_default()
    }

    /// Writes the file (through a temporary file and a rename, so a crash leaves the old one).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, self.to_json())?;
        std::fs::rename(&tmp, path)
    }
}

// ---- the process-wide table the screens and the engine share ------------------------------------------------------------------------------

struct Global {
    prefs: Prefs,
    path: Option<PathBuf>,
    /// The server of the game connection now (its address; empty: none).
    server: String,
    loaded: bool,
    /// The file on disk is of a newer format (or unreadable): the choices of this run stay in memory and the file is never written.
    keep_file: bool,
}

static GLOBAL: Mutex<Global> = Mutex::new(Global { prefs: Prefs { servers: BTreeMap::new() }, path: None, server: String::new(), loaded: false, keep_file: false });
/// Counts every change of the table or of the server, so the engine knows to take a new copy.
static GENERATION: AtomicU64 = AtomicU64::new(1);

pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// Reads the file once (the game directory is known from the first frame).
pub fn init(game_dir: &Path) {
    let mut g = GLOBAL.lock().unwrap();
    if !g.loaded {
        g.loaded = true;
        install(&mut g, game_dir.join(FILE_NAME));
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

fn install(g: &mut Global, path: PathBuf) {
    let text = std::fs::read_to_string(&path).ok();
    g.keep_file = text.as_deref().is_some_and(Prefs::is_foreign);
    if g.keep_file {
        eprintln!("[voice] {} is of a newer format or unreadable: it is left as it is", path.display());
    }
    g.prefs = text.map(|t| Prefs::from_json(&t)).unwrap_or_default();
    g.path = Some(path);
}

/// The server the choices apply to now (`""`: none).
pub fn set_server(server: &str) {
    let mut g = GLOBAL.lock().unwrap();
    if g.server != server {
        g.server = server.to_string();
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

/// The choice for a player on the current server.
pub fn get(name: &str) -> Pref {
    let g = GLOBAL.lock().unwrap();
    g.prefs.get(&g.server, name)
}

/// Changes the choice for a player on the current server and writes the file (a failure to write is printed and the choice still counts for this run).
pub fn update(name: &str, f: impl FnOnce(Pref) -> Pref) {
    update_in(&mut GLOBAL.lock().unwrap(), name, f);
}

fn update_in(g: &mut Global, name: &str, f: impl FnOnce(Pref) -> Pref) {
    let server = g.server.clone();
    let now = f(g.prefs.get(&server, name));
    g.prefs.set(&server, name, now);
    GENERATION.fetch_add(1, Ordering::Relaxed);
    if g.keep_file {
        return;
    }
    if let Some(path) = g.path.clone() {
        if let Err(e) = g.prefs.save(&path) {
            eprintln!("[voice] cannot write {}: {e}", path.display());
        }
    }
}

/// The table of the current server for the engine.
pub fn current_table() -> HashMap<String, Pref> {
    let g = GLOBAL.lock().unwrap();
    g.prefs.for_server(&g.server)
}

#[cfg(test)]
pub fn reset_for_test(path: Option<PathBuf>) {
    let mut g = GLOBAL.lock().unwrap();
    *g = Global { prefs: Prefs::default(), path, server: String::new(), loaded: true, keep_file: false };
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_without_an_entry_is_at_100_percent_and_not_muted() {
        let p = Prefs::default();
        assert_eq!(p.get("1.2.3.4", "Steve"), Pref { volume: 100, muted: false });
    }

    #[test]
    fn choices_are_per_server_and_per_name_ignoring_case() {
        let mut p = Prefs::default();
        p.set("a", "Steve", Pref { volume: 150, muted: false });
        p.set("b", "Steve", Pref { volume: 100, muted: true });
        assert_eq!(p.get("a", "STEVE").volume, 150);
        assert_eq!(p.get("a", "steve"), Pref { volume: 150, muted: false });
        assert!(p.get("b", "Steve").muted && p.get("b", "Steve").volume == 100);
        assert_eq!(p.get("c", "Steve"), Pref::default());
        assert_eq!(p.get("a", "Alex"), Pref::default());
    }

    #[test]
    fn the_default_choice_removes_the_entry_and_the_empty_server() {
        let mut p = Prefs::default();
        p.set("a", "Steve", Pref { volume: 0, muted: false });
        assert!(p.to_json().contains("steve"));
        p.set("a", "steve", Pref::default());
        assert_eq!(p, Prefs::default());
        assert!(!p.to_json().contains("steve") && !p.to_json().contains("\"a\""));
    }

    #[test]
    fn the_volume_is_capped_at_200() {
        let mut p = Prefs::default();
        p.set("a", "x", Pref { volume: 900, muted: false });
        assert_eq!(p.get("a", "x").volume, 200);
    }

    #[test]
    fn the_file_round_trips_and_survives_junk() {
        let mut p = Prefs::default();
        p.set("10.0.0.5", "Steve", Pref { volume: 35, muted: true });
        p.set("10.0.0.5", "Alex", Pref { volume: 200, muted: false });
        p.set("play.example.org", "Notch", Pref { volume: 100, muted: true });
        assert_eq!(Prefs::from_json(&p.to_json()), p);
        for junk in ["", "not json", "[]", "{}", "{\"format\":1}", "{\"format\":99,\"servers\":{\"a\":{\"x\":{\"muted\":true}}}}", "{\"format\":1,\"servers\":{\"a\":5}}"] {
            assert_eq!(Prefs::from_json(junk), Prefs::default(), "{junk:?}");
        }
        // odd entries are tolerated one by one
        let q = Prefs::from_json("{\"format\":1,\"servers\":{\"a\":{\"x\":{\"volume\":\"loud\",\"muted\":true},\"y\":7,\"z\":{\"volume\":5000}}}}");
        assert_eq!(q.get("a", "x"), Pref { volume: 100, muted: true });
        assert_eq!(q.get("a", "z").volume, 200);
    }

    #[test]
    fn the_global_table_persists_a_mute_across_a_restart() {
        // (one test: the table is a process-wide static)
        let dir = std::env::temp_dir().join(format!("mcr-voice-players-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(FILE_NAME);
        let _ = std::fs::remove_file(&file);
        reset_for_test(Some(file.clone()));
        set_server("10.0.0.5");
        let g0 = generation();
        assert!(!get("Steve").muted);
        update("Steve", |p| Pref { muted: true, ..p });
        update("Alex", |p| Pref { volume: 50, ..p });
        assert!(generation() > g0);
        assert!(get("steve").muted && get("Alex").volume == 50);
        // another server knows nothing of it
        set_server("10.0.0.6");
        assert_eq!(get("Steve"), Pref::default());
        assert!(current_table().is_empty());
        set_server("10.0.0.5");
        assert_eq!(current_table().len(), 2);
        // a restart: the table is read from the file again
        assert!(file.exists() && !dir.join("voice-players.json.tmp").exists());
        reset_for_test(Some(file.clone()));
        *GLOBAL.lock().unwrap() = Global { prefs: Prefs::load(&file), path: Some(file.clone()), server: "10.0.0.5".into(), loaded: true, keep_file: false };
        assert!(get("Steve").muted);
        assert_eq!(get("Alex"), Pref { volume: 50, muted: false });
        // un-muting removes the entry from the file
        update("Steve", |p| Pref { muted: false, ..p });
        update("Alex", |p| Pref { volume: 100, ..p });
        assert_eq!(Prefs::load(&file), Prefs::default());
        let _ = std::fs::remove_dir_all(&dir);
        reset_for_test(None);
    }

    #[test]
    fn a_file_of_a_newer_format_or_junk_is_foreign_and_an_empty_one_is_not() {
        assert!(Prefs::is_foreign("{\"format\":2,\"servers\":{}}"));
        assert!(Prefs::is_foreign("not json"));
        assert!(Prefs::is_foreign("[]"));
        assert!(Prefs::is_foreign("{}"));
        assert!(!Prefs::is_foreign(""));
        assert!(!Prefs::is_foreign(&Prefs::default().to_json()));
    }

    #[test]
    fn compat_a_a_newer_voice_file_is_not_overwritten_by_a_mute() {
        let dir = std::env::temp_dir().join(format!("mcr-voice-players-newer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(FILE_NAME);
        let newer = "{\"format\":2,\"servers\":{\"a\":{\"steve\":{\"muted\":true,\"pan\":3}}}}";
        std::fs::write(&file, newer).unwrap();
        let mut g = Global { prefs: Prefs::default(), path: None, server: "a".into(), loaded: true, keep_file: false };
        install(&mut g, file.clone());
        assert!(g.keep_file);
        // the choice counts in memory, the file is untouched
        update_in(&mut g, "Alex", |p| Pref { volume: 50, ..p });
        assert_eq!(g.prefs.get("a", "Alex").volume, 50);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), newer);
        // a file of this format is written as before
        std::fs::write(&file, Prefs::default().to_json()).unwrap();
        install(&mut g, file.clone());
        assert!(!g.keep_file);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_gain_scales_with_the_volume_and_a_mute_is_silent() {
        assert_eq!(Pref::default().gain(0.8), 0.8);
        assert_eq!(Pref { volume: 50, muted: false }.gain(0.8), 0.4);
        assert_eq!(Pref { volume: 200, muted: false }.gain(0.5), 1.0);
        assert_eq!(Pref { volume: 0, muted: false }.gain(1.0), 0.0);
        assert_eq!(Pref { volume: 200, muted: true }.gain(1.0), 0.0);
    }
}
