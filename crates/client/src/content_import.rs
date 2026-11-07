//! NEWWORLD-DEEP-TALL, part 2: "Import from folder..." on the Content Packs screen. A text field holds the folder (typed, pasted, picked with the
//! system's folder picker, or one of the recent folders); the packs found there (`*.mcsp`, `*.mcwg`) are listed with a checkbox, and the checked ones
//! are added to the new world's pick list (copied into its `content/packs/` when the world is made, see `content_screen::install_picked`) or, on Edit
//! World, added to the world at once. The folders used last are remembered in `<game dir>/content-import-folders.txt` (newest first, 8 at most).
//! Hard-coded English, like the other extension screens.

use crate::content_screen::{SharedPacks, Target};
use crate::gui::{self, Button};
use crate::screen::{render_background, Action, Base, Screen};
use crate::widgets::TextField;
use crate::Ctx;
use mc_content::library::{self, LibraryEntry};
use mc_content::world;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

/// The remembered folders, one per line, in the game folder.
pub const RECENT_FILE: &str = "content-import-folders.txt";
const MAX_RECENT: usize = 8;
/// A folder lists this many packs at most.
const MAX_LISTED: usize = 200;
const ROW: i32 = 22;

/// The text of the folder field as a path: trimmed, with the quotes a pasted "Copy as path" has.
pub fn clean_path(text: &str) -> PathBuf {
    PathBuf::from(text.trim().trim_matches('"').trim())
}

/// The remembered folders, newest first (an unreadable or missing file is an empty list).
pub fn load_recent(game_dir: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(game_dir.join(RECENT_FILE)).unwrap_or_default();
    text.lines().map(str::trim).filter(|l| !l.is_empty()).take(MAX_RECENT).map(str::to_string).collect()
}

/// Put `folder` first in the remembered folders (once), at most [`MAX_RECENT`]. A write that fails is ignored (it is only a convenience).
pub fn remember(game_dir: &Path, folder: &Path) {
    let text = folder.display().to_string();
    if text.is_empty() {
        return;
    }
    let mut all = load_recent(game_dir);
    all.retain(|f| *f != text);
    all.insert(0, text);
    all.truncate(MAX_RECENT);
    let _ = std::fs::write(game_dir.join(RECENT_FILE), all.join("\n") + "\n");
}

/// What a folder holds.
#[derive(Default)]
pub struct Scan {
    pub found: Vec<LibraryEntry>,
    /// Files with a pack extension that are not usable packs.
    pub refused: usize,
    /// Why the list is empty when the folder cannot be read.
    pub problem: Option<String>,
}

/// The packs of `folder`. A folder that does not exist, is a file, or cannot be read gives an empty list and a `problem` (never a panic).
pub fn scan(folder: &Path) -> Scan {
    if folder.as_os_str().is_empty() {
        return Scan { problem: Some("Type or pick a folder.".into()), ..Scan::default() };
    }
    if !folder.is_dir() {
        return Scan { problem: Some("That folder does not exist.".into()), ..Scan::default() };
    }
    if std::fs::read_dir(folder).is_err() {
        return Scan { problem: Some("That folder cannot be read.".into()), ..Scan::default() };
    }
    let l = library::list_folder(folder, MAX_LISTED);
    Scan { refused: l.refused.len(), found: l.entries, problem: None }
}

/// The short line under a pack's name: its description (first line), else what it holds.
pub fn blurb(e: &LibraryEntry) -> String {
    let first = e.description.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    if first.is_empty() {
        e.summary.describe()
    } else {
        first.to_string()
    }
}

/// The name and the contents line of a pack file anywhere on disk (the pick list shows imported packs by name).
pub fn describe_file(path: &Path) -> Option<(String, String)> {
    let p = mc_content::pack::read_file(path).ok()?;
    Some((p.manifest.name.clone(), p.summary().describe()))
}

/// Add the packs at `paths` to the pick list of a new world (a path already in it is skipped). Returns how many were added.
pub fn add_to_pending(list: &SharedPacks, paths: &[PathBuf]) -> usize {
    let mut added = 0;
    for p in paths {
        if !list.borrow().contains(p) {
            list.borrow_mut().push(p.clone());
            added += 1;
        }
    }
    added
}

/// Add the packs at `paths` to a closed world's `content/` folder (backup first, like the Content Packs screen's Add). Returns (added, the errors).
pub fn add_to_world(dir: &Path, paths: &[PathBuf]) -> (usize, Vec<String>) {
    let (mut added, mut errors) = (0, Vec::new());
    for p in paths {
        match std::fs::read(p).map_err(|e| e.to_string()).and_then(|b| world::add_pack(dir, &b)) {
            Ok(_) => added += 1,
            Err(e) => errors.push(format!("{}: {e}", p.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()))),
        }
    }
    (added, errors)
}

pub struct ImportPacksScreen {
    base: Base,
    target: Target,
    game_dir: PathBuf,
    field: TextField,
    text: String,
    scan: Scan,
    checked: Vec<bool>,
    first: usize,
    message: String,
    recent: Vec<String>,
    recent_next: usize,
    browsing: Option<Receiver<Option<PathBuf>>>,
}

impl ImportPacksScreen {
    /// The screen opens on the folder used last (when there is one) and lists it.
    pub fn new(ctx: &Ctx, target: Target) -> Self {
        Self::with_folder(ctx, target, None)
    }

    /// [`ImportPacksScreen::new`] on a given folder (the menu scene and the tests); `None`: the folder used last.
    pub fn with_folder(ctx: &Ctx, target: Target, folder: Option<String>) -> Self {
        let recent = load_recent(&ctx.game_dir);
        let text = folder.or_else(|| recent.first().cloned()).unwrap_or_default();
        let mut s = Self {
            base: Base::default(),
            target,
            game_dir: ctx.game_dir.clone(),
            field: TextField::new(0, 0, 0, 0),
            text,
            scan: Scan::default(),
            checked: Vec::new(),
            first: 0,
            message: String::new(),
            recent,
            recent_next: 0,
            browsing: None,
        };
        if !s.text.is_empty() {
            s.rescan();
        }
        s
    }

    fn rescan(&mut self) {
        let folder = clean_path(&self.text);
        self.scan = scan(&folder);
        self.checked = vec![false; self.scan.found.len()];
        self.first = 0;
        self.message = match (&self.scan.problem, self.scan.found.len(), self.scan.refused) {
            (Some(p), _, _) => p.clone(),
            (None, 0, 0) => "No content packs in that folder.".into(),
            (None, 0, n) => format!("No usable content packs there ({n} file{} could not be read).", if n == 1 { "" } else { "s" }),
            (None, n, 0) => format!("{n} content pack{} found.", if n == 1 { "" } else { "s" }),
            (None, n, r) => format!("{n} content pack{} found ({r} file{} could not be read).", if n == 1 { "" } else { "s" }, if r == 1 { "" } else { "s" }),
        };
        if self.scan.problem.is_none() && !self.scan.found.is_empty() {
            remember(&self.game_dir, &folder);
            self.recent = load_recent(&self.game_dir);
        }
        self.update_labels();
    }

    fn rows(&self) -> usize {
        (((self.base.height - 56 - 80) / ROW).max(2)) as usize
    }

    fn picked_paths(&self) -> Vec<PathBuf> {
        self.scan.found.iter().zip(&self.checked).filter(|(_, c)| **c).map(|(e, _)| e.path.clone()).collect()
    }

    fn update_labels(&mut self) {
        if self.base.buttons.is_empty() {
            return;
        }
        let n = self.checked.iter().filter(|c| **c).count();
        let all = !self.checked.is_empty() && n == self.checked.len();
        let b = self.base.button(3);
        b.message = if n == 0 { "Import".to_string() } else { format!("Import {n}") };
        b.active = n > 0;
        self.base.button(5).message = if all { "Select none".into() } else { "Select all".into() };
        self.base.button(5).active = !self.checked.is_empty();
        let recent = self.base.button(2);
        recent.active = !self.recent.is_empty();
    }

    fn import(&mut self) -> Action {
        let picked = self.picked_paths();
        if picked.is_empty() {
            return Action::None;
        }
        remember(&self.game_dir, &clean_path(&self.text));
        match &self.target {
            Target::Pending(list) => {
                add_to_pending(list, &picked);
                Action::Back
            }
            Target::World(dir) => {
                let (added, errors) = add_to_world(dir, &picked);
                if errors.is_empty() {
                    Action::Back
                } else {
                    self.message = format!("Added {added}. Not added: {}", errors.join("; "));
                    Action::None
                }
            }
        }
    }

    fn browse(&mut self) {
        if self.browsing.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let start = clean_path(&self.text);
        std::thread::spawn(move || {
            let mut d = rfd::FileDialog::new().set_title("Choose the folder with the content packs");
            if start.is_dir() {
                d = d.set_directory(&start);
            }
            let _ = tx.send(d.pick_folder());
        });
        self.browsing = Some(rx);
        self.message = "Choose a folder in the window that opened ...".into();
    }

    fn set_folder(&mut self, ctx: &Ctx, text: &str) {
        self.text = text.to_string();
        self.field.set_text(&ctx.font, text);
        self.rescan();
    }
}

fn clip(ctx: &mut Ctx, text: &str, width: i32) -> String {
    if ctx.font.width(text) <= width {
        return text.to_string();
    }
    let mut out = String::new();
    for c in text.chars() {
        let next = format!("{out}{c}...");
        if ctx.font.width(&next) > width {
            break;
        }
        out.push(c);
    }
    format!("{out}...")
}

impl Screen for ImportPacksScreen {
    fn repeat_events(&self) -> bool {
        true
    }

    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let w2 = width / 2;
        self.base.buttons.push(Button::sized(0, w2 + 85, 30, 70, 20, "Browse..."));
        self.base.buttons.push(Button::sized(1, w2 - 155, 54, 100, 20, "List packs"));
        self.base.buttons.push(Button::sized(2, w2 - 50, 54, 100, 20, "Recent folder"));
        self.base.buttons.push(Button::sized(5, w2 + 55, 54, 100, 20, "Select all"));
        self.base.buttons.push(Button::sized(3, w2 - 155, height - 28, 150, 20, "Import"));
        self.base.buttons.push(Button::sized(4, w2 + 5, height - 28, 150, 20, "Cancel"));
        self.field = TextField::new(w2 - 155, 30, 235, 20);
        self.field.set_max_length(260);
        self.field.set_focused(true);
        let text = self.text.clone();
        self.field.set_text(&ctx.font, &text);
        self.update_labels();
    }

    fn tick(&mut self, ctx: &mut Ctx) {
        self.field.tick();
        let done = self.browsing.as_ref().map(|rx| rx.try_recv());
        match done {
            Some(Ok(Some(path))) => {
                self.browsing = None;
                self.set_folder(ctx, &path.display().to_string());
            }
            Some(Ok(None)) | Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                self.browsing = None;
                self.message.clear();
            }
            _ => {}
        }
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let (w, h) = (self.base.width, self.base.height);
        render_background(ctx, w, h);
        gui::draw_centered_string(ctx, "Import Content Packs", w / 2, 6, 16777215);
        gui::draw_string(ctx, "Folder with content packs (.mcsp, .mcwg)", w / 2 - 155, 19, 10526880);
        self.field.render(ctx);
        let (x0, y0, rows) = (w / 2 - 155, 80, self.rows());
        gui::fill(&mut ctx.tess, x0, y0, x0 + 310, y0 + rows as i32 * ROW, 0x80000000u32 as i32);
        for r in 0..rows {
            let i = self.first + r;
            let Some(e) = self.scan.found.get(i) else { break };
            let y = y0 + r as i32 * ROW;
            // the checkbox
            gui::fill(&mut ctx.tess, x0 + 4, y + 4, x0 + 14, y + 14, 0xFFA0A0A0u32 as i32);
            gui::fill(&mut ctx.tess, x0 + 5, y + 5, x0 + 13, y + 13, 0xFF000000u32 as i32);
            if self.checked.get(i).copied().unwrap_or(false) {
                gui::fill(&mut ctx.tess, x0 + 6, y + 6, x0 + 12, y + 12, 0xFF55FF55u32 as i32);
            }
            let name = clip(ctx, &e.name, 285);
            gui::draw_string(ctx, &name, x0 + 20, y + 2, 16777215);
            let line = clip(ctx, &blurb(e), 285);
            gui::draw_string(ctx, &line, x0 + 20, y + 12, 8421504);
        }
        if self.scan.found.is_empty() {
            gui::draw_string(ctx, "No packs listed", x0 + 4, y0 + 4, 8421504);
        }
        let more_below = self.scan.found.len().saturating_sub(self.first + rows);
        if more_below > 0 || self.first > 0 {
            let hint = format!("{} more (Up / Down keys scroll)", more_below + self.first);
            gui::draw_centered_string(ctx, &hint, w / 2, y0 + rows as i32 * ROW + 2, 8421504);
        }
        if !self.message.is_empty() {
            let m = clip(ctx, &self.message.clone(), 310);
            gui::draw_centered_string(ctx, &m, w / 2, h - 42, 16777120);
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            match id {
                0 => self.browse(),
                1 => {
                    self.text = self.field.text();
                    self.rescan();
                }
                2 => {
                    if !self.recent.is_empty() {
                        let f = self.recent[self.recent_next % self.recent.len()].clone();
                        self.recent_next += 1;
                        self.set_folder(ctx, &f);
                    }
                }
                3 => return self.import(),
                4 => return Action::Back,
                5 => {
                    let all = !self.checked.is_empty() && self.checked.iter().all(|c| *c);
                    self.checked.iter_mut().for_each(|c| *c = !all);
                    self.update_labels();
                }
                _ => {}
            }
        }
        let (x0, y0) = (self.base.width / 2 - 155, 80);
        if mouse_x >= x0 && mouse_x < x0 + 310 && mouse_y >= y0 && mouse_y < y0 + self.rows() as i32 * ROW {
            let i = self.first + ((mouse_y - y0) / ROW) as usize;
            if let Some(c) = self.checked.get_mut(i) {
                *c = !*c;
                self.update_labels();
            }
        }
        self.field.mouse_clicked(ctx, mouse_x, mouse_y, button);
        Action::None
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, chr: char, key: i32) -> Action {
        match key {
            crate::keys::ESCAPE => return Action::Back,
            crate::keys::RETURN | crate::keys::NUMPADENTER => {
                self.text = self.field.text();
                self.rescan();
            }
            crate::keys::UP => self.first = self.first.saturating_sub(1),
            crate::keys::DOWN => {
                let last = self.scan.found.len().saturating_sub(self.rows());
                self.first = (self.first + 1).min(last);
            }
            _ => {
                self.field.key_pressed(ctx, chr, key);
                self.text = self.field.text();
            }
        }
        Action::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_content::{ContentPack, Meta};
    use std::collections::BTreeMap;

    fn pack_bytes(name: &str, description: &str) -> Vec<u8> {
        let meta = Meta { name: name.into(), author: "tester".into(), description: description.into(), version: "1".into(), ..Meta::default() };
        let mut extra = BTreeMap::new();
        extra.insert("entities/thing.json".to_string(), b"{\"base\":\"zombie\",\"scale\":1.1}".to_vec());
        ContentPack::build(&meta, "test", None, extra).expect("builds").to_bytes().expect("bytes")
    }

    fn write_packs(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for (name, desc) in [("Alpha Mobs", "Zombies that are a little bigger."), ("Bravo Mobs", ""), ("Charlie Mobs", "Third pack")] {
            let p = dir.join(format!("{}.mcsp", name.to_lowercase().replace(' ', "_")));
            std::fs::write(&p, pack_bytes(name, desc)).unwrap();
            out.push(p);
        }
        out
    }

    #[test]
    fn a_folder_lists_its_packs_with_name_and_description() {
        let tmp = tempfile::tempdir().unwrap();
        write_packs(tmp.path());
        std::fs::write(tmp.path().join("notes.txt"), "not a pack").unwrap();
        std::fs::write(tmp.path().join("broken.mcsp"), "not a zip").unwrap();
        let s = scan(tmp.path());
        assert!(s.problem.is_none());
        assert_eq!(s.found.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Alpha Mobs", "Bravo Mobs", "Charlie Mobs"]);
        assert_eq!(s.refused, 1, "the broken pack is counted, not listed");
        assert_eq!(blurb(&s.found[0]), "Zombies that are a little bigger.");
        assert!(!blurb(&s.found[1]).is_empty(), "a pack with no description shows what it holds");
    }

    #[test]
    fn a_bad_folder_gives_an_empty_list_and_a_message() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a-file.txt");
        std::fs::write(&file, "x").unwrap();
        for bad in [tmp.path().join("no-such-folder"), file, PathBuf::new(), PathBuf::from("\u{0}:<>|")] {
            let s = scan(&bad);
            assert!(s.found.is_empty(), "{bad:?}");
            assert!(s.problem.is_some(), "{bad:?}");
        }
        // an empty folder is fine and empty
        let s = scan(tmp.path().join("nothing").as_path());
        assert!(s.found.is_empty());
        let empty = tempfile::tempdir().unwrap();
        let s = scan(empty.path());
        assert!(s.found.is_empty() && s.problem.is_none() && s.refused == 0);
        assert_eq!(clean_path("  \"C:\\packs\\mine\"  "), PathBuf::from("C:\\packs\\mine"));
    }

    #[test]
    fn importing_two_of_three_packs_copies_exactly_those_into_the_new_world() {
        let src = tempfile::tempdir().unwrap();
        let found = scan(src.path());
        assert!(found.found.is_empty());
        write_packs(src.path());
        let s = scan(src.path());
        // the screen's checkboxes: Alpha and Charlie
        let picked: Vec<PathBuf> = [0usize, 2].iter().map(|i| s.found[*i].path.clone()).collect();
        let list: SharedPacks = Default::default();
        assert_eq!(add_to_pending(&list, &picked), 2);
        assert_eq!(add_to_pending(&list, &picked), 0, "a pack already picked is not added twice");
        // Create World copies the picked packs into the new world's pack folder
        let saves = tempfile::tempdir().unwrap();
        let world_dir = saves.path().join("New World");
        let notes = crate::content_screen::install_picked(&world_dir, &list.borrow());
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(notes.iter().all(|n| !n.contains("not added")), "{notes:?}");
        let content = mc_content::world::open(&world_dir).unwrap().expect("the content folder");
        let mut names: Vec<_> = content.packs.iter().map(|p| p.pack.manifest.name.clone()).collect();
        names.sort();
        assert_eq!(names, ["Alpha Mobs", "Charlie Mobs"], "exactly the checked packs, not Bravo");
        let files: Vec<_> = std::fs::read_dir(mc_content::world::packs_dir(&world_dir)).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(files.len(), 2, "{files:?}");
        // the source folder is untouched
        assert_eq!(scan(src.path()).found.len(), 3);
    }

    #[test]
    fn importing_into_an_existing_world_adds_the_packs_and_reports_a_bad_one() {
        let src = tempfile::tempdir().unwrap();
        let all = write_packs(src.path());
        let bad = src.path().join("bad.mcsp");
        std::fs::write(&bad, b"nope").unwrap();
        let saves = tempfile::tempdir().unwrap();
        let world_dir = saves.path().join("W");
        std::fs::create_dir_all(&world_dir).unwrap();
        let (added, errors) = add_to_world(&world_dir, &[all[1].clone(), bad]);
        assert_eq!(added, 1);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].starts_with("bad.mcsp"));
    }

    #[test]
    fn the_recent_folders_are_remembered_newest_first_once_and_capped() {
        let game = tempfile::tempdir().unwrap();
        assert!(load_recent(game.path()).is_empty(), "no file: no folders");
        remember(game.path(), Path::new("/a"));
        remember(game.path(), Path::new("/b"));
        remember(game.path(), Path::new("/a"));
        assert_eq!(load_recent(game.path()), ["/a", "/b"]);
        for i in 0..20 {
            remember(game.path(), Path::new(&format!("/f{i}")));
        }
        let r = load_recent(game.path());
        assert_eq!(r.len(), MAX_RECENT);
        assert_eq!(r[0], "/f19");
        remember(game.path(), Path::new(""));
        assert_eq!(load_recent(game.path()), r, "an empty folder is not remembered");
        // a game folder that does not exist: no crash
        remember(&game.path().join("missing"), Path::new("/x"));
    }
}
