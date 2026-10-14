//! The sound system of the client (D177): `SoundEngine`, `Sounds` (the sound pools) and `Sound` of 1.6.4. The original used
//! paulscode's SoundSystem on OpenAL with jorbis; here the mixer of `sound_mixer.rs` plays the Ogg files of the user's own
//! game assets (`assets/virtual/legacy/{sound,records,music}`, which the launcher downloads; never committed).
//!
//! What is the same: the pools (`sound/mob/pig/say1.ogg` is the name `mob.pig.say`, trailing digits trimmed for sounds and
//! music, not for records; `getRandom` picks one of the variants), `play(id, x, y, z, volume, pitch)` (range 16, or 16 *
//! volume when louder than 1; volume capped at 1; times the sound slider), the GUI sounds (volume * 0.25, no position),
//! the listener (position and the look vector from `update`), delayed sounds, the background music timer
//! (`tickMusic`: the first delay is `nextInt(12000)`, then `12000 + nextInt(12000)` after each start, only while no music
//! or record plays and the music slider is not 0) and the jukebox (`playRecord`, volume 0.5 * the sound slider, range 64).
//! Not the same: the engine mixes in software (linear distance gain and a stereo pan instead of OpenAL's source model), a
//! background music track is chosen by a plain random draw, and looping entity sources (minecarts) are not ported.

use mc_jvm::JavaRandom;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What a voice is: sound effects share the 28 normal channels of paulscode, music and records are streams.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Sfx,
    Music,
    Record,
}

/// OpenAL's listener.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listener {
    pub pos: [f32; 3],
    pub at: [f32; 3],
    pub up: [f32; 3],
}

impl Default for Listener {
    fn default() -> Self {
        Self { pos: [0.0; 3], at: [0.0, 0.0, -1.0], up: [0.0, 1.0, 0.0] }
    }
}

/// A source to start: the file (relative to the assets root), pitch, gain (volume times the slider) and, for a positioned
/// source, its place and range.
#[derive(Clone, Debug)]
pub struct NewVoice {
    pub kind: Kind,
    pub file: String,
    pub pitch: f32,
    pub gain: f32,
    pub spatial: Option<([f32; 3], f32)>,
}

/// The sound card side.
pub trait Output: Send {
    fn play(&mut self, v: NewVoice);
    fn playing(&self, kind: Kind) -> bool;
    fn stop(&mut self, kind: Kind);
    fn set_gain(&mut self, kind: Kind, gain: f32);
    fn set_listener(&mut self, l: Listener);
    fn sfx_voices(&self) -> usize;
}

/// An output that plays nothing (no device, or a test): music counts as playing until stopped.
#[derive(Default)]
pub struct NullOutput {
    pub playing_kinds: Vec<Kind>,
    pub listener: Listener,
}

impl Output for NullOutput {
    fn play(&mut self, v: NewVoice) {
        if v.kind != Kind::Sfx && !self.playing_kinds.contains(&v.kind) {
            self.playing_kinds.push(v.kind);
        }
    }
    fn playing(&self, kind: Kind) -> bool {
        self.playing_kinds.contains(&kind)
    }
    fn stop(&mut self, kind: Kind) {
        self.playing_kinds.retain(|k| *k != kind);
    }
    fn set_gain(&mut self, _kind: Kind, _gain: f32) {}
    fn set_listener(&mut self, l: Listener) {
        self.listener = l;
    }
    fn sfx_voices(&self) -> usize {
        0
    }
}

/// `Sounds`: names to the files that variant them.
pub struct Sounds {
    map: BTreeMap<String, Vec<String>>,
    random: JavaRandom,
    trim_trailing_digits: bool,
}

impl Sounds {
    pub fn new(trim_trailing_digits: bool, seed: i64) -> Self {
        Self { map: BTreeMap::new(), random: JavaRandom::new(seed), trim_trailing_digits }
    }

    /// `Sounds.load(path)`: `path` is relative to the pool's directory, with its extension (`mob/pig/say1.ogg`); the
    /// stored `file` is where the engine finds it.
    pub fn load(&mut self, path: &str, file: String) {
        let Some(dot) = path.find('.') else { return };
        let mut name = path[..dot].to_string();
        if self.trim_trailing_digits {
            while name.chars().last().is_some_and(|c| c.is_ascii_digit()) {
                name.pop();
            }
        }
        self.map.entry(name.replace('/', ".")).or_default().push(file);
    }

    /// `getRandom(path)`.
    pub fn get_random(&self, name: &str) -> Option<&str> {
        let list = self.map.get(name)?;
        Some(&list[self.random.next_int_bounded(list.len() as i32) as usize])
    }

    /// `getRandom()`: a random name, then a random file of it.
    pub fn get_any(&self) -> Option<&str> {
        if self.map.is_empty() {
            return None;
        }
        let key = self.map.keys().nth(self.random.next_int_bounded(self.map.len() as i32) as usize)?;
        self.get_random(key)
    }

    #[cfg(test)]
    pub fn variants(&self, name: &str) -> usize {
        self.map.get(name).map_or(0, |l| l.len())
    }
}

/// One line of the sound log (`MC_SOUND_LOG=1` prints them; tests read them).
#[derive(Clone, Debug, PartialEq)]
pub struct Played {
    pub name: String,
    pub file: String,
    pub volume: f32,
    pub pitch: f32,
    pub pos: Option<[f32; 3]>,
}

struct Delayed {
    id: String,
    x: f32,
    y: f32,
    z: f32,
    volume: f32,
    pitch: f32,
    delay: i32,
}

pub struct SoundEngine {
    sounds: Sounds,
    records: Sounds,
    music: Sounds,
    out: Box<dyn Output>,
    random: JavaRandom,
    music_cooldown: i32,
    next_event_index: i32,
    delayed: Vec<Delayed>,
    pub sound_volume: f32,
    pub music_volume: f32,
    pub log: Vec<Played>,
    pub print_log: bool,
    /// The "Now playing: C418 - <disc>" text of a jukebox (`WorldRenderer.playRecordMusic` -> `GameGui.setRecordPlayingOverlay`), for
    /// the game to take and show.
    pub overlay: Option<String>,
}

/// `paulscode` clamps a source's pitch to this range.
fn clamp_pitch(p: f32) -> f32 {
    p.clamp(0.5, 2.0)
}

impl SoundEngine {
    /// Scans `root` (`assets/virtual/legacy`): the `sound`, `records` and `music` directories (`SoundEngine.load()`).
    pub fn scan(root: &Path, out: Box<dyn Output>, seed: i64) -> Self {
        let mut sounds = Sounds::new(true, seed);
        let mut records = Sounds::new(false, seed ^ 0x5DEECE66D);
        let mut music = Sounds::new(true, seed ^ 0x2545F491);
        for (dir, pool) in [("sound", &mut sounds), ("records", &mut records), ("music", &mut music)] {
            let mut files = Vec::new();
            collect_ogg(&root.join(dir), &mut files);
            files.sort();
            for f in files {
                let rel = f.strip_prefix(root.join(dir)).unwrap_or(&f).to_string_lossy().replace('\\', "/");
                let file = f.strip_prefix(root).unwrap_or(&f).to_string_lossy().replace('\\', "/");
                pool.load(&rel, file);
            }
        }
        let random = JavaRandom::new(seed.wrapping_mul(31));
        let music_cooldown = random.next_int_bounded(12000);
        Self {
            sounds,
            records,
            music,
            out,
            random,
            music_cooldown,
            next_event_index: 0,
            delayed: Vec::new(),
            sound_volume: 1.0,
            music_volume: 1.0,
            log: Vec::new(),
            print_log: false,
            overlay: None,
        }
    }

    fn record(&mut self, name: &str, file: &str, volume: f32, pitch: f32, pos: Option<[f32; 3]>) {
        if self.print_log {
            match pos {
                Some(p) => eprintln!("[sound] {name} -> {file} volume={volume:.3} pitch={pitch:.3} at ({:.2}, {:.2}, {:.2})", p[0], p[1], p[2]),
                None => eprintln!("[sound] {name} -> {file} volume={volume:.3} pitch={pitch:.3}"),
            }
        }
        if self.log.len() < 100_000 {
            self.log.push(Played { name: name.into(), file: file.into(), volume, pitch, pos });
        }
    }

    /// `volumeChanged()`: the music slider moved.
    pub fn volume_changed(&mut self) {
        if self.music_volume == 0.0 {
            self.out.stop(Kind::Music);
            self.out.stop(Kind::Record);
        } else {
            self.out.set_gain(Kind::Music, self.music_volume);
            self.out.set_gain(Kind::Record, self.music_volume);
        }
    }

    /// `tickMusic()`.
    pub fn tick_music(&mut self) {
        if self.music_volume != 0.0 && !self.out.playing(Kind::Music) && !self.out.playing(Kind::Record) {
            if self.music_cooldown > 0 {
                self.music_cooldown -= 1;
            } else if let Some(file) = self.music.get_any().map(str::to_string) {
                self.music_cooldown = self.random.next_int_bounded(12000) + 12000;
                self.record("music", &file, self.music_volume, 1.0, None);
                self.out.play(NewVoice { kind: Kind::Music, file, pitch: 1.0, gain: self.music_volume, spatial: None });
            }
        }
    }

    /// `update(listener, tickDelta)`: the listener from the interpolated position and angles of the player.
    pub fn update(&mut self, pos: (f64, f64, f64), yaw: f32, pitch: f32) {
        if self.sound_volume == 0.0 {
            return;
        }
        use mc_core::math_helper::{cos, sin};
        let rad = std::f32::consts::PI / 180.0;
        let c = cos(-yaw * rad - std::f32::consts::PI);
        let s = sin(-yaw * rad - std::f32::consts::PI);
        let at = [-s, -sin(-pitch * rad - std::f32::consts::PI), -c];
        self.out.set_listener(Listener { pos: [pos.0 as f32, pos.1 as f32, pos.2 as f32], at, up: [0.0, 1.0, 0.0] });
    }

    /// `play(id, x, y, z, volume, pitch)`: a sound at a place.
    pub fn play(&mut self, id: &str, x: f32, y: f32, z: f32, volume: f32, pitch: f32) {
        if self.sound_volume == 0.0 {
            return;
        }
        let Some(file) = self.sounds.get_random(id).map(str::to_string) else { return };
        if volume <= 0.0 {
            return;
        }
        self.next_event_index = (self.next_event_index + 1) % 256;
        let mut range = 16.0f32;
        if volume > 1.0 {
            range *= volume;
        }
        // paulscode drops a normal source when all 28 channels are busy; a priority one (volume > 1) replaces the oldest
        if self.out.sfx_voices() >= 28 && volume <= 1.0 {
            return;
        }
        let v = volume.min(1.0);
        let pitch = clamp_pitch(pitch);
        self.record(id, &file, v, pitch, Some([x, y, z]));
        self.out.play(NewVoice { kind: Kind::Sfx, file, pitch, gain: v * self.sound_volume, spatial: Some(([x, y, z], range)) });
    }

    /// `play(id, volume, pitch)`: a GUI sound, without a place, a quarter as loud.
    pub fn play_gui(&mut self, id: &str, volume: f32, pitch: f32) {
        if self.sound_volume == 0.0 {
            return;
        }
        let Some(file) = self.sounds.get_random(id).map(str::to_string) else { return };
        if volume <= 0.0 {
            return;
        }
        self.next_event_index = (self.next_event_index + 1) % 256;
        let v = volume.min(1.0) * 0.25;
        let pitch = clamp_pitch(pitch);
        self.record(id, &file, v, pitch, None);
        self.out.play(NewVoice { kind: Kind::Sfx, file, pitch, gain: v * self.sound_volume, spatial: None });
    }

    /// `playLater(...)`.
    #[allow(clippy::too_many_arguments)]
    pub fn play_later(&mut self, id: &str, x: f32, y: f32, z: f32, volume: f32, pitch: f32, delay: i32) {
        self.delayed.push(Delayed { id: id.into(), x, y, z, volume, pitch, delay });
    }

    /// `tickDelayedEvents()`.
    pub fn tick_delayed(&mut self) {
        let mut due = Vec::new();
        self.delayed.retain_mut(|d| {
            d.delay -= 1;
            if d.delay <= 0 {
                due.push((d.id.clone(), d.x, d.y, d.z, d.volume, d.pitch));
                false
            } else {
                true
            }
        });
        for (id, x, y, z, v, p) in due {
            self.play(&id, x, y, z, v, p);
        }
    }

    /// `ClientWorld.playSound(x, y, z, name, volume, pitch, ignoreDistance)`: only what is within hearing distance of the
    /// camera is played; thunder (`ignore_distance`) arrives after the time sound takes to travel.
    #[allow(clippy::too_many_arguments)]
    pub fn client_play(&mut self, camera: (f64, f64, f64), x: f64, y: f64, z: f64, name: &str, volume: f32, pitch: f32, ignore_distance: bool) {
        let mut range = 16.0f32;
        if volume > 1.0 {
            range *= volume;
        }
        let (dx, dy, dz) = (camera.0 - x, camera.1 - y, camera.2 - z);
        let d2 = dx * dx + dy * dy + dz * dz;
        if d2 < (range * range) as f64 {
            if ignore_distance && d2 > 100.0 {
                let t = d2.sqrt() / 40.0;
                self.play_later(name, x as f32, y as f32, z as f32, volume, pitch, (t * 20.0).round() as i32);
            } else {
                self.play(name, x as f32, y as f32, z as f32, volume, pitch);
            }
        }
    }

    /// `playRecord(id, x, y, z)`: a jukebox (`None` stops it).
    pub fn play_record(&mut self, id: Option<&str>, x: f32, y: f32, z: f32) {
        if self.sound_volume == 0.0 && id.is_some() {
            return;
        }
        if self.out.playing(Kind::Record) {
            self.out.stop(Kind::Record);
        }
        if let Some(id) = id {
            if let Some(file) = self.records.get_random(id).map(str::to_string) {
                if self.out.playing(Kind::Music) {
                    self.out.stop(Kind::Music);
                }
                let gain = 0.5 * self.sound_volume;
                self.record(id, &file, gain, 1.0, Some([x, y, z]));
                self.out.play(NewVoice { kind: Kind::Record, file, pitch: 1.0, gain, spatial: Some(([x, y, z], 64.0)) });
            }
        }
    }
}

fn collect_ogg(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_ogg(&p, out);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ogg")) {
            out.push(p);
        }
    }
}

/// Where the launcher keeps the 1.6.4 assets: `assets/virtual/legacy` beside the jar, in the game directory, or in the
/// official launcher's `.minecraft`; `MC_ASSETS` overrides.
pub fn find_assets(jar: &Path, game_dir: &Path) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("MC_ASSETS") {
        candidates.push(PathBuf::from(p));
    }
    if let Some(d) = jar.parent() {
        candidates.push(d.join("assets/virtual/legacy"));
    }
    candidates.push(game_dir.join("assets/virtual/legacy"));
    if let Ok(a) = std::env::var("APPDATA") {
        candidates.push(PathBuf::from(a).join(".minecraft/assets/virtual/legacy"));
    }
    candidates.into_iter().find(|c| c.join("sound").is_dir())
}

static ENGINE: Mutex<Option<SoundEngine>> = Mutex::new(None);

/// Starts the engine (once): the real output when a device opens, else a silent one that still logs.
pub fn init(jar: &Path, game_dir: &Path, options: &crate::options::GameOptions) {
    if std::env::var("MC_SOUND").is_ok_and(|v| v == "off") {
        return;
    }
    let Some(root) = find_assets(jar, game_dir) else {
        eprintln!("sound: no assets/virtual/legacy/sound found; the game is silent");
        return;
    };
    let silent = std::env::var("MC_SOUND").is_ok_and(|v| v == "null");
    let out: Box<dyn Output> = if silent {
        Box::new(NullOutput::default())
    } else {
        match crate::sound_mixer::MixerOutput::open(&root) {
            Ok(o) => Box::new(o),
            Err(e) => {
                eprintln!("sound: {e}; the game is silent");
                Box::new(NullOutput::default())
            }
        }
    };
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i64);
    let mut e = SoundEngine::scan(&root, out, seed);
    e.print_log = std::env::var("MC_SOUND_LOG").is_ok();
    e.sound_volume = options.sound;
    e.music_volume = options.music;
    *ENGINE.lock().unwrap() = Some(e);
}

/// Runs `f` on the engine, if there is one.
pub fn with<R>(f: impl FnOnce(&mut SoundEngine) -> R) -> Option<R> {
    ENGINE.lock().unwrap().as_mut().map(f)
}

/// The GUI click of a button (`soundEngine.play("random.click", 1.0F, 1.0F)`).
pub fn click() {
    with(|e| e.play_gui("random.click", 1.0, 1.0));
}

/// The sliders of the options (read each tick, as `GameOptions.set` calls `volumeChanged`).
pub fn set_volumes(sound: f32, music: f32) {
    with(|e| {
        e.sound_volume = sound;
        if e.music_volume != music {
            e.music_volume = music;
            e.volume_changed();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(files: &[&str]) -> PathBuf {
        let d = tempfile::tempdir().unwrap().keep();
        for f in files {
            let p = d.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        }
        d
    }

    fn engine(files: &[&str]) -> SoundEngine {
        SoundEngine::scan(&tree(files), Box::new(NullOutput::default()), 7)
    }

    #[test]
    fn names_trim_trailing_digits_and_use_dots() {
        let e = engine(&["sound/mob/pig/say1.ogg", "sound/mob/pig/say2.ogg", "sound/mob/pig/death.ogg", "sound/random/click.ogg", "records/13.ogg", "records/cat.ogg", "music/calm1.ogg", "music/hal2.ogg"]);
        assert_eq!(e.sounds.variants("mob.pig.say"), 2);
        assert_eq!(e.sounds.variants("mob.pig.death"), 1);
        assert_eq!(e.sounds.variants("random.click"), 1);
        // records keep their digits ("13"), music trims them
        assert_eq!(e.records.variants("13"), 1);
        assert_eq!(e.records.get_random("cat"), Some("records/cat.ogg"));
        assert_eq!(e.music.variants("calm"), 1);
        assert_eq!(e.music.variants("hal"), 1);
        assert_eq!(e.sounds.get_random("mob.pig.fly"), None);
        assert_eq!(e.sounds.get_random("random.click"), Some("sound/random/click.ogg"));
    }

    #[test]
    fn the_variant_pick_covers_all_variants() {
        let e = engine(&["sound/dig/stone1.ogg", "sound/dig/stone2.ogg", "sound/dig/stone3.ogg", "sound/dig/stone4.ogg"]);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..200 {
            seen.insert(e.sounds.get_random("dig.stone").unwrap().to_string());
        }
        assert_eq!(seen.len(), 4);
    }

    #[test]
    fn play_applies_the_volume_cap_range_and_slider() {
        let mut e = engine(&["sound/random/explode1.ogg"]);
        e.sound_volume = 0.5;
        e.play("random.explode", 1.0, 2.0, 3.0, 4.0, 1.0);
        let p = e.log.last().unwrap();
        assert_eq!(p.volume, 1.0, "volume above 1 is capped (and widens the range instead)");
        assert_eq!(p.pos, Some([1.0, 2.0, 3.0]));
        e.play("random.explode", 0.0, 0.0, 0.0, 0.0, 1.0);
        assert_eq!(e.log.len(), 1, "volume 0 plays nothing");
        e.play("random.nothing", 0.0, 0.0, 0.0, 1.0, 1.0);
        assert_eq!(e.log.len(), 1, "an unknown name plays nothing");
        e.sound_volume = 0.0;
        e.play("random.explode", 0.0, 0.0, 0.0, 1.0, 1.0);
        assert_eq!(e.log.len(), 1, "sound slider at 0: silent");
        e.sound_volume = 1.0;
        e.play("random.explode", 0.0, 0.0, 0.0, 1.0, 9.0);
        assert_eq!(e.log.last().unwrap().pitch, 2.0, "pitch is clamped to OpenAL's range");
    }

    #[test]
    fn gui_sounds_are_a_quarter_as_loud_and_unpositioned() {
        let mut e = engine(&["sound/random/click.ogg"]);
        e.play_gui("random.click", 1.0, 1.0);
        let p = e.log.last().unwrap();
        assert_eq!((p.volume, p.pos), (0.25, None));
    }

    #[test]
    fn client_play_only_within_16_blocks_times_volume() {
        let mut e = engine(&["sound/random/click.ogg", "sound/random/explode1.ogg"]);
        let cam = (0.0, 0.0, 0.0);
        e.client_play(cam, 15.0, 0.0, 0.0, "random.click", 1.0, 1.0, false);
        e.client_play(cam, 17.0, 0.0, 0.0, "random.click", 1.0, 1.0, false);
        assert_eq!(e.log.len(), 1);
        e.client_play(cam, 40.0, 0.0, 0.0, "random.explode", 4.0, 1.0, false);
        assert_eq!(e.log.len(), 2, "volume 4 is heard up to 64 blocks");
        // thunder: later, by distance (d / 40 s)
        e.client_play(cam, 30.0, 0.0, 0.0, "random.click", 10.0, 1.0, true);
        assert_eq!(e.log.len(), 2);
        for _ in 0..14 {
            e.tick_delayed();
        }
        assert_eq!(e.log.len(), 2);
        e.tick_delayed();
        assert_eq!(e.log.len(), 3, "30 blocks: round(30 / 40 * 20) = 15 ticks");
    }

    #[test]
    fn music_waits_its_random_delay_then_repeats_after_12000_to_24000_ticks() {
        let mut e = engine(&["music/calm1.ogg", "music/hal1.ogg"]);
        let first = e.music_cooldown;
        assert!((0..12000).contains(&first));
        for _ in 0..first {
            e.tick_music();
        }
        assert!(e.log.is_empty());
        e.tick_music();
        assert_eq!(e.log.len(), 1);
        assert!(e.log[0].name == "music" && (12000..24000).contains(&e.music_cooldown));
        // while it plays, no second track
        for _ in 0..30000 {
            e.tick_music();
        }
        assert_eq!(e.log.len(), 1);
        // slider 0 stops it, and nothing starts
        e.music_volume = 0.0;
        e.volume_changed();
        e.music_cooldown = 0;
        e.tick_music();
        assert_eq!(e.log.len(), 1);
    }

    #[test]
    fn a_record_plays_at_half_the_sound_slider_and_replaces_the_music() {
        let mut e = engine(&["records/cat.ogg", "music/calm1.ogg"]);
        e.sound_volume = 0.8;
        e.music_cooldown = 0;
        e.tick_music();
        e.play_record(Some("cat"), 1.0, 2.0, 3.0);
        let p = e.log.last().unwrap();
        assert_eq!((p.name.as_str(), p.volume), ("cat", 0.4));
        assert!(!e.out.playing(Kind::Music) && e.out.playing(Kind::Record));
        e.play_record(None, 0.0, 0.0, 0.0);
        assert!(!e.out.playing(Kind::Record));
    }
}
