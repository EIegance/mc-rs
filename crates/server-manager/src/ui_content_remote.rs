//! RM-8: the Content tab of a remote server (plan section 4 listed it as "not on remote in the alpha").
//!
//! The tab is the local Content tab ([`crate::ui_content`], over `mc_content::world`) running on a copy of the world's `content/` folder (packs, `lock.json`,
//! the undo backups) in the config mirror's cache folder (`<cache>/<level>/content`). [`pull`] copies the host's folder there through the file ops
//! (when the tab opens and on "Reload from host"); every change the tab makes (order, switch on / off, add, remove, restore previous) is then
//! [`push`]ed: the files that differ from what was pulled are uploaded (the lock last), the removed ones deleted. Before a push the host's listing is
//! compared with what was pulled: if it differs (another PC or the World Studio changed the folder) nothing is written (`conflict`), the host's folder is
//! pulled again and the tab says so. Not here: the blend frontier and the world gen state (they read the world's chunks, which stay on the host).
//!
//! The sync functions take any [`FileOps`] (the tests run them over two temp folders); the page runs them on a worker thread.

use crate::files_ops::{self, FileOps, FsError, RemoteFiles, XCtx};
use crate::view::ProfileView;
use eframe::egui;
use mc_remote::RelPath;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// A content folder bigger than this is not managed from here (packs are small; this guards against a huge folder in the way).
pub const MAX_BYTES: u64 = 256 * 1024 * 1024;
const MAX_DEPTH: usize = 8;
const LOCK: &str = "lock.json";

/// The files and folders of a content folder (paths below it, `/` separated): per file its sha256 and size.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub files: BTreeMap<String, (String, u64)>,
    pub dirs: BTreeSet<String>,
}

fn sha_file(p: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(hex(&h.finalize()));
        }
        h.update(&buf[..n]);
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn io_err(e: std::io::Error) -> FsError {
    FsError::new("io", e.to_string())
}

/// What is in the cache folder `dir` (a missing folder is an empty snapshot).
pub fn scan(dir: &Path) -> std::io::Result<Snapshot> {
    fn walk(root: &Path, rel: &str, s: &mut Snapshot, depth: usize) -> std::io::Result<()> {
        if depth > MAX_DEPTH {
            return Ok(());
        }
        let here = if rel.is_empty() { root.to_path_buf() } else { root.join(rel) };
        for e in std::fs::read_dir(&here)? {
            let e = e?;
            let Ok(name) = e.file_name().into_string() else { continue };
            let child = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            let ft = e.file_type()?;
            if ft.is_dir() {
                s.dirs.insert(child.clone());
                walk(root, &child, s, depth + 1)?;
            } else if ft.is_file() && !child.ends_with(".part") {
                s.files.insert(child.clone(), (sha_file(&e.path())?, e.metadata()?.len()));
            }
        }
        Ok(())
    }
    let mut s = Snapshot::default();
    if dir.is_dir() {
        walk(dir, "", &mut s, 0)?;
    }
    Ok(s)
}

fn content_rel(level: &str) -> Result<RelPath, FsError> {
    mc_host::profiles::valid_world_folder(level).map_err(|m| FsError::new("bad_path", format!("the world folder name: {m}")))?;
    RelPath::parse(&format!("{level}/content")).map_err(|e| FsError::new("bad_path", e.to_string()))
}

fn child(base: &RelPath, rel: &str) -> Result<RelPath, FsError> {
    let p = if rel.is_empty() { base.as_str().to_string() } else { format!("{}/{rel}", base.as_str()) };
    RelPath::parse(&p).map_err(|e| FsError::new("bad_path", e.to_string()))
}

/// The host's content folder: folders and files with sizes (empty when there is none).
fn list_remote(ops: &dyn FileOps, base: &RelPath) -> Result<(BTreeSet<String>, BTreeMap<String, u64>), FsError> {
    fn walk(ops: &dyn FileOps, base: &RelPath, rel: &str, dirs: &mut BTreeSet<String>, files: &mut BTreeMap<String, u64>, depth: usize) -> Result<(), FsError> {
        if depth > MAX_DEPTH {
            return Err(FsError::new("bad_path", "the content folder is nested too deep"));
        }
        for e in ops.list(&child(base, rel)?)? {
            let c = if rel.is_empty() { e.name.clone() } else { format!("{rel}/{}", e.name) };
            match e.kind {
                files_ops::Kind::Dir => {
                    dirs.insert(c.clone());
                    walk(ops, base, &c, dirs, files, depth + 1)?;
                }
                files_ops::Kind::File => {
                    files.insert(c, e.size);
                }
                files_ops::Kind::Link => {}
            }
        }
        Ok(())
    }
    let (mut dirs, mut files) = (BTreeSet::new(), BTreeMap::new());
    match ops.list(base) {
        Err(e) if e.is("not_found") => return Ok((dirs, files)),
        Err(e) => return Err(e),
        Ok(_) => {}
    }
    walk(ops, base, "", &mut dirs, &mut files, 0)?;
    Ok((dirs, files))
}

/// Copies the host's `<level>/content` into `<world_dir>/content` (replacing what was there). A host without the folder leaves the cache without it.
/// A failed pull keeps the old cache.
pub fn pull(ops: &dyn FileOps, level: &str, world_dir: &Path, cx: &XCtx) -> Result<Snapshot, FsError> {
    let base = content_rel(level)?;
    let (dirs, files) = list_remote(ops, &base)?;
    let total: u64 = files.values().sum();
    if total > MAX_BYTES {
        return Err(FsError::new("too_large", format!("the content folder on the host is {} MB: too big to manage from here (use the Files tab)", total >> 20)));
    }
    cx.set_total(total);
    std::fs::create_dir_all(world_dir).map_err(io_err)?;
    let tmp = world_dir.join(".content-pull");
    let _ = std::fs::remove_dir_all(&tmp);
    let fetched = (|| -> Result<(), FsError> {
        std::fs::create_dir_all(&tmp).map_err(io_err)?;
        for d in &dirs {
            std::fs::create_dir_all(tmp.join(d)).map_err(io_err)?;
        }
        for (rel, size) in &files {
            files_ops::download_file(ops, &child(&base, rel)?, &tmp.join(rel), *size, cx)?;
        }
        Ok(())
    })();
    if let Err(e) = fetched {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    let dest = world_dir.join("content");
    let _ = std::fs::remove_dir_all(&dest);
    if dirs.is_empty() && files.is_empty() {
        let _ = std::fs::remove_dir_all(&tmp);
        return Ok(Snapshot::default());
    }
    std::fs::rename(&tmp, &dest).map_err(io_err)?;
    scan(&dest).map_err(io_err)
}

/// Sends what differs between `<world_dir>/content` and `before` (what the last pull / push left). `conflict` when the host's folder is not what
/// `before` says (nothing is written then).
pub fn push(ops: &dyn FileOps, level: &str, world_dir: &Path, before: &Snapshot, cx: &XCtx) -> Result<Snapshot, FsError> {
    let base = content_rel(level)?;
    let local_dir = world_dir.join("content");
    let now = scan(&local_dir).map_err(io_err)?;
    let (rdirs, rfiles) = list_remote(ops, &base)?;
    let same = rfiles.len() == before.files.len() && before.files.iter().all(|(k, v)| rfiles.get(k) == Some(&v.1)) && rdirs == before.dirs;
    if !same {
        return Err(FsError::new("conflict", "the content folder on the host changed since it was read"));
    }
    let mut changed: Vec<&String> = now.files.iter().filter(|(k, v)| before.files.get(*k) != Some(*v)).map(|(k, _)| k).collect();
    // the lock goes last: a push that stops half way leaves the old lock with the new packs, never a lock that names packs the host does not have
    changed.sort_by_key(|k| (k.as_str() == LOCK, (*k).clone()));
    cx.set_total(changed.iter().map(|k| now.files[*k].1).sum());
    if !now.files.is_empty() || !now.dirs.is_empty() {
        ops.mkdir(&base)?;
    }
    for d in &now.dirs {
        ops.mkdir(&child(&base, d)?)?;
    }
    for k in changed {
        files_ops::upload_file(ops, &local_dir.join(k), &child(&base, k)?, cx)?;
        cx.finish_file(now.files[k].1);
    }
    let gone_dirs: Vec<&String> = before.dirs.iter().filter(|d| !now.dirs.contains(*d)).collect();
    let under_gone = |p: &str| gone_dirs.iter().any(|d| p.starts_with(&format!("{d}/")));
    let mut doomed: Vec<RelPath> = Vec::new();
    for d in &gone_dirs {
        if !under_gone(d) {
            doomed.push(child(&base, d)?);
        }
    }
    for f in before.files.keys().filter(|f| !now.files.contains_key(*f) && !under_gone(f)) {
        doomed.push(child(&base, f)?);
    }
    for p in doomed {
        match ops.delete(std::slice::from_ref(&p)) {
            Ok(()) => {}
            Err(e) if e.is("not_found") => {}
            Err(e) => return Err(e),
        }
    }
    Ok(now)
}

/// A world gen pack of the Manager's library chosen as a preset of a remote server: the file goes into the host server's `packs/` folder (the
/// local Manager copies it into the profile's `packs/`). A pack of that name that the host holds already stays. Runs on a thread; the result is a
/// status line.
pub fn upload_library_pack(r: &crate::view::RemoteRef, src: &Path, file: &str) {
    let (link, server, src, file) = (r.link.clone(), r.server.clone(), src.to_path_buf(), file.to_string());
    std::thread::spawn(move || {
        let l2 = link.clone();
        let ops = RemoteFiles::new(&server, "server", move || l2.conn());
        let folder = mc_content::library::FOLDER;
        let res = (|| -> Result<bool, FsError> {
            let dir = RelPath::parse(folder).map_err(|e| FsError::new("bad_path", e.to_string()))?;
            let rel = RelPath::parse(&format!("{folder}/{file}")).map_err(|e| FsError::new("bad_path", e.to_string()))?;
            if ops.list(&dir).is_ok_and(|l| l.iter().any(|e| e.name == file)) {
                return Ok(false);
            }
            ops.mkdir(&dir)?;
            files_ops::upload_file(&ops, &src, &rel, &XCtx::new(0))?;
            Ok(true)
        })();
        match res {
            Ok(true) => link.note(true, format!("Copied {file} into the packs/ folder on {}.", link.entry.name)),
            Ok(false) => {}
            Err(e) => link.note(false, format!("Could not copy {file} into the packs/ folder on {}: {}. The preset names a pack the host does not have.", link.entry.name, e.msg)),
        }
        link.repaint();
    });
}

// ------------------------------------------------------------------------------------------------ the page

enum Phase {
    /// Nothing read yet (or the server's world folder changed).
    Idle,
    Pulling,
    Ready,
    Pushing,
    Failed(String),
}

enum Done {
    Pulled(Result<Snapshot, FsError>),
    Pushed(Result<Snapshot, FsError>),
}

struct Sync {
    phase: Phase,
    level: String,
    snapshot: Snapshot,
    rx: Option<Receiver<Done>>,
    cx: Option<Arc<XCtx>>,
}

thread_local! {
    static STATES: RefCell<HashMap<(u32, String), Sync>> = RefCell::new(HashMap::new());
}

fn spawn(sync: &mut Sync, ctx: &egui::Context, ops: Arc<dyn FileOps>, world_dir: std::path::PathBuf, push_from: Option<Snapshot>) {
    let pushing = push_from.is_some();
    let (tx, rx) = channel();
    let cx = Arc::new(XCtx::new(0));
    let (level, c2, ctx2) = (sync.level.clone(), cx.clone(), ctx.clone());
    std::thread::spawn(move || {
        let done = match push_from {
            Some(before) => Done::Pushed(push(&*ops, &level, &world_dir, &before, &c2)),
            None => Done::Pulled(pull(&*ops, &level, &world_dir, &c2)),
        };
        let _ = tx.send(done);
        ctx2.request_repaint();
    });
    sync.phase = if pushing { Phase::Pushing } else { Phase::Pulling };
    sync.rx = Some(rx);
    sync.cx = Some(cx);
}

/// The Content tab of the remote server `view` shows.
pub fn page(ui: &mut egui::Ui, view: &mut ProfileView, app_dir: &Path, running: bool) {
    let Some(r) = view.remote.clone() else { return };
    let level = view.level_name();
    let ctx = ui.ctx().clone();
    let key = (r.link.entry.id, r.server.clone());
    STATES.with(|all| {
        let mut all = all.borrow_mut();
        let sync = all.entry(key).or_insert_with(|| Sync { phase: Phase::Idle, level: level.clone(), snapshot: Snapshot::default(), rx: None, cx: None });
        let world_dir = view.dir.join(&level);
        let link = r.link.clone();
        let ops: Arc<dyn FileOps> = Arc::new(RemoteFiles::new(&r.server, "server", move || link.conn()));
        // another world folder (level-name changed): read that one
        if sync.level != level && !matches!(sync.phase, Phase::Pulling | Phase::Pushing) {
            sync.level = level.clone();
            sync.phase = Phase::Idle;
        }
        // what the worker answered
        if let Some(rx) = &sync.rx {
            if let Ok(done) = rx.try_recv() {
                sync.rx = None;
                sync.cx = None;
                match done {
                    Done::Pulled(Ok(s)) => {
                        sync.snapshot = s;
                        sync.phase = Phase::Ready;
                        view.content.refresh();
                    }
                    Done::Pulled(Err(e)) => sync.phase = Phase::Failed(e.msg),
                    Done::Pushed(Ok(s)) => {
                        sync.snapshot = s;
                        sync.phase = Phase::Ready;
                        view.content.refresh();
                    }
                    Done::Pushed(Err(e)) => {
                        // the cache holds a change the host does not: read the host's folder again so the tab shows what is really there
                        let text = if e.is("conflict") {
                            "The content folder on the host changed since this tab read it (another PC or the World Studio). Your change was not saved; the tab shows the host's version now.".to_string()
                        } else {
                            format!("Your change was not saved on {}: {}", r.link.entry.name, e.msg)
                        };
                        view.content.say_error(text);
                        sync.phase = Phase::Idle;
                    }
                }
            }
        }
        if matches!(sync.phase, Phase::Idle) {
            if r.link.connected() {
                spawn(sync, &ctx, ops.clone(), world_dir.clone(), None);
            } else {
                ui.add_space(6.0);
                ui.colored_label(ui.visuals().warn_fg_color, format!("Reconnecting to {}... the content folder is read when it is back.", r.link.entry.name));
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
                return;
            }
        }
        match &sync.phase {
            Phase::Idle | Phase::Pulling | Phase::Pushing => {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    let what = if matches!(sync.phase, Phase::Pushing) { format!("Saving the change to {}...", r.link.entry.name) } else { format!("Reading the content folder from {}...", r.link.entry.name) };
                    ui.label(what);
                    if let Some(cx) = &sync.cx {
                        let st = cx.status();
                        if !st.is_empty() {
                            ui.weak(st);
                        }
                    }
                });
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
                if let Some((ok, text)) = view.content.message() {
                    ui.colored_label(if ok { ui.visuals().text_color() } else { ui.visuals().error_fg_color }, text);
                }
            }
            Phase::Failed(e) => {
                ui.add_space(8.0);
                ui.colored_label(ui.visuals().error_fg_color, format!("Could not read the content folder from {}: {e}", r.link.entry.name));
                if ui.button("Try again").clicked() {
                    sync.phase = Phase::Idle;
                }
            }
            Phase::Ready => {
                view.content.set_remote(Some(format!("{}: {level}/content", r.link.entry.name)));
                ui.horizontal(|ui| {
                    ui.weak(format!("Changes here are saved to {} at once.", r.link.entry.name));
                    if ui.small_button("Reload from host").on_hover_text("Reads the host's content folder again (another PC or the World Studio may have changed it).").clicked() {
                        sync.phase = Phase::Idle;
                    }
                });
                if !r.link.connected() {
                    ui.colored_label(ui.visuals().warn_fg_color, format!("Reconnecting to {}... a change waits for it.", r.link.entry.name));
                }
                crate::ui_content::content_tab(ui, view, app_dir, running, false);
                if view.content.acted() {
                    let before = sync.snapshot.clone();
                    spawn(sync, &ctx, ops, world_dir, Some(before));
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files_ops::LocalFiles;
    use std::fs;

    /// A "host": a server folder with a world, a content folder in it; and a cache folder like the mirror's.
    struct Env {
        _t: tempfile::TempDir,
        host: std::path::PathBuf,
        cache: std::path::PathBuf,
        ops: LocalFiles,
    }

    fn env() -> Env {
        let t = tempfile::tempdir().unwrap();
        let (host, cache) = (t.path().join("host"), t.path().join("cache/world"));
        fs::create_dir_all(host.join("world/content/packs")).unwrap();
        fs::write(host.join("world/content/packs/10-a.mcsp"), b"pack a").unwrap();
        fs::write(host.join("world/content/lock.json"), b"{\"v\":1}").unwrap();
        fs::create_dir_all(host.join("world/content/backups/0001-add")).unwrap();
        fs::write(host.join("world/content/backups/0001-add/lock.json"), b"{}").unwrap();
        let ops = LocalFiles::new(host.clone());
        Env { _t: t, host, cache, ops }
    }

    fn cx() -> XCtx {
        XCtx::new(0)
    }

    #[test]
    fn a_pull_copies_the_hosts_content_folder_and_a_push_sends_the_difference() {
        let e = env();
        let snap = pull(&e.ops, "world", &e.cache, &cx()).unwrap();
        assert_eq!(snap.files.keys().map(String::as_str).collect::<Vec<_>>(), ["backups/0001-add/lock.json", "lock.json", "packs/10-a.mcsp"]);
        assert!(snap.dirs.contains("packs") && snap.dirs.contains("backups/0001-add"));
        assert_eq!(fs::read(e.cache.join("content/packs/10-a.mcsp")).unwrap(), b"pack a");
        assert!(!e.cache.join(".content-pull").exists());

        // the tab's changes: a new pack, the lock rewritten, the old pack moved (renamed), an undo backup gone
        fs::write(e.cache.join("content/packs/20-b.mcsp"), b"pack b").unwrap();
        fs::write(e.cache.join("content/lock.json"), b"{\"v\":2}").unwrap();
        fs::rename(e.cache.join("content/packs/10-a.mcsp"), e.cache.join("content/packs/05-a.mcsp")).unwrap();
        fs::remove_dir_all(e.cache.join("content/backups/0001-add")).unwrap();
        fs::create_dir_all(e.cache.join("content/backups/0002-move")).unwrap();
        fs::write(e.cache.join("content/backups/0002-move/lock.json"), b"{\"v\":1}").unwrap();
        let after = push(&e.ops, "world", &e.cache, &snap, &cx()).unwrap();
        let c = e.host.join("world/content");
        assert_eq!(fs::read(c.join("packs/20-b.mcsp")).unwrap(), b"pack b");
        assert_eq!(fs::read(c.join("packs/05-a.mcsp")).unwrap(), b"pack a");
        assert!(!c.join("packs/10-a.mcsp").exists(), "the removed pack is gone on the host");
        assert!(!c.join("backups/0001-add").exists() && c.join("backups/0002-move/lock.json").exists());
        assert_eq!(fs::read(c.join("lock.json")).unwrap(), b"{\"v\":2}");
        // pushing again with nothing changed sends nothing and is fine
        assert_eq!(push(&e.ops, "world", &e.cache, &after, &cx()).unwrap(), after);
        // and a fresh pull sees the same folder
        assert_eq!(pull(&e.ops, "world", &e.cache, &cx()).unwrap(), after);
    }

    #[test]
    fn a_host_that_changed_meanwhile_is_a_conflict_and_nothing_is_written() {
        let e = env();
        let snap = pull(&e.ops, "world", &e.cache, &cx()).unwrap();
        fs::write(e.cache.join("content/lock.json"), b"mine").unwrap();
        // the World Studio / another PC changes the host's folder
        fs::write(e.host.join("world/content/packs/30-c.mcsp"), b"c").unwrap();
        let err = push(&e.ops, "world", &e.cache, &snap, &cx()).unwrap_err();
        assert!(err.is("conflict"), "{err:?}");
        assert_eq!(fs::read(e.host.join("world/content/lock.json")).unwrap(), b"{\"v\":1}", "the host's lock is untouched");
        // the page then pulls again: the cache shows the host's folder
        pull(&e.ops, "world", &e.cache, &cx()).unwrap();
        assert!(e.cache.join("content/packs/30-c.mcsp").exists());
        assert_eq!(fs::read(e.cache.join("content/lock.json")).unwrap(), b"{\"v\":1}");
        // a changed size of one file is a conflict too
        let snap = pull(&e.ops, "world", &e.cache, &cx()).unwrap();
        fs::write(e.host.join("world/content/lock.json"), b"{\"v\":99999}").unwrap();
        assert!(push(&e.ops, "world", &e.cache, &snap, &cx()).unwrap_err().is("conflict"));
    }

    #[test]
    fn a_world_without_content_pulls_empty_and_the_first_push_creates_the_folder() {
        let t = tempfile::tempdir().unwrap();
        let (host, cache) = (t.path().join("host"), t.path().join("cache/world"));
        fs::create_dir_all(host.join("world")).unwrap();
        let ops = LocalFiles::new(host.clone());
        let snap = pull(&ops, "world", &cache, &cx()).unwrap();
        assert_eq!(snap, Snapshot::default());
        assert!(!cache.join("content").exists());
        // the tab adds a pack (mc-content makes the folder)
        fs::create_dir_all(cache.join("content/packs")).unwrap();
        fs::write(cache.join("content/packs/10-a.mcsp"), b"a").unwrap();
        fs::write(cache.join("content/lock.json"), b"{}").unwrap();
        push(&ops, "world", &cache, &snap, &cx()).unwrap();
        assert_eq!(fs::read(host.join("world/content/packs/10-a.mcsp")).unwrap(), b"a");
        // no world folder at all on the host: also empty, nothing crashes
        let none = LocalFiles::new(t.path().join("empty-host"));
        fs::create_dir_all(t.path().join("empty-host")).unwrap();
        assert_eq!(pull(&none, "world", &t.path().join("cache2/world"), &cx()).unwrap(), Snapshot::default());
    }

    #[test]
    fn a_failed_pull_keeps_the_old_cache_and_bad_names_are_refused() {
        let e = env();
        pull(&e.ops, "world", &e.cache, &cx()).unwrap();
        // a cancelled pull (the user closed the program / the host went away) leaves the cache as it was
        let c = cx();
        c.cancel();
        assert!(pull(&e.ops, "world", &e.cache, &c).is_err());
        assert!(e.cache.join("content/lock.json").exists() && !e.cache.join(".content-pull").exists());
        for bad in ["", "..", "a/b", "../x"] {
            assert!(pull(&e.ops, bad, &e.cache, &cx()).unwrap_err().is("bad_path"), "{bad}");
        }
    }

    /// The real tab's functions on the cache: add a pack, then push it.
    #[test]
    fn the_content_tabs_own_changes_go_through_the_sync() {
        let e = env();
        let snap = pull(&e.ops, "world", &e.cache, &cx()).unwrap();
        // mc-content on the cache folder: an unreadable pack file is refused and changes nothing
        let r = mc_content::world::add_pack(&e.cache, b"not a pack");
        assert!(r.is_err());
        assert_eq!(push(&e.ops, "world", &e.cache, &snap, &cx()).unwrap(), snap, "a refused change is no change");
    }
}
