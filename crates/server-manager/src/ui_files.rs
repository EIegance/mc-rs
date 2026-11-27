//! RM-6: the Files tab of a server, local or on a remote Linux host (plan section 4): a folder tree, a list with breadcrumbs, upload (buttons and
//! drag and drop onto the window), download (files; folders and selections as one zip), new folder, rename, copy / cut / paste, delete, a text
//! editor with the conflict message, and a strip of running transfers with progress, cancel and resume after a lost connection.
//!
//! Every operation runs on a worker thread through [`FileOps`] (`files_ops.rs`: `LocalFiles` / `RemoteFiles`); the page only polls their answers.

use crate::files_ops::{self, copy_name, Entry, FileOps, FsError, Kind, LocalFiles, RemoteFiles, Slots, TextFile, XCtx, TAIL_MAX};
use crate::profiles::human;
use crate::ui_misc::Action;
use crate::view::ProfileView;
use eframe::egui::{self, Color32, RichText};
use mc_remote::RelPath;
use mc_settings::logtime::LogStamp;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

const OK: Color32 = Color32::from_rgb(110, 190, 110);
/// Transfers that run at the same time (the agent allows 4 per PC; the text and tree requests need room too).
const MAX_TRANSFERS: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Root {
    Server,
    Backups,
}

impl Root {
    fn idx(self) -> usize {
        self as usize
    }

    fn label(self) -> &'static str {
        match self {
            Root::Server => "Server folder",
            Root::Backups => "Backups",
        }
    }
}

#[derive(Default)]
struct TreeNode {
    dirs: Vec<String>,
    error: Option<String>,
}

enum ListState {
    Loading,
    Ready,
    Failed(String),
}

enum Opened {
    Text(TextFile),
    /// A text file over 2 MiB: its last 256 kB, read only.
    Tail { text: String },
}

enum Msg {
    Listed { root: Root, path: RelPath, res: Result<Vec<Entry>, FsError> },
    Opened { root: Root, path: RelPath, res: Result<Opened, FsError> },
    Saved { path: RelPath, text: String, res: Result<String, FsError> },
    Op { what: String, res: Result<(), FsError>, refresh: Vec<(Root, RelPath)>, select: Vec<String> },
}

struct Editor {
    root: Root,
    path: RelPath,
    text: String,
    /// The text as it is on the host (what Revert goes back to).
    orig: String,
    /// The version the text was read at (`if_sha256` of the save).
    sha: String,
    loading: bool,
    read_only: bool,
    saving: bool,
    conflict: bool,
    note: Option<(bool, String)>,
}

impl Editor {
    fn dirty(&self) -> bool {
        !self.read_only && !self.loading && self.text != self.orig
    }
}

enum Prompt {
    NewFolder { name: String, fresh: bool },
    Rename { from: String, name: String, fresh: bool },
}

/// What waits for the answer of "Discard your changes?".
#[derive(Clone)]
enum Then {
    Nav(Root, RelPath),
    CloseEditor,
}

/// RM-8: the user's answer to "'x' exists already".
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum UploadAnswer {
    Replace,
    Skip,
    ReplaceAll,
    Cancel,
}

/// RM-8: uploads that would put a file or folder onto one that exists: nothing starts until every such name was answered (Cancel drops them all).
struct UploadAsk {
    /// What exists in the folder now (name as the file system compares it -> a folder?).
    taken: HashMap<String, bool>,
    /// The uploads that go ahead: new names, and the ones the user answered Replace to.
    go: Vec<PathBuf>,
    /// The ones still to be asked about; the first is on screen.
    ask: Vec<PathBuf>,
    /// Names a file or folder cannot replace (a folder for a file and the other way round).
    refused: Vec<String>,
}

fn upload_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

impl UploadAsk {
    /// A local Windows folder compares names without case; the hosts' Linux folders do.
    fn key(local: bool, name: &str) -> String {
        if local && cfg!(windows) {
            name.to_lowercase()
        } else {
            name.to_string()
        }
    }

    fn new(entries: &[Entry], local: bool) -> Self {
        UploadAsk { taken: entries.iter().map(|e| (Self::key(local, &e.name), e.kind == Kind::Dir)).collect(), go: Vec::new(), ask: Vec::new(), refused: Vec::new() }
    }

    /// Sorts the paths into the ones that start and the ones to ask about.
    fn add(&mut self, local: bool, paths: Vec<PathBuf>) {
        for p in paths {
            if self.taken.contains_key(&Self::key(local, &upload_name(&p))) {
                self.ask.push(p);
            } else {
                self.go.push(p);
            }
        }
    }

    /// Is the file or folder on screen a folder on the host (`Some(true)`) / a file, and is the upload of the other kind (it cannot replace it)?
    fn mismatch(&self, local: bool, p: &Path) -> bool {
        self.taken.get(&Self::key(local, &upload_name(p))).is_some_and(|dir| *dir != p.is_dir())
    }

    /// Applies the answer to the first name (or all). True when nothing is left to ask.
    fn answer(&mut self, local: bool, a: UploadAnswer) -> bool {
        match a {
            UploadAnswer::Cancel => {
                self.ask.clear();
                self.go.clear();
                self.refused.clear();
            }
            UploadAnswer::Skip => {
                if !self.ask.is_empty() {
                    self.ask.remove(0);
                }
            }
            UploadAnswer::Replace | UploadAnswer::ReplaceAll => {
                let n = if a == UploadAnswer::Replace { 1 } else { self.ask.len() };
                for p in self.ask.drain(..n.min(self.ask.len())).collect::<Vec<_>>() {
                    if self.mismatch(local, &p) {
                        self.refused.push(upload_name(&p));
                    } else {
                        self.go.push(p);
                    }
                }
            }
        }
        self.ask.is_empty()
    }
}

#[derive(Clone)]
struct Clip {
    root: Root,
    dir: RelPath,
    names: Vec<String>,
    cut: bool,
}

struct Xfer {
    title: String,
    cx: Arc<XCtx>,
    rx: Receiver<Result<(), FsError>>,
    result: Option<Result<(), FsError>>,
    refresh: Option<(Root, RelPath)>,
    /// The file or zip a download writes (for "Show in Explorer").
    dest: Option<PathBuf>,
    started: Instant,
    /// How long it took (set when it ends: the row of a finished transfer must not keep counting).
    took: Option<std::time::Duration>,
    sample: (Instant, u64),
    speed: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cmd {
    UploadFiles,
    UploadFolder,
    Download,
    NewFolder,
    Rename,
    Copy,
    Cut,
    Paste,
    Delete,
    Refresh,
    Up,
    Open(usize),
    Explorer,
}

pub struct FilesUi {
    ops: [Arc<dyn FileOps>; 2],
    /// The folders of this PC the two roots are (a local server), for "Open in Explorer".
    local_dirs: Option<[PathBuf; 2]>,
    root: Root,
    cwd: RelPath,
    entries: Vec<Entry>,
    state: ListState,
    listed_at: Instant,
    selected: BTreeSet<String>,
    anchor: Option<String>,
    tree: HashMap<(Root, String), TreeNode>,
    inflight: HashSet<(Root, String)>,
    clip: Option<Clip>,
    editor: Option<Editor>,
    prompt: Option<Prompt>,
    delete_ask: Option<Vec<String>>,
    discard_ask: Option<Then>,
    upload_ask: Option<UploadAsk>,
    xfers: Vec<Xfer>,
    slots: Arc<Slots>,
    note: Option<(bool, String)>,
    busy: usize,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    ctx: egui::Context,
}

/// The Files tab. Returns what the app should do (Explorer).
pub fn files_tab(ui: &mut egui::Ui, view: &mut ProfileView) -> Vec<Action> {
    if view.files.ui.is_none() {
        let f = FilesUi::for_view(view, ui.ctx().clone());
        view.files.ui = Some(Box::new(f));
    }
    match view.files.ui.as_mut() {
        Some(f) => f.show(ui),
        None => Vec::new(),
    }
}

fn fmt_time(secs: u64) -> String {
    if secs == 0 {
        return String::new();
    }
    let s = LogStamp::from_unix_local(secs as i64);
    format!("{:04}-{:02}-{:02} {:02}:{:02}", s.year, s.month, s.day, s.hour, s.minute)
}

/// The last bytes of a big text file as the read-only view; `binary` for a file that is not text.
fn tail_text(bytes: Vec<u8>, size: u64) -> Result<String, FsError> {
    if bytes.contains(&0) {
        return Err(FsError::new("binary", "A binary file: not shown."));
    }
    let text = String::from_utf8_lossy(&bytes).to_string();
    Ok(if size > bytes.len() as u64 { format!("... (the last {} of {})\n{text}", human(bytes.len() as u64), human(size)) } else { text })
}

fn rel_text(p: &RelPath) -> String {
    if p.is_root() {
        "/".to_string()
    } else {
        format!("/{p}")
    }
}

impl FilesUi {
    pub fn for_view(view: &ProfileView, ctx: egui::Context) -> Self {
        match &view.remote {
            Some(r) => {
                let (a, b) = (r.link.clone(), r.link.clone());
                let server = RemoteFiles::new(&r.server, "server", move || a.conn());
                let backups = RemoteFiles::new(&r.server, "backups", move || b.conn());
                Self::new([Arc::new(server), Arc::new(backups)], None, ctx)
            }
            None => Self::new([Arc::new(LocalFiles::new(view.dir.clone())), Arc::new(LocalFiles::new(view.backups_dir.clone()))], Some([view.dir.clone(), view.backups_dir.clone()]), ctx),
        }
    }

    pub fn new(ops: [Arc<dyn FileOps>; 2], local_dirs: Option<[PathBuf; 2]>, ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        let mut f = FilesUi {
            ops,
            local_dirs,
            root: Root::Server,
            cwd: RelPath::root(),
            entries: Vec::new(),
            state: ListState::Loading,
            listed_at: Instant::now(),
            selected: BTreeSet::new(),
            anchor: None,
            tree: HashMap::new(),
            inflight: HashSet::new(),
            clip: None,
            editor: None,
            prompt: None,
            delete_ask: None,
            discard_ask: None,
            upload_ask: None,
            xfers: Vec::new(),
            slots: Arc::new(Slots::new(MAX_TRANSFERS)),
            note: None,
            busy: 0,
            tx,
            rx,
            ctx,
        };
        f.request_list(Root::Server, RelPath::root());
        f
    }

    // ---- workers ----

    fn request_list(&mut self, root: Root, path: RelPath) {
        if !self.inflight.insert((root, path.as_str().to_string())) {
            return;
        }
        let (ops, tx, ctx) = (self.ops[root.idx()].clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let res = ops.list(&path);
            let _ = tx.send(Msg::Listed { root, path, res });
            ctx.request_repaint();
        });
    }

    /// Runs one blocking operation on a worker; its answer refreshes the listed folders.
    fn spawn_op(&mut self, what: String, refresh: Vec<(Root, RelPath)>, select: Vec<String>, f: impl FnOnce(&dyn FileOps) -> Result<(), FsError> + Send + 'static) {
        self.busy += 1;
        self.note = None;
        let (ops, tx, ctx) = (self.ops[self.root.idx()].clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let res = f(&*ops);
            let _ = tx.send(Msg::Op { what, res, refresh, select });
            ctx.request_repaint();
        });
    }

    fn start_xfer(&mut self, title: String, total: u64, refresh: Option<(Root, RelPath)>, dest: Option<PathBuf>, job: impl FnOnce(&dyn FileOps, &XCtx) -> Result<(), FsError> + Send + 'static) {
        let cx = Arc::new(XCtx::new(total));
        let (ops, ctx, slots) = (self.ops[self.root.idx()].clone(), self.ctx.clone(), self.slots.clone());
        let (done_tx, rx) = channel();
        let c2 = cx.clone();
        std::thread::spawn(move || {
            let r = if slots.acquire(&c2) {
                let r = job(&*ops, &c2);
                slots.release();
                r
            } else {
                Err(FsError::cancelled())
            };
            let _ = done_tx.send(r);
            ctx.request_repaint();
        });
        let now = Instant::now();
        self.xfers.push(Xfer { title, cx, rx, result: None, refresh, dest, started: now, took: None, sample: (now, 0), speed: 0.0 });
    }

    fn pump(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Listed { root, path, res } => {
                    self.inflight.remove(&(root, path.as_str().to_string()));
                    let here = root == self.root && path == self.cwd;
                    match res {
                        Ok(entries) => {
                            let dirs = entries.iter().filter(|e| e.kind == Kind::Dir).map(|e| e.name.clone()).collect();
                            self.tree.insert((root, path.as_str().to_string()), TreeNode { dirs, error: None });
                            if here {
                                self.selected.retain(|n| entries.iter().any(|e| e.name == *n));
                                self.entries = entries;
                                self.state = ListState::Ready;
                                self.listed_at = Instant::now();
                            }
                        }
                        Err(e) => {
                            self.tree.insert((root, path.as_str().to_string()), TreeNode { dirs: Vec::new(), error: Some(e.msg.clone()) });
                            if here {
                                self.listed_at = Instant::now();
                                match (e.is("not_found"), path.parent()) {
                                    // the folder is gone (deleted by someone else): go up
                                    (true, Some(up)) => {
                                        self.cwd = up.clone();
                                        self.state = ListState::Loading;
                                        self.request_list(root, up);
                                    }
                                    _ => self.state = ListState::Failed(e.msg),
                                }
                            }
                        }
                    }
                }
                Msg::Opened { root, path, res } => {
                    let Some(ed) = self.editor.as_mut().filter(|e| e.root == root && e.path == path) else { continue };
                    match res {
                        Ok(Opened::Text(t)) => {
                            (ed.text, ed.orig, ed.sha, ed.loading) = (t.text.clone(), t.text, t.sha256, false);
                        }
                        Ok(Opened::Tail { text }) => {
                            (ed.text, ed.orig, ed.loading, ed.read_only) = (text.clone(), text, false, true);
                            ed.note = Some((true, "Larger than 2 MiB: the end of the file, read only. Use Download for the whole file.".into()));
                        }
                        Err(e) => {
                            let name = path.file_name().unwrap_or("").to_string();
                            self.editor = None;
                            self.note = Some((false, if e.is("binary") { format!("'{name}' is not a text file. Use Download.") } else { format!("Could not open '{name}': {}", e.msg) }));
                        }
                    }
                }
                Msg::Saved { path, text, res } => {
                    let Some(ed) = self.editor.as_mut().filter(|e| e.path == path) else { continue };
                    ed.saving = false;
                    match res {
                        Ok(sha) => {
                            (ed.sha, ed.orig, ed.conflict) = (sha, text, false);
                            ed.note = Some((true, "Saved.".into()));
                        }
                        Err(e) if e.is("conflict") => {
                            ed.conflict = true;
                            ed.note = Some((false, "The file changed on the server; your edit was not saved.".into()));
                        }
                        Err(e) => ed.note = Some((false, format!("Not saved: {}", e.msg))),
                    }
                }
                Msg::Op { what, res, refresh, select } => {
                    self.busy = self.busy.saturating_sub(1);
                    self.note = Some(match res {
                        Ok(()) => (true, what),
                        Err(e) => (false, format!("Could not {}: {}", what.to_lowercase(), e.msg)),
                    });
                    for (root, path) in refresh {
                        self.request_list(root, path);
                    }
                    if !select.is_empty() {
                        self.selected = select.into_iter().collect();
                    }
                }
            }
        }
        // transfers
        let mut relist = Vec::new();
        for x in self.xfers.iter_mut().filter(|x| x.result.is_none()) {
            if let Ok(r) = x.rx.try_recv() {
                if let (Ok(()), Some(t)) = (&r, &x.refresh) {
                    relist.push(t.clone());
                }
                x.took = Some(x.started.elapsed());
                x.result = Some(r);
            }
        }
        for (root, path) in relist {
            self.request_list(root, path);
        }
    }

    // ---- navigation ----

    fn dirty(&self) -> bool {
        self.editor.as_ref().is_some_and(Editor::dirty)
    }

    fn navigate(&mut self, root: Root, path: RelPath) {
        if self.dirty() {
            self.discard_ask = Some(Then::Nav(root, path));
            return;
        }
        self.apply_nav(root, path);
    }

    fn apply_nav(&mut self, root: Root, path: RelPath) {
        self.editor = None;
        self.root = root;
        self.cwd = path.clone();
        self.entries.clear();
        self.state = ListState::Loading;
        self.selected.clear();
        self.anchor = None;
        self.note = None;
        self.request_list(root, path);
    }

    fn open_entry(&mut self, i: usize) {
        let Some(e) = self.entries.get(i).cloned() else { return };
        let Ok(rel) = self.cwd.join(&e.name) else { return };
        if e.kind == Kind::Dir {
            self.navigate(self.root, rel);
            return;
        }
        self.open_text(self.root, rel, e.size);
    }

    fn open_text(&mut self, root: Root, path: RelPath, size: u64) {
        self.editor = Some(Editor { root, path: path.clone(), text: String::new(), orig: String::new(), sha: String::new(), loading: true, read_only: false, saving: false, conflict: false, note: None });
        let (ops, tx, ctx) = (self.ops[root.idx()].clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let res = match ops.text_get(&path) {
                Ok(t) => Ok(Opened::Text(t)),
                Err(e) if e.is("too_large") => ops.tail(&path, size, TAIL_MAX).and_then(|b| {
                    let n = b.len() as u64;
                    tail_text(b, size.max(n))
                }).map(|text| Opened::Tail { text }),
                Err(e) => Err(e),
            };
            let _ = tx.send(Msg::Opened { root, path, res });
            ctx.request_repaint();
        });
    }

    fn save_editor(&mut self, overwrite: bool) {
        let Some(ed) = self.editor.as_mut().filter(|e| !e.read_only && !e.loading && !e.saving) else { return };
        ed.saving = true;
        ed.note = None;
        let (path, text, sha) = (ed.path.clone(), ed.text.clone(), if overwrite { None } else { Some(ed.sha.clone()) });
        let (ops, tx, ctx) = (self.ops[ed.root.idx()].clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let res = ops.text_put(&path, &text, sha.as_deref());
            let _ = tx.send(Msg::Saved { path, text, res });
            ctx.request_repaint();
        });
    }

    fn close_editor(&mut self) {
        if self.dirty() {
            self.discard_ask = Some(Then::CloseEditor);
            return;
        }
        self.editor = None;
        self.request_list(self.root, self.cwd.clone());
    }

    // ---- commands ----

    fn selected_entries(&self) -> Vec<Entry> {
        self.entries.iter().filter(|e| self.selected.contains(&e.name)).cloned().collect()
    }

    fn click(&mut self, i: usize, m: egui::Modifiers) {
        let name = self.entries[i].name.clone();
        let anchor_i = self.anchor.as_ref().and_then(|a| self.entries.iter().position(|e| e.name == *a));
        match (m.shift, m.command, anchor_i) {
            (true, _, Some(a)) => {
                let (lo, hi) = (a.min(i), a.max(i));
                if !m.command {
                    self.selected.clear();
                }
                self.selected.extend(self.entries[lo..=hi].iter().map(|e| e.name.clone()));
            }
            (_, true, _) => {
                if !self.selected.remove(&name) {
                    self.selected.insert(name.clone());
                }
                self.anchor = Some(name);
            }
            _ => {
                self.selected.clear();
                self.selected.insert(name.clone());
                self.anchor = Some(name);
            }
        }
    }

    fn run(&mut self, cmd: Cmd, actions: &mut Vec<Action>) {
        match cmd {
            Cmd::Refresh => {
                self.tree.clear();
                self.state = ListState::Loading;
                self.request_list(self.root, self.cwd.clone());
            }
            Cmd::Up => {
                if let Some(p) = self.cwd.parent() {
                    self.navigate(self.root, p);
                }
            }
            Cmd::Open(i) => self.open_entry(i),
            Cmd::Explorer => {
                if let Some(dirs) = &self.local_dirs {
                    let mut p = dirs[self.root.idx()].clone();
                    for c in self.cwd.components() {
                        p.push(c);
                    }
                    actions.push(Action::Explorer(p));
                }
            }
            Cmd::UploadFiles => {
                if let Some(files) = crate::ctl::pick().map(|p| vec![p]).or_else(|| rfd::FileDialog::new().set_title("Pick files to upload").pick_files()) {
                    self.upload_paths(files);
                }
            }
            Cmd::UploadFolder => {
                if let Some(dir) = crate::ctl::pick().or_else(|| rfd::FileDialog::new().set_title("Pick a folder to upload").pick_folder()) {
                    self.upload_paths(vec![dir]);
                }
            }
            Cmd::Download => self.download(),
            Cmd::NewFolder => self.prompt = Some(Prompt::NewFolder { name: String::new(), fresh: true }),
            Cmd::Rename => {
                if let [only] = self.selected_entries().as_slice() {
                    self.prompt = Some(Prompt::Rename { from: only.name.clone(), name: only.name.clone(), fresh: true });
                }
            }
            Cmd::Copy | Cmd::Cut => {
                let names: Vec<String> = self.selected_entries().into_iter().map(|e| e.name).collect();
                if !names.is_empty() {
                    let cut = cmd == Cmd::Cut;
                    self.note = Some((true, format!("{} {} item(s). Open a folder and press Paste.", if cut { "Cut" } else { "Copied" }, names.len())));
                    self.clip = Some(Clip { root: self.root, dir: self.cwd.clone(), names, cut });
                }
            }
            Cmd::Paste => self.paste(),
            Cmd::Delete => {
                let names: Vec<String> = self.selected_entries().into_iter().map(|e| e.name).collect();
                if !names.is_empty() {
                    self.delete_ask = Some(names);
                }
            }
        }
    }

    fn upload_paths(&mut self, paths: Vec<PathBuf>) {
        let local = self.local_dirs.is_some();
        // names that exist in the folder already are asked about first (Replace / Skip / Replace all / Cancel); the rest wait for the answers
        let mut ask = match self.upload_ask.take() {
            Some(a) => a,
            None => UploadAsk::new(&self.entries, local),
        };
        ask.add(local, paths);
        self.finish_upload_ask(ask);
    }

    /// Starts what was approved; keeps the ask open while a name is still waiting for its answer.
    fn finish_upload_ask(&mut self, mut ask: UploadAsk) {
        if !ask.ask.is_empty() {
            self.upload_ask = Some(ask);
            return;
        }
        if !ask.refused.is_empty() {
            self.note = Some((false, format!("Not uploaded: {} (a folder and a file cannot replace each other).", ask.refused.join(", "))));
        }
        for p in std::mem::take(&mut ask.go) {
            let name = upload_name(&p);
            let (root, dir) = (self.root, self.cwd.clone());
            let target = dir.clone();
            self.start_xfer(format!("Upload {name}"), 0, Some((root, dir)), None, move |ops, cx| files_ops::upload_tree(ops, &p, &target, cx));
        }
    }

    fn download(&mut self) {
        let sel = self.selected_entries();
        if sel.is_empty() {
            self.note = Some((false, "Pick a file or folder first.".into()));
            return;
        }
        let rels: Vec<RelPath> = sel.iter().filter_map(|e| self.cwd.join(&e.name).ok()).collect();
        if rels.len() != sel.len() {
            self.note = Some((false, "A name here cannot be downloaded to this PC.".into()));
            return;
        }
        if sel.len() == 1 && sel[0].kind != Kind::Dir {
            let e = sel[0].clone();
            let Some(dest) = crate::ctl::pick().or_else(|| rfd::FileDialog::new().set_title("Save as").set_file_name(e.name.clone()).save_file()) else { return };
            let (rel, size, d2) = (rels[0].clone(), e.size, dest.clone());
            self.start_xfer(format!("Download {}", e.name), size, None, Some(dest), move |ops, cx| files_ops::download_file(ops, &rel, &d2, size, cx));
            return;
        }
        let base = if let [one] = sel.as_slice() {
            one.name.clone()
        } else {
            self.cwd.file_name().map(String::from).unwrap_or_else(|| if self.root == Root::Server { "server".to_string() } else { "backups".to_string() })
        };
        let Some(dest) = crate::ctl::pick().or_else(|| rfd::FileDialog::new().set_title("Save the zip as").set_file_name(format!("{base}.zip")).add_filter("Zip", &["zip"]).save_file()) else { return };
        let d2 = dest.clone();
        self.start_xfer(format!("Download {base}.zip"), 0, None, Some(dest), move |ops, cx| files_ops::download_zip(ops, &rels, &d2, cx).map(|_| ()));
    }

    fn paste(&mut self) {
        let Some(clip) = self.clip.clone() else { return };
        if clip.root != self.root {
            self.note = Some((false, "Copy and paste work inside the server folder, or inside the backups, not between them.".into()));
            return;
        }
        let (dir, here) = (self.cwd.clone(), self.cwd.clone());
        let taken: HashSet<String> = self.entries.iter().map(|e| e.name.clone()).collect();
        let n = clip.names.len();
        let verb = if clip.cut { "Moved" } else { "Pasted" };
        if clip.cut {
            self.clip = None;
        }
        let refresh = vec![(self.root, clip.dir.clone()), (self.root, dir.clone())];
        self.spawn_op(format!("{verb} {n} item(s)"), refresh, Vec::new(), move |ops| {
            let mut taken = taken;
            for name in &clip.names {
                let from = clip.dir.join(name).map_err(|e| FsError::new("bad_path", e.to_string()))?;
                if clip.cut {
                    if clip.dir == here {
                        continue;
                    }
                    let to = here.join(name).map_err(|e| FsError::new("bad_path", e.to_string()))?;
                    ops.rename(&from, &to)?;
                } else {
                    let to_name = if taken.contains(name) { copy_name(name, &|c| taken.contains(c)) } else { name.clone() };
                    let to = here.join(&to_name).map_err(|e| FsError::new("bad_path", e.to_string()))?;
                    ops.copy(&from, &to)?;
                    taken.insert(to_name);
                }
            }
            Ok(())
        });
    }

    fn do_prompt(&mut self, p: Prompt) {
        let cwd = self.cwd.clone();
        match p {
            Prompt::NewFolder { name, .. } => {
                let name = name.trim().to_string();
                match checked_name(&name).and_then(|n| cwd.join(n).map_err(|e| e.to_string())) {
                    Ok(rel) => {
                        let refresh = vec![(self.root, cwd)];
                        self.spawn_op(format!("Created the folder '{name}'"), refresh, vec![name], move |ops| ops.mkdir(&rel));
                    }
                    Err(e) => self.note = Some((false, e)),
                }
            }
            Prompt::Rename { from, name, .. } => {
                let name = name.trim().to_string();
                if name == from {
                    return;
                }
                if self.entries.iter().any(|e| e.name == name) {
                    self.note = Some((false, format!("'{name}' exists already.")));
                    return;
                }
                match (cwd.join(&from), checked_name(&name).and_then(|n| cwd.join(n).map_err(|e| e.to_string()))) {
                    (Ok(a), Ok(b)) => {
                        let refresh = vec![(self.root, cwd)];
                        self.spawn_op(format!("Renamed '{from}' to '{name}'"), refresh, vec![name], move |ops| ops.rename(&a, &b));
                    }
                    (_, Err(e)) => self.note = Some((false, e)),
                    (Err(e), _) => self.note = Some((false, e.to_string())),
                }
            }
        }
    }

    fn do_delete(&mut self, names: Vec<String>) {
        let rels: Vec<RelPath> = names.iter().filter_map(|n| self.cwd.join(n).ok()).collect();
        let refresh = vec![(self.root, self.cwd.clone())];
        self.selected.clear();
        self.spawn_op(format!("Deleted {} item(s)", rels.len()), refresh, Vec::new(), move |ops| ops.delete(&rels));
    }

    // ---- drawing ----

    pub fn show(&mut self, ui: &mut egui::Ui) -> Vec<Action> {
        let mut actions = Vec::new();
        let ctx = ui.ctx().clone();
        self.pump();
        // files dropped onto the window are uploaded into the open folder
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !dropped.is_empty() {
            self.upload_paths(dropped);
        }
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        // the listing follows the folder (the server and other users change it)
        let every = if self.local_dirs.is_some() { Duration::from_millis(1500) } else { Duration::from_secs(3) };
        if self.listed_at.elapsed() > every && !matches!(self.state, ListState::Loading) {
            self.listed_at = Instant::now();
            self.request_list(self.root, self.cwd.clone());
        }
        ctx.request_repaint_after(Duration::from_millis(500));

        let mut cmd: Option<Cmd> = None;
        let mut nav: Option<(Root, RelPath)> = None;
        ui.horizontal_wrapped(|ui| {
            for r in [Root::Server, Root::Backups] {
                if ui.selectable_label(self.root == r, r.label()).clicked() && self.root != r {
                    nav = Some((r, RelPath::root()));
                }
            }
            ui.separator();
            let mut acc = RelPath::root();
            if self.cwd.is_root() {
                ui.strong("/");
            } else {
                if ui.link("/").clicked() {
                    nav = Some((self.root, RelPath::root()));
                }
                let comps: Vec<String> = self.cwd.components().map(String::from).collect();
                for (k, c) in comps.iter().enumerate() {
                    acc = acc.join(c).unwrap_or(acc);
                    if k + 1 == comps.len() {
                        ui.strong(c);
                    } else {
                        if ui.link(c).clicked() {
                            nav = Some((self.root, acc.clone()));
                        }
                        ui.label("/");
                    }
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            let sel = self.selected.len();
            let btn = |ui: &mut egui::Ui, on: bool, text: &str, tip: &str| {
                let r = ui.add_enabled(on, egui::Button::new(text));
                (if tip.is_empty() { r } else { r.on_hover_text(tip) }).clicked()
            };
            if btn(ui, true, "Upload files...", "Send files from this PC into this folder. You can also drop files onto the window.") {
                cmd = Some(Cmd::UploadFiles);
            }
            if btn(ui, true, "Upload folder...", "Send a whole folder from this PC into this folder.") {
                cmd = Some(Cmd::UploadFolder);
            }
            if btn(ui, sel > 0, "Download", "A file is saved as it is; folders and several items come as one .zip.") {
                cmd = Some(Cmd::Download);
            }
            ui.separator();
            if btn(ui, true, "New folder", "") {
                cmd = Some(Cmd::NewFolder);
            }
            if btn(ui, sel == 1, "Rename", "F2") {
                cmd = Some(Cmd::Rename);
            }
            if btn(ui, sel > 0, "Copy", "") {
                cmd = Some(Cmd::Copy);
            }
            if btn(ui, sel > 0, "Cut", "Cut and Paste moves the items.") {
                cmd = Some(Cmd::Cut);
            }
            if btn(ui, self.clip.is_some(), "Paste", "Paste into the open folder.") {
                cmd = Some(Cmd::Paste);
            }
            if btn(ui, sel > 0, "Delete", "Delete key") {
                cmd = Some(Cmd::Delete);
            }
            ui.separator();
            if btn(ui, true, "Refresh", "") {
                cmd = Some(Cmd::Refresh);
            }
            if self.local_dirs.is_some() && btn(ui, true, "Open in Explorer", "") {
                cmd = Some(Cmd::Explorer);
            }
            if self.busy > 0 {
                ui.weak("Working...");
            }
        });
        if let Some((ok, text)) = &self.note {
            ui.colored_label(if *ok { OK } else { ui.visuals().error_fg_color }, text);
        }
        ui.separator();

        if !self.xfers.is_empty() {
            egui::Panel::bottom("files-xfers").show(ui, |ui| self.xfer_strip(ui, &mut actions));
        }
        egui::Panel::left("files-tree").default_size(190.0).show(ui, |ui| {
            egui::ScrollArea::both().id_salt("files-tree-scroll").auto_shrink([false, false]).show(ui, |ui| self.tree_node(ui, &RelPath::root(), self.root.label(), &mut nav));
        });
        if self.editor.is_some() {
            self.editor_ui(ui);
        } else {
            self.list_ui(ui, &mut cmd);
        }
        if hovering {
            let r = ui.max_rect();
            ui.painter().rect_filled(r, egui::CornerRadius::ZERO, Color32::from_black_alpha(140));
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, format!("Drop to upload into {}", rel_text(&self.cwd)), egui::FontId::proportional(22.0), Color32::WHITE);
        }
        self.dialogs(&ctx);

        // keys (only while nothing is being typed: no editor, no dialog)
        if self.editor.is_none() && self.prompt.is_none() && self.delete_ask.is_none() && self.discard_ask.is_none() {
            let (f2, del) = ui.input(|i| (i.key_pressed(egui::Key::F2), i.key_pressed(egui::Key::Delete)));
            if f2 {
                cmd = Some(Cmd::Rename);
            } else if del {
                cmd = Some(Cmd::Delete);
            }
        }
        if let Some((root, path)) = nav {
            self.navigate(root, path);
        }
        if let Some(c) = cmd {
            self.run(c, &mut actions);
        }
        actions
    }

    fn tree_node(&mut self, ui: &mut egui::Ui, path: &RelPath, label: &str, nav: &mut Option<(Root, RelPath)>) {
        let root = self.root;
        let id = ui.make_persistent_id(("files-tree", root.idx(), path.as_str()));
        let selected = *path == self.cwd;
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, path.is_root())
            .show_header(ui, |ui| {
                if ui.selectable_label(selected, label).clicked() {
                    *nav = Some((root, path.clone()));
                }
            })
            .body(|ui| {
                let key = (root, path.as_str().to_string());
                let Some(node) = self.tree.get(&key) else {
                    self.request_list(root, path.clone());
                    ui.weak("...");
                    return;
                };
                if let Some(e) = &node.error {
                    ui.weak(e);
                } else if node.dirs.is_empty() {
                    ui.weak("(no folders)");
                }
                for d in node.dirs.clone() {
                    if let Ok(child) = path.join(&d) {
                        self.tree_node(ui, &child, &d, nav);
                    }
                }
            });
    }

    fn list_ui(&mut self, ui: &mut egui::Ui, cmd: &mut Option<Cmd>) {
        match &self.state {
            ListState::Loading if self.entries.is_empty() => {
                ui.weak("Loading...");
            }
            ListState::Failed(e) => {
                ui.colored_label(ui.visuals().error_fg_color, format!("Cannot list this folder: {e}"));
            }
            _ => {}
        }
        let mut clicked: Option<(usize, egui::Modifiers)> = None;
        let mut menu: Option<Cmd> = None;
        let mut to_select: Option<usize> = None;
        egui::ScrollArea::vertical().id_salt("files-list").auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("files-grid").num_columns(3).spacing([18.0, 3.0]).striped(true).show(ui, |ui| {
                ui.strong("Name");
                ui.strong("Size");
                ui.strong("Modified");
                ui.end_row();
                if !self.cwd.is_root() {
                    if ui.selectable_label(false, "..  (up)").clicked() {
                        *cmd = Some(Cmd::Up);
                    }
                    ui.label("");
                    ui.label("");
                    ui.end_row();
                }
                for (i, e) in self.entries.iter().enumerate() {
                    let selected = self.selected.contains(&e.name);
                    let text = match e.kind {
                        Kind::Dir => format!("{}/", e.name),
                        Kind::Link => format!("{} (link)", e.name),
                        Kind::File => e.name.clone(),
                    };
                    let r = ui.selectable_label(selected, text);
                    if r.clicked() {
                        clicked = Some((i, ui.input(|inp| inp.modifiers)));
                    }
                    if r.double_clicked() {
                        *cmd = Some(Cmd::Open(i));
                    }
                    if r.secondary_clicked() && !selected {
                        to_select = Some(i);
                    }
                    r.context_menu(|ui| {
                        for (label, c) in [("Open", Cmd::Open(i)), ("Download", Cmd::Download), ("Rename", Cmd::Rename), ("Copy", Cmd::Copy), ("Cut", Cmd::Cut), ("Delete", Cmd::Delete)] {
                            if ui.button(label).clicked() {
                                menu = Some(c);
                            }
                        }
                    });
                    ui.label(if e.kind == Kind::Dir { String::new() } else { human(e.size) });
                    ui.label(fmt_time(e.mtime));
                    ui.end_row();
                }
            });
            if self.entries.is_empty() && matches!(self.state, ListState::Ready) {
                ui.weak("This folder is empty. Drop files here to upload them.");
            }
        });
        if let Some(i) = to_select {
            self.click(i, egui::Modifiers::NONE);
        }
        if let Some((i, m)) = clicked {
            self.click(i, m);
        }
        if menu.is_some() {
            *cmd = menu;
        }
    }

    fn editor_ui(&mut self, ui: &mut egui::Ui) {
        let (mut save, mut overwrite, mut revert, mut close, mut reload) = (false, false, false, false, false);
        if let Some(ed) = self.editor.as_mut() {
            let name = ed.path.file_name().unwrap_or("").to_string();
            ui.horizontal(|ui| {
                ui.strong(format!("{}{}", rel_text(&ed.path), if ed.dirty() { " *" } else { "" }));
                if !ed.read_only {
                    save = ui.add_enabled(ed.dirty() && !ed.saving, egui::Button::new("Save")).on_hover_text("Ctrl+S").clicked();
                    revert = ui.add_enabled(ed.dirty(), egui::Button::new("Revert")).on_hover_text("Back to the text as it is on the server.").clicked();
                }
                close = ui.button("Close").clicked();
                if ed.saving {
                    ui.weak("Saving...");
                }
            });
            if let Some((ok, t)) = &ed.note {
                ui.colored_label(if *ok { OK } else { ui.visuals().error_fg_color }, t);
            }
            if ed.conflict {
                ui.horizontal(|ui| {
                    reload = ui.button("Reload from the server").on_hover_text("Throws your edit away and shows the file as it is now.").clicked();
                    overwrite = ui.button("Save mine anyway").on_hover_text("Replaces the server's version with your text.").clicked();
                });
            }
            ui.separator();
            if ed.loading {
                ui.weak(format!("Loading {name}..."));
            } else {
                egui::ScrollArea::both().id_salt("files-editor").auto_shrink([false, false]).show(ui, |ui| {
                    if ed.read_only {
                        ui.add(egui::TextEdit::multiline(&mut ed.text.as_str()).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
                    } else {
                        ui.add(egui::TextEdit::multiline(&mut ed.text).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY).desired_rows(24));
                    }
                });
            }
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)) && ed.dirty() {
                save = true;
            }
        }
        if revert {
            if let Some(ed) = self.editor.as_mut() {
                ed.text = ed.orig.clone();
                ed.conflict = false;
                ed.note = None;
            }
        }
        if reload {
            if let Some((root, path)) = self.editor.as_ref().map(|e| (e.root, e.path.clone())) {
                let size = self.entries.iter().find(|e| Some(e.name.as_str()) == path.file_name()).map(|e| e.size).unwrap_or(0);
                self.open_text(root, path, size);
            }
        }
        if save || overwrite {
            self.save_editor(overwrite);
        }
        if close {
            self.close_editor();
        }
    }

    fn xfer_strip(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.add_space(2.0);
        let finished = self.xfers.iter().any(|x| x.result.is_some());
        if finished {
            ui.horizontal(|ui| {
                ui.strong("Transfers");
                if ui.small_button("Clear finished").clicked() {
                    self.xfers.retain(|x| x.result.is_none());
                }
            });
        } else {
            ui.strong("Transfers");
        }
        egui::ScrollArea::vertical().id_salt("files-xfers-scroll").max_height(130.0).auto_shrink([false, true]).show(ui, |ui| {
            let mut remove = None;
            for (i, x) in self.xfers.iter_mut().enumerate() {
                let done = x.cx.done();
                if x.sample.0.elapsed() >= Duration::from_secs(1) {
                    let dt = x.sample.0.elapsed().as_secs_f64();
                    x.speed = done.saturating_sub(x.sample.1) as f64 / dt;
                    x.sample = (Instant::now(), done);
                }
                ui.horizontal(|ui| {
                    ui.label(&x.title);
                    match &x.result {
                        None => {
                            let total = x.cx.total();
                            let bar = if total > 0 { egui::ProgressBar::new((done as f32 / total as f32).min(1.0)).text(format!("{} / {}", human(done), human(total))) } else { egui::ProgressBar::new(0.0).animate(true).text(human(done)) };
                            ui.add(bar.desired_width(200.0));
                            if x.speed > 0.0 {
                                ui.weak(format!("{}/s", human(x.speed as u64)));
                            }
                            let st = x.cx.status();
                            if !st.is_empty() {
                                ui.weak(st);
                            }
                            if ui.small_button("Cancel").clicked() {
                                x.cx.cancel();
                            }
                        }
                        Some(Ok(())) => {
                            ui.colored_label(OK, format!("Done ({}, {:.0} s)", human(done), x.took.unwrap_or_else(|| x.started.elapsed()).as_secs_f64()));
                            if let Some(d) = &x.dest {
                                if ui.small_button("Show in Explorer").clicked() {
                                    if let Some(parent) = d.parent() {
                                        actions.push(Action::Explorer(parent.to_path_buf()));
                                    }
                                }
                            }
                        }
                        Some(Err(e)) if e.is("cancelled") => {
                            ui.weak("Cancelled");
                        }
                        Some(Err(e)) => {
                            ui.colored_label(ui.visuals().error_fg_color, e.msg.clone());
                        }
                    }
                    if x.result.is_some() && ui.small_button("x").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                self.xfers.remove(i);
            }
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        // new folder / rename
        if let Some(mut p) = self.prompt.take() {
            let (title, fresh, text): (&str, bool, &mut String) = match &mut p {
                Prompt::NewFolder { name, fresh } => ("New folder", std::mem::replace(fresh, false), name),
                Prompt::Rename { name, fresh, .. } => ("Rename", std::mem::replace(fresh, false), name),
            };
            let mut answer = None;
            let modal = egui::Modal::new(egui::Id::new("files-prompt")).show(ctx, |ui| {
                ui.set_max_width(360.0);
                ui.heading(title);
                let r = ui.add(egui::TextEdit::singleline(text).desired_width(320.0));
                if fresh {
                    r.request_focus();
                }
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    if ui.button("OK").clicked() || enter {
                        answer = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        answer = Some(false);
                    }
                });
            });
            if modal.should_close() {
                answer = answer.or(Some(false));
            }
            match answer {
                Some(true) => self.do_prompt(p),
                Some(false) => {}
                None => self.prompt = Some(p),
            }
        }
        // delete
        if let Some(names) = self.delete_ask.clone() {
            let mut answer = None;
            let modal = egui::Modal::new(egui::Id::new("files-delete")).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.heading("Delete?");
                let shown: Vec<&str> = names.iter().take(6).map(String::as_str).collect();
                ui.label(RichText::new(format!("{}{}", shown.join(", "), if names.len() > 6 { format!(" and {} more", names.len() - 6) } else { String::new() })).strong());
                ui.label("Folders are deleted with everything in them. This cannot be undone.");
                ui.horizontal(|ui| {
                    if ui.button("Delete").clicked() {
                        answer = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        answer = Some(false);
                    }
                });
            });
            if modal.should_close() {
                answer = answer.or(Some(false));
            }
            match answer {
                Some(true) => {
                    self.delete_ask = None;
                    self.do_delete(names);
                }
                Some(false) => self.delete_ask = None,
                None => {}
            }
        }
        // an upload onto a name that exists
        if let Some(mut ask) = self.upload_ask.take() {
            let local = self.local_dirs.is_some();
            let first = ask.ask.first().cloned().unwrap_or_default();
            let name = upload_name(&first);
            let on_host_is_dir = ask.taken.get(&UploadAsk::key(local, &name)).copied().unwrap_or(false);
            let mismatch = ask.mismatch(local, &first);
            let more = ask.ask.len().saturating_sub(1);
            let place = if self.cwd.is_root() { "this folder".to_string() } else { rel_text(&self.cwd) };
            let mut answer = None;
            let modal = egui::Modal::new(egui::Id::new("files-upload-ask")).show(ctx, |ui| {
                ui.set_max_width(440.0);
                ui.heading(if mismatch { "Cannot replace" } else { "Replace?" });
                ui.label(RichText::new(&name).strong());
                if mismatch {
                    ui.label(if on_host_is_dir { "A folder of that name exists in " } else { "A file of that name exists in " }.to_string() + &place + ", and a " + if on_host_is_dir { "file" } else { "folder" } + " cannot replace it. Rename one of them first.");
                } else if on_host_is_dir {
                    ui.label(format!("A folder of that name exists already in {place}. The files of the uploaded folder replace the files with the same names; other files in it stay."));
                } else {
                    ui.label(format!("A file of that name exists already in {place}. The upload replaces it."));
                }
                if more > 0 {
                    ui.weak(format!("{more} more upload{} to ask about.", if more == 1 { "" } else { "s" }));
                }
                ui.horizontal(|ui| {
                    if ui.add_enabled(!mismatch, egui::Button::new("Replace")).clicked() {
                        answer = Some(UploadAnswer::Replace);
                    }
                    if ui.button("Skip").clicked() {
                        answer = Some(UploadAnswer::Skip);
                    }
                    if ui.button("Replace all").clicked() {
                        answer = Some(UploadAnswer::ReplaceAll);
                    }
                    if ui.button("Cancel").clicked() {
                        answer = Some(UploadAnswer::Cancel);
                    }
                });
            });
            if modal.should_close() {
                answer = answer.or(Some(UploadAnswer::Cancel));
            }
            match answer {
                Some(a) => {
                    ask.answer(local, a);
                    self.finish_upload_ask(ask);
                }
                None => self.upload_ask = Some(ask),
            }
        }
        // unsaved text
        if let Some(then) = self.discard_ask.clone() {
            let mut answer = None;
            let modal = egui::Modal::new(egui::Id::new("files-discard")).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.heading("Discard your changes?");
                ui.label("The text you edited is not saved.");
                ui.horizontal(|ui| {
                    if ui.button("Discard").clicked() {
                        answer = Some(true);
                    }
                    if ui.button("Keep editing").clicked() {
                        answer = Some(false);
                    }
                });
            });
            if modal.should_close() {
                answer = answer.or(Some(false));
            }
            match answer {
                Some(true) => {
                    self.discard_ask = None;
                    self.editor = None;
                    match then {
                        Then::Nav(root, path) => self.apply_nav(root, path),
                        Then::CloseEditor => self.request_list(self.root, self.cwd.clone()),
                    }
                }
                Some(false) => self.discard_ask = None,
                None => {}
            }
        }
    }
}

/// A new file or folder name: one component the host (and Windows) accept.
fn checked_name(name: &str) -> Result<&str, String> {
    if name.is_empty() {
        return Err("Type a name.".into());
    }
    if name.contains('/') || name.contains('\\') {
        return Err("A name cannot hold / or \\.".into());
    }
    RelPath::parse(name).map_err(|e| format!("'{name}' is not a usable name: {e}"))?;
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_for_new_items_are_one_safe_component() {
        assert_eq!(checked_name("plugins"), Ok("plugins"));
        assert!(checked_name("").is_err() && checked_name("a/b").is_err() && checked_name("a\\b").is_err());
        assert!(checked_name("..").is_err() && checked_name("CON").is_err() && checked_name("x.").is_err());
    }

    #[test]
    fn a_big_log_shows_its_tail_and_a_binary_file_is_refused() {
        let t = tail_text(b"last lines\n".to_vec(), 300 * 1024).unwrap();
        assert!(t.starts_with("... (the last 11 B of 300.0 KB)") && t.ends_with("last lines\n"), "{t}");
        assert_eq!(tail_text(b"short".to_vec(), 5).unwrap(), "short");
        assert!(tail_text(vec![1, 0, 2], 3).unwrap_err().is("binary"));
    }

    #[test]
    fn times_are_shown_like_the_other_lists() {
        assert_eq!(fmt_time(0), "");
        assert_eq!(fmt_time(1_700_000_000).len(), 16);
    }

    /// The page's model without a window: listing, tree nodes, a text file with the conflict, the editor's dirty flag, a transfer.
    #[test]
    fn the_page_lists_edits_and_transfers_without_a_window() {
        let d = tempfile::tempdir().unwrap();
        let (srv, bak) = (d.path().join("srv"), d.path().join("bak"));
        std::fs::create_dir_all(srv.join("world")).unwrap();
        std::fs::write(srv.join("server.properties"), "a=1\n").unwrap();
        let mut f = FilesUi::new([Arc::new(LocalFiles::new(srv.clone())), Arc::new(LocalFiles::new(bak))], Some([srv.clone(), d.path().join("bak")]), egui::Context::default());
        let wait = |f: &mut FilesUi, what: &str, ok: &dyn Fn(&FilesUi) -> bool| {
            let end = Instant::now() + Duration::from_secs(10);
            while Instant::now() < end {
                f.pump();
                if ok(f) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("timed out: {what}");
        };
        wait(&mut f, "the first listing", &|f| matches!(f.state, ListState::Ready));
        assert_eq!(f.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["world", "server.properties"]);
        assert!(f.tree.get(&(Root::Server, String::new())).unwrap().dirs == ["world"]);
        // open the text file, edit, save; an outside change makes the next save a conflict
        f.open_text(Root::Server, RelPath::parse("server.properties").unwrap(), 4);
        wait(&mut f, "the text", &|f| f.editor.as_ref().is_some_and(|e| !e.loading));
        f.editor.as_mut().unwrap().text = "a=2\n".into();
        assert!(f.dirty());
        f.save_editor(false);
        wait(&mut f, "the save", &|f| f.editor.as_ref().is_some_and(|e| !e.saving));
        assert!(!f.dirty() && f.editor.as_ref().unwrap().note.as_ref().unwrap().0);
        assert_eq!(std::fs::read_to_string(srv.join("server.properties")).unwrap(), "a=2\n");
        std::fs::write(srv.join("server.properties"), "changed outside\n").unwrap();
        f.editor.as_mut().unwrap().text = "a=3\n".into();
        f.save_editor(false);
        wait(&mut f, "the conflict", &|f| f.editor.as_ref().is_some_and(|e| e.conflict));
        assert_eq!(std::fs::read_to_string(srv.join("server.properties")).unwrap(), "changed outside\n", "nothing was overwritten");
        assert!(f.editor.as_ref().unwrap().note.as_ref().unwrap().1.contains("changed on the server"));
        f.save_editor(true);
        wait(&mut f, "the overwrite", &|f| f.editor.as_ref().is_some_and(|e| !e.saving && !e.conflict));
        assert_eq!(std::fs::read_to_string(srv.join("server.properties")).unwrap(), "a=3\n");
        // a dirty editor asks before navigating away
        f.editor.as_mut().unwrap().text = "unsaved".into();
        f.navigate(Root::Server, RelPath::parse("world").unwrap());
        assert!(f.discard_ask.is_some() && f.cwd.is_root());
        // a delete and a new folder through the ops refresh the list
        f.editor = None;
        f.discard_ask = None;
        f.spawn_op("Created the folder 'mods'".into(), vec![(Root::Server, RelPath::root())], vec!["mods".into()], {
            let r = RelPath::parse("mods").unwrap();
            move |ops| ops.mkdir(&r)
        });
        wait(&mut f, "the new folder", &|f| f.busy == 0 && f.entries.iter().any(|e| e.name == "mods"));
        assert!(f.selected.contains("mods"));
        // an upload transfer ends and refreshes
        let src = d.path().join("up.txt");
        std::fs::write(&src, "x").unwrap();
        f.upload_paths(vec![src]);
        wait(&mut f, "the upload", &|f| f.xfers.iter().all(|x| x.result.is_some()) && f.entries.iter().any(|e| e.name == "up.txt"));
        assert!(matches!(f.xfers[0].result, Some(Ok(()))));
    }

    fn ent(name: &str, dir: bool) -> Entry {
        Entry { name: name.into(), kind: if dir { Kind::Dir } else { Kind::File }, size: 1, mtime: 0 }
    }

    /// RM-8: the answers of the "exists already" question, without a window.
    #[test]
    fn an_upload_onto_an_existing_name_asks_and_each_answer_does_its_part() {
        let d = tempfile::tempdir().unwrap();
        let mk = |sub: &str, name: &str, dir: bool| {
            let p = d.path().join(sub).join(name);
            if dir {
                std::fs::create_dir_all(&p).unwrap();
            } else {
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(&p, "x").unwrap();
            }
            p
        };
        let entries = [ent("a.txt", false), ent("b.txt", false), ent("plugins", true)];
        let (new, a, b, plugins, as_file, as_dir) = (mk("1", "new.txt", false), mk("2", "a.txt", false), mk("3", "b.txt", false), mk("4", "plugins", true), mk("5", "plugins", false), mk("6", "a.txt", true));
        let sort = |ask: &UploadAsk| ask.go.iter().map(|p| upload_name(p)).collect::<Vec<_>>();
        // new names go ahead at once; the others wait
        let mut ask = UploadAsk::new(&entries, false);
        ask.add(false, vec![new.clone(), a.clone(), b.clone(), plugins.clone()]);
        assert_eq!((sort(&ask), ask.ask.len()), (vec!["new.txt".to_string()], 3));
        // Replace takes the first, Skip drops the next, the last one is asked until it is answered
        assert!(!ask.answer(false, UploadAnswer::Replace));
        assert!(!ask.answer(false, UploadAnswer::Skip));
        assert_eq!(ask.ask, std::slice::from_ref(&plugins));
        assert!(ask.answer(false, UploadAnswer::Replace));
        assert_eq!(sort(&ask), ["new.txt", "a.txt", "plugins"]);
        // Replace all takes every one that is left
        let mut ask = UploadAsk::new(&entries, false);
        ask.add(false, vec![a.clone(), b.clone(), plugins.clone()]);
        assert!(ask.answer(false, UploadAnswer::ReplaceAll));
        assert_eq!(sort(&ask), ["a.txt", "b.txt", "plugins"]);
        // Cancel drops everything, also the names that were fine
        let mut ask = UploadAsk::new(&entries, false);
        ask.add(false, vec![new.clone(), a.clone(), b.clone()]);
        assert!(ask.answer(false, UploadAnswer::Cancel));
        assert!(ask.go.is_empty() && ask.ask.is_empty());
        // a folder cannot replace a file and a file cannot replace a folder: refused by name, never started
        let mut ask = UploadAsk::new(&entries, false);
        ask.add(false, vec![as_file.clone(), as_dir.clone(), a.clone()]);
        assert!(ask.mismatch(false, &as_file) && ask.mismatch(false, &as_dir) && !ask.mismatch(false, &a));
        assert!(ask.answer(false, UploadAnswer::ReplaceAll));
        assert_eq!(sort(&ask), ["a.txt"]);
        assert_eq!(ask.refused, ["plugins", "a.txt"]);
        // names compare without case where the file system does (a Windows server folder)
        let mut ask = UploadAsk::new(&entries, true);
        ask.add(true, vec![mk("7", "A.TXT", false)]);
        assert_eq!(ask.ask.len(), usize::from(cfg!(windows)));
    }

    /// RM-8: the page holds every upload back until the names that exist are answered; Replace overwrites, Cancel changes nothing.
    #[test]
    fn the_page_asks_before_it_overwrites_an_upload() {
        let d = tempfile::tempdir().unwrap();
        let (srv, bak) = (d.path().join("srv"), d.path().join("bak"));
        std::fs::create_dir_all(srv.join("plugins")).unwrap();
        std::fs::write(srv.join("a.txt"), "old").unwrap();
        let mut f = FilesUi::new([Arc::new(LocalFiles::new(srv.clone())), Arc::new(LocalFiles::new(bak))], Some([srv.clone(), d.path().join("bak")]), egui::Context::default());
        let wait = |f: &mut FilesUi, what: &str, ok: &dyn Fn(&FilesUi) -> bool| {
            let end = Instant::now() + Duration::from_secs(10);
            while Instant::now() < end {
                f.pump();
                if ok(f) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("timed out: {what}");
        };
        wait(&mut f, "the listing", &|f| matches!(f.state, ListState::Ready));
        let (up_a, up_new) = (d.path().join("up/a.txt"), d.path().join("up/new.txt"));
        std::fs::create_dir_all(d.path().join("up")).unwrap();
        std::fs::write(&up_a, "NEW CONTENT").unwrap();
        std::fs::write(&up_new, "fresh").unwrap();
        f.upload_paths(vec![up_a.clone(), up_new.clone()]);
        // nothing started, not even the new name; the question is open
        assert!(f.xfers.is_empty() && f.upload_ask.is_some());
        assert_eq!(std::fs::read_to_string(srv.join("a.txt")).unwrap(), "old");
        // Cancel: nothing is uploaded at all
        let mut ask = f.upload_ask.take().unwrap();
        ask.answer(true, UploadAnswer::Cancel);
        f.finish_upload_ask(ask);
        assert!(f.xfers.is_empty() && f.upload_ask.is_none());
        std::thread::sleep(Duration::from_millis(50));
        assert!(!srv.join("new.txt").exists() && std::fs::read_to_string(srv.join("a.txt")).unwrap() == "old");
        // Replace: both go, the old file is overwritten
        f.upload_paths(vec![up_a, up_new]);
        let mut ask = f.upload_ask.take().unwrap();
        ask.answer(true, UploadAnswer::Replace);
        f.finish_upload_ask(ask);
        wait(&mut f, "the uploads", &|f| f.xfers.len() == 2 && f.xfers.iter().all(|x| x.result.is_some()));
        assert!(f.xfers.iter().all(|x| matches!(x.result, Some(Ok(())))));
        assert_eq!(std::fs::read_to_string(srv.join("a.txt")).unwrap(), "NEW CONTENT");
        assert_eq!(std::fs::read_to_string(srv.join("new.txt")).unwrap(), "fresh");
    }
}
