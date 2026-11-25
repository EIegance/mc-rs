//! S1: the recovery draft. While the document or a content page has changes that no Save / Apply / Publish has taken, the Studio writes a draft (the
//! world gen config as JSON and the pages as a content pack) every `INTERVAL` seconds; a clean close or a successful save removes it, a crash or a power
//! cut leaves it, and the next start offers it. Files (all written to a temporary name, synced and renamed over the old one):
//!
//! * `draft.json`: when, the title, the pack page's texts and the config's JSON;
//! * `pages.mcsp`: the pages (structures, entities, loot, atmosphere) as a content pack, when they hold anything.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// Seconds between two draft writes while something is modified.
pub const INTERVAL: f64 = 30.0;
/// The pack id the pages' content is stored under in `pages.mcsp`.
pub const PAGES_ID: &str = "studio_draft";

const FILE: &str = "draft.json";
const PAGES: &str = "pages.mcsp";
const RESTORE_WORLD: &str = "restore-world";

/// What a draft holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub title: String,
    /// The config, as the canonical JSON text.
    pub cfg_json: String,
    /// The pack page's texts: `name`, `id`, `author`, `version`, `description`, `include_worldgen`, `include_preview`.
    pub pack: Value,
    /// The pages as `.mcsp` bytes; `None` when no page holds anything.
    pub pages: Option<Vec<u8>>,
    /// `pages` is `None` because the pages did not build (not because they are empty): the pages file of the last good draft stays.
    pub keep_pages: bool,
    /// Which pages (structures, entities, loot, atmosphere) were loaded from a pack: only those own their whole section of it when applied (M2).
    pub owns: [bool; 4],
}

/// A draft read back, with its time (unix seconds).
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub saved_at: u64,
    pub snapshot: Snapshot,
}

/// Where the Studio keeps its draft: `MC_STUDIO_DRAFT`, else next to the other per-user data of the program. `None` for a screenshot run
/// (unless the folder is named) and when there is no per-user folder.
pub fn dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("MC_STUDIO_DRAFT") {
        return Some(PathBuf::from(d));
    }
    if std::env::var_os("MC_STUDIO_SHOT").is_some() {
        return None;
    }
    let base = std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("mc-world-studio").join("draft"))
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Writes the draft (`pages.mcsp` first, then `draft.json`: a draft counts once its `draft.json` is whole).
pub fn write(dir: &Path, s: &Snapshot) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let pages = match &s.pages {
        Some(bytes) => {
            mc_core::atomic_io::write_atomic(&dir.join(PAGES), bytes)?;
            true
        }
        None if s.keep_pages => dir.join(PAGES).is_file(),
        None => {
            let _ = std::fs::remove_file(dir.join(PAGES));
            false
        }
    };
    let head = json!({"format": 1, "saved_at": now_secs(), "title": s.title, "pack": s.pack, "cfg": s.cfg_json, "pages": pages, "owns": s.owns});
    mc_core::atomic_io::write_atomic(&dir.join(FILE), head.to_string().as_bytes())
}

/// The draft in `dir`, if there is a whole one.
pub fn read(dir: &Path) -> Option<Found> {
    let head: Value = serde_json::from_slice(&std::fs::read(dir.join(FILE)).ok()?).ok()?;
    if head.get("format").and_then(Value::as_u64) != Some(1) {
        return None;
    }
    let pages = if head.get("pages").and_then(Value::as_bool) == Some(true) { Some(std::fs::read(dir.join(PAGES)).ok()?) } else { None };
    Some(Found {
        saved_at: head.get("saved_at").and_then(Value::as_u64)?,
        snapshot: Snapshot {
            title: head.get("title")?.as_str()?.to_string(),
            cfg_json: head.get("cfg")?.as_str()?.to_string(),
            pack: head.get("pack")?.clone(),
            pages,
            keep_pages: false,
            // (a draft without the key owns nothing: the safe reading)
            owns: {
                let mut o = [false; 4];
                for (slot, v) in o.iter_mut().zip(head.get("owns").and_then(Value::as_array).into_iter().flatten()) {
                    *slot = v.as_bool() == Some(true);
                }
                o
            },
        },
    })
}

/// Removes the draft (a missing one is fine).
pub fn clear(dir: &Path) {
    for f in [FILE, PAGES] {
        let _ = std::fs::remove_file(dir.join(f));
    }
    let _ = std::fs::remove_dir_all(dir.join(RESTORE_WORLD));
}

/// A world folder (in the draft folder, made new) that holds the pages' pack, for the pages' `load_from_world`: the way the pages read a pack back.
pub fn pages_world(dir: &Path, pages: &[u8]) -> Result<PathBuf, String> {
    let world = dir.join(RESTORE_WORLD);
    let _ = std::fs::remove_dir_all(&world);
    std::fs::create_dir_all(&world).map_err(|e| format!("{}: {e}", world.display()))?;
    mc_content::world::add_pack(&world, pages)?;
    Ok(world)
}

/// "5 minutes ago" for the offer.
pub fn ago(saved_at: u64) -> String {
    let secs = now_secs().saturating_sub(saved_at);
    match secs {
        0..=89 => "a moment ago".to_string(),
        90..=5399 => format!("{} minutes ago", (secs + 30) / 60),
        5400..=129_599 => format!("{} hours ago", (secs + 1800) / 3600),
        _ => format!("{} days ago", secs / 86_400),
    }
}

/// The state the app keeps: where the draft goes, the one found at the start (offered until answered) and when it was last written.
#[derive(Default)]
pub struct DraftState {
    pub dir: Option<PathBuf>,
    pub offer: Option<Found>,
    /// When (egui time) the draft was last written.
    pub last_write: f64,
    /// Since when (egui time) something has been modified without a pause; `None` while nothing is.
    pub pending_since: Option<f64>,
    /// A draft file of this session is on the disk (and must go when nothing is modified any more).
    pub written: bool,
    /// The write that failed last, for the status line (once).
    pub error: Option<String>,
}

impl DraftState {
    /// Reads the draft the last run left behind, if any.
    pub fn from_env() -> Self {
        Self::from_dir(dir())
    }

    pub fn from_dir(dir: Option<PathBuf>) -> Self {
        let offer = dir.as_deref().and_then(read);
        DraftState { dir, offer, ..Self::default() }
    }

    /// Whether a frame may write or remove the draft (not while the offer waits for an answer: that draft is the only copy).
    pub fn active(&self) -> bool {
        self.dir.is_some() && self.offer.is_none()
    }

    /// Removes the draft file (after a save, a clean close or a discard).
    pub fn clear(&mut self) {
        if let Some(d) = &self.dir {
            clear(d);
        }
        self.written = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(pages: bool) -> Snapshot {
        Snapshot { title: "My gen".into(), cfg_json: "{\"name\":\"x\"}".into(), pack: json!({"name": "My gen", "id": "my_gen"}), pages: pages.then(|| b"PK".to_vec()), keep_pages: false, owns: [false, true, false, true] }
    }

    #[test]
    fn a_draft_is_written_read_back_and_cleared() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().join("draft");
        assert!(read(&d).is_none(), "no draft yet");
        write(&d, &snap(true)).unwrap();
        let f = read(&d).expect("a whole draft");
        assert_eq!(f.snapshot, snap(true));
        assert!(f.saved_at > 1_700_000_000);
        // the next write replaces it; a draft without pages drops the old pages file
        write(&d, &snap(false)).unwrap();
        assert_eq!(read(&d).unwrap().snapshot, snap(false));
        assert!(!d.join(PAGES).exists());
        assert!(std::fs::read_dir(&d).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".tmp")), "no temporary file left");
        clear(&d);
        assert!(read(&d).is_none());
        clear(&d); // nothing there: fine
    }

    /// S1: a draft whose pages did not build keeps the pages file of the last good draft (and says it still has pages).
    #[test]
    fn a_failed_page_build_keeps_the_last_good_pages_file() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        write(d, &snap(true)).unwrap();
        let mut failed = snap(false);
        failed.keep_pages = true;
        write(d, &failed).unwrap();
        let f = read(d).expect("a whole draft");
        assert_eq!(f.snapshot.pages.as_deref(), Some(&b"PK"[..]), "the old pages are still offered");
        // nothing there to keep: no pages
        clear(d);
        write(d, &failed).unwrap();
        assert!(read(d).unwrap().snapshot.pages.is_none());
    }

    /// M2: which pages own their section travels with the draft; a draft without the key owns nothing.
    #[test]
    fn the_owned_sections_travel_with_the_draft() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        write(d, &snap(false)).unwrap();
        assert_eq!(read(d).unwrap().snapshot.owns, [false, true, false, true]);
        let text = std::fs::read_to_string(d.join(FILE)).unwrap();
        let mut head: Value = serde_json::from_str(&text).unwrap();
        head.as_object_mut().unwrap().remove("owns");
        std::fs::write(d.join(FILE), head.to_string()).unwrap();
        assert_eq!(read(d).unwrap().snapshot.owns, [false; 4]);
    }

    #[test]
    fn a_torn_or_foreign_draft_is_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        std::fs::write(d.join(FILE), b"{\"format\": 1, \"saved_at\": 5, \"tit").unwrap();
        assert!(read(d).is_none());
        std::fs::write(d.join(FILE), b"{\"format\": 9}").unwrap();
        assert!(read(d).is_none());
        // the head says pages exist but the file is gone
        write(d, &snap(true)).unwrap();
        std::fs::remove_file(d.join(PAGES)).unwrap();
        assert!(read(d).is_none());
    }

    #[test]
    fn the_offer_blocks_writes_until_answered() {
        let tmp = tempfile::tempdir().unwrap();
        write(tmp.path(), &snap(false)).unwrap();
        let mut s = DraftState::from_dir(Some(tmp.path().to_path_buf()));
        assert!(s.offer.is_some() && !s.active(), "the draft of the last run is offered, and must not be overwritten before");
        s.offer = None;
        assert!(s.active());
        s.clear();
        assert!(read(tmp.path()).is_none());
    }

    #[test]
    fn the_pages_pack_opens_as_a_world_for_the_pages_to_read() {
        let tmp = tempfile::tempdir().unwrap();
        let extra = std::collections::BTreeMap::new();
        let meta = mc_content::Meta { id: PAGES_ID.into(), name: "Studio draft".into(), author: String::new(), description: String::new(), version: "1".into(), needs: Vec::new() };
        let pack = mc_content::ContentPack::build(&meta, "test", None, extra).unwrap();
        let world = pages_world(tmp.path(), &pack.to_bytes().unwrap()).unwrap();
        let c = mc_content::world::open(&world).unwrap().expect("a content folder");
        assert!(c.active().any(|p| p.pack.manifest.id == PAGES_ID));
        // a second restore starts from a clean folder
        pages_world(tmp.path(), &pack.to_bytes().unwrap()).unwrap();
        assert_eq!(mc_content::world::open(&world).unwrap().unwrap().active().count(), 1);
    }

    #[test]
    fn ago_reads_like_a_person() {
        let now = now_secs();
        assert_eq!(ago(now), "a moment ago");
        assert_eq!(ago(now - 600), "10 minutes ago");
        assert_eq!(ago(now - 3 * 3600), "3 hours ago");
        assert_eq!(ago(now - 3 * 86_400), "3 days ago");
    }
}
