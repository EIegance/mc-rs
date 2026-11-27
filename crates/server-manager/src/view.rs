//! What the UI holds for the selected profile: the properties being edited, the manager settings, the lists, worlds and files.

use crate::ext_pages::ExtPage;
use crate::layout::Layout;
use crate::lists::{self, Entry, ListKind};
use crate::profiles::ProfileSettings;
use crate::props::PropsFile;
use crate::worlds::{self, WorldInfo};
use std::path::PathBuf;

pub struct ProfileView {
    pub name: String,
    pub dir: PathBuf,
    pub backups_dir: PathBuf,
    pub props: PropsFile,
    /// The bytes of server.properties as last read or written (the editor is "dirty" when `props` differs).
    pub props_disk: Vec<u8>,
    pub props_error: Option<String>,
    pub settings: ProfileSettings,
    settings_disk: ProfileSettings,
    pub lists: Vec<(ListKind, Vec<Entry>)>,
    pub list_inputs: [String; 4],
    /// The egui clock when the lists were read.
    pub lists_read: f64,
    /// The egui clock when server.properties was last compared with the file.
    pub props_polled: f64,
    pub worlds: Vec<WorldInfo>,
    /// The background size scan of `worlds` (a big world or LOD store takes seconds to walk): polled by [`Self::poll_sizes`].
    size_rx: Option<std::sync::mpsc::Receiver<Vec<(String, u64, u64)>>>,
    pub backups: Vec<(PathBuf, u64)>,
    pub files: FilesState,
    pub new_key: String,
    pub new_value: String,
    /// The Properties tab's search box (all categories).
    pub props_search: String,
    /// The Extensions tab's search box (Switches page).
    pub ext_search: String,
    /// The extension parameter files of the server folder, one page each (SET-6b).
    pub ext_pages: Vec<ExtPage>,
    /// The file name of the Extensions page shown; empty: the switches page.
    pub ext_selected: String,
    /// The Content tab (ST-3).
    pub content: crate::ui_content::State,
    /// ART-MANAGE M4: the Players tab shows the Uploads page (instead of the players and lists), and its state.
    pub uploads_page: bool,
    pub art: crate::ui_art::State,
    /// The packs the World Gen preset can name (WG-F5 for servers): the server folder's `packs/`, then the manager's library.
    pub packs: Vec<PackChoice>,
    /// SRV-UPDATE: the server's view of its update folders (its own and this install's) and the card shown on the main page.
    pub update_srv: std::sync::Arc<mc_update::server::UpdateServer>,
    pub update_card: crate::client_update::CardInfo,
    update_card_at: f64,
    /// RM-5: set for a server of a remote Linux host: `dir` is the config mirror's cache folder, and the pages that need the server's own files
    /// (worlds, content, files) say they are not available yet.
    pub remote: Option<RemoteRef>,
}

/// The host and the server a remote view belongs to.
#[derive(Clone)]
pub struct RemoteRef {
    pub link: std::sync::Arc<crate::remote::link::HostLink>,
    pub server: String,
}

/// A world gen pack the preset dropdown offers: its file name (what server.properties gets), its title and, for a pack of the manager's
/// library that the server folder does not hold yet, the file to copy into the server's `packs/` when it is chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackChoice {
    pub file: String,
    pub title: String,
    pub copy_from: Option<PathBuf>,
}

/// The packs with a world gen part in `<server folder>/packs/` and in the manager's library `<app folder>/packs/` (a library pack of the
/// same file name as one the server holds is not listed twice).
pub fn pack_choices(server_dir: &std::path::Path, app_dir: &std::path::Path) -> Vec<PackChoice> {
    use mc_content::library;
    let mut out: Vec<PackChoice> = library::list_folder(&library::folder(server_dir), 200)
        .entries
        .into_iter()
        .filter(|e| e.summary.worldgen)
        .map(|e| PackChoice { file: e.file_name, title: e.name, copy_from: None })
        .collect();
    for e in library::list_folder(&library::folder(app_dir), 200).entries {
        if e.summary.worldgen && !out.iter().any(|p| p.file == e.file_name) {
            out.push(PackChoice { file: e.file_name, title: e.name, copy_from: Some(e.path) });
        }
    }
    out
}

#[derive(Default)]
pub struct FilesState {
    /// The folder shown, relative to the profile folder.
    pub rel: PathBuf,
    /// `(name, is_dir, size)`.
    pub entries: Vec<(String, bool, u64)>,
    pub open: Option<(PathBuf, String)>,
    /// The result of the last "Add client update..." (SRV-UPDATE).
    pub update_note: Option<Result<String, String>>,
}

impl ProfileView {
    pub fn load(layout: &Layout, name: &str) -> Self {
        Self::load_in(layout, name, layout.profile_dir(name), layout.backups_dir.join(name), None)
    }

    /// The view of a remote server: the pages run on the mirror's cache folder `dir`.
    pub fn load_remote(layout: &Layout, key: &str, dir: PathBuf, remote: RemoteRef) -> Self {
        let backups = dir.join(".no-backups");
        Self::load_in(layout, key, dir, backups, Some(remote))
    }

    fn load_in(layout: &Layout, name: &str, dir: PathBuf, backups_dir: PathBuf, remote: Option<RemoteRef>) -> Self {
        let mut v = Self {
            name: name.to_string(),
            backups_dir,
            remote,
            props: PropsFile::default(),
            props_disk: Vec::new(),
            props_error: None,
            settings: ProfileSettings::load(&dir),
            settings_disk: ProfileSettings::load(&dir),
            lists: Vec::new(),
            list_inputs: Default::default(),
            lists_read: f64::NEG_INFINITY,
            props_polled: 0.0,
            worlds: Vec::new(),
            size_rx: None,
            backups: Vec::new(),
            files: FilesState::default(),
            new_key: String::new(),
            new_value: String::new(),
            props_search: String::new(),
            ext_search: String::new(),
            ext_pages: Vec::new(),
            ext_selected: String::new(),
            content: Default::default(),
            uploads_page: false,
            art: Default::default(),
            packs: pack_choices(&dir, &layout.app_dir),
            update_srv: crate::client_update::update_server(&dir, layout.mc_serve.as_deref().and_then(|e| e.parent())),
            update_card: Default::default(),
            update_card_at: f64::NEG_INFINITY,
            dir,
        };
        v.reload_props();
        v.refresh_ext_pages();
        v.reload_lists(0.0);
        v.reload_worlds();
        v.reload_files();
        v.refresh_update_card(0.0);
        v
    }

    /// `serve-client-updates` as the editor has it.
    pub fn serving_updates(&self) -> bool {
        crate::client_update::serving(self.props.get("serve-client-updates"))
    }

    /// The card's data again, at most every five seconds (the folders' answers are cached by file time).
    pub fn refresh_update_card(&mut self, now: f64) {
        if now - self.update_card_at < 5.0 {
            return;
        }
        self.update_card_at = now;
        self.update_card = crate::client_update::card_info(&self.update_srv, self.serving_updates(), mc_update::embedded_pubkey().is_some());
    }

    /// The card's switch: writes `serve-client-updates` (the server reads it at its start).
    pub fn set_serving_updates(&mut self, on: bool) {
        let clean = !self.props_dirty();
        self.props.set("serve-client-updates", if on { "true" } else { "false" });
        if clean {
            self.save_props();
        }
        self.invalidate_update_card();
    }

    /// The card is read again at the next poll.
    pub fn invalidate_update_card(&mut self) {
        self.update_card_at = f64::NEG_INFINITY;
    }

    pub fn props_path(&self) -> PathBuf {
        self.dir.join("server.properties")
    }

    pub fn reload_props(&mut self) {
        match std::fs::read(self.props_path()) {
            Ok(bytes) => {
                self.props = PropsFile::parse(&bytes);
                self.props_disk = bytes;
                self.props_error = None;
            }
            Err(_) => {
                // no file yet: the server writes one at its first start; the editor starts from nothing
                self.props = PropsFile::default();
                self.props_disk = self.props.to_bytes();
                self.props_error = None;
            }
        }
    }

    /// The server rewrites the file (it adds the defaults at its start, `whitelist on` writes `white-list`): while nothing is being edited,
    /// the editor takes the file's new content, so a later Save does not undo it. Looks every two seconds.
    pub fn poll_props(&mut self, now: f64) {
        if now - self.props_polled < 2.0 {
            return;
        }
        self.props_polled = now;
        self.refresh_ext_pages();
        self.refresh_update_card(now);
        if !self.props_dirty() && std::fs::read(self.props_path()).is_ok_and(|b| b != self.props_disk) {
            self.reload_props();
        }
    }

    /// Looks for the parameter files again (the server writes `enchanting-rework.properties` at its first start, a file may be added by hand):
    /// a page without unsaved edits follows its file; a page with edits stays as it is.
    pub fn refresh_ext_pages(&mut self) {
        let mut out = Vec::new();
        for fresh in ExtPage::discover(&self.dir) {
            match self.ext_pages.iter().position(|p| p.file == fresh.file) {
                Some(i) => {
                    let mut old = self.ext_pages.swap_remove(i);
                    old.sync_from_disk();
                    out.push(old);
                }
                None => out.push(fresh),
            }
        }
        self.ext_pages = out;
    }

    /// How many extension files have unsaved edits.
    pub fn ext_dirty(&self) -> usize {
        self.ext_pages.iter().filter(|p| p.dirty()).count()
    }

    pub fn props_dirty(&self) -> bool {
        self.props.to_bytes() != self.props_disk
    }

    pub fn save_props(&mut self) {
        let bytes = self.props.to_bytes();
        match mc_settings::file::write_atomic_bytes(&self.props_path(), &bytes) {
            Ok(()) => {
                self.props_disk = bytes;
                self.props_error = None;
            }
            Err(e) => self.props_error = Some(format!("server.properties: {e}")),
        }
    }

    /// Writes `manager.json` when the settings changed.
    pub fn persist_settings(&mut self) {
        if self.settings != self.settings_disk && self.settings.save(&self.dir).is_ok() {
            self.settings_disk = self.settings.clone();
        }
    }

    pub fn reload_lists(&mut self, now: f64) {
        self.lists = ListKind::ALL.iter().map(|k| (*k, lists::read(&self.dir.join(k.file())))).collect();
        self.lists_read = now;
    }

    /// The worlds again (names at once; the sizes follow from a background scan, see [`Self::poll_sizes`]).
    pub fn reload_worlds(&mut self) {
        self.worlds = worlds::list_quick(&self.dir);
        self.backups = worlds::list_backups(&self.backups_dir);
        let names: Vec<String> = self.worlds.iter().map(|w| w.name.clone()).collect();
        let dir = self.dir.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(worlds::measure(&dir, &names));
        });
        self.size_rx = Some(rx);
    }

    /// Takes the finished size scan; true while one is still running (the UI repaints again soon).
    pub fn poll_sizes(&mut self) -> bool {
        let Some(rx) = &self.size_rx else { return false };
        match rx.try_recv() {
            Ok(sizes) => {
                for (n, files, bytes) in sizes {
                    if let Some(w) = self.worlds.iter_mut().find(|w| w.name == n) {
                        (w.files, w.size, w.sized) = (files, bytes, true);
                    }
                }
                self.size_rx = None;
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => {
                self.size_rx = None;
                false
            }
        }
    }

    /// Unsaved edits of server.properties or of an extension page.
    pub fn edits_pending(&self) -> bool {
        self.props_dirty() || self.ext_dirty() > 0
    }

    /// Writes server.properties and every extension page with edits; the first error (the files that could not be written stay dirty).
    pub fn save_edits(&mut self) -> Result<(), String> {
        if self.props_dirty() {
            self.save_props();
            if let Some(e) = &self.props_error {
                return Err(e.clone());
            }
        }
        for p in self.ext_pages.iter_mut().filter(|p| p.dirty()) {
            p.save()?;
        }
        Ok(())
    }

    pub fn reload_files(&mut self) {
        let dir = self.dir.join(&self.files.rel);
        let mut v: Vec<(String, bool, u64)> = std::fs::read_dir(&dir)
            .map(|d| d.flatten().map(|e| (e.file_name().to_string_lossy().to_string(), e.path().is_dir(), e.metadata().map(|m| m.len()).unwrap_or(0))).collect())
            .unwrap_or_default();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        self.files.entries = v;
    }

    /// The `level-name` of the properties (the world the server runs).
    pub fn level_name(&self) -> String {
        self.props.get("level-name").filter(|n| !n.is_empty()).unwrap_or("world").to_string()
    }
}

/// The port a profile's server will listen on, read from its file (for the "port already used" check at start).
pub fn port_of(profile_dir: &std::path::Path) -> u16 {
    PropsFile::load(&profile_dir.join("server.properties")).ok().and_then(|p| p.get("server-port").and_then(|v| v.parse().ok())).unwrap_or(25565)
}
