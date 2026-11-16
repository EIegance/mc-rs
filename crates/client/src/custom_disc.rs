//! CUSTOM-ART discs on the client (`docs/extensions/custom-art/PLAN.md` slices A5 / A6; not vanilla; the server's `ca-enabled`).
//!
//! - **The Disc Lathe** ([`Lathe`]): the screen (`container_screens::disc_lathe`) asks for a sound file ([`pick_file`]: the system's file picker on a worker
//!   thread), whose waveform is read on that thread ([`load_path`]). The player drags a start and an end handle over the waveform (never more than the server's
//!   longest disc, `Lathe::set_start` / `set_end`) and may [`toggle_preview`] the range locally. "Write" ([`request_write`]) cuts that range out of the file on this
//!   PC, turns it into a canonical Ogg Vorbis disc (`mc_disc_audio::process_file_range`, the server's limits from its `Hello`) and hands it to the connection: [`pump`] starts the `MCRS|Art` upload, and when the server says it is stored, sends `WriteDisc`; the
//!   server then puts the Custom Disc in the lathe's output slot.
//! - **Playback** ([`on_event`]): the server's `PlayDisc` names the disc, the jukebox and how far into the song it is (a player who arrives mid-song joins
//!   there). A disc not in the art cache is downloaded first (`ArtClient::want`); it starts when it is `Ready`, the time the download took skipped too.
//!   `StopDisc` (and any vanilla record event) stops it. The sound is the record stream of `sound.rs` (`play_custom_record`).
//!
//! Both are process-wide (one connection, one lathe screen at a time); a new connection resets them ([`new_connection`]).

use mc_core::custom_art::tag::DiscLook;
use mc_disc_audio::{Disc, Options, Stage, Waveform};
use mc_net::art_channel::{self as ch, Code, DiscFallback, Hash, Hello, Kind, Meta, PlayDisc};
use mc_net::art_client::{ArtClient, ArtEvent};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------------------------------------------- the Disc Lathe

/// Where the lathe is.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Nothing chosen.
    Idle,
    /// The file picker is open.
    Picking,
    /// The pipeline runs (reading the file for its waveform, or converting the chosen range).
    Working(Stage),
    /// A file is chosen and its range selected; "Preview" and "Write" work from it.
    Ready,
    /// The upload runs: bytes sent, total.
    Uploading(u32, u32),
    /// Stored; the server is asked to write it (since then).
    Writing(Instant),
    /// The output holds the written disc.
    Done,
    Error(String),
}

/// A chosen file: where it is and its waveform.
pub struct Source {
    pub path: PathBuf,
    pub wave: Waveform,
}

/// What to do when the disc of the chosen range has been made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    Nothing,
    Preview,
}

/// The lathe's state, shared by the screen, the worker thread and the connection.
pub struct Lathe {
    pub status: Status,
    /// The chosen file's name (no folders).
    pub file_name: String,
    /// The chosen file and its waveform (the screen draws it and drags the range).
    pub source: Option<Source>,
    /// Bumped by every new file: the screen redraws its waveform when it changes.
    pub source_id: u64,
    /// The selected part of the file, seconds (always valid: inside the file, at most the server's longest disc).
    pub range: (f64, f64),
    /// The disc made of `disc_range` of the file (cleared when the range moves).
    pub disc: Option<Disc>,
    disc_range: (f64, f64),
    after: After,
    /// The local preview plays (or is about to).
    pub preview: bool,
    /// LATHE-VIDEO: what the decoder has read of the file so far (seconds, and the length when the container says it), while it works.
    pub progress: Option<(f64, Option<f64>)>,
    /// LATHE-VIDEO: the file is longer than the longest disc and the player has not moved the window yet (the screen says to drag it).
    pub hint_section: bool,
    /// The upload's hash, once it started.
    pub hash: Option<Hash>,
    /// The write the player asked for: (window id, comparator signal, look, title).
    write: Option<(u8, u8, DiscLook, String)>,
    /// Bumped by every new file and every conversion: a worker that finishes for an older one is ignored.
    job: u64,
    /// The server's `Hello` (its limits).
    pub hello: Option<Hello>,
}

impl Lathe {
    const fn new() -> Lathe {
        Lathe {
            status: Status::Idle,
            file_name: String::new(),
            source: None,
            source_id: 0,
            range: (0.0, 0.0),
            disc: None,
            disc_range: (0.0, 0.0),
            after: After::Nothing,
            preview: false,
            progress: None,
            hint_section: false,
            hash: None,
            write: None,
            job: 0,
            hello: None,
        }
    }

    /// The pipeline's options from the server's limits (the plan's defaults before a `Hello`).
    pub fn options(&self) -> Options {
        let mut o = Options::default();
        if let Some(h) = self.hello.filter(|h| h.enabled) {
            o.max_secs = (h.max_disc_secs as u32).clamp(1, mc_core::custom_art::DISC_SECONDS_MAX as u32);
            o.max_bytes = h.max_disc_bytes as usize;
        }
        o
    }

    /// The longest range, seconds.
    pub fn max_secs(&self) -> f64 {
        self.options().max_secs as f64
    }

    /// Whether a file can be chosen (and the range moved) now.
    pub fn can_pick(&self) -> bool {
        !matches!(self.status, Status::Picking | Status::Working(_) | Status::Uploading(..) | Status::Writing(_))
    }

    /// Whether the pipeline runs (reading the file or making the disc): "Cancel" stops it.
    pub fn working(&self) -> bool {
        matches!(self.status, Status::Working(_))
    }

    /// LATHE-VIDEO: "Cancel": the worker is told to stop (it checks `cancelled`), its result is ignored, the lathe is back to what it was before (the file chosen
    /// earlier, or nothing).
    pub fn cancel(&mut self) {
        if !self.working() {
            return;
        }
        CANCELLED.fetch_max(self.job, Ordering::SeqCst);
        self.job += 1;
        self.progress = None;
        self.write = None;
        self.after = After::Nothing;
        self.status = if self.source.is_some() { Status::Ready } else { Status::Idle };
    }

    /// The whole window was dragged so that it starts at `t` seconds (the same length).
    pub fn set_window(&mut self, t: f64) {
        if let Some(s) = self.source.as_ref().filter(|_| self.can_pick()) {
            let r = mc_disc_audio::move_window(self.range, t, s.wave.length);
            self.set_range(r);
        }
    }

    /// "Compressed to fit", when the disc made for the selected range had to be made smaller.
    pub fn compressed_note(&self) -> Option<String> {
        self.disc.as_ref().filter(|d| d.compressed && self.disc_ready()).map(|d| mc_disc_audio::describe(d.step))
    }

    /// The start handle was dragged to `t` seconds: the range follows within the file and the disc's length (the disc made for the old range is dropped).
    pub fn set_start(&mut self, t: f64) {
        if let Some(s) = self.source.as_ref().filter(|_| self.can_pick()) {
            let r = mc_disc_audio::move_start(self.range, t, s.wave.length, self.max_secs());
            self.set_range(r);
        }
    }

    /// The end handle was dragged to `t` seconds.
    pub fn set_end(&mut self, t: f64) {
        if let Some(s) = self.source.as_ref().filter(|_| self.can_pick()) {
            let r = mc_disc_audio::move_end(self.range, t, s.wave.length, self.max_secs());
            self.set_range(r);
        }
    }

    fn set_range(&mut self, r: (f64, f64)) {
        if r == self.range {
            return;
        }
        self.range = r;
        self.hint_section = false;
        self.disc = None;
        self.hash = None;
        self.stop_preview();
        if matches!(self.status, Status::Error(_)) {
            self.status = Status::Ready;
        }
    }

    /// The disc made for the selected range, if there is one.
    fn disc_ready(&self) -> bool {
        self.disc.is_some() && self.disc_range == self.range
    }

    fn stop_preview(&mut self) {
        if self.preview {
            self.preview = false;
            crate::sound::with(|e| e.stop_preview());
        }
    }

    /// The line the screen shows, and whether it is an error.
    pub fn line(&self) -> (String, bool) {
        match &self.status {
            Status::Idle => ("Choose a sound file".into(), false),
            Status::Picking => ("Choosing a file...".into(), false),
            Status::Working(Stage::Decoding) => (
                match self.progress {
                    Some((secs, Some(total))) if total > 0.0 => format!("Reading the file... {}%", ((secs / total * 100.0) as u32).min(100)),
                    Some((secs, None)) if secs >= 1.0 => format!("Reading the file... {}", mc_disc_audio::mmss(secs as u32)),
                    _ => "Reading the file...".into(),
                },
                false,
            ),
            Status::Working(Stage::Resampling) => ("Resampling...".into(), false),
            Status::Working(Stage::Normalising) => ("Levelling...".into(), false),
            Status::Working(Stage::Encoding) => ("Encoding...".into(), false),
            Status::Ready => (if self.preview { format!("Playing: {}", self.file_name) } else { self.file_name.clone() }, false),
            Status::Uploading(s, t) => (format!("Uploading {}%", if *t == 0 { 0 } else { (*s as u64 * 100 / *t as u64) as u32 }), false),
            Status::Writing(_) => ("Writing...".into(), false),
            Status::Done => {
                let note = self.compressed_note().map(|n| format!(" ({})", n.to_lowercase())).unwrap_or_default();
                (format!("Written! {}{note}", mc_disc_audio::mmss_tenths(self.range.1 - self.range.0)), false)
            }
            Status::Error(e) => (e.clone(), true),
        }
    }
}

static LATHE: Mutex<Lathe> = Mutex::new(Lathe::new());

/// Jobs up to this number were cancelled ("Cancel"): their workers stop at the next check.
static CANCELLED: AtomicU64 = AtomicU64::new(0);

/// Runs `f` on the lathe's state.
pub fn lathe<R>(f: impl FnOnce(&mut Lathe) -> R) -> R {
    f(&mut LATHE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// A write that the server did not answer with a disc in the output for this long is a refusal (the input was taken out, the output was full).
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(8);

/// A scene (`ingui=disc_lathe`) chose its file before the screen opened: the opening keeps it.
static HOLD_NEXT_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The visual scenes' set-up: a lathe with `sound` chosen (its waveform read now) and, if given, the range `start..end` selected; the screen that opens next
/// starts from it. False when the file cannot be read.
pub fn scene_open(sound: &Path, range: Option<(f64, f64)>) -> bool {
    lathe_opened();
    let job = lathe(|l| {
        l.job += 1;
        l.job
    });
    load_path(sound, job);
    let ok = lathe(|l| {
        if let Some((a, b)) = range {
            l.set_end(b);
            l.set_start(a);
        }
        l.source.is_some()
    });
    HOLD_NEXT_OPEN.store(ok, std::sync::atomic::Ordering::SeqCst);
    ok
}

/// The lathe's screen opened: a fresh start (the server's limits are kept).
pub fn lathe_opened() {
    if HOLD_NEXT_OPEN.swap(false, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    lathe(|l| {
        l.stop_preview();
        CANCELLED.fetch_max(l.job, Ordering::SeqCst);
        let hello = l.hello;
        let (job, source_id) = (l.job + 1, l.source_id + 1);
        *l = Lathe::new();
        l.hello = hello;
        l.job = job;
        l.source_id = source_id;
    });
}

/// The lathe's screen closed: a preview stops, its temporary file goes.
pub fn lathe_closed() {
    lathe(|l| l.stop_preview());
    let _ = std::fs::remove_file(preview_path());
}

/// The sound files the picker lists first (the video containers are `mc_disc_audio::VIDEO_EXTS`).
const SOUND_EXTS: [&str; 8] = ["ogg", "oga", "mp3", "flac", "wav", "m4a", "aac", "opus"];

/// The hooks of the worker of job `job`: its steps and the decoder's progress go to the lathe (while the job is the current one), "Cancel" stops it.
fn run_job<R>(job: u64, f: impl FnOnce(&mut mc_disc_audio::Hooks) -> R) -> R {
    let mut stage = |stage: Stage| {
        lathe(|l| {
            if l.job == job {
                l.status = Status::Working(stage);
            }
        })
    };
    let mut read = |secs: f64, total: Option<f64>| {
        lathe(|l| {
            if l.job == job {
                l.progress = Some((secs, total));
            }
        })
    };
    let cancelled = || CANCELLED.load(Ordering::SeqCst) >= job;
    f(&mut mc_disc_audio::Hooks { stage: &mut stage, read: &mut read, cancelled: &cancelled })
}

/// A decoder that panics on a damaged file must not leave the lathe "working" for ever: the panic is an error.
fn guarded<R>(f: impl FnOnce() -> Result<R, mc_disc_audio::AudioError>) -> Result<R, mc_disc_audio::AudioError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err(mc_disc_audio::AudioError::Unsupported("the decoder failed".into())))
}

/// "Choose...": the system's file picker on a worker thread, then the waveform on the same thread.
pub fn pick_file() {
    let job = lathe(|l| {
        if !l.can_pick() {
            return None;
        }
        l.job += 1;
        l.status = Status::Picking;
        Some(l.job)
    });
    let Some(job) = job else { return };
    std::thread::spawn(move || {
        let all: Vec<&str> = SOUND_EXTS.iter().chain(mc_disc_audio::VIDEO_EXTS.iter()).copied().collect();
        let file = rfd::FileDialog::new()
            .set_title("Choose a sound or video file for the disc")
            .add_filter("Sound and video files", &all)
            .add_filter("Sound files", &SOUND_EXTS)
            .add_filter("Video files", &mc_disc_audio::VIDEO_EXTS)
            .add_filter("All files", &["*"])
            .pick_file();
        match file {
            Some(path) => load_path(&path, job),
            None => lathe(|l| {
                if l.job == job {
                    l.status = if l.source.is_some() { Status::Ready } else { Status::Idle };
                }
            }),
        }
    });
}

/// Reads a chosen file's waveform (on the caller's thread); the result goes to the lathe unless a newer file was chosen meanwhile. The range starts at the
/// beginning, as long as the server's longest disc allows.
pub fn load_path(path: &Path, job: u64) {
    lathe(|l| {
        if l.job == job {
            l.status = Status::Working(Stage::Decoding);
        }
    });
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let r = guarded(|| run_job(job, |h| mc_disc_audio::analyse_file_with(path, h)));
    lathe(|l| {
        if l.job != job {
            return;
        }
        l.progress = None;
        l.stop_preview();
        l.file_name = name;
        l.hash = None;
        l.disc = None;
        l.write = None;
        l.after = After::Nothing;
        l.source_id += 1;
        match r {
            Ok(wave) => {
                l.range = mc_disc_audio::initial_range(wave.length, l.max_secs());
                l.hint_section = wave.length > l.max_secs() + 1e-9;
                l.source = Some(Source { path: path.to_path_buf(), wave });
                l.status = Status::Ready;
            }
            Err(e) => {
                l.source = None;
                l.range = (0.0, 0.0);
                l.status = Status::Error(e.to_string());
            }
        }
    });
}

/// Converts the selected range on a worker thread (the pipeline of `mc_disc_audio`); `after` says what happens when it is done. Called with the lathe locked.
fn start_make(l: &mut Lathe, after: After) {
    let Some(src) = l.source.as_ref() else { return };
    l.job += 1;
    let (job, path, opts, range) = (l.job, src.path.clone(), l.options(), l.range);
    l.after = after;
    l.progress = None;
    l.status = Status::Working(Stage::Decoding);
    std::thread::spawn(move || {
        let r = guarded(|| run_job(job, |h| mc_disc_audio::process_file_range_with(&path, &opts, range, h)));
        lathe(|l| {
            if l.job != job {
                return;
            }
            l.progress = None;
            match r {
                Ok(d) => {
                    l.disc = Some(d);
                    l.disc_range = range;
                    made(l);
                }
                Err(e) => {
                    l.disc = None;
                    l.write = None;
                    l.after = After::Nothing;
                    l.status = Status::Error(e.to_string());
                }
            }
        });
    });
}

/// The disc of the selected range exists: a waiting write goes on to the upload, a waiting preview plays.
fn made(l: &mut Lathe) {
    l.status = Status::Ready;
    if l.write.is_some() {
        l.status = Status::Uploading(0, l.disc.as_ref().map_or(0, |d| d.ogg.len() as u32));
    }
    if std::mem::replace(&mut l.after, After::Nothing) == After::Preview {
        play_preview(l);
    }
}

/// The preview's temporary file (the disc exactly as it would be written).
fn preview_path() -> PathBuf {
    std::env::temp_dir().join(format!("mcrs-disc-preview-{}.ogg", std::process::id()))
}

fn play_preview(l: &mut Lathe) {
    let Some(d) = l.disc.as_ref() else { return };
    let path = preview_path();
    if std::fs::write(&path, &d.ogg).is_err() {
        l.status = Status::Error("Cannot play the preview".into());
        return;
    }
    l.preview = crate::sound::with(|e| e.play_preview(&path)).unwrap_or(false);
}

/// "Preview" / "Stop": plays the selected range locally, as it would be written (made first when it is not, then played), or stops it.
pub fn toggle_preview() {
    lathe(|l| {
        if l.preview {
            l.stop_preview();
        } else if l.source.is_some() && l.can_pick() {
            if l.disc_ready() {
                play_preview(l);
            } else {
                start_make(l, After::Preview);
            }
        }
    });
}

/// Each frame: a preview that has played to the end is over.
pub fn preview_tick() {
    lathe(|l| {
        if l.preview && !crate::sound::with(|e| e.preview_playing()).unwrap_or(false) {
            l.preview = false;
        }
    });
}

/// The title a file suggests: its name without the extension (cut to the item's 32 characters).
pub fn title_of(file_name: &str) -> String {
    let stem = Path::new(file_name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    mc_core::custom_art::tag::clean_text(&stem)
}

/// "Write": the selected range becomes a disc (made now when it is not), goes to the server, then into the output of the lathe of window `window`. False
/// when no file is chosen or the lathe is busy.
pub fn request_write(window: u8, signal: u8, look: DiscLook, title: &str) -> bool {
    lathe(|l| {
        if l.source.is_none() || !l.can_pick() {
            return false;
        }
        l.stop_preview();
        l.write = Some((window, signal.clamp(1, 15), look.clamped(), mc_core::custom_art::tag::clean_text(title)));
        l.hash = None;
        if l.disc_ready() {
            l.status = Status::Uploading(0, l.disc.as_ref().map_or(0, |d| d.ogg.len() as u32));
        } else {
            start_make(l, After::Nothing);
        }
        true
    })
}

/// The output slot shows a Custom Disc: written, if it is ours. A write the server never answers turns into an error after [`WRITE_TIMEOUT`].
pub fn lathe_output(stack: Option<&mc_core::item::ItemStack>) {
    lathe(|l| {
        let Status::Writing(since) = l.status else { return };
        let ours = l.hash.map(|h| ch::hex(&h));
        let written = stack.and_then(mc_core::custom_art::tag::DiscTag::from_stack).is_some_and(|t| Some(t.hash) == ours);
        if written {
            l.status = Status::Done;
            l.write = None;
        } else if since.elapsed() > WRITE_TIMEOUT {
            l.status = Status::Error("Not written: a disc in, the output empty".into());
            l.write = None;
        }
    })
}

/// The connection's part, each tick: a write that was asked for starts its upload; the upload's progress shows.
pub fn pump(art: &mut ArtClient) {
    lathe(|l| {
        let Some((_, signal, _, title)) = l.write.clone() else { return };
        if l.hash.is_none() {
            let Some(d) = l.disc.as_ref().filter(|_| l.disc_range == l.range) else { return };
            let meta = Meta::Disc { seconds: d.seconds.min(u16::MAX as u32) as u16, signal };
            match art.start_upload(meta, &title, mc_core::custom_art::WINDOW_DISC_LATHE, d.ogg.clone()) {
                Ok(h) => l.hash = Some(h),
                Err(e) => {
                    l.status = Status::Error(match e {
                        mc_net::art_client::UploadError::NoServer => "This server has no Custom Art".into(),
                        mc_net::art_client::UploadError::NotAllowed => "You may not upload here".into(),
                        mc_net::art_client::UploadError::Busy => "Another upload is running".into(),
                        mc_net::art_client::UploadError::TooBig => "The disc is too big for this server".into(),
                        mc_net::art_client::UploadError::Invalid => "The disc is too long for this server".into(),
                    });
                    l.write = None;
                    return;
                }
            }
        }
        if let (Status::Uploading(..), Some((s, t))) = (&l.status, art.upload_progress()) {
            l.status = Status::Uploading(s, t);
        }
    });
}

// ---------------------------------------------------------------------------------------------------------------- playback

type Pos = (i32, i32, i32);

/// A disc that plays in a jukebox.
struct Cur {
    pos: Pos,
    /// The disc as the server named it.
    hash: Hash,
    /// Its own file plays (not a fallback): only then a removal of `hash` stops it.
    real: bool,
    play: PlayDisc,
    since: Instant,
}

struct Playback {
    /// The discs waiting for their file: the message and when it came. One, or (JUKEBOX-MULTI) one per jukebox.
    pending: Vec<(PlayDisc, Instant)>,
    /// The jukeboxes whose disc plays. One, or (JUKEBOX-MULTI) several.
    current: Vec<Cur>,
    /// ART-MANAGE M2: discs whose fallback is an owner's sound that is on its way: (the server's disc, the message with the sound's hash, when the disc began).
    fb_wait: Vec<(Hash, PlayDisc, Instant)>,
    /// Vanilla-record fallbacks that are cut when the disc's song is over: the jukebox and that moment.
    cuts: Vec<(Pos, Instant)>,
    /// The server's disc fallback (its `Hello`).
    fallback: DiscFallback,
    /// Removed discs the server says to play another file for.
    instead: BTreeMap<Hash, Hash>,
}

static PLAYBACK: Mutex<Playback> =
    Mutex::new(Playback { pending: Vec::new(), current: Vec::new(), fb_wait: Vec::new(), cuts: Vec::new(), fallback: DiscFallback::Silent, instead: BTreeMap::new() });

fn playback<R>(f: impl FnOnce(&mut Playback) -> R) -> R {
    f(&mut PLAYBACK.lock().unwrap_or_else(|e| e.into_inner()))
}

/// A new connection: nothing plays or waits, the lathe forgets the old server.
pub fn new_connection() {
    playback(|p| {
        p.pending.clear();
        p.current.clear();
        p.fb_wait.clear();
        p.cuts.clear();
        p.fallback = DiscFallback::Silent;
        p.instead.clear();
    });
    lathe(|l| {
        l.hello = None;
        if matches!(l.status, Status::Uploading(..) | Status::Writing(_)) {
            l.status = Status::Error("The connection was lost".into());
        }
        l.write = None;
    });
}

/// The player changed dimension (or respawned into another world): what plays was stopped with the old world's sounds, and a disc that was still
/// downloading, a fallback that was waiting for its sound or one that was to be cut would otherwise start in the new world at the old coordinates
/// (the server sends no stop for another dimension). The server's fallback mode and its "play this instead" list belong to the connection and stay.
pub fn world_changed() {
    playback(|p| {
        p.pending.clear();
        p.current.clear();
        p.fb_wait.clear();
        p.cuts.clear();
    });
}

/// The cache file of a disc.
pub fn disc_path(cache_dir: &Path, hash: &Hash) -> PathBuf {
    cache_dir.join(format!("{}.{}", ch::hex(hash), Kind::Disc.ext()))
}

/// Where in the song playback starts: the server's position plus the time since its message (download, decode), in seconds; `None` past the end.
pub fn start_at(p: &PlayDisc, since: Duration) -> Option<f64> {
    let t = p.at_ms as f64 / 1000.0 + since.as_secs_f64();
    (t < p.seconds as f64 + 1.0).then_some(t)
}

/// What the game should do with a disc whose file is ready.
#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub file: PathBuf,
    pub pos: (i32, i32, i32),
    pub at: f64,
    /// The song's length in seconds.
    pub seconds: f64,
    pub title: String,
}

/// What a disc does when its own file cannot play (removed, missing, damaged, or slower than the server's fetch timeout).
#[derive(Clone, Debug, PartialEq)]
pub enum Fx {
    /// Silence; "Now playing: <title>" shows as for any disc.
    Silent { title: String },
    /// A vanilla record, cut when the song is over (`remaining` seconds from now).
    Record { name: &'static str, pos: Pos, title: String, remaining: f64 },
    /// An owner's sound: fetched, then played from where the song is by [`ready`].
    Sound { hash: Hash },
    /// The song is over: nothing to do.
    Nothing,
}

/// The fallback for the disc `p`, announced `since` ago.
pub fn fallback_fx(fb: DiscFallback, p: &PlayDisc, since: Duration) -> Fx {
    let Some(t) = start_at(p, since) else { return Fx::Nothing };
    match fb {
        DiscFallback::Silent => Fx::Silent { title: p.title.clone() },
        DiscFallback::Record(i) => Fx::Record { name: ch::RECORDS[(i as usize).min(ch::RECORDS.len() - 1)], pos: (p.x, p.y, p.z), title: p.title.clone(), remaining: (p.seconds as f64 - t).max(0.0) },
        DiscFallback::Sound(hash) => Fx::Sound { hash },
    }
}

/// Carries out a fallback. The silent one and the vanilla record act on the sound engine now; an owner's sound waits for its file ([`ready`] starts it).
fn run_fx(art: &mut ArtClient, fx: Fx, p: &PlayDisc, since: Duration, multi: bool) {
    match fx {
        Fx::Nothing => {}
        Fx::Silent { title } => {
            crate::sound::with(|e| e.now_playing_silent(&title));
        }
        Fx::Record { name, pos, title, remaining } => {
            playback(|pb| {
                if !multi {
                    pb.current.clear();
                    pb.cuts.clear();
                }
                pb.current.retain(|c| c.pos != pos);
                pb.cuts.retain(|(q, _)| *q != pos);
                pb.current.push(Cur { pos, hash: p.hash, real: false, play: p.clone(), since: Instant::now().checked_sub(since).unwrap_or_else(Instant::now) });
                pb.cuts.push((pos, Instant::now() + Duration::from_secs_f64(remaining)));
            });
            crate::sound::with(|e| {
                e.play_record(Some(name), pos.0 as f32, pos.1 as f32, pos.2 as f32);
                e.now_playing_silent(&title);
            });
        }
        Fx::Sound { hash } => {
            let when = Instant::now().checked_sub(since).unwrap_or_else(Instant::now);
            playback(|pb| {
                if multi {
                    pb.fb_wait.retain(|(_, q, _)| (q.x, q.y, q.z) != (p.x, p.y, p.z));
                } else {
                    pb.fb_wait.clear();
                }
                pb.fb_wait.push((p.hash, PlayDisc { hash, ..p.clone() }, when));
            });
            // (a file in the cache answers with `Ready` at the next events; a removed one with `Removed`, which turns this into the silent fallback)
            art.want(hash, Kind::Disc);
        }
    }
}

/// The records cut at the end of their song: the jukeboxes whose vanilla-record fallback is over at `now` (removed from the bookkeeping; the caller stops the stream).
pub fn due_cuts(now: Instant) -> Vec<Pos> {
    playback(|pb| {
        let due: Vec<Pos> = pb.cuts.iter().filter(|(_, end)| *end <= now).map(|(p, _)| *p).collect();
        pb.cuts.retain(|(_, end)| *end > now);
        for pos in &due {
            pb.current.retain(|c| c.pos != *pos);
        }
        due
    })
}

/// Each tick: the fallback records whose song is over stop.
pub fn tick() {
    for pos in due_cuts(Instant::now()) {
        crate::sound::with(|e| e.play_record(None, pos.0 as f32, pos.1 as f32, pos.2 as f32));
    }
}

/// The `MCRS|Art` events of the connection (called each tick with what `take_events` returned). The payloads to send go into `out`.
pub fn on_event(art: &mut ArtClient, ev: ArtEvent, out: &mut Vec<Vec<u8>>) {
    let multi = crate::backport::jukebox_multi();
    match ev {
        ArtEvent::Hello(h) => {
            lathe(|l| l.hello = Some(h));
            if h.enabled {
                playback(|pb| pb.fallback = h.disc_fallback);
                if let DiscFallback::Sound(hash) = h.disc_fallback {
                    // (fetched ahead, so the fallback plays at once when it is needed)
                    art.want(hash, Kind::Disc);
                }
            }
        }
        ArtEvent::Upload { hash, code } => lathe(|l| {
            if l.hash != Some(hash) {
                return;
            }
            let Some((window, signal, look, title)) = l.write.clone() else { return };
            if code == Code::Ok {
                if let Some(p) = art.write_disc(window, hash, signal, look, &title) {
                    out.push(p);
                }
                l.status = Status::Writing(Instant::now());
            } else {
                l.status = Status::Error(format!("Not stored: {}", code.text()));
                l.write = None;
                l.hash = None;
            }
        }),
        ArtEvent::PlayDisc(p) => {
            // (a removed disc the server wants another file for plays that file)
            let p = playback(|pb| pb.instead.get(&p.hash).map(|i| PlayDisc { hash: *i, ..p.clone() })).unwrap_or(p);
            let hash = p.hash;
            disc_offered(p.clone(), multi);
            // (a file in the cache answers at once with `Ready`, handled with the next events; a removed one with `Removed`)
            art.want(hash, Kind::Disc);
            if art.is_slow(&hash) {
                // (already past the fetch timeout: the fallback plays now, the real disc joins when it arrives)
                let fb = playback(|pb| pb.fallback);
                run_fx(art, fallback_fx(fb, &p, Duration::ZERO), &p, Duration::ZERO, multi);
            }
        }
        ArtEvent::Ready { hash, kind: Kind::Disc } => {
            for s in ready(art.cache().dir(), hash, multi) {
                crate::sound::with(|e| e.play_custom_record(&s.file, s.pos.0 as f32, s.pos.1 as f32, s.pos.2 as f32, s.at, s.seconds, &s.title));
            }
        }
        ArtEvent::StopDisc { x, y, z } => {
            if stop((x, y, z)) {
                crate::sound::with(|e| e.play_record(None, x as f32, y as f32, z as f32));
            }
        }
        ArtEvent::Missing(h) | ArtEvent::Removed(h) | ArtEvent::Damaged(h) => {
            // (nothing will come: the waiting discs show the fallback; a fallback sound that is gone too is silence)
            let (waiting, sounds, fb) = playback(|pb| {
                let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut pb.pending).into_iter().partition(|(p, _)| p.hash == h);
                pb.pending = rest;
                let (sounds, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut pb.fb_wait).into_iter().partition(|(_, q, _)| q.hash == h);
                pb.fb_wait = rest;
                (mine, sounds, pb.fallback)
            });
            for (p, when) in waiting {
                let since = when.elapsed();
                run_fx(art, fallback_fx(fb, &p, since), &p, since, multi);
            }
            for (orig, q, when) in sounds {
                let since = when.elapsed();
                let p = PlayDisc { hash: orig, ..q };
                run_fx(art, fallback_fx(DiscFallback::Silent, &p, since), &p, since, multi);
            }
        }
        ArtEvent::TimedOut { hash, kind: Kind::Disc } => {
            // (the real file goes on downloading; the fallback fills the wait and `ready` replaces it)
            let (waiting, fb) = playback(|pb| (pb.pending.iter().filter(|(p, _)| p.hash == hash).cloned().collect::<Vec<_>>(), pb.fallback));
            for (p, when) in waiting {
                let since = when.elapsed();
                run_fx(art, fallback_fx(fb, &p, since), &p, since, multi);
            }
        }
        ArtEvent::Revoked { hash, instead } => {
            let acts = playback(|pb| revoke(pb, hash, instead));
            let fb = playback(|pb| pb.fallback);
            for (p, since, playing) in acts {
                if playing {
                    crate::sound::with(|e| e.play_record(None, p.x as f32, p.y as f32, p.z as f32));
                }
                match instead {
                    Some(i) => {
                        // (the song goes on from where it is, from the other file)
                        let q = PlayDisc { hash: i, at_ms: p.at_ms.saturating_add(since.as_millis().min(u32::MAX as u128) as u32), ..p.clone() };
                        disc_offered(q, multi);
                        art.want(i, Kind::Disc);
                    }
                    None => run_fx(art, fallback_fx(fb, &p, since), &p, since, multi),
                }
            }
        }
        ArtEvent::Restored(hash) => playback(|pb| {
            pb.instead.remove(&hash);
        }),
        _ => {}
    }
}

/// The server removed the disc `hash` (`instead`: play that file for it from now on): the discs that wait for it, and the ones that play it, with how long they have
/// been going and whether their stream is running. The ones that play are forgotten; the caller stops their stream.
fn revoke(pb: &mut Playback, hash: Hash, instead: Option<Hash>) -> Vec<(PlayDisc, Duration, bool)> {
    match instead {
        Some(i) => {
            pb.instead.insert(hash, i);
        }
        None => {
            pb.instead.remove(&hash);
        }
    }
    let mut acts = Vec::new();
    let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut pb.pending).into_iter().partition(|(p, _)| p.hash == hash);
    pb.pending = rest;
    acts.extend(mine.into_iter().map(|(p, when)| (p, when.elapsed(), false)));
    let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut pb.current).into_iter().partition(|c| c.hash == hash && c.real);
    pb.current = rest;
    for c in mine {
        pb.cuts.retain(|(q, _)| *q != c.pos);
        acts.push((c.play, c.since.elapsed(), true));
    }
    acts
}

/// The server says a Custom Disc plays (`PlayDisc`): it waits for its file. With one record stream (`multi` false) it takes the place of any other that waits;
/// with several (JUKEBOX-MULTI) only the one waiting for the same jukebox is replaced.
pub fn disc_offered(p: PlayDisc, multi: bool) {
    playback(|pb| {
        if multi {
            pb.pending.retain(|(q, _)| (q.x, q.y, q.z) != (p.x, p.y, p.z));
            pb.fb_wait.retain(|(_, q, _)| (q.x, q.y, q.z) != (p.x, p.y, p.z));
        } else {
            pb.pending.clear();
            pb.fb_wait.clear();
        }
        pb.pending.push((p, Instant::now()));
    });
}

/// The file of the waiting disc `hash` is ready: what to play (each of them is a current one now: a disc that waits in several jukeboxes starts in all of them);
/// nothing when none waits for it or its song is over. With one record stream (`multi` false) a new one replaces the one that played. The file of a fallback sound
/// (ART-MANAGE M2) starts the same way, unless the disc's own file plays there already; a disc's own file that arrives later replaces its fallback.
pub fn ready(cache_dir: &Path, hash: Hash, multi: bool) -> Vec<Start> {
    playback(|pb| {
        let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut pb.pending).into_iter().partition(|(p, _)| p.hash == hash);
        pb.pending = rest;
        // the fallback sounds that wait for this file, and the ones that waited for this disc (its own file is here: they are not needed)
        let (fbs, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut pb.fb_wait).into_iter().partition(|(_, q, _)| q.hash == hash);
        pb.fb_wait = rest.into_iter().filter(|(orig, _, _)| *orig != hash).collect();
        let mut starts: Vec<(Hash, bool, PlayDisc, Instant)> = mine.into_iter().map(|(p, when)| (p.hash, true, p, when)).collect();
        for (orig, q, when) in fbs {
            let (pos, real_here) = ((q.x, q.y, q.z), pb.current.iter().any(|c| (c.pos.0, c.pos.1, c.pos.2) == (q.x, q.y, q.z) && c.real && c.hash == orig));
            if !real_here && pb.pending.iter().all(|(p, _)| (p.x, p.y, p.z) != pos || p.hash == orig) {
                starts.push((orig, false, q, when));
            }
        }
        let mut out = Vec::new();
        for (orig, real, p, when) in starts {
            let Some(at) = start_at(&p, when.elapsed()) else { continue };
            let pos = (p.x, p.y, p.z);
            if !multi {
                pb.current.clear();
                pb.cuts.clear();
            }
            pb.current.retain(|c| c.pos != pos);
            pb.cuts.retain(|(q, _)| *q != pos);
            pb.current.push(Cur { pos, hash: orig, real, play: PlayDisc { hash: orig, ..p.clone() }, since: when });
            out.push(Start { file: disc_path(cache_dir, &hash), pos, at, seconds: p.seconds as f64, title: p.title });
        }
        out
    })
}

/// A vanilla record event (world event 1005) took a record stream. `None` (one stream): no Custom Disc plays any more, and none waits. `Some(pos)` (JUKEBOX-MULTI):
/// the disc of that jukebox is replaced or taken out, the others go on.
pub fn record_event(at: Option<(i32, i32, i32)>) {
    playback(|pb| match at {
        None => {
            pb.current.clear();
            pb.pending.clear();
            pb.fb_wait.clear();
            pb.cuts.clear();
        }
        Some(pos) => {
            pb.current.retain(|c| c.pos != pos);
            pb.pending.retain(|(p, _)| (p.x, p.y, p.z) != pos);
            pb.fb_wait.retain(|(_, q, _)| (q.x, q.y, q.z) != pos);
            pb.cuts.retain(|(q, _)| *q != pos);
        }
    });
}

/// `StopDisc` at `pos`: true when the disc of that jukebox plays here (its record stream is to stop); a disc still waiting for its file is forgotten.
pub fn stop(pos: (i32, i32, i32)) -> bool {
    playback(|pb| {
        pb.pending.retain(|(p, _)| (p.x, p.y, p.z) != pos);
        pb.fb_wait.retain(|(_, q, _)| (q.x, q.y, q.z) != pos);
        pb.cuts.retain(|(q, _)| *q != pos);
        let n = pb.current.len();
        pb.current.retain(|c| c.pos != pos);
        pb.current.len() != n
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The state is process-wide: the tests that touch it take turns.
    static TURN: Mutex<()> = Mutex::new(());

    fn turn() -> std::sync::MutexGuard<'static, ()> {
        TURN.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn play(at_ms: u32, seconds: u16) -> PlayDisc {
        PlayDisc { x: 1, y: 64, z: -3, hash: [7; 32], seconds, at_ms, title: "Song".into() }
    }

    #[test]
    fn a_player_who_arrives_mid_song_starts_where_the_song_is() {
        assert_eq!(start_at(&play(0, 10), Duration::ZERO), Some(0.0));
        assert_eq!(start_at(&play(4_000, 10), Duration::from_millis(1500)), Some(5.5), "the download time is skipped too");
        assert_eq!(start_at(&play(9_000, 10), Duration::from_secs(5)), None, "over");
    }

    #[test]
    fn a_disc_waits_for_its_file_then_plays_and_stops() {
        let _g = turn();
        new_connection();
        let dir = Path::new("cache");
        playback(|pb| pb.pending = vec![(play(2_000, 30), Instant::now())]);
        assert!(ready(dir, [8; 32], false).is_empty(), "another file");
        let mut got = ready(dir, [7; 32], false);
        assert_eq!(got.len(), 1);
        let s = got.pop().expect("its file");
        assert_eq!((s.pos, s.title.as_str()), ((1, 64, -3), "Song"));
        assert!(s.at >= 2.0 && s.at < 3.0);
        assert_eq!(s.file, dir.join(format!("{}.ogg", "07".repeat(32))));
        assert!(ready(dir, [7; 32], false).is_empty(), "once");
        assert!(!stop((9, 9, 9)), "another jukebox");
        assert!(stop((1, 64, -3)));
        assert!(!stop((1, 64, -3)));
        // a stop while the file is still on its way: nothing plays when it arrives
        playback(|pb| pb.pending = vec![(play(0, 30), Instant::now())]);
        assert!(!stop((1, 64, -3)));
        assert!(ready(dir, [7; 32], false).is_empty());
    }

    /// MEDIA audit 1115 #8: a disc still downloading when the player goes through a portal does not start in the other dimension.
    #[test]
    fn a_dimension_change_forgets_the_discs_that_were_on_their_way() {
        let _g = turn();
        new_connection();
        let dir = Path::new("cache");
        playback(|pb| {
            pb.pending = vec![(play(0, 30), Instant::now())];
            pb.fb_wait = vec![([7; 32], play(0, 30), Instant::now())];
            pb.cuts = vec![((1, 64, -3), Instant::now())];
            pb.fallback = DiscFallback::Silent;
        });
        world_changed();
        assert!(playback(|pb| pb.pending.is_empty() && pb.fb_wait.is_empty() && pb.cuts.is_empty() && pb.current.is_empty()));
        assert!(ready(dir, [7; 32], false).is_empty(), "the file arrives in the new world: nothing starts");
        assert!(due_cuts(Instant::now() + Duration::from_secs(60)).is_empty());
        // (a disc offered in the new world still waits and plays)
        disc_offered(play(0, 30), false);
        assert_eq!(ready(dir, [7; 32], false).len(), 1);
    }

    fn play_at(x: i32, hash: u8) -> PlayDisc {
        PlayDisc { x, y: 64, z: 0, hash: [hash; 32], seconds: 60, at_ms: 0, title: "S".into() }
    }

    /// JUKEBOX-MULTI: discs in several jukeboxes wait and play side by side; a stop, an eject or a replacement touches that jukebox only. With one stream
    /// (switch off) the newest disc takes the place of the others, as before.
    #[test]
    fn several_discs_play_side_by_side_and_stop_one_by_one() {
        let _g = turn();
        new_connection();
        let dir = Path::new("cache");
        // two jukeboxes, one disc (the same file twice) and another disc
        disc_offered(play_at(0, 1), true);
        disc_offered(play_at(1, 1), true);
        disc_offered(play_at(2, 2), true);
        let two = ready(dir, [1; 32], true);
        assert_eq!(two.iter().map(|s| s.pos.0).collect::<Vec<_>>(), vec![0, 1], "one file ready: both jukeboxes that wait for it start");
        let three = ready(dir, [2; 32], true);
        assert_eq!(three.len(), 1);
        assert!(stop((1, 64, 0)), "the second jukebox's disc stops");
        assert!(!stop((1, 64, 0)));
        assert!(stop((0, 64, 0)) && stop((2, 64, 0)), "the others played until their own stop");
        // a replacement and a vanilla record in one jukebox leave the others alone
        disc_offered(play_at(5, 3), true);
        disc_offered(play_at(6, 3), true);
        disc_offered(play_at(5, 4), true);
        record_event(Some((6, 64, 0)));
        let mut waiting: Vec<(i32, u8)> = playback(|pb| pb.pending.iter().map(|(p, _)| (p.x, p.hash[0])).collect());
        waiting.sort();
        assert_eq!(waiting, vec![(5, 4)], "the jukebox 5 now waits for its newer disc, 6 was taken by a vanilla record");
        // one stream: the newest disc replaces the waiting ones, and a record event clears everything
        new_connection();
        disc_offered(play_at(0, 1), false);
        disc_offered(play_at(1, 1), false);
        assert_eq!(ready(dir, [1; 32], false).len(), 1);
        assert!(!stop((0, 64, 0)) && stop((1, 64, 0)));
        disc_offered(play_at(0, 1), false);
        let _ = ready(dir, [1; 32], false);
        record_event(None);
        assert!(!stop((0, 64, 0)), "a vanilla record took the one stream");
    }

    #[test]
    fn the_lathe_takes_the_servers_limits_and_reports_its_steps() {
        let _g = turn();
        lathe_opened();
        lathe(|l| {
            assert_eq!(l.options().max_secs, 360);
            l.hello = Some(Hello { enabled: true, may_upload: true, max_px: 64, max_disc_secs: 120, max_painting_bytes: 1, max_disc_bytes: 5000, quota_bytes: 1, used_bytes: 0, rate_kbps: 1, ..Hello::disabled() });
            assert_eq!((l.options().max_secs, l.options().max_bytes), (120, 5000));
            assert_eq!(l.line(), ("Choose a sound file".to_string(), false));
            l.status = Status::Uploading(50, 200);
            assert_eq!(l.line().0, "Uploading 25%");
            assert!(!l.can_pick());
        });
        assert!(!request_write(1, 1, DiscLook::default(), "x"), "no file");
        assert_eq!(title_of("My Song.final.mp3"), "My Song.final");
        assert_eq!(title_of("\u{a7}cRed.ogg"), "cRed");
        lathe_opened();
    }

    /// A lathe with a file of `len` seconds chosen (no real file: the tests that make a disc use a path that does not exist).
    fn with_file(len: f64) {
        lathe(|l| {
            l.source = Some(Source { path: PathBuf::from("mcrs-no-such-file.wav"), wave: Waveform { length: len, truncated: false, peaks: vec![0.5; (len * 100.0) as usize] } });
            l.range = mc_disc_audio::initial_range(len, l.max_secs());
            l.file_name = "song.wav".into();
            l.status = Status::Ready;
        });
    }

    fn fake_disc(l: &mut Lathe) {
        l.disc = Some(Disc { ogg: vec![1, 2, 3], seconds: 5, length: 5.0, channels: 1, cut: false, gain_db: 0.0, step: mc_disc_audio::Step { quality: 0.4, mono: false }, compressed: false });
        l.disc_range = l.range;
    }

    #[test]
    fn the_handles_move_the_range_within_the_file_and_the_longest_disc() {
        let _g = turn();
        lathe_opened();
        with_file(1000.0);
        lathe(|l| {
            assert_eq!(l.range, (0.0, 360.0), "the server's longest disc (6 minutes by default)");
            l.set_end(900.0);
            assert_eq!(l.range, (0.0, 360.0), "the end cannot go past the disc length");
            l.set_start(500.0);
            assert_eq!(l.range, (359.0, 360.0), "the start stops a second before the end");
            l.set_end(1000.0);
            assert_eq!(l.range, (359.0, 719.0));
            l.set_start(0.0);
            assert_eq!(l.range, (359.0, 719.0), "the start cannot go further back than the disc is long");
            l.set_end(5000.0);
            assert!(l.range.1 <= 719.0 && l.range.1 - l.range.0 <= 360.0);
            // a server with a shorter limit
            l.hello = Some(Hello { enabled: true, may_upload: true, max_px: 64, max_disc_secs: 60, max_painting_bytes: 1, max_disc_bytes: 5000, quota_bytes: 1, used_bytes: 0, rate_kbps: 1, ..Hello::disabled() });
            l.set_start(0.0);
            l.set_end(1000.0);
            assert!(l.range.1 - l.range.0 <= 60.0, "{:?}", l.range);
            // a busy lathe keeps its range
            let before = l.range;
            l.status = Status::Uploading(1, 2);
            l.set_end(before.0 + 10.0);
            assert_eq!(l.range, before);
        });
        lathe_opened();
    }

    #[test]
    fn moving_a_handle_drops_the_disc_made_for_the_old_range() {
        let _g = turn();
        lathe_opened();
        with_file(100.0);
        lathe(|l| {
            fake_disc(l);
            assert!(l.disc_ready());
            l.set_end(l.range.1);
            assert!(l.disc_ready(), "no move, nothing dropped");
            l.set_end(50.0);
            assert!(l.disc.is_none() && !l.disc_ready());
            assert_eq!(l.range, (0.0, 50.0));
            l.status = Status::Error("old".into());
            l.set_end(60.0);
            assert_eq!(l.status, Status::Ready, "a new range clears the old error");
        });
        lathe_opened();
    }

    #[test]
    fn a_write_needs_a_file_uploads_a_ready_disc_and_makes_a_missing_one() {
        let _g = turn();
        lathe_opened();
        assert!(!request_write(1, 1, DiscLook::default(), "x"), "no file chosen");
        with_file(100.0);
        // the disc of this range exists: the write goes straight to the upload
        lathe(fake_disc);
        assert!(request_write(3, 7, DiscLook { pattern: 2, color_a: 1, color_b: 2 }, "\u{a7}cTitle"));
        lathe(|l| {
            assert_eq!(l.status, Status::Uploading(0, 3));
            assert_eq!(l.write, Some((3, 7, DiscLook { pattern: 2, color_a: 1, color_b: 2 }, "cTitle".to_string())));
            assert!(!l.can_pick());
        });
        assert!(!request_write(3, 7, DiscLook::default(), "x"), "busy");
        lathe_opened();
        // no disc for the range: it is made first (this file does not exist: the error ends the write)
        with_file(100.0);
        assert!(request_write(1, 1, DiscLook::default(), "x"));
        let t0 = Instant::now();
        loop {
            let (status, write) = lathe(|l| (l.status.clone(), l.write.clone()));
            if let Status::Error(e) = status {
                assert!(e.contains("cannot read the file"), "{e}");
                assert!(write.is_none(), "a failed make ends the write");
                break;
            }
            assert!(t0.elapsed() < Duration::from_secs(10), "the worker did not answer");
            std::thread::sleep(Duration::from_millis(10));
        }
        lathe_opened();
    }

    #[test]
    fn a_made_disc_goes_on_to_the_upload_only_when_a_write_waits() {
        let _g = turn();
        lathe_opened();
        with_file(100.0);
        lathe(|l| {
            fake_disc(l);
            made(l);
            assert_eq!(l.status, Status::Ready, "nothing waits: just ready");
            l.write = Some((1, 1, DiscLook::default(), String::new()));
            made(l);
            assert_eq!(l.status, Status::Uploading(0, 3));
            assert_eq!(l.line().0, "Uploading 0%");
        });
        lathe_opened();
        assert!(lathe(|l| l.source.is_none() && l.disc.is_none() && l.write.is_none() && l.range == (0.0, 0.0)), "a fresh lathe has nothing");
    }

    #[test]
    fn a_failed_file_is_an_error_and_a_good_one_selects_the_start() {
        let _g = turn();
        lathe_opened();
        let job = lathe(|l| {
            l.job += 1;
            l.job
        });
        load_path(Path::new("mcrs-no-such-file.ogg"), job);
        lathe(|l| {
            assert!(matches!(l.status, Status::Error(_)) && l.source.is_none());
            assert!(l.can_pick(), "another file may be chosen");
        });
        // a file from before (an older job) is ignored
        let stale = job - 1;
        load_path(Path::new("mcrs-no-such-file.ogg"), stale);
        lathe(|l| assert!(l.source.is_none()));
        lathe_opened();
    }

    // ------------------------------------------------------------------------------------------------------------ ART-MANAGE M2: fallbacks, removal, timeout

    use mc_net::art_channel::ToClient;
    use mc_net::art_client::ArtCache;

    fn art_client(tag: &str) -> (ArtClient, PathBuf) {
        let dir = std::env::temp_dir().join(format!("mc_custom_disc_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut c = ArtClient::new(ArtCache::new(&dir, 1 << 30));
        let hello = Hello { enabled: true, may_upload: true, max_px: 64, max_disc_secs: 360, max_painting_bytes: 1 << 20, max_disc_bytes: 12 << 20, quota_bytes: 1 << 30, used_bytes: 0, rate_kbps: 512, ..Hello::disabled() };
        c.on_message(&ToClient::Hello(hello).encode().unwrap()).unwrap();
        c.take_events();
        (c, dir)
    }

    /// Feeds the events to the disc layer until there are none.
    fn drain_events(art: &mut ArtClient) {
        let mut out = Vec::new();
        loop {
            let events = art.take_events();
            if events.is_empty() {
                return;
            }
            for ev in events {
                on_event(art, ev, &mut out);
            }
        }
    }

    fn tell(art: &mut ArtClient, m: ToClient) {
        art.on_message(&m.encode().unwrap()).unwrap();
        drain_events(art);
    }

    fn with_fallback(art: &mut ArtClient, fb: DiscFallback) {
        let hello = Hello { enabled: true, disc_fallback: fb, ..*art.hello().unwrap() };
        tell(art, ToClient::Hello(hello));
    }

    fn song(hash: u8, at_ms: u32, seconds: u16) -> PlayDisc {
        PlayDisc { x: 1, y: 64, z: -3, hash: [hash; 32], seconds, at_ms, title: "Song".into() }
    }

    #[test]
    fn the_fallback_of_each_mode_keeps_the_name_and_is_cut_at_the_discs_length() {
        let p = song(7, 10_000, 60);
        assert_eq!(fallback_fx(DiscFallback::Silent, &p, Duration::from_secs(2)), Fx::Silent { title: "Song".into() });
        assert_eq!(
            fallback_fx(DiscFallback::Record(1), &p, Duration::from_secs(2)),
            Fx::Record { name: "cat", pos: (1, 64, -3), title: "Song".into(), remaining: 48.0 },
            "the vanilla record plays on for the rest of the song"
        );
        assert_eq!(fallback_fx(DiscFallback::Sound([9; 32]), &p, Duration::ZERO), Fx::Sound { hash: [9; 32] });
        // over: nothing in any mode
        for fb in [DiscFallback::Silent, DiscFallback::Record(0), DiscFallback::Sound([9; 32])] {
            assert_eq!(fallback_fx(fb, &song(7, 59_000, 60), Duration::from_secs(5)), Fx::Nothing);
        }
    }

    #[test]
    fn a_removed_disc_plays_the_fallback_a_vanilla_record_is_cut_and_the_real_disc_joins_when_it_comes() {
        let _g = turn();
        new_connection();
        let (mut art, dir) = art_client("record");
        with_fallback(&mut art, DiscFallback::Record(3));
        // the server removed the disc; the PlayDisc finds it gone: the pending disc is dropped and the fallback record starts
        let hash = [7u8; 32];
        tell(&mut art, ToClient::Revoked(vec![(hash, None)]));
        tell(&mut art, ToClient::PlayDisc(song(7, 0, 30)));
        assert!(playback(|pb| pb.pending.is_empty()), "nothing waits for a removed file");
        let (cuts, cur) = playback(|pb| (pb.cuts.clone(), pb.current.iter().map(|c| (c.pos, c.hash, c.real)).collect::<Vec<_>>()));
        assert_eq!(cur, vec![((1, 64, -3), hash, false)], "the fallback plays in that jukebox");
        assert_eq!(cuts.len(), 1);
        // it is cut when the song is over
        assert!(due_cuts(Instant::now()).is_empty());
        assert_eq!(due_cuts(Instant::now() + Duration::from_secs(31)), vec![(1, 64, -3)]);
        assert!(playback(|pb| pb.current.is_empty() && pb.cuts.is_empty()));
        // a stop (eject) cancels the cut too
        tell(&mut art, ToClient::PlayDisc(song(7, 0, 30)));
        assert!(stop((1, 64, -3)));
        assert!(playback(|pb| pb.cuts.is_empty()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_slow_disc_plays_the_fallback_after_the_timeout_and_the_real_disc_replaces_it() {
        let _g = turn();
        new_connection();
        let (mut art, dir) = art_client("slow");
        with_fallback(&mut art, DiscFallback::Record(2));
        tell(&mut art, ToClient::PlayDisc(song(5, 0, 120)));
        art.poll();
        assert!(playback(|pb| pb.cuts.is_empty() && pb.current.is_empty()), "before the timeout: waiting, as today");
        art.advance_clock(Duration::from_secs(21));
        art.poll();
        drain_events(&mut art);
        assert_eq!(playback(|pb| pb.cuts.len()), 1, "the fallback record plays after 20 s");
        assert_eq!(playback(|pb| pb.pending.len()), 1, "the real disc still waits");
        // the real file arrives: it starts mid-song in that jukebox and takes the fallback's place
        let starts = ready(Path::new("cache"), [5; 32], false);
        assert_eq!(starts.len(), 1);
        assert!(playback(|pb| pb.cuts.is_empty() && pb.current.len() == 1 && pb.current[0].real), "the fallback's cut is gone");
        // a PlayDisc of a file that already timed out plays the fallback at once
        new_connection();
        with_fallback(&mut art, DiscFallback::Record(2));
        tell(&mut art, ToClient::PlayDisc(song(5, 0, 120)));
        assert_eq!(playback(|pb| pb.cuts.len()), 1, "already past the timeout");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_owners_sound_is_fetched_then_played_from_where_the_song_is_and_the_real_disc_takes_over() {
        let _g = turn();
        new_connection();
        let (mut art, dir) = art_client("sound");
        let sound = vec![3u8; 64];
        let sound_hash = ch::sha256(&sound);
        art.cache().put(&sound_hash, Kind::Disc, &sound).unwrap();
        with_fallback(&mut art, DiscFallback::Sound(sound_hash));
        let real = [8u8; 32];
        tell(&mut art, ToClient::Revoked(vec![(real, None)]));
        // the disc is removed: the sound is wanted (it is in the cache: Ready at once) and ready() hands it to the engine like any disc
        let mut p = song(8, 4_000, 90);
        p.hash = real;
        let mut out = Vec::new();
        on_event(&mut art, ArtEvent::PlayDisc(p.clone()), &mut out);
        assert_eq!(playback(|pb| pb.fb_wait.len()), 0, "the removal is answered at the next events");
        drain_events(&mut art);
        // (`on_event` for Ready ran `ready` and started the sound: nothing waits any more)
        assert_eq!(playback(|pb| (pb.pending.len(), pb.fb_wait.len())), (0, 0));
        let cur = playback(|pb| pb.current.iter().map(|c| (c.hash, c.real)).collect::<Vec<_>>());
        assert_eq!(cur, vec![(real, false)], "the owner's sound plays in the jukebox, as the fallback of the disc");
        // the same through the pure functions: the file of the fallback sound is what starts
        new_connection();
        let when = Instant::now();
        playback(|pb| {
            pb.fb_wait.push((real, PlayDisc { hash: sound_hash, ..p.clone() }, when));
            pb.pending.push((p.clone(), when));
        });
        let starts = ready(art.cache().dir(), sound_hash, false);
        assert_eq!(starts.len(), 1);
        assert_eq!((starts[0].file.clone(), starts[0].pos, starts[0].title.as_str(), starts[0].seconds), (disc_path(art.cache().dir(), &sound_hash), (1, 64, -3), "Song", 90.0));
        assert!(starts[0].at >= 4.0 && starts[0].at < 5.0);
        // the real file arrives later and replaces it; the fallback sound that waited for another disc is dropped
        assert_eq!(playback(|pb| pb.pending.len()), 1);
        let again = ready(art.cache().dir(), real, false);
        assert_eq!(again.len(), 1);
        assert!(playback(|pb| pb.current.len() == 1 && pb.current[0].real));
        // a fallback sound that is gone as well is silence, not a loop
        new_connection();
        let gone_sound = [2u8; 32];
        let mut out = Vec::new();
        with_fallback(&mut art, DiscFallback::Sound(gone_sound));
        tell(&mut art, ToClient::Removed(gone_sound));
        on_event(&mut art, ArtEvent::PlayDisc(p.clone()), &mut out);
        tell(&mut art, ToClient::Revoked(vec![(real, None)]));
        drain_events(&mut art);
        assert_eq!(playback(|pb| (pb.pending.len(), pb.fb_wait.len())), (0, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_disc_that_plays_when_it_is_removed_stops_and_shows_the_fallback_and_an_instead_file_plays_from_where_the_song_is() {
        let _g = turn();
        new_connection();
        let (mut art, dir) = art_client("playing");
        // a disc plays (its own file): the server removes it
        let hash = [4u8; 32];
        let play = song(4, 0, 100);
        playback(|pb| pb.current.push(Cur { pos: (1, 64, -3), hash, real: true, play: play.clone(), since: Instant::now().checked_sub(Duration::from_secs(10)).unwrap_or_else(Instant::now) }));
        let acts = playback(|pb| revoke(pb, hash, None));
        assert_eq!(acts.len(), 1);
        assert!(acts[0].2, "it was playing: its stream stops");
        assert!(acts[0].1 >= Duration::from_secs(10), "and it knows how far the song is");
        assert!(playback(|pb| pb.current.is_empty()));
        // a fallback record playing for the disc is not "the real file": a removal of the hash leaves it alone
        playback(|pb| pb.current.push(Cur { pos: (1, 64, -3), hash, real: false, play: play.clone(), since: Instant::now() }));
        assert!(playback(|pb| revoke(pb, hash, None)).is_empty());
        playback(|pb| pb.current.clear());
        // "show instead": the pending disc and a later PlayDisc of the removed hash wait for the other file instead
        let other = [6u8; 32];
        disc_offered(song(4, 0, 100), false);
        tell(&mut art, ToClient::Revoked(vec![(hash, Some(other))]));
        assert_eq!(playback(|pb| pb.pending.iter().map(|(p, _)| p.hash).collect::<Vec<_>>()), vec![other]);
        assert!(art.is_wanted(&other), "and the other file is asked for");
        tell(&mut art, ToClient::PlayDisc(song(4, 0, 100)));
        assert_eq!(playback(|pb| pb.pending.iter().map(|(p, _)| p.hash).collect::<Vec<_>>()), vec![other]);
        // a restore: later discs play their own file again
        tell(&mut art, ToClient::Restored(hash));
        assert!(playback(|pb| pb.instead.is_empty()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
