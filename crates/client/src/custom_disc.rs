//! CUSTOM-ART discs on the client (`docs/extensions/custom-art/PLAN.md` slices A5 / A6; not vanilla; the server's `ca-enabled`).
//!
//! - **The Disc Lathe** ([`Lathe`]): the screen (`container_screens::disc_lathe`) asks for a sound file ([`pick_file`]: the system's file picker on a worker
//!   thread), which the pipeline of `mc_disc_audio` turns into a canonical Ogg Vorbis disc on that thread (the server's limits from its `Hello`). "Write"
//!   ([`request_write`]) hands the disc to the connection: [`pump`] starts the `MCRS|Art` upload, and when the server says it is stored, sends `WriteDisc`; the
//!   server then puts the Custom Disc in the lathe's output slot.
//! - **Playback** ([`on_event`]): the server's `PlayDisc` names the disc, the jukebox and how far into the song it is (a player who arrives mid-song joins
//!   there). A disc not in the art cache is downloaded first (`ArtClient::want`); it starts when it is `Ready`, the time the download took skipped too.
//!   `StopDisc` (and any vanilla record event) stops it. The sound is the record stream of `sound.rs` (`play_custom_record`).
//!
//! Both are process-wide (one connection, one lathe screen at a time); a new connection resets them ([`new_connection`]).

use mc_core::custom_art::tag::DiscLook;
use mc_disc_audio::{Disc, Options, Stage};
use mc_net::art_channel::{self as ch, Code, Hash, Hello, Kind, Meta, PlayDisc};
use mc_net::art_client::{ArtClient, ArtEvent};
use std::path::{Path, PathBuf};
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
    /// The pipeline runs.
    Working(Stage),
    /// A disc is made; "Write" uploads it.
    Ready,
    /// The upload runs: bytes sent, total.
    Uploading(u32, u32),
    /// Stored; the server is asked to write it (since then).
    Writing(Instant),
    /// The output holds the written disc.
    Done,
    Error(String),
}

/// The lathe's state, shared by the screen, the worker thread and the connection.
pub struct Lathe {
    pub status: Status,
    /// The chosen file's name (no folders).
    pub file_name: String,
    pub disc: Option<Disc>,
    /// The upload's hash, once it started.
    pub hash: Option<Hash>,
    /// The write the player asked for: (window id, comparator signal, look, title).
    write: Option<(u8, u8, DiscLook, String)>,
    /// Bumped by every new file: a worker that finishes for an older one is ignored.
    job: u64,
    /// The server's `Hello` (its limits).
    pub hello: Option<Hello>,
}

impl Lathe {
    const fn new() -> Lathe {
        Lathe { status: Status::Idle, file_name: String::new(), disc: None, hash: None, write: None, job: 0, hello: None }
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

    /// Whether a file can be chosen now.
    pub fn can_pick(&self) -> bool {
        !matches!(self.status, Status::Picking | Status::Working(_) | Status::Uploading(..) | Status::Writing(_))
    }

    /// The line the screen shows, and whether it is an error.
    pub fn line(&self) -> (String, bool) {
        let disc = self.disc.as_ref();
        let len = disc.map(|d| format!(" {}", mc_disc_audio::mmss(d.seconds))).unwrap_or_default();
        match &self.status {
            Status::Idle => ("Choose a sound file".into(), false),
            Status::Picking => ("Choosing a file...".into(), false),
            Status::Working(Stage::Decoding) => ("Reading the file...".into(), false),
            Status::Working(Stage::Resampling) => ("Resampling...".into(), false),
            Status::Working(Stage::Normalising) => ("Levelling...".into(), false),
            Status::Working(Stage::Encoding) => ("Encoding...".into(), false),
            Status::Ready => (format!("{}{len}{}", self.file_name, if disc.is_some_and(|d| d.cut) { " (cut)" } else { "" }), false),
            Status::Uploading(s, t) => (format!("Uploading {}%", if *t == 0 { 0 } else { (*s as u64 * 100 / *t as u64) as u32 }), false),
            Status::Writing(_) => ("Writing...".into(), false),
            Status::Done => (format!("Written!{len}"), false),
            Status::Error(e) => (e.clone(), true),
        }
    }
}

static LATHE: Mutex<Lathe> = Mutex::new(Lathe::new());

/// Runs `f` on the lathe's state.
pub fn lathe<R>(f: impl FnOnce(&mut Lathe) -> R) -> R {
    f(&mut LATHE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// A write that the server did not answer with a disc in the output for this long is a refusal (the input was taken out, the output was full).
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(8);

/// The lathe's screen opened: a fresh start (the server's limits are kept).
pub fn lathe_opened() {
    lathe(|l| {
        let hello = l.hello;
        let job = l.job + 1;
        *l = Lathe::new();
        l.hello = hello;
        l.job = job;
    });
}

/// "Choose File...": the system's file picker on a worker thread, then the pipeline on the same thread.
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
        let file = rfd::FileDialog::new()
            .set_title("Choose a sound file for the disc")
            .add_filter("Sound files", &["ogg", "oga", "mp3", "flac", "wav", "m4a", "aac", "mp4"])
            .add_filter("All files", &["*"])
            .pick_file();
        match file {
            Some(path) => process_path(&path, job),
            None => lathe(|l| {
                if l.job == job {
                    l.status = if l.disc.is_some() { Status::Ready } else { Status::Idle };
                }
            }),
        }
    });
}

/// The pipeline over a chosen file (on the caller's thread); the result goes to the lathe unless a newer file was chosen meanwhile.
pub fn process_path(path: &Path, job: u64) {
    let opts = lathe(|l| l.options());
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let r = mc_disc_audio::process_file(path, &opts, &mut |stage| {
        lathe(|l| {
            if l.job == job {
                l.status = Status::Working(stage);
            }
        })
    });
    lathe(|l| {
        if l.job != job {
            return;
        }
        l.file_name = name;
        l.hash = None;
        match r {
            Ok(d) => {
                l.disc = Some(d);
                l.status = Status::Ready;
            }
            Err(e) => {
                l.disc = None;
                l.status = Status::Error(e.to_string());
            }
        }
    });
}

/// The title a file suggests: its name without the extension (cut to the item's 32 characters).
pub fn title_of(file_name: &str) -> String {
    let stem = Path::new(file_name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    mc_core::custom_art::tag::clean_text(&stem)
}

/// "Write": the disc goes to the server, then into the output of the lathe of window `window`. False when there is no disc ready.
pub fn request_write(window: u8, signal: u8, look: DiscLook, title: &str) -> bool {
    lathe(|l| {
        if !matches!(l.status, Status::Ready | Status::Error(_)) || l.disc.is_none() {
            return false;
        }
        l.write = Some((window, signal.clamp(1, 15), look.clamped(), mc_core::custom_art::tag::clean_text(title)));
        l.hash = None;
        l.status = Status::Uploading(0, l.disc.as_ref().map_or(0, |d| d.ogg.len() as u32));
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
            let Some(d) = l.disc.as_ref() else { return };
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

struct Playback {
    /// The disc waiting for its file: the message and when it came.
    pending: Option<(PlayDisc, Instant)>,
    /// The jukebox whose disc plays.
    current: Option<(i32, i32, i32)>,
}

static PLAYBACK: Mutex<Playback> = Mutex::new(Playback { pending: None, current: None });

fn playback<R>(f: impl FnOnce(&mut Playback) -> R) -> R {
    f(&mut PLAYBACK.lock().unwrap_or_else(|e| e.into_inner()))
}

/// A new connection: nothing plays or waits, the lathe forgets the old server.
pub fn new_connection() {
    playback(|p| {
        p.pending = None;
        p.current = None;
    });
    lathe(|l| {
        l.hello = None;
        if matches!(l.status, Status::Uploading(..) | Status::Writing(_)) {
            l.status = Status::Error("The connection was lost".into());
        }
        l.write = None;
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

/// The `MCRS|Art` events of the connection (called each tick with what `take_events` returned). The payloads to send go into `out`.
pub fn on_event(art: &mut ArtClient, ev: ArtEvent, out: &mut Vec<Vec<u8>>) {
    match ev {
        ArtEvent::Hello(h) => lathe(|l| l.hello = Some(h)),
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
            let hash = p.hash;
            playback(|pb| {
                pb.pending = Some((p, Instant::now()));
            });
            // (a file in the cache answers at once with `Ready`, handled with the next events)
            art.want(hash, Kind::Disc);
        }
        ArtEvent::Ready { hash, kind: Kind::Disc } => {
            if let Some(s) = ready(art.cache().dir(), hash) {
                crate::sound::with(|e| e.play_custom_record(&s.file, s.pos.0 as f32, s.pos.1 as f32, s.pos.2 as f32, s.at, s.seconds, &s.title));
            }
        }
        ArtEvent::StopDisc { x, y, z } => {
            if stop((x, y, z)) {
                crate::sound::with(|e| e.play_record(None, x as f32, y as f32, z as f32));
            }
        }
        ArtEvent::Missing(h) | ArtEvent::Removed(h) | ArtEvent::Damaged(h) => playback(|pb| {
            if pb.pending.as_ref().is_some_and(|(p, _)| p.hash == h) {
                pb.pending = None;
            }
        }),
        _ => {}
    }
}

/// The file of the waiting disc `hash` is ready: what to play (and it is the current one now); `None` when nothing waits for it or the song is over.
pub fn ready(cache_dir: &Path, hash: Hash) -> Option<Start> {
    playback(|pb| {
        let (p, when) = pb.pending.take_if(|(p, _)| p.hash == hash)?;
        let at = start_at(&p, when.elapsed())?;
        pb.current = Some((p.x, p.y, p.z));
        Some(Start { file: disc_path(cache_dir, &hash), pos: (p.x, p.y, p.z), at, seconds: p.seconds as f64, title: p.title })
    })
}

/// A vanilla record event (world event 1005) took the record stream: no Custom Disc plays any more, and none waits.
pub fn record_event() {
    playback(|pb| {
        pb.current = None;
        pb.pending = None;
    });
}

/// `StopDisc` at `pos`: true when the disc of that jukebox plays here (the record stream is to stop); a disc still waiting for its file is forgotten.
pub fn stop(pos: (i32, i32, i32)) -> bool {
    playback(|pb| {
        if pb.pending.as_ref().is_some_and(|(p, _)| (p.x, p.y, p.z) == pos) {
            pb.pending = None;
        }
        if pb.current == Some(pos) {
            pb.current = None;
            return true;
        }
        false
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
        playback(|pb| pb.pending = Some((play(2_000, 30), Instant::now())));
        assert!(ready(dir, [8; 32]).is_none(), "another file");
        let s = ready(dir, [7; 32]).expect("its file");
        assert_eq!((s.pos, s.title.as_str()), ((1, 64, -3), "Song"));
        assert!(s.at >= 2.0 && s.at < 3.0);
        assert_eq!(s.file, dir.join(format!("{}.ogg", "07".repeat(32))));
        assert!(ready(dir, [7; 32]).is_none(), "once");
        assert!(!stop((9, 9, 9)), "another jukebox");
        assert!(stop((1, 64, -3)));
        assert!(!stop((1, 64, -3)));
        // a stop while the file is still on its way: nothing plays when it arrives
        playback(|pb| pb.pending = Some((play(0, 30), Instant::now())));
        assert!(!stop((1, 64, -3)));
        assert!(ready(dir, [7; 32]).is_none());
    }

    #[test]
    fn the_lathe_takes_the_servers_limits_and_reports_its_steps() {
        let _g = turn();
        lathe_opened();
        lathe(|l| {
            assert_eq!(l.options().max_secs, 360);
            l.hello = Some(Hello { enabled: true, may_upload: true, max_px: 64, max_disc_secs: 120, max_painting_bytes: 1, max_disc_bytes: 5000, quota_bytes: 1, used_bytes: 0, rate_kbps: 1 });
            assert_eq!((l.options().max_secs, l.options().max_bytes), (120, 5000));
            assert_eq!(l.line(), ("Choose a sound file".to_string(), false));
            l.status = Status::Uploading(50, 200);
            assert_eq!(l.line().0, "Uploading 25%");
            assert!(!l.can_pick());
        });
        assert!(!request_write(1, 1, DiscLook::default(), "x"), "no disc");
        assert_eq!(title_of("My Song.final.mp3"), "My Song.final");
        assert_eq!(title_of("\u{a7}cRed.ogg"), "cRed");
        lathe_opened();
    }
}
