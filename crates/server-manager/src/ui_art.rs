//! ART-MANAGE M4: the "Uploads" page of the Players tab (`docs/extensions/custom-art/MANAGE-PLAN.md` section 2): who uploaded what to the world's Custom Art
//! store, the limits and bans per player, what removed art shows instead, the server-wide fallbacks. The data and the rules are `art_data`. While the server
//! runs, every action is an `art ...` console command (the server owns its files) and `art list` is asked again; the page reads the files every two seconds
//! and the server's `[art]` lines for the limits it really applies. While it is stopped the Manager edits the files itself.

use crate::art_audio;
use crate::art_data::{self, ArtLine, DiscFb, File, Kind, Limit, Op, PaintingFb, State as FileState, Store, Used, RECORDS};
use crate::console::Console;
use crate::lists::ListKind;
use crate::profiles::human;
use crate::ui_misc::Action;
use crate::view::ProfileView;
use eframe::egui::{self, Color32, RichText};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

const WARN: Color32 = Color32::from_rgb(230, 180, 60);
const GOOD: Color32 = Color32::from_rgb(110, 200, 110);
/// The longest side of a thumbnail texture (pixels); a bigger picture is shrunk with nearest sampling.
const THUMB_PX: usize = 96;

/// One line of the players table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerRow {
    pub name: String,
    pub paintings: Used<u32>,
    pub painting_bytes: Used<u64>,
    pub discs: Used<u32>,
    pub disc_bytes: Used<u64>,
    pub uploads_on: bool,
    /// The player has an override in `players.json`.
    pub custom: bool,
}

/// The rows of the table: from the files and the properties (the limits the server would apply), then the server's own answer on top while it runs.
pub fn player_rows(store: &Store, defaults: &art_data::Defaults, ops: &[String], live: &[ArtLine]) -> Vec<PlayerRow> {
    let mut rows: Vec<PlayerRow> = store
        .names()
        .values()
        .map(|name| {
            let u = store.usage(name);
            let entry = store.player(name);
            let (lp, ld) = defaults.limits(entry, ops.iter().any(|o| o.eq_ignore_ascii_case(name)));
            PlayerRow {
                name: name.clone(),
                paintings: Used { used: u.paintings, limit: lp.count },
                painting_bytes: Used { used: u.painting_bytes, limit: lp.bytes },
                discs: Used { used: u.discs, limit: ld.count },
                disc_bytes: Used { used: u.disc_bytes, limit: ld.bytes },
                uploads_on: !entry.is_some_and(|e| e.uploads_off),
                custom: entry.is_some_and(|e| e.paintings.is_some() || e.discs.is_some()),
            }
        })
        .collect();
    for l in live {
        if let ArtLine::Player { name, paintings, painting_bytes, discs, disc_bytes, uploads_on } = l {
            let custom = store.player(name).is_some_and(|e| e.paintings.is_some() || e.discs.is_some());
            let row = PlayerRow { name: name.clone(), paintings: *paintings, painting_bytes: *painting_bytes, discs: *discs, disc_bytes: *disc_bytes, uploads_on: *uploads_on, custom };
            match rows.iter_mut().find(|r| r.name.eq_ignore_ascii_case(name)) {
                Some(r) => *r = row,
                None => rows.push(row),
            }
        }
    }
    rows.sort_by_key(|r| r.name.to_ascii_lowercase());
    rows
}

/// Sorts `lines` (console lines since the last look) into the state: `[art] player` lines wait for the `total` line that ends an `art list`.
fn digest(lines: &[String], st: &mut State) {
    for text in lines {
        match art_data::parse_line(text) {
            Some(l @ ArtLine::Player { .. }) => st.pending.push(l),
            Some(ArtLine::Total { bytes, cap, trash_files, trash_bytes, .. }) => {
                st.live_players = std::mem::take(&mut st.pending);
                st.live_total = Some((bytes, cap, trash_files, trash_bytes));
            }
            Some(ArtLine::Saved) => st.stale = true,
            Some(ArtLine::Reloaded) => st.status = Some("The server applied the settings.".into()),
            Some(ArtLine::Done(t)) => st.status = Some(t),
            Some(ArtLine::Scan { phase, note }) => {
                st.scanning = matches!(phase.as_str(), "started" | "progress");
                st.scan_note = Some(note);
                if !st.scanning {
                    st.stale = true;
                }
            }
            Some(ArtLine::Fallback { .. }) | Some(ArtLine::File(_)) | None => {}
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
struct LimitEdit {
    custom: bool,
    count_unl: bool,
    count: u32,
    mb_unl: bool,
    mb: u64,
}

impl LimitEdit {
    fn from(entry: Option<Limit>, default: Limit) -> LimitEdit {
        let l = entry.unwrap_or(default);
        LimitEdit { custom: entry.is_some(), count_unl: l.count.is_none(), count: l.count.unwrap_or(100), mb_unl: l.bytes.is_none(), mb: l.bytes.map_or(64, |b| b >> 20) }
    }
    fn limit(&self) -> Option<Limit> {
        self.custom.then(|| Limit { count: (!self.count_unl).then_some(self.count), bytes: (!self.mb_unl).then_some(self.mb << 20) })
    }
}

/// The preview player's state.
#[derive(Default)]
struct Audio {
    /// The hash that is playing (or being prepared).
    playing: Option<String>,
    loading: Option<Receiver<Result<PathBuf, String>>>,
    error: Option<String>,
}

#[derive(Default)]
pub struct State {
    /// The folder the store was read for.
    dir: Option<PathBuf>,
    store: Option<Store>,
    error: Option<String>,
    sig: Vec<(u128, u64)>,
    checked: Option<f64>,
    stale: bool,
    // what the server said
    asked: bool,
    seen: u64,
    pending: Vec<ArtLine>,
    live_players: Vec<ArtLine>,
    /// `(bytes, cap, trash files, trash bytes)` of the last `art list`.
    live_total: Option<(u64, Option<u64>, u32, u64)>,
    status: Option<String>,
    // the page
    selected: Option<String>,
    filter: String,
    open_name: String,
    edit_for: Option<String>,
    edit: [LimitEdit; 2],
    instead_for: Option<String>,
    instead_pick: Option<String>,
    pick_image: bool,
    pick_sound: bool,
    confirm_empty: bool,
    /// ART-MANAGE M5: a scan is running on the server (its `[art] scan` lines), the last line of it, and the prune panel.
    scanning: bool,
    scan_note: Option<String>,
    prune_open: bool,
    /// Days of the prune panel (0 = not set yet: the default).
    prune_days: u32,
    thumbs: HashMap<(String, bool), Option<egui::TextureHandle>>,
    audio: Audio,
}

impl State {
    /// Opens a player's detail (the screenshot hook).
    pub fn select(&mut self, name: &str) {
        self.selected = Some(name.to_string());
    }

    fn reload(&mut self, dir: &std::path::Path) {
        match Store::load(dir) {
            Ok(s) => {
                self.store = Some(s);
                self.error = None;
            }
            Err(e) => {
                self.store = None;
                self.error = Some(e);
            }
        }
        self.sig = Store::signature(dir);
        self.stale = false;
        self.edit_for = None;
    }

    /// Reads the folder again when it changed (or was never read). Cheap enough to call every frame: it looks at the files every two seconds.
    fn refresh(&mut self, dir: &std::path::Path, now: f64) {
        let other = self.dir.as_deref() != Some(dir);
        if other {
            let selected = self.selected.take();
            *self = State { dir: Some(dir.to_path_buf()), selected, ..State::default() };
            self.reload(dir);
            self.checked = Some(now);
            return;
        }
        if self.checked.is_some_and(|t| now - t < 2.0) && !self.stale {
            return;
        }
        self.checked = Some(now);
        if self.stale || Store::signature(dir) != self.sig {
            self.reload(dir);
        }
    }

    fn feed(&mut self, console: &Arc<Mutex<Console>>) {
        let lines: Vec<String> = {
            let c = console.lock().unwrap();
            if c.total < self.seen {
                self.seen = 0;
            }
            let new = (c.total - self.seen) as usize;
            self.seen = c.total;
            c.lines.iter().skip(c.lines.len().saturating_sub(new)).filter(|l| l.text.contains("[art] ")).map(|l| l.text.clone()).collect()
        };
        digest(&lines, self);
    }

    /// The thumbnail of a file (cached; `None` when the picture cannot be read).
    fn thumb(&mut self, ctx: &egui::Context, store: &Store, f: &File) -> Option<egui::TextureHandle> {
        let key = (f.hash.clone(), f.state == FileState::Removed);
        self.thumbs
            .entry(key)
            .or_insert_with(|| {
                let bytes = std::fs::read(store.blob_path(f)).ok().filter(|b| b.len() <= 4 << 20)?;
                let img = decode_png(&bytes)?;
                Some(ctx.load_texture(format!("art-{}", f.hash), img, egui::TextureOptions::NEAREST))
            })
            .clone()
    }
}

/// A PNG as an egui image, shrunk (nearest) so that its longest side is at most [`THUMB_PX`].
pub fn decode_png(bytes: &[u8]) -> Option<egui::ColorImage> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = dec.read_info().ok()?;
    let (w, h) = (r.info().width as usize, r.info().height as usize);
    if w == 0 || h == 0 || w * h > 16_000_000 {
        return None;
    }
    let line_size = r.output_line_size(w as u32)?;
    let mut buf = vec![0u8; line_size.checked_mul(h)?];
    let info = r.next_frame(&mut buf).ok()?;
    let rgba = |x: usize, y: usize| -> [u8; 4] {
        let line = &buf[y * line_size..];
        match info.color_type {
            png::ColorType::Rgba => [line[x * 4], line[x * 4 + 1], line[x * 4 + 2], line[x * 4 + 3]],
            png::ColorType::Rgb => [line[x * 3], line[x * 3 + 1], line[x * 3 + 2], 255],
            png::ColorType::GrayscaleAlpha => [line[x * 2], line[x * 2], line[x * 2], line[x * 2 + 1]],
            _ => [line[x], line[x], line[x], 255],
        }
    };
    let scale = w.max(h).div_ceil(THUMB_PX).max(1);
    let (tw, th) = ((w / scale).max(1), (h / scale).max(1));
    let mut out = Vec::with_capacity(tw * th * 4);
    for y in 0..th {
        for x in 0..tw {
            out.extend_from_slice(&rgba((x * scale).min(w - 1), (y * scale).min(h - 1)));
        }
    }
    Some(egui::ColorImage::from_rgba_unmultiplied([tw, th], &out))
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn limit_text(v: &Used<u32>) -> String {
    match v.limit {
        Some(l) => format!("{} / {l}", v.used),
        None => format!("{} / no limit", v.used),
    }
}

fn mb_text(v: &Used<u64>) -> String {
    match v.limit {
        Some(l) => format!("{} / {} MB", human(v.used), l >> 20),
        None => format!("{} / no limit", human(v.used)),
    }
}

fn painting_label(f: &Option<PaintingFb>, store: &Store) -> String {
    match f {
        None => "Server setting (ca-fallback-painting)".into(),
        Some(PaintingFb::Canvas) => "Blank canvas".into(),
        Some(PaintingFb::Placeholder) => "Placeholder with a ? mark".into(),
        Some(PaintingFb::Vanilla) => "A vanilla painting of the same size".into(),
        Some(PaintingFb::Image(h)) => format!("Picture: {}", store.file(h).map_or_else(|| format!("{} (not stored)", &h[..8]), |f| format!("{} ({})", f.title, &h[..8]))),
    }
}

fn disc_label(f: &Option<DiscFb>, store: &Store) -> String {
    match f {
        None => "Server setting (ca-fallback-disc)".into(),
        Some(DiscFb::Silent) => "Silence, keeping the name".into(),
        Some(DiscFb::Record(r)) => format!("Vanilla record: {r}"),
        Some(DiscFb::Sound(h)) => format!("Sound: {}", store.file(h).map_or_else(|| format!("{} (not stored)", &h[..8]), |f| format!("{} ({})", f.title, &h[..8]))),
    }
}

/// The Uploads page. `online` are the players the console roster shows; `console` is the running server's console (`None` while it is stopped).
pub fn uploads_page(ui: &mut egui::Ui, view: &mut ProfileView, console: Option<Arc<Mutex<Console>>>, online: &[String], now: f64) -> Vec<Action> {
    let mut actions = Vec::new();
    let running = console.is_some();
    let dir = view.dir.join(view.level_name()).join("custom_art");
    let defaults = art_data::Defaults::from_props(&view.props);
    let enabled = view.props.get("ca-enabled").is_none_or(|v| !v.trim().eq_ignore_ascii_case("false"));
    let ops: Vec<String> = view.lists.iter().find(|(k, _)| *k == ListKind::Ops).map(|(_, e)| e.iter().map(|e| e.name.clone()).collect()).unwrap_or_default();
    let props_dirty = view.props_dirty();
    let mut st = std::mem::take(&mut view.art);
    st.refresh(&dir, now);
    match &console {
        Some(c) => {
            st.feed(c);
            if !st.asked {
                st.asked = true;
                if enabled {
                    actions.push(Action::Send("art list".into()));
                }
            }
        }
        None => {
            st.asked = false;
            st.scanning = false;
            st.live_players.clear();
            st.pending.clear();
            st.live_total = None;
        }
    }
    let mut ops_to_do: Vec<Op> = Vec::new();
    let mut goto_props = false;
    let mut reload_cmd = false;
    let mut scan_now = false;
    let mut refresh = false;
    let ctx = ui.ctx().clone();

    // the preview: a prepared file starts playing
    if let Some(rx) = &st.audio.loading {
        match rx.try_recv() {
            Ok(Ok(path)) => {
                st.audio.loading = None;
                if let Err(e) = art_audio::play(&path) {
                    st.audio.error = Some(e);
                    st.audio.playing = None;
                }
            }
            Ok(Err(e)) => {
                st.audio.loading = None;
                st.audio.error = Some(e);
                st.audio.playing = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(200)),
            Err(_) => st.audio.loading = None,
        }
    }

    let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
    // (screenshots: MC_MANAGER_SCROLL=600 shows the page from that offset down)
    if let Some(y) = std::env::var("MC_MANAGER_SCROLL").ok().and_then(|v| v.parse::<f32>().ok()) {
        area = area.vertical_scroll_offset(y);
    }
    area.show(ui, |ui| {
        ui.heading("Uploads");
        ui.weak(if running {
            "The server is running: changes are sent to it as art commands and it saves its files."
        } else {
            "The server is stopped: changes are written to the world's custom_art files, and the server reads them at its start."
        });
        if !enabled {
            ui.colored_label(WARN, "Custom Art is switched off (ca-enabled=false): the files below are not used until it is on.");
        }
        ui.horizontal(|ui| {
            if ui.button("Refresh").clicked() {
                refresh = true;
            }
            if ui.button("Limit settings...").on_hover_text("Opens the Properties tab on the ca-* rows: limits per player, store cap, trash days, fallbacks.").clicked() {
                goto_props = true;
            }
            if ui.add_enabled(running && !props_dirty, egui::Button::new("Apply settings now")).on_hover_text("Sends art reload: the server reads the ca-* rows of the saved server.properties and players.json again.").clicked() {
                reload_cmd = true;
            }
        });
        if let Some(s) = &st.status {
            ui.label(RichText::new(s).color(GOOD));
        }
        if let Some(e) = &st.error {
            ui.colored_label(Color32::LIGHT_RED, e);
            ui.weak("The files are left as they are: nothing can be edited here until that is fixed.");
            return;
        }
        let Some(store) = st.store.take() else { return };

        // ---------------------------------------------------------------- the store
        ui.add_space(6.0);
        ui.group(|ui| {
            ui.strong("Art store");
            let (bytes, cap, tf, tb) = match (running, st.live_total) {
                (true, Some((b, c, tf, tb))) => (b, c, tf as usize, tb),
                _ => {
                    let (tf, tb) = store.trash_stats();
                    (store.total_bytes(), Some(defaults.total_bytes), tf, tb)
                }
            };
            let frac = cap.map_or(0.0, |c| (bytes as f32 / c.max(1) as f32).min(1.0));
            ui.add(egui::ProgressBar::new(frac).desired_width(320.0).text(match cap {
                Some(c) => format!("{} of {} ({} files)", human(bytes), human(c), store.live_count()),
                None => format!("{} ({} files)", human(bytes), store.live_count()),
            }));
            ui.horizontal(|ui| {
                ui.label(format!("Trash: {tf} files, {} (kept {} days, then purged).", human(tb), defaults.trash_days));
                if ui.add_enabled(tf > 0, egui::Button::new("Empty trash...")).clicked() {
                    st.confirm_empty = true;
                }
            });
            if st.confirm_empty {
                ui.horizontal(|ui| {
                    ui.colored_label(WARN, "Delete the trashed files for good? Art that shows them will then keep showing its fallback.");
                    if ui.button("Empty trash").clicked() {
                        ops_to_do.push(Op::PurgeAll);
                        st.confirm_empty = false;
                    }
                    if ui.button("Cancel").clicked() {
                        st.confirm_empty = false;
                    }
                });
            }
            uses_box(ui, &mut st, &store, running, &mut scan_now, &mut ops_to_do);
            ui.weak(format!(
                "Defaults per player: paintings {} / {} MB, discs {} / {} MB; operators {}. Change them in the ca-* rows of the Properties tab.",
                defaults.max_paintings,
                defaults.painting_bytes >> 20,
                defaults.max_discs,
                defaults.disc_bytes >> 20,
                if defaults.ops_unlimited { "have no limit" } else { "have the same limits" }
            ));
        });

        // ---------------------------------------------------------------- the players
        ui.add_space(6.0);
        ui.heading("Players");
        let live: Vec<ArtLine> = if running { st.live_players.clone() } else { Vec::new() };
        let rows = player_rows(&store, &defaults, &ops, &live);
        ui.horizontal(|ui| {
            ui.label("Find:");
            ui.add(egui::TextEdit::singleline(&mut st.filter).desired_width(140.0));
            ui.label("Player:");
            let r = ui.add(egui::TextEdit::singleline(&mut st.open_name).hint_text("a name, for a limit or a ban").desired_width(170.0));
            let name = st.open_name.trim().to_string();
            if (ui.add_enabled(art_data::valid_name(&name), egui::Button::new("Open")).clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && art_data::valid_name(&name))) && art_data::valid_name(&name) {
                st.selected = Some(rows.iter().find(|p| p.name.eq_ignore_ascii_case(&name)).map_or(name, |p| p.name.clone()));
                st.open_name.clear();
            }
        });
        if rows.is_empty() {
            ui.weak("Nobody has uploaded anything to this world yet.");
        }
        let filter = st.filter.trim().to_ascii_lowercase();
        egui::Grid::new("art-players").num_columns(6).spacing([14.0, 4.0]).striped(true).show(ui, |ui| {
            for h in ["Player", "Paintings", "Painting space", "Discs", "Disc space", "Uploads"] {
                ui.strong(h);
            }
            ui.end_row();
            for p in rows.iter().filter(|p| filter.is_empty() || p.name.to_ascii_lowercase().contains(&filter)) {
                let on = online.iter().any(|o| o.eq_ignore_ascii_case(&p.name));
                let label = if on { format!("{} (online)", p.name) } else { p.name.clone() };
                if ui.selectable_label(st.selected.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(&p.name)), label).clicked() {
                    st.selected = Some(p.name.clone());
                }
                ui.label(limit_text(&p.paintings));
                ui.label(mb_text(&p.painting_bytes));
                ui.label(limit_text(&p.discs));
                ui.label(mb_text(&p.disc_bytes));
                ui.horizontal(|ui| {
                    if p.uploads_on {
                        ui.label("on");
                    } else {
                        ui.label(RichText::new("off").color(Color32::LIGHT_RED));
                    }
                    if p.custom {
                        ui.weak("own limits");
                    }
                });
                ui.end_row();
            }
        });

        // ---------------------------------------------------------------- one player
        if let Some(name) = st.selected.clone() {
            ui.add_space(8.0);
            ui.group(|ui| {
                player_detail(ui, &ctx, &mut st, &store, &defaults, &ops, &rows, &name, now_secs(), &mut ops_to_do);
            });
        }

        // ---------------------------------------------------------------- the fallbacks
        ui.add_space(8.0);
        ui.group(|ui| {
            fallbacks_box(ui, &mut st, &store, &mut ops_to_do);
        });
        st.store = Some(store);
    });

    // ------------------------------------------------------------------ what was asked
    if goto_props {
        view.props_search = "ca-".to_string();
        actions.push(Action::OpenProperties);
    }
    if reload_cmd {
        actions.push(Action::Send("art reload".into()));
        actions.push(Action::Send("art list".into()));
    }
    if scan_now {
        if running {
            st.scanning = true;
            st.scan_note = Some("Scan asked: the server reads its loaded chunks a few at a time and the files on another thread.".into());
            actions.push(Action::Send("art scan".into()));
        } else {
            st.scan_note = Some("Scanning the world folder (the server is stopped)...".into());
            actions.push(Action::ArtScan(view.level_name().to_string()));
        }
    }
    if refresh {
        st.stale = true;
        st.thumbs.clear();
        if running && enabled {
            actions.push(Action::Send("art list".into()));
        }
    }
    for op in ops_to_do {
        if running {
            st.status = Some(format!("Sent: {}", op.command()));
            actions.push(Action::Send(op.command()));
            actions.push(Action::Send("art list".into()));
            st.stale = true;
        } else {
            // (the store is loaded: it was taken out for the page and put back)
            let mut store = st.store.take().unwrap_or_else(|| Store { dir: dir.clone(), ..Store::default() });
            match op.apply(&mut store, now_secs()) {
                Ok(msg) => st.status = Some(msg),
                Err(e) => st.status = Some(format!("Not done: {e}")),
            }
            st.store = Some(store);
            st.stale = true;
        }
    }
    view.art = st;
    actions
}

#[allow(clippy::too_many_arguments)]
fn player_detail(ui: &mut egui::Ui, ctx: &egui::Context, st: &mut State, store: &Store, defaults: &art_data::Defaults, ops: &[String], rows: &[PlayerRow], name: &str, now: u64, todo: &mut Vec<Op>) {
    let entry = store.player(name);
    let op = ops.iter().any(|o| o.eq_ignore_ascii_case(name));
    ui.horizontal(|ui| {
        ui.heading(name);
        if ui.small_button("Close").clicked() {
            st.selected = None;
        }
    });
    let Some(row) = rows.iter().find(|r| r.name.eq_ignore_ascii_case(name)) else {
        ui.weak("Not in the list.");
        return;
    };
    // the limits
    if st.edit_for.as_deref() != Some(name) {
        let (dp, dd) = (Limit { count: Some(defaults.max_paintings), bytes: Some(defaults.painting_bytes) }, Limit { count: Some(defaults.max_discs), bytes: Some(defaults.disc_bytes) });
        st.edit = [LimitEdit::from(entry.and_then(|e| e.paintings), dp), LimitEdit::from(entry.and_then(|e| e.discs), dd)];
        st.edit_for = Some(name.to_string());
    }
    if op && defaults.ops_unlimited {
        ui.weak("An operator has no limits (ca-ops-unlimited); the numbers below apply if that is switched off.");
    }
    for (i, kind) in [Kind::Painting, Kind::Disc].into_iter().enumerate() {
        let current = entry.and_then(|e| e.limit(kind));
        ui.horizontal(|ui| {
            ui.label(RichText::new(if kind == Kind::Painting { "Paintings:" } else { "Discs:" }).strong());
            let e = &mut st.edit[i];
            ui.checkbox(&mut e.custom, "Own limit");
            if e.custom {
                ui.add_enabled(!e.count_unl, egui::DragValue::new(&mut e.count).range(0..=100_000).suffix(" files"));
                ui.checkbox(&mut e.count_unl, "any number");
                ui.add_enabled(!e.mb_unl, egui::DragValue::new(&mut e.mb).range(0..=1_000_000).suffix(" MB"));
                ui.checkbox(&mut e.mb_unl, "any size");
            } else {
                ui.weak("the server default");
            }
            if ui.add_enabled(e.limit() != current, egui::Button::new("Apply")).clicked() {
                todo.push(Op::SetLimit { player: name.to_string(), kind, limit: e.limit() });
            }
        });
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new("May upload:").strong());
        if row.uploads_on {
            ui.label("yes");
            if ui.button("Ban uploads").clicked() {
                todo.push(Op::Ban { player: name.to_string(), off: true });
            }
        } else {
            ui.colored_label(Color32::LIGHT_RED, "no");
            if ui.button("Allow uploads").clicked() {
                todo.push(Op::Ban { player: name.to_string(), off: false });
            }
        }
    });

    // the uploads
    ui.add_space(6.0);
    let files = store.files_of(name);
    ui.strong(format!("Uploads ({})", files.len()));
    if files.is_empty() {
        ui.weak("This player has no files.");
    }
    if let Some(e) = &st.audio.error {
        ui.colored_label(Color32::LIGHT_RED, e);
    }
    egui::Grid::new("art-files").num_columns(7).spacing([12.0, 6.0]).striped(true).show(ui, |ui| {
        for f in &files {
            file_row(ui, ctx, st, store, f, name, defaults, now, todo);
            ui.end_row();
        }
    });
    // "Show instead" for one file
    if let Some(h) = st.instead_for.clone() {
        if let Some(f) = store.file(&h) {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(format!("Show instead of '{}':", f.title));
                let cands = store.stand_ins(f);
                let current = st.instead_pick.clone().or_else(|| f.instead.clone());
                let text = match &current {
                    None => "The fallback".to_string(),
                    Some(c) => store.file(c).map_or_else(|| format!("{} (not stored)", &c[..8]), |x| format!("{} ({})", x.title, &c[..8])),
                };
                egui::ComboBox::from_id_salt("art-instead").width(260.0).selected_text(text).show_ui(ui, |ui| {
                    if ui.selectable_label(current.is_none(), "The fallback").clicked() {
                        st.instead_pick = Some(String::new());
                    }
                    for c in cands {
                        if ui.selectable_label(current.as_deref() == Some(c.hash.as_str()), format!("{} - {} ({})", c.title, c.owners.join(", "), &c.hash[..8])).clicked() {
                            st.instead_pick = Some(c.hash.clone());
                        }
                    }
                });
                if ui.button("Apply").clicked() {
                    let other = current.filter(|c| !c.is_empty());
                    todo.push(Op::Instead { hash: h.clone(), other });
                    st.instead_for = None;
                    st.instead_pick = None;
                }
                if ui.button("Cancel").clicked() {
                    st.instead_for = None;
                    st.instead_pick = None;
                }
            });
            ui.weak("Used when this file is deleted: clients show the other file in its place (for a painting, one of the same size). Shows the fallback when none is picked.");
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn file_row(ui: &mut egui::Ui, ctx: &egui::Context, st: &mut State, store: &Store, f: &File, player: &str, defaults: &art_data::Defaults, now: u64, todo: &mut Vec<Op>) {
    // the picture or the play button
    match f.kind {
        Kind::Painting => match st.thumb(ctx, store, f) {
            Some(t) => {
                let s = t.size_vec2();
                let k = (48.0 / s.x.max(s.y)).max(0.01);
                ui.add(egui::Image::new(egui::load::SizedTexture::new(t.id(), s * k)));
            }
            None => {
                ui.weak("(no picture)");
            }
        },
        Kind::Disc => {
            let playing = st.audio.playing.as_deref() == Some(f.hash.as_str());
            if playing {
                let busy = st.audio.loading.is_some();
                if ui.button(if busy { "Loading..." } else { "Stop" }).clicked() {
                    art_audio::stop();
                    st.audio.playing = None;
                    st.audio.loading = None;
                }
            } else if ui.button("Play").clicked() {
                art_audio::stop();
                st.audio.error = None;
                st.audio.playing = Some(f.hash.clone());
                st.audio.loading = Some(art_audio::prepare(store.blob_path(f), art_audio::preview_path()));
            }
        }
    }
    ui.vertical(|ui| {
        ui.set_min_width(200.0);
        ui.label(&f.title);
        ui.weak(format!("{} - {}", f.kind.name(), f.size_text())).on_hover_text(&f.hash);
        if let Some(i) = &f.instead {
            ui.weak(format!("shows {} instead", &i[..8]));
        }
    });
    ui.label(human(f.bytes));
    ui.label(art_data::date_text(f.created));
    ui.vertical(|ui| {
        ui.set_min_width(110.0);
        ui.label(f.owners.join(", "));
        if f.owners.len() > 1 {
            ui.weak("shared");
        }
    });
    ui.vertical(|ui| {
        ui.set_min_width(70.0);
        match store.uses.as_ref() {
            None => {
                ui.weak("?").on_hover_text("Not scanned yet: \"Scan for uses\" counts where the world uses each file.");
            }
            Some(u) => {
                let n = u.count(&f.hash);
                let r = ui.label(if n == 0 { "unused".to_string() } else if n == 1 { "1 place".to_string() } else { format!("{n} places") });
                let mut tip = format!("As of the scan of {}.", art_data::date_text(u.scanned_at));
                if let Some(fu) = u.files.get(&f.hash) {
                    tip += &format!("\n{}", fu.breakdown());
                    for e in &fu.examples {
                        tip += &format!("\n  {e}");
                    }
                    if fu.total as usize > fu.examples.len() {
                        tip += "\n  ...";
                    }
                }
                r.on_hover_text(tip);
            }
        }
    });
    ui.horizontal_wrapped(|ui| match f.state {
        FileState::Removed => {
            let left = art_data::trash_days_left(f, defaults.trash_days, now);
            let by = f.removed_by.as_deref().map_or(String::new(), |b| match b {
                art_data::BY_OPERATOR => ", by an operator".into(),
                art_data::BY_PRUNE => ", pruned as unused".into(),
                b => format!(", by {b}"),
            });
            ui.colored_label(WARN, match left {
                Some(d) => format!("In the trash, {d} days left{by}"),
                None => format!("In the trash, kept until purged{by}"),
            });
            if ui.small_button("Restore").clicked() {
                todo.push(Op::Restore { hash: f.hash.clone() });
            }
            if ui.small_button("Purge now").on_hover_text("Deletes the file for good.").clicked() {
                todo.push(Op::Purge { hash: f.hash.clone() });
            }
            if ui.small_button("Show instead...").clicked() {
                st.instead_for = Some(f.hash.clone());
                st.instead_pick = None;
            }
        }
        _ => {
            ui.label(RichText::new(if f.state == FileState::Live { "Live" } else { "Waiting" }).color(GOOD));
            if ui.small_button("Delete").on_hover_text("Moves the file to the trash for everybody; its paintings and discs show the fallback. It can be restored.").clicked() {
                todo.push(Op::Delete { hash: f.hash.clone() });
            }
            if f.owners.len() > 1 && ui.small_button(format!("Take away from {player}")).on_hover_text("This player stops owning the file; the other owners keep it.").clicked() {
                todo.push(Op::TakeAway { hash: f.hash.clone(), player: player.to_string() });
            }
            if ui.small_button("Show instead...").clicked() {
                st.instead_for = Some(f.hash.clone());
                st.instead_pick = None;
            }
        }
    });
}

/// The "Uses" part of the store box (ART-MANAGE M5): the last scan, "Scan for uses", and "Prune unreferenced" with its list.
fn uses_box(ui: &mut egui::Ui, st: &mut State, store: &Store, running: bool, scan_now: &mut bool, todo: &mut Vec<Op>) {
    ui.separator();
    ui.strong("Uses");
    match &store.uses {
        None => {
            ui.weak("Not scanned yet. A scan counts, for every file, the places of the world that use it: paintings on the wall, items in chests, item frames, dropped items, inventories, ender chests, jukeboxes.");
        }
        Some(u) => {
            ui.label(format!(
                "Last scan {}: {} files used in {} places ({} chunks and {} player files read in {:.1} s).",
                art_data::date_text(u.scanned_at),
                u.files.len(),
                u.total_uses(),
                u.chunks,
                u.players,
                u.duration_ms as f64 / 1000.0
            ));
            if u.unreadable > 0 {
                ui.colored_label(WARN, format!("{} chunk(s) or player file(s) could not be read, so some counts may be too low. Scan again (a running server may have been writing them).", u.unreadable));
            }
        }
    }
    if let Some(n) = &st.scan_note {
        ui.weak(n);
    }
    ui.horizontal(|ui| {
        let tip = if running {
            "Sends art scan: the server reads its loaded chunks and online players from memory, a few per tick, and the rest of the world from its files on another thread; the game keeps running."
        } else {
            "Runs mc_serve --art-scan on the stopped world: reads every region file and player file."
        };
        if ui.add_enabled(!st.scanning, egui::Button::new(if st.scanning { "Scanning..." } else { "Scan for uses" })).on_hover_text(tip).clicked() {
            *scan_now = true;
        }
        if ui.button(if st.prune_open { "Hide prune" } else { "Prune unreferenced..." }).on_hover_text("Lists the files no place of the world uses (by the last scan) and moves them to the trash, where their owners can still restore them.").clicked() {
            st.prune_open = !st.prune_open;
        }
    });
    if !st.prune_open {
        return;
    }
    if st.prune_days == 0 {
        st.prune_days = art_data::PRUNE_GRACE_DAYS;
    }
    ui.horizontal(|ui| {
        ui.label("Only files older than");
        ui.add(egui::DragValue::new(&mut st.prune_days).range(1..=3650).suffix(" days"));
        ui.weak("(files uploaded in the last day are never pruned)");
    });
    match store.prune_plan(st.prune_days, now_secs()) {
        Err(e) => {
            ui.colored_label(WARN, e);
        }
        Ok(plan) => {
            ui.label(format!(
                "{} unused file(s), {}, would go to the trash. Kept: {} in use, {} too new, {} named by a fallback or \"show instead\".",
                plan.candidates.len(),
                human(plan.bytes),
                plan.used,
                plan.recent,
                plan.protected
            ));
            for h in plan.candidates.iter().take(15) {
                if let Some(f) = store.file(h) {
                    ui.weak(format!("  {} - {} - {} - {}", f.title, f.kind.name(), f.owners.join(", "), art_data::date_text(f.created)));
                }
            }
            if plan.candidates.len() > 15 {
                ui.weak(format!("  and {} more", plan.candidates.len() - 15));
            }
            if ui.add_enabled(!plan.candidates.is_empty(), egui::Button::new(format!("Move {} file(s) to the trash", plan.candidates.len()))).clicked() {
                todo.push(Op::Prune { days: st.prune_days });
                st.prune_open = false;
            }
        }
    }
}

fn fallbacks_box(ui: &mut egui::Ui, st: &mut State, store: &Store, todo: &mut Vec<Op>) {
    ui.strong("Fallbacks");
    ui.weak("What the world's paintings and discs show when their file is deleted, missing or not yet downloaded. The art itself is never changed.");
    let fb = &store.fallbacks;
    ui.horizontal(|ui| {
        ui.label("Painting:");
        egui::ComboBox::from_id_salt("art-fb-painting").width(280.0).selected_text(painting_label(&fb.painting, store)).show_ui(ui, |ui| {
            for (label, op) in [
                ("Server setting", None),
                ("Blank canvas", Some(PaintingFb::Canvas)),
                ("Placeholder with a ? mark", Some(PaintingFb::Placeholder)),
                ("A vanilla painting of the same size", Some(PaintingFb::Vanilla)),
            ] {
                if ui.selectable_label(fb.painting == op, label).clicked() {
                    st.pick_image = false;
                    todo.push(Op::SetPaintingFallback(op));
                }
            }
            if ui.selectable_label(matches!(fb.painting, Some(PaintingFb::Image(_))), "A stored picture...").clicked() {
                st.pick_image = true;
            }
        });
    });
    let pictures: Vec<&File> = store.files.values().filter(|f| f.kind == Kind::Painting && f.state == FileState::Live).collect();
    if st.pick_image || matches!(fb.painting, Some(PaintingFb::Image(_))) {
        ui.horizontal(|ui| {
            ui.label("   Picture:");
            let current = match &fb.painting {
                Some(PaintingFb::Image(h)) => store.file(h).map(|f| format!("{} ({})", f.title, &h[..8])),
                _ => None,
            };
            egui::ComboBox::from_id_salt("art-fb-image").width(280.0).selected_text(current.unwrap_or_else(|| "Pick a picture".into())).show_ui(ui, |ui| {
                for f in &pictures {
                    if ui.selectable_label(false, format!("{} - {}, {} ({})", f.title, f.owners.join(", "), f.size_text(), &f.hash[..8])).clicked() {
                        st.pick_image = false;
                        todo.push(Op::SetPaintingFallback(Some(PaintingFb::Image(f.hash.clone()))));
                    }
                }
            });
            if pictures.is_empty() {
                ui.weak("No live painting is stored yet.");
            }
        });
    }
    ui.horizontal(|ui| {
        ui.label("Disc:");
        egui::ComboBox::from_id_salt("art-fb-disc").width(280.0).selected_text(disc_label(&fb.disc, store)).show_ui(ui, |ui| {
            if ui.selectable_label(fb.disc.is_none(), "Server setting").clicked() {
                st.pick_sound = false;
                todo.push(Op::SetDiscFallback(None));
            }
            if ui.selectable_label(fb.disc == Some(DiscFb::Silent), "Silence, keeping the name").clicked() {
                st.pick_sound = false;
                todo.push(Op::SetDiscFallback(Some(DiscFb::Silent)));
            }
            for r in RECORDS {
                if ui.selectable_label(fb.disc == Some(DiscFb::Record(r.to_string())), format!("Vanilla record: {r}")).clicked() {
                    st.pick_sound = false;
                    todo.push(Op::SetDiscFallback(Some(DiscFb::Record(r.to_string()))));
                }
            }
            if ui.selectable_label(matches!(fb.disc, Some(DiscFb::Sound(_))), "A stored sound...").clicked() {
                st.pick_sound = true;
            }
        });
    });
    if st.pick_sound || matches!(fb.disc, Some(DiscFb::Sound(_))) {
        let sounds: Vec<&File> = store.files.values().filter(|f| f.kind == Kind::Disc && f.state == FileState::Live).collect();
        ui.horizontal(|ui| {
            ui.label("   Sound:");
            let current = match &fb.disc {
                Some(DiscFb::Sound(h)) => store.file(h).map(|f| format!("{} ({})", f.title, &h[..8])),
                _ => None,
            };
            egui::ComboBox::from_id_salt("art-fb-sound").width(280.0).selected_text(current.unwrap_or_else(|| "Pick a sound".into())).show_ui(ui, |ui| {
                for f in &sounds {
                    if ui.selectable_label(false, format!("{} - {}, {} ({})", f.title, f.owners.join(", "), f.size_text(), &f.hash[..8])).clicked() {
                        st.pick_sound = false;
                        todo.push(Op::SetDiscFallback(Some(DiscFb::Sound(f.hash.clone()))));
                    }
                }
            });
            if sounds.is_empty() {
                ui.weak("No live disc is stored yet.");
            }
        });
    }
    ui.weak("A picture or sound is chosen from the stored files (upload it in the game first). A picture is cropped to the painting's shape; a sound is cut at the disc's length.");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art_data::Defaults;

    const H1: &str = "1111111111111111111111111111111111111111111111111111111111111111";

    fn store_with_alice() -> Store {
        let mut s = Store::default();
        let f = |hash: &str, kind: Kind, bytes: u64| File {
            hash: hash.into(),
            kind,
            w: 1,
            h: 1,
            px: 16,
            seconds: 5,
            signal: 1,
            owners: vec!["Alice".into()],
            created: 1,
            bytes,
            title: "t".into(),
            state: FileState::Live,
            removed_at: None,
            removed_by: None,
            instead: None,
        };
        s.files.insert(H1.into(), f(H1, Kind::Painting, 2 << 20));
        s
    }

    #[test]
    fn the_table_shows_the_files_with_the_default_limits_and_an_operator_unlimited() {
        let s = store_with_alice();
        let d = Defaults::default();
        let rows = player_rows(&s, &d, &[], &[]);
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].paintings, rows[0].painting_bytes.limit, rows[0].discs.limit, rows[0].uploads_on, rows[0].custom),
            (Used { used: 1, limit: Some(100) }, Some(32 << 20), Some(20), true, false)
        );
        let rows = player_rows(&s, &d, &["alice".to_string()], &[]);
        assert_eq!((rows[0].paintings.limit, rows[0].disc_bytes.limit), (None, None));
    }

    #[test]
    fn the_servers_answer_replaces_the_computed_row_and_adds_players_without_files() {
        let s = store_with_alice();
        let mut st = State::default();
        digest(
            &[
                "[art] player name=Alice paintings=1/7 painting_bytes=2097152/9437184 discs=0/20 disc_bytes=0/134217728 uploads=off".to_string(),
                "[INFO] [art] player name=Zed paintings=0/100 painting_bytes=0/33554432 discs=0/20 disc_bytes=0/134217728 uploads=on".to_string(),
                "Something else".to_string(),
                "[art] total files=1 bytes=2097152/2147483648 trash_files=0 trash_bytes=0 players=2".to_string(),
                "[art] player name=stale paintings=0/1 painting_bytes=0/1 discs=0/1 disc_bytes=0/1 uploads=on".to_string(),
            ],
            &mut st,
        );
        assert_eq!(st.live_players.len(), 2, "a player line after the total belongs to the next list");
        assert_eq!(st.live_total, Some((2_097_152, Some(2_147_483_648), 0, 0)));
        let rows = player_rows(&s, &Defaults::default(), &[], &st.live_players);
        assert_eq!(rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Alice", "Zed"]);
        assert_eq!((rows[0].paintings.limit, rows[0].uploads_on), (Some(7), false));
        digest(&["[art] saved".to_string(), "[art] restored hash=".to_string() + H1 + " owners=1"], &mut st);
        assert!(st.stale, "a saved line makes the page read the files again");
        assert!(st.status.as_deref().is_some_and(|t| t.starts_with("Restored")));
    }

    #[test]
    fn the_limit_editor_round_trips_an_override() {
        let d = Limit { count: Some(100), bytes: Some(32 << 20) };
        let e = LimitEdit::from(None, d);
        assert_eq!((e.custom, e.limit()), (false, None));
        let own = Limit { count: None, bytes: Some(64 << 20) };
        let e = LimitEdit::from(Some(own), d);
        assert_eq!(e.limit(), Some(own));
        let e = LimitEdit { custom: true, count_unl: false, count: 5, mb_unl: true, mb: 9 };
        assert_eq!(e.limit(), Some(Limit { count: Some(5), bytes: None }));
    }

    #[test]
    fn a_png_becomes_a_small_texture_image_and_junk_is_refused() {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, 200, 100);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            let data: Vec<u8> = (0..200 * 100).flat_map(|i| [(i % 200) as u8, 10, 20, 255]).collect();
            w.write_image_data(&data).unwrap();
        }
        let img = decode_png(&out).unwrap();
        assert!(img.size[0] <= THUMB_PX && img.size[1] <= THUMB_PX && img.size[0] > img.size[1], "{:?}", img.size);
        assert_eq!(img.pixels[0], egui::Color32::from_rgba_unmultiplied(0, 10, 20, 255));
        assert!(decode_png(b"not a png").is_none());
        assert!(decode_png(&[]).is_none());
    }
}
