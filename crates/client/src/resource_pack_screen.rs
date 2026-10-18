//! `ResourcePacksScreen` (Options > Resource Packs...): one scrolling list, "Default" first and then every pack of
//! `<game dir>/resourcepacks`, 36 pixels an entry (the pack's `pack.png` icon, its name, two lines of its description).
//! Clicking an entry selects it at once: `setSelectedPacks`, `reloadResources()`, `options.skin = <name>`, `options.save()`.
//! 1.6.4 selects one pack at a time (no stacking in the screen; two lists and the arrow buttons are 1.7's).
//! "Open resource pack folder" opens the folder with the operating system; "Done" goes back. The folder is scanned again
//! the first time the screen is drawn and every 20 ticks after.

use std::collections::HashMap;

use render_gl::{gl, Image, Texture};

use crate::gui::{self, Button};
use crate::resource_packs::ResourcePacks;
use crate::screen::{render_background, Action, Base, Screen};
use crate::widgets::ListWidget;
use crate::Ctx;

pub struct ResourcePacksScreen {
    base: Base,
    list: ListWidget,
    /// `cooldown`: starts at -1, so the first render scans the folder; `tick` counts it down.
    cooldown: i32,
    /// The icons as textures (`UnopenedPack.bindIcon`: made on first use), by the pack's key; the default pack's separately.
    icons: HashMap<String, Texture>,
    default_icon: Option<Texture>,
}

impl ResourcePacksScreen {
    pub fn new() -> Self {
        Self { base: Base::default(), list: ListWidget::new(0, 0, 0, 0, 36), cooldown: -1, icons: HashMap::new(), default_icon: None }
    }

    /// `ResourcePackList.entryClicked(index)`: the entry 0 (Default) clears the selection, another selects its pack; either way the
    /// resources are reloaded and `options.skin` is saved with the new name.
    pub fn entry_clicked(ctx: &mut Ctx, index: usize) {
        ctx.packs.set_selected(index.checked_sub(1));
        ctx.reload_resources();
        ctx.options.skin = ctx.packs.selected_name();
        ctx.options.save();
    }

    fn free_icons(&mut self) {
        for (_, t) in self.icons.drain() {
            t.delete();
        }
        if let Some(t) = self.default_icon.take() {
            t.delete();
        }
    }

    /// `ResourcePacks.getDirectory()` opened by the system's file browser: `open` on a Mac, `cmd.exe /C start` on Windows, else
    /// `Desktop.browse` (`xdg-open`). Nothing is checked after the process starts.
    fn open_folder(dir: &std::path::Path) {
        let path = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let path = path.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        let started = if cfg!(target_os = "macos") {
            std::process::Command::new("/usr/bin/open").arg(&path).spawn()
        } else if cfg!(windows) {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                std::process::Command::new("cmd.exe").raw_arg(format!("/C start \"Open file\" \"{path}\"")).spawn()
            }
            #[cfg(not(windows))]
            {
                Err(std::io::Error::other("not windows"))
            }
        } else {
            std::process::Command::new("xdg-open").arg(&path).spawn()
        };
        if let Err(e) = started {
            eprintln!("[client] could not open {path}: {e}");
        }
    }
}

/// The name an entry shows: one longer than 32 characters is cut there, trimmed, and gets "..." (`renderEntry`).
fn shown_name(name: &str) -> String {
    if name.chars().count() > 32 {
        let head: String = name.chars().take(32).collect();
        format!("{}...", java_trim(&head))
    } else {
        name.to_string()
    }
}

/// `String.trim()`: characters up to U+0020 go from both ends.
fn java_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c <= ' ')
}

/// One entry as `renderEntry` draws it.
struct Row {
    icon: Option<Texture>,
    name: String,
    lines: Vec<String>,
    /// The Default entry's description is one string, not wrapped.
    default_entry: bool,
}

fn upload_icon(img: &Image) -> Texture {
    Texture::upload(img)
}

impl Screen for ResourcePacksScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.base.buttons.push(Button::option(5, width / 2 - 154, height - 48, &ctx.lang.translate("resourcePack.openFolder")));
        self.base.buttons.push(Button::option(6, width / 2 + 4, height - 48, &ctx.lang.translate("gui.done")));
        self.list = ListWidget::new(width, height, 32, height - 55 + 4, 36);
        // `new ResourcePackList(resourcePacks)`: `resourcePacks.reload()`
        ctx.packs.reload();
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.cooldown -= 1;
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        // `resourcePacks.render()`: a click, then the list
        let size = 1 + ctx.packs.available().len();
        let content = size as i32 * 36;
        if let Some((index, _double)) = self.list.input(ctx, mouse_x, mouse_y, size, content) {
            Self::entry_clicked(ctx, index);
        }
        // the list may have changed in the reload above
        let packs: &ResourcePacks = &ctx.packs;
        let mut rows: Vec<Row> = Vec::new();
        let mut selected = None;
        let default_desc = packs.default_metadata.as_ref().map(|m| m.description.clone());
        let default_img = packs.default_icon.clone();
        let avail: Vec<(String, String, String, Option<Image>)> =
            packs.available().iter().map(|p| (p.key(), p.name(), p.description(), p.icon.clone())).collect();
        if packs.selected().is_empty() {
            selected = Some(0);
        }
        for i in 0..avail.len() {
            if packs.is_selected(i) {
                selected = Some(i + 1);
            }
        }
        // the Default entry: its icon and description are drawn only when the default pack's `pack` section reads
        let default_icon = match (&self.default_icon, &default_img) {
            (Some(t), _) => Some(*t),
            (None, Some(img)) => {
                let t = upload_icon(img);
                self.default_icon = Some(t);
                Some(t)
            }
            _ => None,
        };
        rows.push(Row { icon: default_icon, name: "Default".into(), lines: default_desc.into_iter().collect(), default_entry: true });
        for (key, name, desc, img) in avail {
            let icon = match self.icons.get(&key) {
                Some(t) => Some(*t),
                None => img.as_ref().map(|img| {
                    let t = upload_icon(img);
                    self.icons.insert(key.clone(), t);
                    t
                }),
            };
            let shown = shown_name(&name);
            let lines = ctx.font.split(&desc, 183).into_iter().take(2).collect();
            rows.push(Row { icon, name: shown, lines, default_entry: false });
        }
        self.list.draw(ctx, size, content, selected, &mut |ctx, i, x, y, height| {
            let Some(row) = rows.get(i) else { return };
            if row.default_entry && row.lines.is_empty() {
                // (`getMetadataSection` failed or the section is missing: the entry is left blank)
                return;
            }
            if let Some(t) = row.icon {
                t.bind();
            }
            unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
            let t = &mut ctx.tess;
            t.begin();
            t.color_rgb(16777215);
            t.vertex_uv(x as f64, (y + height) as f64, 0.0, 0.0, 1.0);
            t.vertex_uv((x + 32) as f64, (y + height) as f64, 0.0, 1.0, 1.0);
            t.vertex_uv((x + 32) as f64, y as f64, 0.0, 1.0, 0.0);
            t.vertex_uv(x as f64, y as f64, 0.0, 0.0, 0.0);
            t.end();
            gui::draw_string(ctx, &row.name, x + 32 + 2, y + 1, 16777215);
            if row.default_entry {
                gui::draw_string(ctx, &row.lines[0], x + 32 + 2, y + 12 + 10, 8421504);
            } else {
                for (n, line) in row.lines.iter().enumerate() {
                    gui::draw_string(ctx, line, x + 32 + 2, y + 12 + 10 * n as i32, 8421504);
                }
            }
        });
        // the folder is looked at again when the cooldown has run out
        if self.cooldown <= 0 {
            ctx.packs.reload();
            self.cooldown = 20;
        }
        gui::draw_centered_string(ctx, &ctx.lang.translate("resourcePack.title"), self.base.width / 2, 16, 16777215);
        gui::draw_centered_string(ctx, &ctx.lang.translate("resourcePack.folderInfo"), self.base.width / 2 - 77, self.base.height - 26, 8421504);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            match id {
                5 => Self::open_folder(ctx.packs.directory()),
                6 => return Action::Back,
                _ => {}
            }
        }
        Action::None
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
    }

    fn removed(&mut self) {
        self.free_icons();
    }

    fn script_screen(&mut self, ctx: &mut Ctx, what: &str) -> Option<Action> {
        // `--do screen:done`, `screen:select:N` (the click on entry N, 0 = Default)
        match what {
            "done" => Some(Action::Back),
            w if w.starts_with("select:") => {
                match w["select:".len()..].parse::<usize>() {
                    Ok(n) if n <= ctx.packs.available().len() => Self::entry_clicked(ctx, n),
                    _ => eprintln!("[client] screen:{what}: no such entry"),
                }
                Some(Action::None)
            }
            _ => {
                eprintln!("[client] screen:{what}: this screen has no such step");
                Some(Action::None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_is_cut_at_32_characters_trimmed_and_dotted() {
        // 32 characters stay whole, 33 are cut
        let n32 = "a".repeat(32);
        assert_eq!(shown_name(&n32), n32);
        assert_eq!(shown_name(&format!("{n32}b")), format!("{n32}..."));
        // the cut head is trimmed (`String.trim()`: spaces and control characters up to U+0020)
        let spaced = format!("{}   {}", "x".repeat(10), "y".repeat(30));
        assert_eq!(shown_name(&spaced), format!("{}   {}...", "x".repeat(10), "y".repeat(19)));
        let trailing = format!("{} {}", "z".repeat(31), "tail");
        assert_eq!(shown_name(&trailing), format!("{}...", "z".repeat(31)));
        // a short name with spaces is shown as it is
        assert_eq!(shown_name(" pad "), " pad ");
    }

    #[test]
    fn java_trim_takes_everything_up_to_a_space() {
        assert_eq!(java_trim("\t a b\u{1} "), "a b");
        assert_eq!(java_trim("\u{a0}x"), "\u{a0}x");
    }
}
