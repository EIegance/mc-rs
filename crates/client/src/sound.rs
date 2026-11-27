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

use crate::sound_category::{category_of, Category, Mix};
use mc_jvm::JavaRandom;
pub use crate::record_table::RecKey;
use crate::record_table::RecordTable;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
#[cfg(not(test))]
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
    /// Where a stream starts, seconds into its file (0: the start; CUSTOM-ART: a player who arrives mid-song), counted from the moment `play` is called.
    pub start: f64,
    /// VOICE-CAP: a sound effect louder than 1.0 (an explosion, thunder, fireworks): these are capped at 28 of their own (see `play_inner`).
    pub priority: bool,
}

/// The sound card side.
pub trait Output: Send {
    fn play(&mut self, v: NewVoice);
    fn playing(&self, kind: Kind) -> bool;
    fn stop(&mut self, kind: Kind);
    fn set_gain(&mut self, kind: Kind, gain: f32);
    fn set_listener(&mut self, l: Listener);
    /// DIRECTIONAL-MUSIC: the record stream is positioned in 3D (panned by direction, a stereo record mixed down to mono) while `on`; off it plays as it
    /// always did. Takes effect on the voice that plays, without restarting it.
    fn set_directional_records(&mut self, _on: bool) {}
    /// JUKEBOX-MULTI: a record stream of its own for the jukebox `key` (the one that played there is replaced, the others go on). The defaults are the one
    /// vanilla record stream: a new record stops whatever plays.
    fn play_record_at(&mut self, _key: RecKey, v: NewVoice) {
        self.stop(Kind::Record);
        self.play(v);
    }
    /// JUKEBOX-MULTI: the record of jukebox `key` stops.
    fn stop_record_at(&mut self, _key: RecKey) {
        self.stop(Kind::Record);
    }
    /// JUKEBOX-MULTI: whether the record of jukebox `key` plays (or is being decoded).
    fn record_at_playing(&self, _key: RecKey) -> bool {
        self.playing(Kind::Record)
    }
    /// JUKEBOX-MULTI: the record of jukebox `key` is silent (not among the nearest) or sounds again; it goes on either way.
    fn mute_record_at(&mut self, _key: RecKey, _muted: bool) {}
    /// JUKEBOX-MULTI: the gain of the record of jukebox `key`.
    fn set_record_gain_at(&mut self, _key: RecKey, gain: f32) {
        self.set_gain(Kind::Record, gain);
    }
    fn sfx_voices(&self) -> usize;
    /// VOICE-CAP: the priority sound effects playing (or waiting for their file); the default is none.
    fn priority_voices(&self) -> usize {
        0
    }
    /// A looping source of an entity (`SoundEngine.play(id, entity, ...)`), named by the entity's network id.
    fn play_loop(&mut self, key: i32, v: NewVoice);
    fn loop_playing(&self, key: i32) -> bool;
    fn stop_loop(&mut self, key: i32);
    fn set_loop_gain(&mut self, key: i32, gain: f32);
    fn set_loop_pitch(&mut self, key: i32, pitch: f32);
    fn set_loop_position(&mut self, key: i32, pos: [f32; 3]);
    /// `SoundEngine.pause()` / `resume()`: every looping source holds still / goes on.
    fn pause_loops(&mut self, paused: bool);
    /// Slice M1 (`MC_MEMSTAT`): the bytes of decoded sound files held.
    fn cache_bytes(&self) -> usize {
        0
    }
    /// `SoundEngine.reload(resourceManager)`: `close()` (everything playing ends) and a new sound system; the files are
    /// then read through the resource packs `packs` (the topmost first: `assets/minecraft/<file>` of each, then the assets
    /// folder), so a pack's sound replaces the default one.
    fn reload(&mut self, _packs: Vec<PathBuf>) {}

    /// The folder of the backports' sound files (`vendor-private/backports`), for the names that start with [`BACKPORT_DIR`].
    fn set_backport_root(&mut self, _root: PathBuf) {}

    /// VOICE: the mixer the streaming voices play on (the real output only; the silent outputs have none).
    fn voice_mixer(&self) -> Option<std::sync::Arc<crate::sound_mixer::Mixer>> {
        None
    }
}

/// An output that plays nothing (no device, or a test): music counts as playing until stopped.
#[derive(Default)]
pub struct NullOutput {
    pub playing_kinds: Vec<Kind>,
    pub listener: Listener,
    /// The looping sources: key -> (gain, pitch, position).
    pub loops: BTreeMap<i32, (f32, f32, Option<[f32; 3]>)>,
    pub loops_paused: bool,
    /// DIRECTIONAL-MUSIC: the last [`Output::set_directional_records`].
    pub directional_records: bool,
    /// JUKEBOX-MULTI: the record streams of the jukeboxes: key -> (gain, muted).
    pub records: BTreeMap<RecKey, (f32, bool)>,
}

impl Output for NullOutput {
    fn reload(&mut self, _packs: Vec<PathBuf>) {
        self.playing_kinds.clear();
        self.loops.clear();
    }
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
        if kind == Kind::Record {
            self.records.clear();
        }
    }
    fn set_gain(&mut self, _kind: Kind, _gain: f32) {}
    fn set_listener(&mut self, l: Listener) {
        self.listener = l;
    }
    fn set_directional_records(&mut self, on: bool) {
        self.directional_records = on;
    }
    fn play_record_at(&mut self, key: RecKey, v: NewVoice) {
        self.records.insert(key, (v.gain, false));
        if !self.playing_kinds.contains(&Kind::Record) {
            self.playing_kinds.push(Kind::Record);
        }
    }
    fn stop_record_at(&mut self, key: RecKey) {
        self.records.remove(&key);
        if self.records.is_empty() {
            self.playing_kinds.retain(|k| *k != Kind::Record);
        }
    }
    fn record_at_playing(&self, key: RecKey) -> bool {
        self.records.contains_key(&key)
    }
    fn mute_record_at(&mut self, key: RecKey, muted: bool) {
        if let Some(r) = self.records.get_mut(&key) {
            r.1 = muted;
        }
    }
    fn set_record_gain_at(&mut self, key: RecKey, gain: f32) {
        if let Some(r) = self.records.get_mut(&key) {
            r.0 = gain;
        }
    }
    fn sfx_voices(&self) -> usize {
        0
    }
    fn play_loop(&mut self, key: i32, v: NewVoice) {
        self.loops.insert(key, (v.gain, v.pitch, v.spatial.map(|s| s.0)));
    }
    fn loop_playing(&self, key: i32) -> bool {
        self.loops.contains_key(&key)
    }
    fn stop_loop(&mut self, key: i32) {
        self.loops.remove(&key);
    }
    fn set_loop_gain(&mut self, key: i32, gain: f32) {
        if let Some(l) = self.loops.get_mut(&key) {
            l.0 = gain;
        }
    }
    fn set_loop_pitch(&mut self, key: i32, pitch: f32) {
        if let Some(l) = self.loops.get_mut(&key) {
            l.1 = pitch;
        }
    }
    fn set_loop_position(&mut self, key: i32, pos: [f32; 3]) {
        if let Some(l) = self.loops.get_mut(&key) {
            l.2 = Some(pos);
        }
    }
    fn pause_loops(&mut self, paused: bool) {
        self.loops_paused = paused;
    }
}

/// The start of the file name of a sound that lives in the backports' folder (BP-1): `backports/sound/bp/enderchest/open.ogg`. The assets folder never has
/// a path like it.
pub const BACKPORT_DIR: &str = "backports/";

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
    /// BP-1: the sound files of `vendor-private/backports/sound` (empty without them): `bp.enderchest.open` (the ender chest), `mob.witch.idle` / `.hurt` /
    /// `.death` (1.6.4 has no files for them). Files are named `backports/sound/...` ([`BACKPORT_DIR`]).
    backport: Sounds,
    records: Sounds,
    music: Sounds,
    out: Box<dyn Output>,
    random: JavaRandom,
    music_cooldown: i32,
    next_event_index: i32,
    delayed: Vec<Delayed>,
    pub sound_volume: f32,
    pub music_volume: f32,
    /// EXT-SND: the levels of the sound categories (all 100 % = vanilla).
    pub mix: Mix,
    pub log: Vec<Played>,
    pub print_log: bool,
    /// SNDAUDIT (`MC_SOUND_TRACE` / `MC_TRACE_P86`): every call that reaches the engine, before any filter, as one `[snd]` line on stderr (the
    /// original's `SoundLog.java` prints the same fields). `trace_tick` is the game tick (set by `Game::tick`), `in_net` is set while a packet's
    /// sound is being handled (`ClientNetworkHandler` in the original).
    pub trace_on: bool,
    pub trace_tick: i64,
    pub trace_bias: i32,
    pub in_net: bool,
    /// The "Now playing: C418 - <disc>" text of a jukebox (`WorldRenderer.playRecordMusic` -> `GameGui.setRecordPlayingOverlay`), for
    /// the game to take and show.
    pub overlay: Option<String>,
    /// `movingEvents`: the entities (network ids) that have a looping source.
    moving: std::collections::BTreeSet<i32>,
    /// The engine's tick count and when each loop started: paulscode starts a source on its own thread, so `playing(name)` is
    /// false until the next tick (see `entity_playing`).
    ticks: u64,
    loop_started: BTreeMap<i32, u64>,
    /// EXT-SND: the category of each looping source, for the volume it is given later.
    loop_cat: BTreeMap<i32, Category>,
    /// The `MinecartSoundInstance` of each minecart the client has, by network id.
    pub carts: BTreeMap<i32, MinecartSound>,
    /// CUSTOM-ART: the Custom Disc that plays (or would, if its level were not 0): kept so that it can start again, at its current position, when the level
    /// comes back.
    custom: Option<CustomRec>,
    /// LATHE-UI: the Disc Lathe's preview plays on the record stream.
    previewing: bool,
    /// DIRECTIONAL-MUSIC (`directional_music`, default off): the jukebox's record (vanilla or custom) is positioned in 3D. The place of the jukebox is in the
    /// record's voice (`spatial`) and the listener is updated every frame, so toggling it moves the sound without restarting the song.
    directional_music: bool,
    /// JUKEBOX-MULTI (`bp_jukebox_multi`, live, read each tick by the game): every jukebox has its own record stream and `recs` knows them; off, the one vanilla
    /// stream. A switch while a record plays stops it (the next disc starts in the new mode).
    multi: bool,
    recs: RecordTable,
}

/// The key of the Disc Lathe's preview among the record streams while [`SoundEngine::multi`] is on (no jukebox has this cell).
const PREVIEW_KEY: RecKey = (i32::MIN, i32::MIN, i32::MIN);

/// A Custom Disc in a jukebox, as the engine remembers it.
struct CustomRec {
    file: String,
    pos: [f32; 3],
    /// Seconds into the song when `since` was taken.
    start: f64,
    since: std::time::Instant,
    /// The song's length.
    seconds: f64,
}

impl CustomRec {
    /// Where in the song it is now; `None` once it is over.
    fn offset(&self) -> Option<f64> {
        let t = self.start + self.since.elapsed().as_secs_f64();
        (t < self.seconds + 1.0).then_some(t)
    }
}

/// `paulscode` clamps a source's pitch to this range.
fn clamp_pitch(p: f32) -> f32 {
    p.clamp(0.5, 2.0)
}

impl SoundEngine {
    /// VOICE: the mixer for streaming voices, and the gain of the Voice category (its slider times Master).
    pub fn voice_mixer(&self) -> Option<std::sync::Arc<crate::sound_mixer::Mixer>> {
        self.out.voice_mixer()
    }

    pub fn voice_gain(&self) -> f32 {
        self.mix.gain(Category::Voice)
    }

    /// Slice M1 (`MC_MEMSTAT`): the sizes of the engine's lists.
    pub fn mem_counts(&self) -> [usize; 6] {
        [self.delayed.len(), self.log.len(), self.moving.len(), self.loop_started.len(), self.carts.len(), self.out.cache_bytes() >> 20]
    }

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
            backport: Sounds::new(true, seed ^ 0x1B7C_0DE5),
            records,
            music,
            out,
            random,
            music_cooldown,
            next_event_index: 0,
            delayed: Vec::new(),
            sound_volume: 1.0,
            music_volume: 1.0,
            mix: Mix::default(),
            log: Vec::new(),
            print_log: false,
            trace_on: std::env::var_os("MC_SOUND_TRACE").is_some() || std::env::var_os("MC_TRACE_P86").is_some(),
            trace_tick: 0,
            trace_bias: 0,
            in_net: false,
            overlay: None,
            moving: Default::default(),
            ticks: 0,
            loop_started: BTreeMap::new(),
            loop_cat: BTreeMap::new(),
            carts: BTreeMap::new(),
            custom: None,
            previewing: false,
            directional_music: false,
            multi: false,
            recs: RecordTable::default(),
        }
    }

    /// BP-1: reads the backports' sound files (`<root>/sound/**.ogg`, the layout of `vendor-private/backports`) so the names they carry play. The files
    /// are read from `root` when played; a name without a file plays its 1.6.4 fallback (`mc_backports::assets::sound_fallback`) or nothing.
    pub fn add_backport_root(&mut self, root: &Path) {
        let mut files = Vec::new();
        collect_ogg(&root.join("sound"), &mut files);
        files.sort();
        for f in files {
            let rel = f.strip_prefix(root.join("sound")).unwrap_or(&f).to_string_lossy().replace('\\', "/");
            self.backport.load(&rel, format!("{BACKPORT_DIR}sound/{rel}"));
        }
        self.out.set_backport_root(root.to_path_buf());
    }

    /// BP-1: the file for a name 1.6.4's own sounds do not have. A `bp.*` name (the ender chest) is a backport's: its file, else the vanilla sound it falls
    /// back to; the witch's names play their backport files while `bp_witch_sounds` is on (`witch_on`, read only for those names).
    fn backport_file(&mut self, id: &str, witch_on: impl FnOnce() -> bool) -> Option<String> {
        if id.starts_with("bp.") {
            if let Some(f) = self.backport.get_random(id) {
                return Some(f.to_string());
            }
            let fallback = mc_backports::assets::sound_fallback(id)?;
            return self.sounds.get_random(fallback).map(str::to_string);
        }
        if id.starts_with("mob.witch.") && witch_on() {
            return self.backport.get_random(id).map(str::to_string);
        }
        None
    }

    /// SNDAUDIT: one `[snd]` line (see `trace_on`).
    #[allow(clippy::too_many_arguments)]
    fn trace(&self, kind: char, name: &str, pos: [f32; 3], volume: f32, pitch: f32, extra: &str) {
        if self.trace_on {
            eprintln!(
                "[snd] jt={} b={} k={kind} n={} name={name} x={:?} y={:?} z={:?} vol={volume:?} pitch={pitch:?}{extra}",
                self.trace_tick,
                self.trace_bias,
                self.in_net as i32,
                pos[0],
                pos[1],
                pos[2]
            );
        }
    }

    fn record(&mut self, name: &str, file: &str, volume: f32, pitch: f32, pos: Option<[f32; 3]>) {
        crate::flight::event("sound", format_args!("{name} -> {file} volume {volume:.3} pitch {pitch:.3} at {pos:?}"));
        if self.print_log {
            match pos {
                Some(p) => eprintln!("[sound] {name} -> {file} volume={volume:.3} pitch={pitch:.3} at ({:.2}, {:.2}, {:.2})", p[0], p[1], p[2]),
                None => eprintln!("[sound] {name} -> {file} volume={volume:.3} pitch={pitch:.3}"),
            }
        }
        // (SND-FIX S6: only the tests read the log; a release build does not keep it)
        if cfg!(test) && self.log.len() < 100_000 {
            self.log.push(Played { name: name.into(), file: file.into(), volume, pitch, pos });
        }
    }

    /// The gain of the background music: the Music slider times the Music and Master levels (EXT-SND; the slider alone at 100 %).
    fn music_gain(&self) -> f32 {
        self.music_volume * self.mix.gain(Category::Music)
    }

    /// DIRECTIONAL-MUSIC: turns the 3D position of the records on or off (read each tick by the game). A playing record changes at once, the song goes on.
    pub fn set_directional_music(&mut self, on: bool) {
        if self.directional_music != on {
            self.directional_music = on;
            self.out.set_directional_records(on);
        }
    }

    /// JUKEBOX-MULTI: turns the several record streams on or off (read each tick by the game). A change stops the record that plays: no mixed state.
    pub fn set_multi_records(&mut self, on: bool) {
        if self.multi != on {
            self.stop_all_records();
            self.multi = on;
        }
    }

    pub fn multi_records(&self) -> bool {
        self.multi
    }

    /// Every record stops (the world changed, or the mode did): the vanilla stream, a Custom Disc, the streams of the jukeboxes.
    pub fn stop_all_records(&mut self) {
        self.custom = None;
        self.previewing = false;
        self.recs.clear();
        if self.out.playing(Kind::Record) {
            self.out.stop(Kind::Record);
        }
    }

    /// JUKEBOX-MULTI: the cells of the jukeboxes whose record is known here (the game stops those whose chunk is gone).
    #[cfg(test)]
    pub fn record_keys(&self) -> Vec<RecKey> {
        self.recs.keys()
    }

    /// JUKEBOX-MULTI, each tick: the records whose jukebox's chunk went (`loaded` says whether the chunk of a cell is there) stop. Returns their cells.
    pub fn records_chunks(&mut self, loaded: impl Fn(RecKey) -> bool) -> Vec<RecKey> {
        let gone = self.recs.chunk_check(loaded);
        for k in &gone {
            self.out.stop_record_at(*k);
        }
        gone
    }

    /// JUKEBOX-MULTI: the record of one jukebox stops (its disc came out, the jukebox broke, its chunk went, the server said so).
    pub fn stop_record_at(&mut self, key: RecKey) {
        self.recs.remove(key);
        self.out.stop_record_at(key);
    }

    /// JUKEBOX-MULTI, each frame with the listener's place: the streams that ended leave the table, and the nearest [`crate::record_table::MAX_AUDIBLE`] sound.
    fn records_frame(&mut self, listener: [f32; 3]) {
        if self.recs.is_empty() {
            return;
        }
        let out = &self.out;
        self.recs.retain(|k| out.record_at_playing(k));
        for (key, muted) in self.recs.plan(listener, crate::record_table::MAX_AUDIBLE) {
            self.out.mute_record_at(key, muted);
        }
    }

    /// `volumeChanged()`: the music slider moved. The records get the slider's value too (paulscode's `streaming` source, a quirk of the
    /// original), times the Jukebox and Master levels.
    pub fn volume_changed(&mut self) {
        if self.multi {
            // (several records: each follows what the one record stream follows, quirk included)
            self.multi_levels(true);
            return;
        }
        if self.custom.is_some() {
            // a Custom Disc is a record of ours, not paulscode's `streaming` source: the Music slider moves the music only
            if self.music_volume == 0.0 {
                self.out.stop(Kind::Music);
            } else {
                let g = self.music_gain();
                self.out.set_gain(Kind::Music, g);
            }
            self.custom_refresh();
            return;
        }
        let record = self.music_volume * self.mix.gain(Category::Jukebox);
        if self.music_volume == 0.0 {
            self.out.stop(Kind::Music);
            self.out.stop(Kind::Record);
        } else {
            self.set_stream_gains(self.music_gain(), record);
        }
    }

    /// EXT-SND: a category level moved. The music follows its slider and levels, a playing record its own gain (half the Sound slider)
    /// times the Jukebox and Master levels; a stream whose level is 0 stops.
    pub fn mix_changed(&mut self) {
        if self.multi {
            self.multi_levels(false);
            return;
        }
        let music = self.music_gain();
        let record = 0.5 * self.sound_volume * self.mix.gain(Category::Jukebox);
        self.set_stream_gains(music, record);
        self.custom_refresh();
    }

    /// JUKEBOX-MULTI: a level moved. The music takes its slider and levels (0 stops it), and every jukebox's stream takes the gain the one record stream takes in
    /// the same case: after the Music slider moved (`volume_changed`, `music_slider`) a vanilla record gets the slider's value times the Jukebox and Master levels
    /// (vanilla's quirk), a Custom Disc half the Sound slider times those levels; after a category level or the Sound slider moved (`mix_changed`) both get half
    /// the Sound slider times them. A level of 0 is silence: the stream goes on silently (its place in the song is kept) instead of ending.
    fn multi_levels(&mut self, music_slider: bool) {
        let music = self.music_gain();
        if music == 0.0 {
            self.out.stop(Kind::Music);
        } else {
            self.out.set_gain(Kind::Music, music);
        }
        let jukebox = self.mix.gain(Category::Jukebox);
        let half = self.custom_gain();
        for key in self.recs.keys() {
            let custom = self.recs.get(key).is_some_and(|e| e.custom);
            let g = if music_slider && !custom { self.music_volume * jukebox } else { half };
            self.out.set_record_gain_at(key, g);
        }
        if self.previewing {
            self.out.set_record_gain_at(PREVIEW_KEY, half);
        }
    }

    /// The gain of a Custom Disc: half the Sound slider times the Jukebox and Master levels (never the Music slider).
    fn custom_gain(&self) -> f32 {
        0.5 * self.sound_volume * self.mix.gain(Category::Jukebox)
    }

    /// The Custom Disc follows its level: audible and not playing (it was stopped at 0, or its stream is gone) it starts again at its current position;
    /// playing, it takes the gain; at 0 it stops but is remembered; over, it is forgotten.
    pub fn custom_refresh(&mut self) {
        let Some(rec) = self.custom.as_ref() else { return };
        let gain = self.custom_gain();
        if gain == 0.0 {
            self.out.stop(Kind::Record);
            return;
        }
        if self.out.playing(Kind::Record) {
            self.out.set_gain(Kind::Record, gain);
            return;
        }
        let Some(at) = rec.offset() else {
            self.custom = None;
            return;
        };
        if self.out.playing(Kind::Music) {
            self.out.stop(Kind::Music);
        }
        let (file, pos) = (rec.file.clone(), rec.pos);
        self.out.play(NewVoice { kind: Kind::Record, file, pitch: 1.0, gain, spatial: Some((pos, 64.0)), start: at, priority: false });
    }

    /// Whether a Custom Disc is remembered (it plays, or waits for its level to come back).
    #[cfg(test)]
    pub fn custom_active(&self) -> bool {
        self.custom.is_some()
    }

    fn set_stream_gains(&mut self, music: f32, record: f32) {
        for (kind, gain) in [(Kind::Music, music), (Kind::Record, record)] {
            if gain == 0.0 {
                self.out.stop(kind);
            } else {
                self.out.set_gain(kind, gain);
            }
        }
    }

    /// `tickMusic()`.
    pub fn tick_music(&mut self) {
        let gain = self.music_gain();
        if gain != 0.0 && !self.out.playing(Kind::Music) && !self.out.playing(Kind::Record) {
            if self.music_cooldown > 0 {
                self.music_cooldown -= 1;
            } else if let Some(file) = self.music.get_any().map(str::to_string) {
                self.music_cooldown = self.random.next_int_bounded(12000) + 12000;
                self.record("music", &file, self.music_volume, 1.0, None);
                self.out.play(NewVoice { kind: Kind::Music, file, pitch: 1.0, gain, spatial: None, start: 0.0, priority: false });
            }
        }
    }

    /// `update(listener, tickDelta)`: the listener from the interpolated position and angles of the player.
    pub fn update(&mut self, pos: (f64, f64, f64), yaw: f32, pitch: f32) {
        use mc_core::math_helper::{cos, sin};
        let rad = std::f32::consts::PI / 180.0;
        let c = cos(-yaw * rad - std::f32::consts::PI);
        let s = sin(-yaw * rad - std::f32::consts::PI);
        let at = [-s, -sin(-pitch * rad - std::f32::consts::PI), -c];
        // (SND-FIX S2: the listener also moves at Sound 0: the voice chat is placed by it; no sound effect plays then, so nothing else changes)
        self.out.set_listener(Listener { pos: [pos.0 as f32, pos.1 as f32, pos.2 as f32], at, up: [0.0, 1.0, 0.0] });
        if self.sound_volume == 0.0 {
            return;
        }
        self.records_frame([pos.0 as f32, pos.1 as f32, pos.2 as f32]);
    }

    /// `play(id, x, y, z, volume, pitch)`: a sound at a place.
    pub fn play(&mut self, id: &str, x: f32, y: f32, z: f32, volume: f32, pitch: f32) {
        self.trace('P', id, [x, y, z], volume, pitch, "");
        self.play_inner(id, x, y, z, volume, pitch);
    }

    fn play_inner(&mut self, id: &str, x: f32, y: f32, z: f32, volume: f32, pitch: f32) {
        if self.sound_volume == 0.0 {
            return;
        }
        // (VOX-SND: a name the server tagged as a villager's sound plays as its plain name; the villager's slider joins the gain below)
        let tagged = id;
        let id = mc_core::villager_sound::split(id).1;
        let file = match self.sounds.get_random(id).map(str::to_string) {
            Some(f) => f,
            // (BP-1: a name 1.6.4 has no file for; nothing is drawn when there is none)
            None => match self.backport_file(id, crate::backport::witch_sounds) {
                Some(f) => f,
                None => return,
            },
        };
        if volume <= 0.0 {
            return;
        }
        // (EXT-SND: a category at 0 plays nothing, and does not take a channel)
        let cat = self.mix.sound_gain(tagged);
        if cat == 0.0 {
            return;
        }
        self.next_event_index = (self.next_event_index + 1) % 256;
        let mut range = 16.0f32;
        if volume > 1.0 {
            range *= volume;
        }
        // paulscode drops a normal source when all 28 channels are busy. A priority one (volume > 1: explosions, thunder, fireworks) is capped at
        // 28 priority sources of its own (VOICE-CAP, F4): a TNT chain of 4.0 voices no longer overruns the mixer; a normal one still counts all sources.
        let priority = volume > 1.0;
        if priority {
            if self.out.priority_voices() >= 28 {
                return;
            }
        } else if self.out.sfx_voices() >= 28 {
            return;
        }
        let v = volume.min(1.0);
        let pitch = clamp_pitch(pitch);
        self.record(id, &file, v, pitch, Some([x, y, z]));
        self.out.play(NewVoice { kind: Kind::Sfx, file, pitch, gain: v * self.sound_volume * cat, spatial: Some(([x, y, z], range)), start: 0.0, priority });
    }

    /// `play(id, volume, pitch)`: a GUI sound, without a place, a quarter as loud.
    pub fn play_gui(&mut self, id: &str, volume: f32, pitch: f32) {
        self.trace('G', id, [0.0; 3], volume, pitch, "");
        if self.sound_volume == 0.0 {
            return;
        }
        let Some(file) = self.sounds.get_random(id).map(str::to_string) else { return };
        if volume <= 0.0 {
            return;
        }
        // (EXT-SND: the click of a button has no category but Master; the other sounds played without a place keep theirs)
        let cat = if id == "random.click" { self.mix.gain(Category::Master) } else { self.mix.gain(category_of(id)) };
        if cat == 0.0 {
            return;
        }
        self.next_event_index = (self.next_event_index + 1) % 256;
        let v = volume.min(1.0) * 0.25;
        let pitch = clamp_pitch(pitch);
        self.record(id, &file, v, pitch, None);
        self.out.play(NewVoice { kind: Kind::Sfx, file, pitch, gain: v * self.sound_volume * cat, spatial: None, start: 0.0, priority: false });
    }

    /// One game tick passes (the sound thread of paulscode starts a queued source before the next one).
    pub fn advance_tick(&mut self) {
        self.ticks += 1;
    }

    /// `isPlaying(entity)`: the source "entity_<id>" plays. A source started in this very tick does not yet (paulscode runs its
    /// commands on a thread of its own: `MinecartSoundInstance` relies on it, it stops a source in the tick it started it).
    pub fn entity_playing(&self, key: i32) -> bool {
        self.out.loop_playing(key) && self.loop_started.get(&key).is_some_and(|t| *t < self.ticks)
    }

    /// `play(id, entity, volume, pitch, priority)`: a looping source that follows the entity (`None` id: only the stop of an
    /// older one). A source that is in `movingEvents` already is only moved.
    #[allow(clippy::too_many_arguments)]
    pub fn play_entity(&mut self, id: Option<&str>, key: i32, pos: [f32; 3], volume: f32, pitch: f32, priority: bool) {
        self.trace('E', id.unwrap_or("null"), pos, volume, pitch, &format!(" id={key} prio={priority}"));
        if self.sound_volume == 0.0 && id.is_some() {
            return;
        }
        if self.moving.contains(&key) {
            self.update_entity(key, pos);
            return;
        }
        if self.entity_playing(key) {
            self.out.stop_loop(key);
        }
        let Some(id) = id else { return };
        let Some(file) = self.sounds.get_random(id).map(str::to_string) else { return };
        if volume <= 0.0 {
            return;
        }
        let category = category_of(id);
        let cat = self.mix.gain(category);
        if cat == 0.0 {
            return;
        }
        let mut range = 16.0f32;
        if volume > 1.0 {
            range *= volume;
        }
        let volume = volume.min(1.0);
        let _ = priority;
        let pitch = clamp_pitch(pitch);
        self.record(id, &file, volume, pitch, Some(pos));
        self.out.play_loop(key, NewVoice { kind: Kind::Sfx, file, pitch, gain: volume * self.sound_volume * cat, spatial: Some((pos, range)), start: 0.0, priority: false });
        self.loop_cat.insert(key, category);
        self.loop_started.insert(key, self.ticks);
        self.moving.insert(key);
    }

    /// `updatePositionAndVelocity(listener, source)`: the source named after `key` moves to `pos` while it plays; one that has
    /// ended leaves `movingEvents`.
    pub fn update_entity(&mut self, key: i32, pos: [f32; 3]) {
        if self.moving.contains(&key) {
            if self.entity_playing(key) {
                self.out.set_loop_position(key, pos);
            } else if !self.out.loop_playing(key) {
                self.moving.remove(&key);
            }
        }
    }

    /// `stop(entity)`: only a source in `movingEvents` is touched.
    pub fn stop_entity(&mut self, key: i32) {
        if self.moving.remove(&key) && self.entity_playing(key) {
            self.out.stop_loop(key);
        }
        self.loop_cat.remove(&key);
        self.loop_started.remove(&key);
    }

    /// `setVolume(entity, volume)`: scaled by the sound slider; nothing while the slider is 0 or the source does not play.
    pub fn set_entity_volume(&mut self, key: i32, volume: f32) {
        if self.sound_volume != 0.0 && self.entity_playing(key) {
            let cat = self.loop_cat.get(&key).map_or(1.0, |c| self.mix.gain(*c));
            self.out.set_loop_gain(key, volume * self.sound_volume * cat);
        }
    }

    pub fn set_entity_pitch(&mut self, key: i32, pitch: f32) {
        if self.sound_volume != 0.0 && self.entity_playing(key) {
            self.out.set_loop_pitch(key, clamp_pitch(pitch));
        }
    }

    /// `SoundEngine.reload(resourceManager)`: `stop()`, `close()`, `start()`: the sounds stop, the lists of sound names stay (the
    /// folder is scanned once, in the constructor), and the files are read through `packs` from now on.
    pub fn reload(&mut self, packs: Vec<PathBuf>) {
        self.stop_loops();
        self.out.reload(packs);
        // (SND-FIX S9: a Custom Disc is not a pack file: it goes on from where it is, and the next song of the music waits for it as before)
        self.custom_refresh();
    }

    /// `SoundEngine.stop()`: every looping source ends (a world is left).
    pub fn stop_loops(&mut self) {
        for key in std::mem::take(&mut self.moving) {
            self.out.stop_loop(key);
        }
        self.loop_started.clear();
        self.loop_cat.clear();
        self.carts.clear();
    }

    /// `SoundEngine.pause()` / `resume()`.
    pub fn pause_loops(&mut self, paused: bool) {
        self.out.pause_loops(paused);
    }

    /// `playLater(...)`.
    #[allow(clippy::too_many_arguments)]
    pub fn play_later(&mut self, id: &str, x: f32, y: f32, z: f32, volume: f32, pitch: f32, delay: i32) {
        self.trace('L', id, [x, y, z], volume, pitch, &format!(" delay={delay}"));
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
            self.trace('D', &id, [x, y, z], v, p, "");
            self.play_inner(&id, x, y, z, v, p);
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

    /// CUSTOM-ART (A6): a Custom Disc in a jukebox, as `playRecord` plays a record (the one record stream, the gain of the Jukebox level, the falloff to
    /// 64 blocks, "Now playing: <title>"), from `file` (a verified file of the art cache, an absolute path) and `start` seconds into it (a player who arrives
    /// mid-song). [`SoundEngine::play_record`] with `None` stops it, as any record.
    #[allow(clippy::too_many_arguments)]
    pub fn play_custom_record(&mut self, file: &Path, x: f32, y: f32, z: f32, start: f64, seconds: f64, title: &str) {
        self.trace('R', "custom", [x, y, z], 0.0, 1.0, "");
        if self.multi {
            self.play_record_multi(None, Some((file, title)), x, y, z, start);
            return;
        }
        self.previewing = false;
        if self.out.playing(Kind::Record) {
            self.out.stop(Kind::Record);
        }
        let file = file.to_string_lossy().to_string();
        // (remembered even when silent now: the level may come back while the song goes on)
        self.custom = Some(CustomRec { file: file.clone(), pos: [x, y, z], start: start.max(0.0), since: std::time::Instant::now(), seconds });
        let gain = self.custom_gain();
        if gain == 0.0 {
            return;
        }
        if self.out.playing(Kind::Music) {
            self.out.stop(Kind::Music);
        }
        self.overlay = Some(format!("Now playing: {}", if title.is_empty() { "Custom Disc" } else { title }));
        self.record("custom_disc", &file, gain, 1.0, Some([x, y, z]));
        self.out.play(NewVoice { kind: Kind::Record, file, pitch: 1.0, gain, spatial: Some(([x, y, z], 64.0)), start: start.max(0.0), priority: false });
    }

    /// ART-MANAGE M2: "Now playing: <title>" for a Custom Disc that makes no sound (its file is removed or missing and the fallback is silence), or that plays a
    /// vanilla record in its place; the game takes the text like a jukebox's.
    pub fn now_playing_silent(&mut self, title: &str) {
        self.overlay = Some(format!("Now playing: {}", if title.is_empty() { "Custom Disc" } else { title }));
    }

    /// LATHE-UI: the Disc Lathe's preview of the chosen range, `file` an Ogg on disk: plays on the record stream (replacing a record), not positioned, at the gain
    /// of a Custom Disc (half the Sound slider times the Jukebox and Master levels). False when nothing plays (that gain is 0).
    pub fn play_preview(&mut self, file: &Path) -> bool {
        self.stop_preview();
        if self.multi {
            // (the jukeboxes' records go on beside the preview)
            let gain = self.custom_gain();
            if gain == 0.0 {
                return false;
            }
            if self.out.playing(Kind::Music) {
                self.out.stop(Kind::Music);
            }
            self.out.play_record_at(PREVIEW_KEY, NewVoice { kind: Kind::Record, file: file.to_string_lossy().to_string(), pitch: 1.0, gain, spatial: None, start: 0.0, priority: false });
            self.previewing = true;
            return true;
        }
        if self.out.playing(Kind::Record) {
            self.out.stop(Kind::Record);
        }
        // (a jukebox disc that was playing is replaced for good)
        self.custom = None;
        let gain = self.custom_gain();
        if gain == 0.0 {
            return false;
        }
        if self.out.playing(Kind::Music) {
            self.out.stop(Kind::Music);
        }
        self.out.play(NewVoice { kind: Kind::Record, file: file.to_string_lossy().to_string(), pitch: 1.0, gain, spatial: None, start: 0.0, priority: false });
        self.previewing = true;
        true
    }

    /// Stops the Disc Lathe's preview (no other record).
    pub fn stop_preview(&mut self) {
        if self.previewing {
            self.previewing = false;
            if self.multi {
                self.out.stop_record_at(PREVIEW_KEY);
            } else {
                self.out.stop(Kind::Record);
            }
        }
    }

    /// Whether the Disc Lathe's preview still plays.
    pub fn preview_playing(&self) -> bool {
        self.previewing && if self.multi { self.out.record_at_playing(PREVIEW_KEY) } else { self.out.playing(Kind::Record) }
    }

    /// `playRecord(id, x, y, z)`: a jukebox (`None` stops it).
    pub fn play_record(&mut self, id: Option<&str>, x: f32, y: f32, z: f32) {
        self.trace('R', id.unwrap_or("null"), [x, y, z], 0.0, 1.0, "");
        if self.multi {
            self.play_record_multi(id, None, x, y, z, 0.0);
            return;
        }
        self.custom = None;
        self.previewing = false;
        if self.sound_volume == 0.0 && id.is_some() {
            return;
        }
        if self.out.playing(Kind::Record) {
            self.out.stop(Kind::Record);
        }
        if let Some(id) = id {
            if let Some(file) = self.records.get_random(id).map(str::to_string) {
                let cat = self.mix.gain(Category::Jukebox);
                if cat == 0.0 {
                    return;
                }
                if self.out.playing(Kind::Music) {
                    self.out.stop(Kind::Music);
                }
                let gain = 0.5 * self.sound_volume * cat;
                self.record(id, &file, gain, 1.0, Some([x, y, z]));
                self.out.play(NewVoice { kind: Kind::Record, file, pitch: 1.0, gain, spatial: Some(([x, y, z], 64.0)), start: 0.0, priority: false });
            }
        }
    }

    /// JUKEBOX-MULTI: `playRecord` / a Custom Disc for the jukebox at (x, y, z) alone: whatever played there stops, the record starts as its own positional stream
    /// (the same voice as the one stream has: range 64, half the Sound slider times the Jukebox level, the falloff and, with Directional Music, the pan), and no
    /// other jukebox is touched. `id` None and no `custom`: the jukebox's record stops (an eject or a break; a jukebox that played nothing stops nothing).
    /// A Custom Disc is given as its file and title.
    fn play_record_multi(&mut self, id: Option<&str>, custom: Option<(&Path, &str)>, x: f32, y: f32, z: f32, start: f64) {
        let key: RecKey = (x.round() as i32, y.round() as i32, z.round() as i32);
        self.stop_record_at(key);
        if id.is_none() && custom.is_none() {
            return;
        }
        if self.sound_volume == 0.0 {
            return;
        }
        let gain = 0.5 * self.sound_volume * self.mix.gain(Category::Jukebox);
        if gain == 0.0 {
            return;
        }
        let (file, title, is_custom) = match (custom, id) {
            (Some((f, t)), _) => (f.to_string_lossy().to_string(), Some(t), true),
            (None, Some(id)) => match self.records.get_random(id).map(str::to_string) {
                Some(f) => (f, None, false),
                None => return,
            },
            (None, None) => return,
        };
        if self.out.playing(Kind::Music) {
            self.out.stop(Kind::Music);
        }
        if let Some(t) = title {
            // (the vanilla record's text was set by the world event)
            self.overlay = Some(format!("Now playing: {}", if t.is_empty() { "Custom Disc" } else { t }));
        }
        self.record(if is_custom { "custom_disc" } else { id.unwrap_or("") }, &file, gain, 1.0, Some([x, y, z]));
        self.out.play_record_at(key, NewVoice { kind: Kind::Record, file, pitch: 1.0, gain, spatial: Some(([x, y, z], 64.0)), start: start.max(0.0), priority: false });
        self.recs.insert(key, is_custom);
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

/// What `MinecartSoundInstance.tick` reads of its minecart and of the player.
#[derive(Clone, Copy, Debug)]
pub struct CartView {
    /// The minecart's network id ("entity_<id>") and its place.
    pub key: i32,
    pub pos: [f32; 3],
    pub velocity: (f64, f64),
    /// `minecart.removed`.
    pub removed: bool,
    /// `minecart.rider == player`.
    pub riding: bool,
    /// The player's network id and place (the "inside" source is the player's).
    pub player_key: i32,
    pub player_pos: [f32; 3],
}

/// `net.minecraft.client.sound.MinecartSoundInstance`: the rolling of a minecart, a looping source that follows it (louder and
/// higher with its speed; the pitch climbs 0.0025 a tick while it moves, from 0) and, for the rider, an "inside" one.
#[derive(Clone, Debug, Default)]
pub struct MinecartSound {
    riding: bool,
    removed: bool,
    moving: bool,
    stopped: bool,
    pitch: f32,
    volume_outside: f32,
    volume_inside: f32,
    velocity: f64,
}

impl MinecartSound {
    /// `tick()`: from `MinecartEntity.tick` (and `remove`, with `removed` set).
    pub fn tick(&mut self, e: &mut SoundEngine, c: &CartView) {
        let mut started = false;
        let was_riding = self.riding;
        let was_removed = self.removed;
        let was_moving = self.moving;
        let (outside0, pitch0, inside0) = (self.volume_outside, self.pitch, self.volume_inside);
        self.riding = c.riding;
        self.removed = c.removed;
        // (`MathHelper.sqrt(double)` gives a float)
        self.velocity = mc_core::math_helper::sqrt_d(c.velocity.0 * c.velocity.0 + c.velocity.1 * c.velocity.1) as f64;
        self.moving = self.velocity >= 0.01;
        if was_riding && !self.riding {
            e.stop_entity(c.player_key);
        }
        if self.removed || (!self.stopped && self.volume_outside == 0.0 && self.volume_inside == 0.0) {
            if !was_removed {
                e.stop_entity(c.key);
                if was_riding || self.riding {
                    e.stop_entity(c.player_key);
                }
            }
            self.stopped = true;
            if self.removed {
                return;
            }
        }
        if !e.entity_playing(c.key) && self.volume_outside > 0.0 {
            e.play_entity(Some("minecart.base"), c.key, c.pos, self.volume_outside, self.pitch, false);
            self.stopped = false;
            started = true;
        }
        if self.riding && !e.entity_playing(c.player_key) && self.volume_inside > 0.0 {
            e.play_entity(Some("minecart.inside"), c.player_key, c.player_pos, self.volume_inside, 1.0, true);
            self.stopped = false;
            started = true;
        }
        if self.moving {
            if self.pitch < 1.0 {
                self.pitch += 0.0025f32;
            }
            if self.pitch > 1.0 {
                self.pitch = 1.0;
            }
            let v = (self.velocity as f32).clamp(0.0, 4.0) / 4.0f32;
            self.volume_inside = 0.0f32 + v * 0.75f32;
            let v = (v * 2.0f32).clamp(0.0, 1.0);
            self.volume_outside = 0.0f32 + v * 0.7f32;
        } else if was_moving {
            self.volume_outside = 0.0;
            self.pitch = 0.0;
            self.volume_inside = 0.0;
        }
        if !self.stopped {
            if self.pitch != pitch0 {
                e.set_entity_pitch(c.key, self.pitch);
            }
            if self.volume_outside != outside0 {
                e.set_entity_volume(c.key, self.volume_outside);
            }
            if self.volume_inside != inside0 {
                e.set_entity_volume(c.player_key, self.volume_inside);
            }
        }
        if !started && (self.volume_outside > 0.0 || self.volume_inside > 0.0) {
            e.update_entity(c.key, c.pos);
            if self.riding {
                e.update_entity(c.player_key, c.pos);
            }
        } else {
            if e.entity_playing(c.key) {
                e.stop_entity(c.key);
            }
            if self.riding && e.entity_playing(c.player_key) {
                e.stop_entity(c.player_key);
            }
        }
    }
}

impl SoundEngine {
    /// One tick of the `MinecartSoundInstance` of every minecart in `carts`; the instance of one that is gone gets its
    /// `remove()` tick (`removed`) and is dropped.
    pub fn tick_carts(&mut self, carts: &[CartView], player_key: i32, player_pos: [f32; 3]) {
        let gone: Vec<i32> = self.carts.keys().copied().filter(|k| !carts.iter().any(|c| c.key == *k)).collect();
        for key in gone {
            let mut st = self.carts.remove(&key).unwrap_or_default();
            let view = CartView { key, pos: [0.0; 3], velocity: (0.0, 0.0), removed: true, riding: false, player_key, player_pos };
            st.tick(self, &view);
        }
        for c in carts {
            let mut st = self.carts.remove(&c.key).unwrap_or_default();
            st.tick(self, c);
            self.carts.insert(c.key, st);
        }
    }
}

#[cfg(not(test))]
static ENGINE: Mutex<Option<SoundEngine>> = Mutex::new(None);
// unit tests run in parallel threads: each gets an engine of its own
#[cfg(test)]
thread_local! {
    static ENGINE_TL: std::cell::RefCell<Option<SoundEngine>> = const { std::cell::RefCell::new(None) };
}

fn set_engine(e: SoundEngine) {
    #[cfg(not(test))]
    {
        *ENGINE.lock().unwrap() = Some(e);
    }
    #[cfg(test)]
    ENGINE_TL.with(|c| *c.borrow_mut() = Some(e));
}

/// Starts the engine (once): the real output when a device opens, else a silent one that still logs.
pub fn init(jar: &Path, game_dir: &Path, options: &crate::options::GameOptions) {
    if std::env::var("MC_SOUND").is_ok_and(|v| v == "off") {
        return;
    }
    // (SND-FIX S5: without the Mojang sound files the engine still runs over empty lists: voice chat, Custom Discs and the Lathe preview need none)
    let root = find_assets(jar, game_dir).unwrap_or_else(|| {
        eprintln!("sound: no assets/virtual/legacy/sound found; only voice chat and Custom Discs make sound");
        game_dir.join("assets/virtual/legacy")
    });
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
    // (BP-1: the Mojang files of the backports, when the folder is there)
    if let Some(bp) = crate::backport::find_root(jar, game_dir) {
        e.add_backport_root(&bp);
    }
    e.print_log = std::env::var("MC_SOUND_LOG").is_ok();
    e.sound_volume = options.sound;
    e.music_volume = options.music;
    e.mix = Mix::from_levels(&crate::gfx_options::sound_levels());
    set_engine(e);
}

/// Runs `f` on the engine, if there is one.
pub fn with<R>(f: impl FnOnce(&mut SoundEngine) -> R) -> Option<R> {
    #[cfg(not(test))]
    {
        ENGINE.lock().unwrap().as_mut().map(f)
    }
    #[cfg(test)]
    ENGINE_TL.with(|c| c.borrow_mut().as_mut().map(f))
}

/// [`with`] that does not wait: none when the engine is not there or its lock is taken (the flight recorder's report).
pub fn try_with<R>(f: impl FnOnce(&mut SoundEngine) -> R) -> Option<R> {
    #[cfg(not(test))]
    {
        match ENGINE.try_lock() {
            Ok(mut g) => g.as_mut().map(f),
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner().as_mut().map(f),
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }
    #[cfg(test)]
    ENGINE_TL.with(|c| c.borrow_mut().as_mut().map(f))
}

/// Test support: installs a silent engine that knows `random.click`, on this thread.
#[cfg(test)]
pub(crate) fn install_test_engine() {
    let d = tempfile::tempdir().unwrap().keep();
    let p = d.join("sound/random/click.ogg");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, b"x").unwrap();
    set_engine(SoundEngine::scan(&d, Box::new(NullOutput::default()), 1));
}

/// Test support: a silent engine over the legacy sound files `legacy` (`sound/<path>`) and the backports' files `backports` (`sound/<path>` below their
/// own root).
#[cfg(test)]
pub(crate) fn test_engine_with_backports(legacy: &[&str], backports: &[&str]) -> SoundEngine {
    let tmp = |files: &[&str]| {
        let d = tempfile::tempdir().unwrap().keep();
        for f in files {
            let p = d.join("sound").join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        }
        d
    };
    let (l, b) = (tmp(legacy), tmp(backports));
    let mut e = SoundEngine::scan(&l, Box::new(NullOutput::default()), 1);
    e.sound_volume = 1.0;
    e.add_backport_root(&b);
    e
}

/// Test support: installs a silent engine that knows the sound files `files` (`sound/<path>`, e.g. `step/grass1.ogg`), on this thread.
#[cfg(test)]
pub(crate) fn install_test_engine_with(files: &[&str]) {
    let d = tempfile::tempdir().unwrap().keep();
    for f in files {
        let p = d.join("sound").join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"x").unwrap();
    }
    let mut e = SoundEngine::scan(&d, Box::new(NullOutput::default()), 1);
    e.sound_volume = 1.0;
    set_engine(e);
}

/// Test support: the names played so far on this thread's engine, in order.
#[cfg(test)]
pub(crate) fn test_played_names() -> Vec<String> {
    with(|e| e.log.iter().map(|p| p.name.clone()).collect()).unwrap_or_default()
}

/// Test support: how many times `name` was played so far on this thread's engine.
#[cfg(test)]
pub(crate) fn test_played(name: &str) -> usize {
    with(|e| e.log.iter().filter(|p| p.name == name).count()).unwrap_or(0)
}

/// `SoundEngine.reload` after a resource reload: the packs the files are read through (the topmost first).
pub fn reload(packs: Vec<PathBuf>) {
    with(|e| e.reload(packs));
}

/// The GUI click of a button (`soundEngine.play("random.click", 1.0F, 1.0F)`).
pub fn click() {
    with(|e| e.play_gui("random.click", 1.0, 1.0));
}

/// `Minecraft.setWorld`: `soundEngine.playRecord(null, 0, 0, 0)` (a jukebox stops) and `soundEngine.stop()` (the looping sources).
pub fn world_changed() {
    with(|e| {
        if e.multi {
            e.stop_all_records();
        } else {
            e.play_record(None, 0.0, 0.0, 0.0);
        }
        e.stop_loops();
    });
}

/// Test support: installs a silent engine that has the music disc `records/cat.ogg`, on this thread.
#[cfg(test)]
pub(crate) fn install_test_engine_with_record() {
    let d = tempfile::tempdir().unwrap().keep();
    let p = d.join("records/cat.ogg");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, b"x").unwrap();
    let mut e = SoundEngine::scan(&d, Box::new(NullOutput::default()), 1);
    e.sound_volume = 1.0;
    set_engine(e);
}

/// Test support: whether a record plays on this thread's engine.
#[cfg(test)]
pub(crate) fn test_record_playing() -> bool {
    with(|e| e.out.playing(Kind::Record)).unwrap_or(false)
}

/// The sliders of the options (read each tick, as `GameOptions.set` calls `volumeChanged`) and the category levels (EXT-SND).
pub fn set_volumes(sound: f32, music: f32, mix: Mix) {
    with(|e| {
        // (the changes are read before the new values are stored: a moved Sound slider must reach a playing or stopped Custom Disc)
        let music_changed = e.music_volume != music;
        let mix_changed = e.mix != mix;
        let sound_changed = e.sound_volume != sound;
        e.sound_volume = sound;
        e.music_volume = music;
        e.mix = mix;
        if music_changed {
            e.volume_changed();
        } else if mix_changed {
            e.mix_changed();
        } else if sound_changed {
            e.custom_refresh();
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

    /// BP-1: the ender chest plays its own file when the backports have it, else the vanilla chest sound; a witch plays its files while the switch is on
    /// and stays silent without them; nothing else changes.
    #[test]
    fn the_backports_sounds_are_looked_up_with_a_vanilla_fallback() {
        let legacy = ["random/chestopen.ogg", "random/chestclosed.ogg", "mob/pig/say1.ogg"];
        let mut e = test_engine_with_backports(&legacy, &["bp/enderchest/open.ogg", "mob/witch/idle1.ogg", "mob/witch/idle2.ogg"]);
        let at = |e: &mut SoundEngine, id: &str| {
            let n = e.log.len();
            e.play(id, 0.0, 0.0, 0.0, 1.0, 1.0);
            e.log.get(n).map(|p| p.file.clone())
        };
        assert_eq!(at(&mut e, "bp.enderchest.open").as_deref(), Some("backports/sound/bp/enderchest/open.ogg"), "its own file");
        assert_eq!(at(&mut e, "bp.enderchest.close").as_deref(), Some("sound/random/chestclosed.ogg"), "no file: the vanilla chest sound");
        assert!(at(&mut e, "mob.witch.idle").unwrap().starts_with("backports/sound/mob/witch/idle"), "the witch has a voice");
        assert_eq!(at(&mut e, "mob.witch.hurt"), None, "a witch sound without a file is silent, as in 1.6.4");
        assert_eq!(at(&mut e, "mob.pig.say").as_deref(), Some("sound/mob/pig/say1.ogg"), "1.6.4's own names are untouched");
        // the witch switch off: silent even with the files
        assert_eq!(e.backport_file("mob.witch.idle", || false), None);
        assert!(e.backport_file("mob.witch.idle", || true).is_some());
        // a PC without the backports' files: the fallback only, the witch silent
        let mut bare = test_engine_with_backports(&legacy, &[]);
        assert_eq!(at(&mut bare, "bp.enderchest.open").as_deref(), Some("sound/random/chestopen.ogg"));
        assert_eq!(at(&mut bare, "mob.witch.idle"), None);
        assert_eq!(at(&mut bare, "bp.nothing"), None, "an unknown backport name has no fallback");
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

    fn cart(key: i32, speed: f64, riding: bool) -> CartView {
        CartView { key, pos: [1.0, 2.0, 3.0], velocity: (speed, 0.0), removed: false, riding, player_key: 99, player_pos: [1.0, 2.0, 3.0] }
    }

    fn carts_engine() -> SoundEngine {
        engine(&["sound/minecart/base.ogg", "sound/minecart/inside.ogg"])
    }

    /// One game tick of the carts, as the game runs it.
    fn cart_tick(e: &mut SoundEngine, carts: &[CartView]) {
        e.advance_tick();
        e.tick_carts(carts, 99, [1.0, 2.0, 3.0]);
    }

    #[test]
    fn a_minecart_starts_rolling_in_the_second_tick_it_moves_and_stops_when_it_stands() {
        let mut e = carts_engine();
        cart_tick(&mut e, &[cart(5, 0.2, false)]);
        assert!(e.log.is_empty(), "the first tick only marks it stopped");
        cart_tick(&mut e, &[cart(5, 0.2, false)]);
        // velocity 0.2: 0.2 / 4 = 0.05, doubled 0.1, times 0.7 = 0.07; the pitch is 0.0025 a tick from 0 (the source clamps it to 0.5)
        assert_eq!(e.log.len(), 1, "the second tick starts the source");
        let p = &e.log[0];
        assert_eq!(p.name, "minecart.base");
        assert!((p.volume - 0.07).abs() < 1.0e-6 && p.pitch == 0.5, "{p:?}");
        assert!(!e.entity_playing(5), "(a source started in this tick does not play yet: paulscode starts it on its own thread)");
        cart_tick(&mut e, &[cart(5, 0.2, false)]);
        assert!(e.entity_playing(5));
        for _ in 0..5 {
            cart_tick(&mut e, &[cart(5, 0.2, false)]);
        }
        assert_eq!(e.log.len(), 1, "a source plays on, it is not started again");
        cart_tick(&mut e, &[cart(5, 0.0, false)]);
        assert!(!e.entity_playing(5), "standing still: silent");
        // and rolling again starts it again
        for _ in 0..3 {
            cart_tick(&mut e, &[cart(5, 1.0, false)]);
        }
        assert_eq!(e.log.len(), 2);
        assert!((e.log[1].volume - 0.35).abs() < 1.0e-6, "1 / 4 = 0.25, doubled 0.5, times 0.7: {}", e.log[1].volume);
    }

    #[test]
    fn the_rider_hears_the_inside_source_and_a_removed_cart_goes_quiet() {
        let mut e = carts_engine();
        for _ in 0..3 {
            cart_tick(&mut e, &[cart(5, 4.0, true)]);
        }
        let names: Vec<_> = e.log.iter().map(|p| (p.name.as_str(), p.volume, p.pitch)).collect();
        // at 4 blocks a tick: outside 0.7, inside 0.75 (at pitch 1)
        assert_eq!(names.len(), 2, "{names:?}");
        assert_eq!(names[0].0, "minecart.base");
        assert!((names[0].1 - 0.7).abs() < 1.0e-6);
        assert_eq!((names[1].0, names[1].2), ("minecart.inside", 1.0));
        assert!((names[1].1 - 0.75).abs() < 1.0e-6);
        cart_tick(&mut e, &[cart(5, 4.0, true)]);
        assert!(e.entity_playing(5) && e.entity_playing(99));
        // getting off: the inside source stops
        cart_tick(&mut e, &[cart(5, 4.0, false)]);
        assert!(e.entity_playing(5) && !e.entity_playing(99));
        // the cart is gone from the world: its `remove()` tick silences it
        cart_tick(&mut e, &[]);
        assert!(!e.entity_playing(5));
        assert!(e.carts.is_empty());
    }

    #[test]
    fn leaving_a_world_stops_the_loops() {
        let mut e = carts_engine();
        for _ in 0..4 {
            cart_tick(&mut e, &[cart(5, 2.0, false)]);
        }
        assert!(e.entity_playing(5));
        e.stop_loops();
        assert!(!e.entity_playing(5) && e.carts.is_empty());
    }

    /// VOICE-CAP (F4): a TNT chain of 100 explosions at 4.0 in one tick hands the output 28 priority voices, not 100; a normal sound still plays.
    #[test]
    fn priority_sounds_cap_at_28() {
        let (mut e, seen) = spy_engine(&["sound/random/explode.ogg", "sound/random/click.ogg"]);
        for _ in 0..100 {
            e.play("random.explode", 0.0, 0.0, 0.0, 4.0, 1.0);
        }
        let prio = seen.lock().unwrap().voices.iter().filter(|v| v.priority).count();
        assert_eq!(prio, 28);
        e.play("random.click", 0.0, 0.0, 0.0, 1.0, 1.0);
        assert_eq!(seen.lock().unwrap().voices.len(), 29);
        assert!(!seen.lock().unwrap().voices.last().unwrap().priority);
    }

    // ---- EXT-SND: the category levels ----

    /// What the engine handed to its output.
    #[derive(Default)]
    struct Spied {
        voices: Vec<NewVoice>,
        gains: Vec<(Kind, f32)>,
        stopped: Vec<Kind>,
        loop_gains: Vec<(i32, f32)>,
        directional: Vec<bool>,
        keyed: Vec<(RecKey, NewVoice)>,
        keyed_stops: Vec<RecKey>,
        mutes: Vec<(RecKey, bool)>,
        keyed_gains: Vec<(RecKey, f32)>,
        listeners: Vec<[f32; 3]>,
    }

    struct Spy {
        inner: NullOutput,
        seen: std::sync::Arc<std::sync::Mutex<Spied>>,
    }

    impl Output for Spy {
        fn play(&mut self, v: NewVoice) {
            self.seen.lock().unwrap().voices.push(v.clone());
            self.inner.play(v);
        }
        fn playing(&self, kind: Kind) -> bool {
            self.inner.playing(kind)
        }
        fn stop(&mut self, kind: Kind) {
            self.seen.lock().unwrap().stopped.push(kind);
            self.inner.stop(kind);
        }
        fn set_gain(&mut self, kind: Kind, gain: f32) {
            self.seen.lock().unwrap().gains.push((kind, gain));
        }
        fn reload(&mut self, packs: Vec<PathBuf>) {
            self.inner.reload(packs);
        }
        fn set_listener(&mut self, l: Listener) {
            self.seen.lock().unwrap().listeners.push(l.pos);
            self.inner.set_listener(l);
        }
        fn set_directional_records(&mut self, on: bool) {
            self.seen.lock().unwrap().directional.push(on);
        }
        fn play_record_at(&mut self, key: RecKey, v: NewVoice) {
            self.seen.lock().unwrap().keyed.push((key, v.clone()));
            self.inner.play_record_at(key, v);
        }
        fn stop_record_at(&mut self, key: RecKey) {
            self.seen.lock().unwrap().keyed_stops.push(key);
            self.inner.stop_record_at(key);
        }
        fn record_at_playing(&self, key: RecKey) -> bool {
            self.inner.record_at_playing(key)
        }
        fn mute_record_at(&mut self, key: RecKey, muted: bool) {
            self.seen.lock().unwrap().mutes.push((key, muted));
            self.inner.mute_record_at(key, muted);
        }
        fn set_record_gain_at(&mut self, key: RecKey, gain: f32) {
            self.seen.lock().unwrap().keyed_gains.push((key, gain));
            self.inner.set_record_gain_at(key, gain);
        }
        fn sfx_voices(&self) -> usize {
            0
        }
        fn priority_voices(&self) -> usize {
            self.seen.lock().unwrap().voices.iter().filter(|v| v.kind == Kind::Sfx && v.priority).count()
        }
        fn play_loop(&mut self, key: i32, v: NewVoice) {
            self.seen.lock().unwrap().voices.push(v.clone());
            self.inner.play_loop(key, v);
        }
        fn loop_playing(&self, key: i32) -> bool {
            self.inner.loop_playing(key)
        }
        fn stop_loop(&mut self, key: i32) {
            self.inner.stop_loop(key);
        }
        fn set_loop_gain(&mut self, key: i32, gain: f32) {
            self.seen.lock().unwrap().loop_gains.push((key, gain));
            self.inner.set_loop_gain(key, gain);
        }
        fn set_loop_pitch(&mut self, key: i32, pitch: f32) {
            self.inner.set_loop_pitch(key, pitch);
        }
        fn set_loop_position(&mut self, key: i32, pos: [f32; 3]) {
            self.inner.set_loop_position(key, pos);
        }
        fn pause_loops(&mut self, paused: bool) {
            self.inner.pause_loops(paused);
        }
    }

    fn spy_engine(files: &[&str]) -> (SoundEngine, std::sync::Arc<std::sync::Mutex<Spied>>) {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Spied::default()));
        let out = Spy { inner: NullOutput::default(), seen: seen.clone() };
        (SoundEngine::scan(&tree(files), Box::new(out), 7), seen)
    }

    fn mix(levels: &[(crate::sound_category::Category, u8)]) -> Mix {
        let mut l = crate::sound_category::VANILLA;
        for (c, p) in levels {
            l[c.index()] = *p;
        }
        Mix::from_levels(&l)
    }

    const SFX: &[&str] = &["sound/mob/zombie/say1.ogg", "sound/mob/cow/say1.ogg", "sound/dig/stone1.ogg", "sound/random/click.ogg", "sound/ambient/weather/rain1.ogg", "sound/damage/hit1.ogg", "sound/note/harp.ogg", "sound/ambient/cave/cave1.ogg"];

    #[test]
    fn at_100_percent_every_gain_is_the_vanilla_gain_bit_for_bit() {
        let (mut e, seen) = spy_engine(SFX);
        e.sound_volume = 0.37;
        for name in ["mob.zombie.say", "mob.cow.say", "dig.stone", "random.click", "ambient.weather.rain", "damage.hit", "note.harp", "ambient.cave.cave"] {
            e.play(name, 1.0, 2.0, 3.0, 0.7, 1.0);
            e.play_gui(name, 0.9, 1.0);
        }
        let voices = seen.lock().unwrap().voices.clone();
        assert_eq!(voices.len(), 16);
        for (i, v) in voices.iter().enumerate() {
            let want = if i % 2 == 0 { 0.7f32 * 0.37 } else { 0.9f32 * 0.25 * 0.37 };
            assert_eq!(v.gain.to_bits(), want.to_bits(), "voice {i}");
        }
    }

    #[test]
    fn a_category_level_scales_only_its_sounds_and_master_scales_all() {
        use crate::sound_category::Category::*;
        let (mut e, seen) = spy_engine(SFX);
        e.mix = mix(&[(Hostile, 50), (Master, 80)]);
        e.play("mob.zombie.say", 0.0, 0.0, 0.0, 1.0, 1.0);
        e.play("mob.cow.say", 0.0, 0.0, 0.0, 1.0, 1.0);
        e.play("dig.stone", 0.0, 0.0, 0.0, 0.5, 1.0);
        let g: Vec<f32> = seen.lock().unwrap().voices.iter().map(|v| v.gain).collect();
        assert_eq!(g, [1.0 * 1.0 * (0.5f32 * 0.8), 1.0 * 1.0 * 0.8, 0.5 * 1.0 * 0.8]);
        // the log (what the original would have played) is not touched by the levels
        assert_eq!(e.log.iter().map(|p| p.volume).collect::<Vec<_>>(), [1.0, 1.0, 0.5]);
    }

    #[test]
    fn a_category_at_0_plays_nothing_but_the_others_do() {
        use crate::sound_category::Category::*;
        let (mut e, seen) = spy_engine(SFX);
        e.mix = mix(&[(Weather, 0)]);
        e.play("ambient.weather.rain", 0.0, 0.0, 0.0, 1.0, 1.0);
        assert!(seen.lock().unwrap().voices.is_empty() && e.log.is_empty());
        e.play("dig.stone", 0.0, 0.0, 0.0, 1.0, 1.0);
        assert_eq!(seen.lock().unwrap().voices.len(), 1);
        e.mix = mix(&[(Master, 0)]);
        e.play("dig.stone", 0.0, 0.0, 0.0, 1.0, 1.0);
        e.play_gui("random.click", 1.0, 1.0);
        assert_eq!(seen.lock().unwrap().voices.len(), 1, "Master 0 silences even the click of a button");
    }

    #[test]
    fn the_villager_sliders_scale_only_the_sounds_a_villager_caused() {
        use mc_core::villager_sound::{tagged, Kind};
        let (mut e, seen) = spy_engine(&["sound/random/door_open.ogg", "sound/random/bow.ogg", "sound/random/pop.ogg", "sound/mob/villager/idle1.ogg"]);
        // voices 50 %, doors 25 %, bell 100 %, work 10 %, guards 0 %, children 100 %
        e.mix = Mix::default().with_villagers(&[50, 25, 100, 10, 0, 100]);
        e.play("random.door_open", 0.0, 0.0, 0.0, 1.0, 1.0);
        e.play(tagged(Kind::Doors, "random.door_open"), 0.0, 0.0, 0.0, 1.0, 1.0);
        e.play("mob.villager.idle", 0.0, 0.0, 0.0, 1.0, 1.0);
        e.play(tagged(Kind::Work, "random.pop"), 0.0, 0.0, 0.0, 1.0, 1.0);
        e.play(tagged(Kind::Guards, "random.bow"), 0.0, 0.0, 0.0, 1.0, 1.0);
        e.play("random.bow", 0.0, 0.0, 0.0, 1.0, 1.0);
        let g: Vec<f32> = seen.lock().unwrap().voices.iter().map(|v| v.gain).collect();
        // a player's door and bow are untouched; the guard's bow at 0 % plays nothing and takes no channel
        assert_eq!(g, [1.0, 0.25, 0.5, 0.1, 1.0]);
        assert_eq!(e.log.len(), 5, "the tag never reaches the log: the sound plays under its plain name");
    }

    #[test]
    fn the_click_of_a_button_has_no_category_but_master() {
        use crate::sound_category::Category::*;
        let (mut e, seen) = spy_engine(SFX);
        e.mix = mix(&[(Blocks, 0), (Master, 50)]);
        e.play_gui("random.click", 1.0, 1.0);
        assert_eq!(seen.lock().unwrap().voices[0].gain, 0.25 * 0.5);
    }

    #[test]
    fn the_music_gain_is_the_slider_times_the_music_and_master_levels() {
        use crate::sound_category::Category::*;
        let (mut e, seen) = spy_engine(&["music/calm1.ogg"]);
        e.music_volume = 0.6;
        e.music_cooldown = 0;
        e.tick_music();
        assert_eq!(seen.lock().unwrap().voices[0].gain.to_bits(), 0.6f32.to_bits(), "100 %: the slider alone");
        // a level moved while it plays: the gain follows
        e.mix = mix(&[(Music, 50), (Master, 50)]);
        e.mix_changed();
        assert_eq!(seen.lock().unwrap().gains.iter().rev().find(|g| g.0 == Kind::Music).copied(), Some((Kind::Music, 0.6 * (0.5 * 0.5))));
        // 0 stops it, and the timer starts none while the level is 0
        e.mix = mix(&[(Music, 0)]);
        e.mix_changed();
        assert!(seen.lock().unwrap().stopped.contains(&Kind::Music));
        e.music_cooldown = 0;
        let before = seen.lock().unwrap().voices.len();
        e.tick_music();
        assert_eq!(seen.lock().unwrap().voices.len(), before);
    }

    #[test]
    fn the_jukebox_level_scales_a_record_and_stops_it_at_0() {
        use crate::sound_category::Category::*;
        let (mut e, seen) = spy_engine(&["records/cat.ogg"]);
        e.sound_volume = 0.8;
        e.mix = mix(&[(Jukebox, 50)]);
        e.play_record(Some("cat"), 1.0, 2.0, 3.0);
        assert_eq!(seen.lock().unwrap().voices[0].gain, 0.5 * 0.8 * 0.5);
        e.mix = mix(&[(Jukebox, 25)]);
        e.mix_changed();
        assert_eq!(seen.lock().unwrap().gains.last().copied(), Some((Kind::Record, 0.5 * 0.8 * 0.25)));
        e.mix = mix(&[(Jukebox, 0)]);
        e.mix_changed();
        assert!(seen.lock().unwrap().stopped.contains(&Kind::Record));
        e.play_record(Some("cat"), 1.0, 2.0, 3.0);
        assert_eq!(seen.lock().unwrap().voices.len(), 1, "a muted jukebox starts nothing");
        // (vanilla's volumeChanged keeps its quirk at 100 %: the records get the Music slider's value)
        e.mix = Mix::default();
        e.music_volume = 0.4;
        e.volume_changed();
        assert_eq!(seen.lock().unwrap().gains.last().copied(), Some((Kind::Record, 0.4)));
    }

    fn custom_engine() -> (SoundEngine, std::sync::Arc<std::sync::Mutex<Spied>>) {
        let (mut e, seen) = spy_engine(&[]);
        e.sound_volume = 0.8;
        e.play_custom_record(Path::new("cache/x.ogg"), 1.0, 2.0, 3.0, 10.0, 120.0, "Song");
        (e, seen)
    }

    /// DIRECTIONAL-MUSIC: off, the engine asks the output for nothing and the record's voice is what it always was; on, only the output's flag changes, so
    /// a song that plays goes on (no new voice, no stop) with the place of its jukebox.
    #[test]
    fn directional_music_toggles_without_restarting_the_song_and_off_is_unchanged() {
        // a vanilla record
        let (mut e, seen) = spy_engine(&["records/cat.ogg"]);
        e.sound_volume = 0.8;
        e.set_directional_music(false);
        assert!(seen.lock().unwrap().directional.is_empty(), "off at the start: the output is not asked");
        e.play_record(Some("cat"), 4.0, 5.0, 6.0);
        let first = seen.lock().unwrap().voices.last().cloned().unwrap();
        assert_eq!((first.kind, first.spatial, first.gain), (Kind::Record, Some(([4.0, 5.0, 6.0], 64.0)), 0.4));
        let n_voices = seen.lock().unwrap().voices.len();
        let n_stops = seen.lock().unwrap().stopped.len();
        e.set_directional_music(true);
        e.set_directional_music(true);
        assert!(e.out.playing(Kind::Record));
        {
            let s = seen.lock().unwrap();
            assert_eq!(s.directional, vec![true], "once, on the change");
            assert_eq!((s.voices.len(), s.stopped.len()), (n_voices, n_stops), "the song was not restarted");
        }
        // the next record has the same voice (place, range, gain) as with it off
        e.play_record(Some("cat"), 4.0, 5.0, 6.0);
        let again = seen.lock().unwrap().voices.last().cloned().unwrap();
        assert_eq!((again.spatial, again.gain, again.pitch), (first.spatial, first.gain, first.pitch));
        e.set_directional_music(false);
        assert_eq!(seen.lock().unwrap().directional, vec![true, false]);
        assert!(e.out.playing(Kind::Record));
        // a Custom Disc keeps its place and its remembered state across the toggle too
        let (mut c, cseen) = custom_engine();
        let v0 = cseen.lock().unwrap().voices.last().cloned().unwrap();
        c.set_directional_music(true);
        c.custom_refresh();
        c.volume_changed();
        assert!(c.custom_active() && c.out.playing(Kind::Record));
        let n = cseen.lock().unwrap().voices.len();
        assert_eq!(n, 1, "no second voice");
        assert_eq!(v0.spatial, Some(([1.0, 2.0, 3.0], 64.0)));
    }

    /// With it on and nothing playing (or the listener not yet known), toggling and a world change are harmless.
    #[test]
    fn directional_music_with_nothing_playing_is_harmless() {
        let (mut e, seen) = spy_engine(&["records/cat.ogg"]);
        e.set_directional_music(true);
        e.update((1.0, 2.0, 3.0), 90.0, 10.0);
        e.play_record(None, 0.0, 0.0, 0.0);
        e.set_directional_music(false);
        assert!(!e.out.playing(Kind::Record));
        assert_eq!(seen.lock().unwrap().directional, vec![true, false]);
    }

    #[test]
    fn a_custom_disc_ignores_the_music_slider() {
        use crate::sound_category::Category::*;
        let (mut e, seen) = custom_engine();
        assert_eq!(seen.lock().unwrap().voices[0].gain, 0.5 * 0.8, "Sound slider, not Music");
        assert_eq!(seen.lock().unwrap().voices[0].kind, Kind::Record);
        e.music_volume = 0.3;
        e.volume_changed();
        assert!(seen.lock().unwrap().gains.iter().all(|g| g.0 != Kind::Record || g.1 == 0.5 * 0.8), "the Music slider did not set the disc's gain");
        e.music_volume = 0.0;
        e.volume_changed();
        assert!(!seen.lock().unwrap().stopped.contains(&Kind::Record), "Music 0 % does not stop it");
        assert!(e.out.playing(Kind::Record));
        // the Music level of the mixer does not touch it either; Jukebox does
        e.mix = mix(&[(Music, 0)]);
        e.mix_changed();
        assert!(e.out.playing(Kind::Record));
        e.mix = mix(&[(Jukebox, 50)]);
        e.mix_changed();
        assert_eq!(seen.lock().unwrap().gains.last().copied(), Some((Kind::Record, 0.5 * 0.8 * 0.5)));
        // a vanilla record keeps its quirk (the Music slider's value)
        let (mut v, vseen) = spy_engine(&["records/cat.ogg"]);
        v.play_record(Some("cat"), 0.0, 0.0, 0.0);
        v.music_volume = 0.4;
        v.volume_changed();
        assert_eq!(vseen.lock().unwrap().gains.last().copied(), Some((Kind::Record, 0.4)));
    }

    #[test]
    fn a_custom_disc_is_audible_again_at_its_position_when_the_volume_comes_back() {
        use crate::sound_category::Category::*;
        for level in [Jukebox, Master] {
            let (mut e, seen) = custom_engine();
            e.mix = mix(&[(level, 0)]);
            e.mix_changed();
            assert!(seen.lock().unwrap().stopped.contains(&Kind::Record) && !e.out.playing(Kind::Record));
            assert!(e.custom_active(), "remembered while silent");
            // five seconds pass at 0 %
            e.custom.as_mut().unwrap().since = std::time::Instant::now() - std::time::Duration::from_secs(5);
            e.mix = Mix::default();
            e.mix_changed();
            assert!(e.out.playing(Kind::Record));
            let v = seen.lock().unwrap().voices.last().cloned().unwrap();
            assert_eq!((v.kind, v.gain, v.spatial), (Kind::Record, 0.4, Some(([1.0, 2.0, 3.0], 64.0))));
            assert!(v.start >= 15.0 && v.start < 16.0, "10 s + 5 s: {}", v.start);
        }
        // the Sound slider to 0 and back, through set_volumes' path
        let (mut e, _seen) = custom_engine();
        e.sound_volume = 0.0;
        e.custom_refresh();
        assert!(!e.out.playing(Kind::Record));
        e.sound_volume = 0.8;
        e.custom_refresh();
        assert!(e.out.playing(Kind::Record));
    }

    /// SND-FIX S2: the listener follows the player at Sound 0 (the voice chat is placed by it), while nothing else plays.
    #[test]
    fn the_listener_moves_while_the_sound_slider_is_at_zero() {
        let (mut e, seen) = spy_engine(SFX);
        e.sound_volume = 0.0;
        e.update((10.0, 64.0, -5.0), 90.0, 0.0);
        e.update((11.0, 64.0, -5.0), 90.0, 0.0);
        assert_eq!(seen.lock().unwrap().listeners, [[10.0, 64.0, -5.0], [11.0, 64.0, -5.0]]);
        e.play("random.click", 0.0, 0.0, 0.0, 1.0, 1.0);
        assert!(seen.lock().unwrap().voices.is_empty(), "no sound effect at Sound 0");
    }

    /// SND-FIX S9: a resource reload stops what plays, but a Custom Disc goes on from where it is (it is no pack file).
    #[test]
    fn a_resource_reload_keeps_a_custom_disc_playing() {
        let (mut e, seen) = custom_engine();
        assert!(e.out.playing(Kind::Record));
        let before = seen.lock().unwrap().voices.len();
        // (five seconds into the song, whatever the speed of the machine)
        e.custom.as_mut().unwrap().since = std::time::Instant::now() - std::time::Duration::from_secs(5);
        e.reload(Vec::new());
        assert!(e.custom_active() && e.out.playing(Kind::Record), "the disc started again");
        let v = seen.lock().unwrap().voices.last().cloned().unwrap();
        assert!(seen.lock().unwrap().voices.len() == before + 1 && v.kind == Kind::Record && v.start >= 15.0, "from its position: {}", v.start);
        // without a Custom Disc a reload is what it was
        let (mut e, seen) = spy_engine(&[]);
        e.reload(Vec::new());
        assert!(seen.lock().unwrap().voices.is_empty());
    }

    /// SND-FIX S5: an assets folder that is not there: the engine runs over empty lists (no sound file plays), and a Custom Disc still plays.
    #[test]
    fn an_engine_without_the_mojang_sound_files_still_plays_a_custom_disc() {
        let missing = tempfile::tempdir().unwrap().path().join("no/such/assets");
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Spied::default()));
        let mut e = SoundEngine::scan(&missing, Box::new(Spy { inner: NullOutput::default(), seen: seen.clone() }), 3);
        e.play("random.click", 0.0, 0.0, 0.0, 1.0, 1.0);
        e.play_gui("random.click", 1.0, 1.0);
        e.tick_music();
        e.play_record(Some("cat"), 1.0, 2.0, 3.0);
        assert!(seen.lock().unwrap().voices.is_empty(), "no Mojang file, no sound");
        e.play_custom_record(Path::new("cache/x.ogg"), 1.0, 2.0, 3.0, 0.0, 60.0, "Song");
        assert_eq!(seen.lock().unwrap().voices.len(), 1);
    }

    /// The Sound slider reaches a Custom Disc through `set_volumes`: a disc stopped at Sound 0 starts when the slider is raised.
    #[test]
    fn the_sound_slider_through_set_volumes_restarts_a_custom_disc_stopped_at_zero() {
        let (mut e, _seen) = custom_engine();
        e.sound_volume = 0.0;
        e.custom_refresh();
        assert!(!e.out.playing(Kind::Record));
        set_engine(e);
        set_volumes(0.8, 1.0, Mix::default());
        assert!(test_record_playing());
    }

    #[test]
    fn a_custom_disc_started_while_muted_starts_when_unmuted_and_a_finished_or_stopped_one_never_does() {
        use crate::sound_category::Category::*;
        let (mut e, seen) = spy_engine(&[]);
        e.sound_volume = 0.8;
        e.mix = mix(&[(Jukebox, 0)]);
        e.play_custom_record(Path::new("cache/x.ogg"), 1.0, 2.0, 3.0, 0.0, 60.0, "Song");
        assert!(seen.lock().unwrap().voices.is_empty() && e.overlay.is_none());
        e.mix = Mix::default();
        e.mix_changed();
        assert!(e.out.playing(Kind::Record));
        // over while it was muted: forgotten
        e.mix = mix(&[(Jukebox, 0)]);
        e.mix_changed();
        e.custom.as_mut().unwrap().since = std::time::Instant::now() - std::time::Duration::from_secs(100);
        e.mix = Mix::default();
        e.mix_changed();
        assert!(!e.out.playing(Kind::Record) && !e.custom_active());
        // stopped (any record event, StopDisc, a world change): never comes back
        e.play_custom_record(Path::new("cache/x.ogg"), 1.0, 2.0, 3.0, 0.0, 60.0, "Song");
        e.play_record(None, 1.0, 2.0, 3.0);
        assert!(!e.custom_active() && !e.out.playing(Kind::Record));
        e.mix_changed();
        assert!(!e.out.playing(Kind::Record));
    }

    #[test]
    fn a_looping_source_keeps_its_category_when_its_volume_changes() {
        use crate::sound_category::Category::*;
        let (mut e, seen) = spy_engine(&["sound/minecart/base1.ogg"]);
        e.sound_volume = 0.5;
        e.mix = mix(&[(Friendly, 50)]);
        e.play_entity(Some("minecart.base"), 7, [0.0; 3], 0.8, 1.0, false);
        assert_eq!(seen.lock().unwrap().voices[0].gain, 0.8 * 0.5 * 0.5);
        e.advance_tick();
        e.advance_tick();
        e.set_entity_volume(7, 0.4);
        assert_eq!(seen.lock().unwrap().loop_gains.last().copied(), Some((7, 0.4 * 0.5 * 0.5)));
        e.mix = mix(&[(Friendly, 100)]);
        e.set_entity_volume(7, 0.4);
        assert_eq!(seen.lock().unwrap().loop_gains.last().copied(), Some((7, 0.4 * 0.5)));
    }
    // ---- JUKEBOX-MULTI

    fn multi_engine() -> (SoundEngine, std::sync::Arc<std::sync::Mutex<Spied>>) {
        let (mut e, seen) = spy_engine(&["records/cat.ogg", "records/13.ogg", "music/calm1.ogg"]);
        e.sound_volume = 0.8;
        e.set_multi_records(true);
        (e, seen)
    }

    /// Two jukeboxes side by side play at once, each as a positional stream of its own at the usual gain; with the switch off the second takes the stream.
    #[test]
    fn several_jukeboxes_play_at_once_and_with_the_switch_off_the_newest_takes_the_stream() {
        let (mut e, seen) = multi_engine();
        e.play_record(Some("cat"), 0.0, 64.0, 0.0);
        e.play_record(Some("13"), 1.0, 64.0, 0.0);
        {
            let s = seen.lock().unwrap();
            assert_eq!(s.keyed.len(), 2);
            assert_eq!(s.keyed[0].0, (0, 64, 0));
            assert_eq!(s.keyed[1].0, (1, 64, 0));
            assert_eq!((s.keyed[1].1.kind, s.keyed[1].1.spatial, s.keyed[1].1.gain), (Kind::Record, Some(([1.0, 64.0, 0.0], 64.0)), 0.4), "the one stream's voice");
            assert!(!s.stopped.contains(&Kind::Record), "the first record was not stopped by the second");
            assert!(s.voices.is_empty(), "no unkeyed record voice");
        }
        assert!(e.out.record_at_playing((0, 64, 0)) && e.out.record_at_playing((1, 64, 0)));
        assert_eq!(e.record_keys().len(), 2);
        // switched off: the one vanilla stream, the second record replaces the first
        let (mut e, seen) = spy_engine(&["records/cat.ogg", "records/13.ogg"]);
        e.sound_volume = 0.8;
        e.play_record(Some("cat"), 0.0, 64.0, 0.0);
        e.play_record(Some("13"), 1.0, 64.0, 0.0);
        let s = seen.lock().unwrap();
        assert_eq!(s.voices.len(), 2);
        assert!(s.stopped.contains(&Kind::Record), "vanilla: the second record stops the first");
        assert!(s.keyed.is_empty());
    }

    /// An eject (world event 1005 with data 0 at that jukebox) stops that jukebox's stream only; one that plays nothing stops nothing; a disc put into a jukebox that plays
    /// replaces that jukebox's record.
    #[test]
    fn an_eject_stops_its_own_jukebox_only() {
        let (mut e, seen) = multi_engine();
        e.play_record(Some("cat"), 0.0, 64.0, 0.0);
        e.play_record(Some("13"), 1.0, 64.0, 0.0);
        e.play_record(None, 5.0, 64.0, 5.0);
        assert!(e.out.record_at_playing((0, 64, 0)) && e.out.record_at_playing((1, 64, 0)), "another jukebox's eject stops nothing");
        e.play_record(None, 0.0, 64.0, 0.0);
        assert!(!e.out.record_at_playing((0, 64, 0)) && e.out.record_at_playing((1, 64, 0)));
        assert_eq!(e.record_keys(), vec![(1, 64, 0)]);
        // a new disc in the jukebox that plays: its stream is replaced
        e.play_record(Some("cat"), 1.0, 64.0, 0.0);
        assert_eq!(seen.lock().unwrap().keyed.iter().filter(|k| k.0 == (1, 64, 0)).count(), 2);
        assert_eq!(e.record_keys(), vec![(1, 64, 0)]);
    }

    /// A Custom Disc and a vanilla record play side by side; the "Now playing" text is the newest one's.
    #[test]
    fn a_custom_disc_and_a_record_play_together_and_the_text_is_the_newest() {
        let (mut e, seen) = multi_engine();
        e.play_record(Some("cat"), 0.0, 64.0, 0.0);
        e.overlay = Some("Now playing: C418 - cat".into());
        e.play_custom_record(Path::new("cache/x.ogg"), 4.0, 64.0, 0.0, 30.0, 120.0, "My Song");
        assert_eq!(e.overlay.as_deref(), Some("Now playing: My Song"));
        let s = seen.lock().unwrap();
        assert_eq!(s.keyed.len(), 2);
        assert_eq!((s.keyed[1].0, s.keyed[1].1.start, s.keyed[1].1.gain), ((4, 64, 0), 30.0, 0.4), "a custom disc from its position in the song");
        assert!(e.out.record_at_playing((0, 64, 0)));
    }

    /// Fourteen jukeboxes in a row: the twelve nearest sound, the two farthest are muted; walking along swaps them; a stream that ended leaves the table.
    #[test]
    fn the_nearest_twelve_sound_and_the_listener_moving_swaps_them() {
        let (mut e, seen) = multi_engine();
        for i in 0..14 {
            e.play_record(Some("cat"), (i * 10) as f32, 64.0, 0.0);
        }
        e.update((0.0, 64.0, 0.0), 0.0, 0.0);
        let muted = |seen: &std::sync::Arc<std::sync::Mutex<Spied>>| {
            let mut m: Vec<i32> = seen.lock().unwrap().mutes.iter().filter(|m| m.1).map(|m| (m.0).0).collect();
            m.sort();
            m
        };
        assert_eq!(muted(&seen), vec![120, 130]);
        let n = seen.lock().unwrap().mutes.len();
        e.update((0.0, 64.0, 0.0), 0.0, 0.0);
        assert_eq!(seen.lock().unwrap().mutes.len(), n, "nothing is asked again while the listener stays");
        e.update((130.0, 64.0, 0.0), 0.0, 0.0);
        let last: Vec<((i32, i32, i32), bool)> = seen.lock().unwrap().mutes[n..].to_vec();
        assert!(last.contains(&((0, 64, 0), true)) && last.contains(&((10, 64, 0), true)));
        assert!(last.contains(&((120, 64, 0), false)) && last.contains(&((130, 64, 0), false)));
        // one stream ended by itself: it leaves the table
        e.out.stop_record_at((20, 64, 0));
        e.update((130.0, 64.0, 0.0), 0.0, 0.0);
        assert_eq!(e.record_keys().len(), 13);
        assert!(!e.record_keys().contains(&(20, 64, 0)));
    }

    /// A jukebox whose chunk went stops its record only; the table of an unloaded-from-the-start jukebox (a joining player's chunks come later) keeps it.
    #[test]
    fn a_chunk_unload_stops_that_jukeboxs_record() {
        let (mut e, _seen) = multi_engine();
        e.play_record(Some("cat"), 0.0, 64.0, 0.0);
        e.play_record(Some("13"), 100.0, 64.0, 0.0);
        assert!(e.records_chunks(|_| true).is_empty());
        let gone = e.records_chunks(|k| k.0 >= 16);
        assert_eq!(gone, vec![(0, 64, 0)]);
        assert!(!e.out.record_at_playing((0, 64, 0)) && e.out.record_at_playing((100, 64, 0)));
    }

    /// The Jukebox level and the Sound slider reach every stream, and a level of 0 silences them without ending the songs; the Music slider moves the vanilla records as it did the one stream (the quirk), live.
    #[test]
    fn the_levels_move_every_stream_and_zero_does_not_end_the_songs() {
        use crate::sound_category::Category::*;
        let (mut e, seen) = multi_engine();
        e.mix = mix(&[(Jukebox, 50)]);
        e.play_record(Some("cat"), 0.0, 64.0, 0.0);
        e.play_record(Some("13"), 1.0, 64.0, 0.0);
        e.mix = mix(&[(Jukebox, 25)]);
        e.mix_changed();
        {
            let s = seen.lock().unwrap();
            let want = 0.5 * 0.8 * 0.25;
            assert!(s.keyed_gains.contains(&((0, 64, 0), want)) && s.keyed_gains.contains(&((1, 64, 0), want)));
        }
        e.mix = mix(&[(Jukebox, 0)]);
        e.mix_changed();
        assert!(!seen.lock().unwrap().stopped.contains(&Kind::Record), "the songs go on silently");
        assert!(e.out.record_at_playing((0, 64, 0)));
        e.play_record(Some("cat"), 2.0, 64.0, 0.0);
        assert_eq!(seen.lock().unwrap().keyed.len(), 2, "a muted jukebox level starts nothing new");
        e.mix = Mix::default();
        e.music_volume = 0.4;
        let before = seen.lock().unwrap().keyed_gains.len();
        e.volume_changed();
        assert_eq!(seen.lock().unwrap().keyed_gains[before..].len(), 2, "both streams were set");
        assert!(seen.lock().unwrap().keyed_gains[before..].iter().all(|g| g.1 == 0.4), "the Music slider (as before, at 100 % Jukebox) sets every vanilla record to its value");
        // with the Jukebox level at 50 % the stream follows it, live, while playing
        e.mix = mix(&[(Jukebox, 50)]);
        e.music_volume = 0.6;
        let before = seen.lock().unwrap().keyed_gains.len();
        e.volume_changed();
        assert!(seen.lock().unwrap().keyed_gains[before..].iter().all(|g| g.1 == 0.6 * 0.5));
        // the Music slider at 0 silences every record (as it stopped the one stream), the song goes on
        e.music_volume = 0.0;
        let before = seen.lock().unwrap().keyed_gains.len();
        e.volume_changed();
        assert!(seen.lock().unwrap().keyed_gains[before..].iter().all(|g| g.1 == 0.0));
        assert!(e.out.record_at_playing((0, 64, 0)));
    }

    /// Turning the switch on or off mid-song stops what plays (no mixed state), and the world changing stops every stream.
    #[test]
    fn the_switch_and_a_world_change_stop_the_streams() {
        let (mut e, _seen) = multi_engine();
        e.play_record(Some("cat"), 0.0, 64.0, 0.0);
        e.play_record(Some("13"), 1.0, 64.0, 0.0);
        e.set_multi_records(true);
        assert_eq!(e.record_keys().len(), 2, "no change, no stop");
        e.set_multi_records(false);
        assert!(!e.out.playing(Kind::Record) && e.record_keys().is_empty());
        e.set_multi_records(true);
        e.play_record(Some("cat"), 0.0, 64.0, 0.0);
        e.stop_all_records();
        assert!(!e.out.playing(Kind::Record) && e.record_keys().is_empty());
    }

    /// The Disc Lathe's preview is a stream of its own: a jukebox starting does not cut it, and stopping it leaves the jukeboxes alone.
    #[test]
    fn the_lathe_preview_and_the_jukeboxes_do_not_cut_each_other() {
        let (mut e, _seen) = multi_engine();
        e.play_record(Some("cat"), 0.0, 64.0, 0.0);
        assert!(e.play_preview(Path::new("p.ogg")));
        assert!(e.preview_playing() && e.out.record_at_playing((0, 64, 0)));
        e.play_record(Some("13"), 1.0, 64.0, 0.0);
        assert!(e.preview_playing(), "a jukebox did not stop the preview");
        e.stop_preview();
        assert!(!e.preview_playing() && e.out.record_at_playing((0, 64, 0)) && e.out.record_at_playing((1, 64, 0)));
    }

}
