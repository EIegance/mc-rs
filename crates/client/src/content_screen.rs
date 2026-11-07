//! The "Content Packs" screen (ST-3): the packs of the library (`<game dir>/packs/`, and the old `worldgen-packs/`) on the left, the packs a world
//! uses on the right, in the order they apply. Reached from Create World (the picked packs are copied into the new world's `content/packs/` when
//! it is made) and from Edit World (the world's own `content/` folder is changed at once, a backup first). Removing a pack a world already uses is
//! allowed and safe (the world keeps what it built). Hard-coded English, like the other extension screens.

use crate::gui::{self, Button};
use crate::screen::{render_background, Action, Base, Screen};
use crate::Ctx;
use mc_content::library::{self, LibraryEntry};
use mc_content::world;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The packs picked on Create World (library files, in order), shared between the two screens.
pub type SharedPacks = Rc<RefCell<Vec<PathBuf>>>;

/// What the screen changes.
#[derive(Clone)]
pub enum Target {
    /// A world that does not exist yet: the picked library files.
    Pending(SharedPacks),
    /// A closed world folder: its `content/` folder, changed at once.
    World(PathBuf),
}

const ROW: i32 = 12;

struct Used {
    /// The file name (a world) or the library path text (pending): what Remove / Up / Down act on.
    key: String,
    title: String,
    detail: String,
}

pub struct ContentPacksScreen {
    base: Base,
    target: Target,
    game_dir: PathBuf,
    lib: Vec<LibraryEntry>,
    used: Vec<Used>,
    sel_lib: Option<usize>,
    sel_used: Option<usize>,
    message: String,
}

impl ContentPacksScreen {
    pub fn new(ctx: &Ctx, target: Target) -> Self {
        let mut s = Self { base: Base::default(), target, game_dir: ctx.game_dir.clone(), lib: Vec::new(), used: Vec::new(), sel_lib: None, sel_used: None, message: String::new() };
        s.refresh();
        s
    }

    fn refresh(&mut self) {
        let listing = library::list(&self.game_dir, 200);
        self.lib = listing.entries;
        self.used = match &self.target {
            Target::Pending(list) => list
                .borrow()
                .iter()
                .map(|p| {
                    let entry = self.lib.iter().find(|l| l.path == *p);
                    // (a pack imported from another folder is not in the library: read its name from the file)
                    let outside = if entry.is_none() { crate::content_import::describe_file(p) } else { None };
                    Used {
                        key: p.display().to_string(),
                        title: entry
                            .map(|l| l.name.clone())
                            .or_else(|| outside.as_ref().map(|o| o.0.clone()))
                            .unwrap_or_else(|| p.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned())),
                        detail: entry.map(|l| l.summary.describe()).or_else(|| outside.map(|o| o.1)).unwrap_or_default(),
                    }
                })
                .collect(),
            Target::World(dir) => match world::open(dir) {
                Ok(Some(c)) => c
                    .packs
                    .iter()
                    .map(|p| Used {
                        key: p.file.clone(),
                        title: if p.enabled { p.pack.manifest.name.clone() } else { format!("{} (off)", p.pack.manifest.name) },
                        detail: p.pack.summary().describe(),
                    })
                    .collect(),
                Ok(None) => Vec::new(),
                Err(e) => {
                    self.message = e;
                    Vec::new()
                }
            },
        };
        self.sel_lib = self.sel_lib.filter(|i| *i < self.lib.len());
        self.sel_used = self.sel_used.filter(|i| *i < self.used.len());
    }

    fn add(&mut self) {
        let Some(entry) = self.sel_lib.and_then(|i| self.lib.get(i)) else { return };
        match &self.target {
            Target::Pending(list) => {
                let dup = list.borrow().iter().any(|p| self.lib.iter().any(|l| l.path == *p && l.id == entry.id));
                if dup {
                    self.message = format!("{} is already in the list.", entry.name);
                } else {
                    list.borrow_mut().push(entry.path.clone());
                    self.message = format!("Added {}.", entry.name);
                }
            }
            Target::World(dir) => {
                self.message = match std::fs::read(&entry.path).map_err(|e| e.to_string()).and_then(|b| world::add_pack(dir, &b)) {
                    Ok(r) => {
                        let mut text = format!("{} {} ({}). Backup kept.", if r.replaced { "Updated" } else { "Added" }, r.name, r.summary.describe());
                        if r.summary.worldgen && !dir.join("worldgen").is_dir() {
                            text.push_str(" Its world gen turns on when you open the world (a backup of the world is made first).");
                        }
                        text
                    }
                    Err(e) => format!("Not added: {e}"),
                };
            }
        }
        self.refresh();
        self.sel_used = self.used.len().checked_sub(1);
    }

    fn remove(&mut self) {
        let Some(i) = self.sel_used else { return };
        match &self.target {
            Target::Pending(list) => {
                if i < list.borrow().len() {
                    list.borrow_mut().remove(i);
                }
            }
            Target::World(dir) => {
                let file = self.used[i].key.clone();
                self.message = match world::remove_pack(dir, &file) {
                    Ok(_) => "Removed. The world keeps what it built; a backup was made.".to_string(),
                    Err(e) => format!("Not removed: {e}"),
                };
            }
        }
        self.sel_used = None;
        self.refresh();
    }

    fn move_selected(&mut self, delta: i32) {
        let Some(i) = self.sel_used else { return };
        let to = i as i32 + delta;
        if to < 0 || to as usize >= self.used.len() {
            return;
        }
        match &self.target {
            Target::Pending(list) => list.borrow_mut().swap(i, to as usize),
            Target::World(dir) => {
                if let Err(e) = world::move_pack(dir, &self.used[i].key, delta) {
                    self.message = format!("Not moved: {e}");
                    return;
                }
            }
        }
        self.sel_used = Some(to as usize);
        self.refresh();
    }

    fn list_geometry(&self) -> (i32, i32, i32) {
        let rows = ((self.base.height - 100 - 50) / ROW).max(3);
        (self.base.width / 2 - 155, 40, rows)
    }

    fn row_at(&self, mx: i32, my: i32, right: bool) -> Option<usize> {
        let (x0, y0, rows) = self.list_geometry();
        let x = if right { self.base.width / 2 + 5 } else { x0 };
        if mx < x || mx >= x + 150 || my < y0 || my >= y0 + rows * ROW {
            return None;
        }
        let first = scroll_for(if right { self.sel_used } else { self.sel_lib }, rows as usize);
        Some(first + ((my - y0) / ROW) as usize)
    }
}

fn scroll_for(sel: Option<usize>, rows: usize) -> usize {
    sel.map_or(0, |s| (s + 1).saturating_sub(rows))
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

impl Screen for ContentPacksScreen {
    fn init(&mut self, _ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let (w2, y) = (width / 2, height - 52);
        let b = |id, x, w, label: &str| Button::sized(id, x, y, w, 20, label);
        self.base.buttons.push(b(0, w2 - 155, 73, "Add >"));
        self.base.buttons.push(b(1, w2 - 78, 73, "< Remove"));
        self.base.buttons.push(b(2, w2 + 5, 73, "Up"));
        self.base.buttons.push(b(3, w2 + 82, 73, "Down"));
        // (NEWWORLD-DEEP-TALL: the packs of any folder, listed with checkboxes)
        self.base.buttons.push(Button::sized(5, w2 - 155, height - 28, 150, 20, "Import from folder..."));
        self.base.buttons.push(Button::sized(4, w2 + 5, height - 28, 150, 20, "Done"));
        self.refresh();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let (w, h) = (self.base.width, self.base.height);
        render_background(ctx, w, h);
        gui::draw_centered_string(ctx, "Content Packs", w / 2, 12, 16777215);
        let (x0, y0, rows) = self.list_geometry();
        let right_x = w / 2 + 5;
        gui::draw_string(ctx, "Library", x0, y0 - 11, 10526880);
        gui::draw_string(ctx, "In this world (applied in order)", right_x, y0 - 11, 10526880);
        for (right, x) in [(false, x0), (true, right_x)] {
            gui::fill(&mut ctx.tess, x, y0, x + 150, y0 + rows * ROW, 0x80000000u32 as i32);
            let sel = if right { self.sel_used } else { self.sel_lib };
            let first = scroll_for(sel, rows as usize);
            let count = if right { self.used.len() } else { self.lib.len() };
            for r in 0..rows as usize {
                let i = first + r;
                if i >= count {
                    break;
                }
                let y = y0 + r as i32 * ROW;
                if sel == Some(i) {
                    gui::fill(&mut ctx.tess, x, y, x + 150, y + ROW, 0x80FFFFFFu32 as i32);
                }
                let title = if right { self.used[i].title.clone() } else { self.lib[i].name.clone() };
                let title = clip(ctx, &title, 144);
                gui::draw_string(ctx, &title, x + 3, y + 2, 16777215);
            }
            if count == 0 {
                let hint = if right { "Nothing yet" } else { "No packs in the packs folder" };
                gui::draw_string(ctx, hint, x + 3, y0 + 2, 8421504);
            }
        }
        // the detail of the picked pack
        let detail = match (self.sel_used, self.sel_lib) {
            (Some(i), _) => self.used.get(i).map(|u| format!("{}: {}", u.title, if u.detail.is_empty() { "-".to_string() } else { u.detail.clone() })),
            (None, Some(i)) => self.lib.get(i).map(|l| format!("{} {} by {}: {}", l.name, l.version, if l.author.is_empty() { "unknown" } else { &l.author }, l.summary.describe())),
            _ => None,
        };
        let dy = y0 + rows * ROW + 4;
        if let Some(d) = detail {
            let d = clip(ctx, &d, 310);
            gui::draw_centered_string(ctx, &d, w / 2, dy, 16777215);
        }
        if !self.message.is_empty() {
            let m = clip(ctx, &self.message.clone(), 310);
            gui::draw_centered_string(ctx, &m, w / 2, dy + 11, 16777120);
        }
        let _ = (mouse_x, mouse_y);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            match id {
                0 => self.add(),
                1 => self.remove(),
                2 => self.move_selected(-1),
                3 => self.move_selected(1),
                4 => return Action::Back,
                5 => return Action::Open(Box::new(crate::content_import::ImportPacksScreen::new(ctx, self.target.clone()))),
                _ => {}
            }
        }
        if let Some(i) = self.row_at(mouse_x, mouse_y, false).filter(|i| *i < self.lib.len()) {
            self.sel_lib = Some(i);
            self.sel_used = None;
        } else if let Some(i) = self.row_at(mouse_x, mouse_y, true).filter(|i| *i < self.used.len()) {
            self.sel_used = Some(i);
            self.sel_lib = None;
        }
        Action::None
    }
}

/// Copy the picked library packs into a new world's content folder (before its first chunk): the lines for the log; a pack that does not copy is
/// reported, not fatal.
pub fn install_picked(world_dir: &Path, picked: &[PathBuf]) -> Vec<String> {
    let mut notes = Vec::new();
    for p in picked {
        match std::fs::read(p).map_err(|e| e.to_string()).and_then(|b| world::add_pack(world_dir, &b)) {
            Ok(r) => notes.push(format!("content pack {} ({})", r.name, r.summary.describe())),
            Err(e) => notes.push(format!("content pack {} was not added: {e}", p.display())),
        }
    }
    notes
}
