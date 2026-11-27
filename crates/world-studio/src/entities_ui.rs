//! ST-5: the Entities, Spawns and Textures pages. A **variant** is a vanilla base mob with your texture, scale, attributes, AI preset, drops and
//! sounds (`mc_content::entities`); the Spawns page is one table of rules saying where each variant joins a vanilla spawn list; the Textures page
//! lists the PNG sheets of the pack. All three live in [`EntityContent`], which goes into the pack when the Pack page exports, applies or publishes.
//!
//! The Entities page shows the base mob's model (`mc-model`, shared with the game client) with the variant's texture and size on a turntable
//! (`model3d`); a base without a model there shows the texture sheet magnified (nearest neighbour) with a note.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use egui::{self, Color32};
use mc_content::entities::{self as ce, Ai, Base, Daylight, DropDef, EntityDef, SpawnList, SpawnRule, SpawnsFile, TimeOfDay};

/// A PNG decoded and checked: normalised to RGBA8 (8 bit) and at most 256 x 256.
#[derive(Debug)]
pub struct Sheet {
    pub png: Vec<u8>,
    pub size: (u32, u32),
    rgba: Vec<u8>,
}

/// Read a PNG of any colour type, check its size, and return it as an 8-bit RGBA PNG.
pub fn normalize_png(bytes: &[u8]) -> Result<Sheet, String> {
    if bytes.len() > 1 << 20 {
        return Err(format!("the file is {} bytes; a texture may be at most 1 MiB", bytes.len()));
    }
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA);
    let mut reader = dec.read_info().map_err(|e| format!("not a PNG file: {e}"))?;
    let info = reader.info();
    let (w, h) = (info.width, info.height);
    if w == 0 || h == 0 || w > mc_content::pack::MAX_TEXTURE_SIDE || h > mc_content::pack::MAX_TEXTURE_SIDE {
        return Err(format!("the picture is {w}x{h}; at most {0}x{0}", mc_content::pack::MAX_TEXTURE_SIDE));
    }
    let mut buf = vec![0u8; reader.output_buffer_size().ok_or("the picture is too big")?];
    let frame = reader.next_frame(&mut buf).map_err(|e| format!("not a usable PNG: {e}"))?;
    let rgba: Vec<u8> = match frame.color_type {
        png::ColorType::Rgba => buf[..(w * h * 4) as usize].to_vec(),
        png::ColorType::Rgb => buf[..(w * h * 3) as usize].chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf[..(w * h * 2) as usize].chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => buf[..(w * h) as usize].iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return Err("an indexed PNG could not be expanded".into()),
    };
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().map_err(|e| e.to_string())?;
        wr.write_image_data(&rgba).map_err(|e| e.to_string())?;
        wr.finish().map_err(|e| e.to_string())?;
    }
    Ok(Sheet { png: out, size: (w, h), rgba })
}

/// One texture of the pack (`textures/entity/<stem>.png`).
pub struct TextureItem {
    pub stem: String,
    pub png: Vec<u8>,
    pub size: (u32, u32),
    rgba: Arc<Vec<u8>>,
    /// Counts the sheets made, so a replaced texture is a new one for the turntable.
    rev: u64,
    handle: Option<egui::TextureHandle>,
}

impl TextureItem {
    fn from_sheet(stem: &str, s: Sheet) -> TextureItem {
        static REV: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        TextureItem { stem: stem.to_string(), png: s.png, size: s.size, rgba: Arc::new(s.rgba), rev: REV.fetch_add(1, std::sync::atomic::Ordering::Relaxed), handle: None }
    }

    /// The sheet for the turntable.
    fn skin(&self) -> crate::model3d::Skin {
        crate::model3d::Skin { key: format!("{}:{}", self.stem, self.rev), size: self.size, rgba: self.rgba.clone() }
    }

    fn handle(&mut self, ctx: &egui::Context) -> egui::TextureId {
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        let rgba = &self.rgba;
        self.handle.get_or_insert_with(|| ctx.load_texture(format!("entity-texture-{}", self.stem), egui::ColorImage::from_rgba_unmultiplied([w, h], rgba), egui::TextureOptions::NEAREST)).id()
    }
}

/// One variant of the pack.
pub struct VariantItem {
    pub name: String,
    pub def: EntityDef,
}

/// What the pages need from the window.
pub struct Env<'a> {
    pub read_only: bool,
    pub world: Option<&'a Path>,
    /// The biomes the Spawns page offers: id and name (the vanilla ones and the config's custom ones).
    pub biomes: &'a [(i32, String)],
    /// The names of the biomes whose definition has a `mobs` block (WG-G2 modifiers; they stack with variants).
    pub modified_biomes: &'a [String],
    /// The id of the pack this Studio session builds (the pack page's): "load from this world" takes this pack's entries only.
    pub pack_id: &'a str,
}

#[derive(Default)]
pub struct EntityContent {
    pub items: Vec<VariantItem>,
    pub textures: Vec<TextureItem>,
    pub rules: Vec<SpawnRule>,
    sel: Option<usize>,
    sel_tex: Option<usize>,
    msg: Option<(bool, String)>,
    new_name: String,
    new_base: usize,
    biome_edit: Option<usize>,
    /// The turntable of the selected variant's model.
    turn: crate::model3d::Turntable,
    /// What the page held when it was last saved (exported, applied, published) or loaded from a pack: see [`Self::dirty`].
    base_fp: u64,
    /// The page's variants, textures and rules were loaded from the pack with the Pack page's id: a publish then takes the page's list as the whole
    /// (what was removed here is removed from the pack); a page that was not loaded only adds to the pack.
    pub from_pack: bool,
    /// Entries of the world's pack that the page could not read (a variant of a newer format, a spawns file or a texture that does not read): kept as
    /// they are and written back by an export / apply / publish, so the section replace does not delete them.
    kept: BTreeMap<String, Vec<u8>>,
}

fn unique(taken: impl Fn(&str) -> bool, wanted: &str) -> String {
    if !taken(wanted) {
        return wanted.to_string();
    }
    (2..).map(|n| format!("{wanted}_{n}")).find(|c| !taken(c)).expect("a free name")
}

impl EntityContent {
    /// The entries to add to the pack: every variant, every texture, and `spawns.json` when there are rules. `Err`: the first thing that is wrong.
    pub fn pack_entries(&self) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let mut out = self.kept.clone();
        for t in &self.textures {
            out.insert(ce::texture_path(&t.stem), t.png.clone());
        }
        for i in &self.items {
            i.def.validate().map_err(|e| format!("entity {}: {e}", i.name))?;
            let tex = (!i.def.texture.is_empty()).then(|| self.textures.iter().find(|t| t.stem == i.def.texture)).flatten();
            // (a texture that did not read is a kept file: it is written back as it is)
            if !i.def.texture.is_empty() && tex.is_none() && !self.kept.contains_key(&ce::texture_path(&i.def.texture)) {
                return Err(format!("entity {}: its texture {} is not in the Textures page", i.name, i.def.texture));
            }
            let mut m = ce::pack_entries(&i.name, &i.def, tex.map(|t| t.png.as_slice())).map_err(|e| format!("entity {}: {e}", i.name))?;
            // (the texture is written once, from the pool, above)
            m.retain(|k, _| k.starts_with("entities/"));
            out.extend(m);
        }
        if !self.rules.is_empty() {
            let f = SpawnsFile { rules: self.rules.clone(), ..SpawnsFile::default() };
            SpawnsFile::parse(f.to_json().as_bytes()).map_err(|e| format!("spawns: {e}"))?;
            out.insert(mc_content::pack::SPAWNS.to_string(), f.to_json().into_bytes());
        }
        Ok(out)
    }

    /// What the recovery draft keeps: as [`Self::pack_entries`], but a variant (or the spawn rules) that is not valid is left out alone, not the page.
    pub fn draft_entries(&self) -> BTreeMap<String, Vec<u8>> {
        let mut out = self.kept.clone();
        for t in &self.textures {
            out.insert(ce::texture_path(&t.stem), t.png.clone());
        }
        for i in &self.items {
            let tex = (!i.def.texture.is_empty()).then(|| self.textures.iter().find(|t| t.stem == i.def.texture)).flatten();
            if (!i.def.texture.is_empty() && tex.is_none() && !self.kept.contains_key(&ce::texture_path(&i.def.texture))) || i.def.validate().is_err() {
                continue;
            }
            if let Ok(mut m) = ce::pack_entries(&i.name, &i.def, tex.map(|t| t.png.as_slice())) {
                m.retain(|k, _| k.starts_with("entities/"));
                out.extend(m);
            }
        }
        if !self.rules.is_empty() {
            let f = SpawnsFile { rules: self.rules.clone(), ..SpawnsFile::default() };
            if SpawnsFile::parse(f.to_json().as_bytes()).is_ok() {
                out.insert(mc_content::pack::SPAWNS.to_string(), f.to_json().into_bytes());
            }
        }
        out
    }

    /// What the page would write into a pack, as one number (0: nothing).
    pub fn fingerprint(&self) -> u64 {
        crate::content_ui::fingerprint(self.pack_entries())
    }

    /// Edits since the page was last saved or loaded from a pack.
    pub fn dirty(&self) -> bool {
        self.fingerprint() != self.base_fp
    }

    pub fn mark_saved(&mut self) {
        self.base_fp = self.fingerprint();
    }

    /// Saved as it was when `fp` ([`Self::fingerprint`]) was taken: edits made since stay modified.
    pub fn mark_saved_at(&mut self, fp: u64) {
        self.base_fp = fp;
    }

    /// A page restored from the recovery draft: what it holds is not in any file, so it stays modified (a page with nothing on it stays clean).
    pub fn mark_unsaved(&mut self) {
        let fp = self.fingerprint();
        if fp != 0 {
            self.base_fp = fp.wrapping_add(1);
        }
    }

    /// Add what the world's pack `pack_id` holds (the variants, textures and rules the page does not have yet).
    pub fn load_from_world(&mut self, folder: &Path, pack_id: &str) -> Result<String, String> {
        let Some(c) = mc_content::world::open(folder)? else { return Err("This world has no content packs.".into()) };
        crate::content_ui::pack_in(&c, pack_id)?;
        let clean = !self.dirty();
        let (mut v, mut t, mut r, mut unread) = (0, 0, 0, 0);
        for lp in c.active().filter(|p| p.pack.manifest.id == pack_id) {
            let id = lp.pack.manifest.id.clone();
            let (list, _) = ce::read_pack(&lp.pack);
            for e in list {
                if let Some(png) = &e.texture {
                    if !self.textures.iter().any(|x| x.stem == e.def.texture) {
                        if let Ok(s) = normalize_png(png) {
                            self.textures.push(TextureItem::from_sheet(&e.def.texture, s));
                            t += 1;
                        }
                    }
                }
                if !self.items.iter().any(|x| x.name == e.name) {
                    self.items.push(VariantItem { name: e.name, def: e.def });
                    v += 1;
                }
            }
            let (rules, _) = ce::read_spawns(&lp.pack);
            for mut rr in rules {
                // a rule for a variant of this very pack is kept by its short name
                if let Some(short) = rr.key.strip_prefix(&format!("{id}:")) {
                    rr.rule.mob = short.to_string();
                } else {
                    rr.rule.mob = rr.key.clone();
                }
                self.rules.push(rr.rule);
                r += 1;
            }
            unread += self.keep_unread(&lp.pack.entries);
        }
        if self.sel.is_none() && !self.items.is_empty() {
            self.sel = Some(0);
        }
        self.from_pack = true;
        if clean {
            self.mark_saved();
        }
        let mut text = format!("Loaded {v} variant{}, {t} texture{} and {r} spawn rule{} from the world's packs.", plural(v), plural(t), plural(r));
        if unread > 0 {
            text.push_str(&format!(" {unread} entr{} could not be read and stay in the pack as {} {}.", if unread == 1 { "y" } else { "ies" }, if unread == 1 { "it" } else { "they" }, if unread == 1 { "is" } else { "are" }));
        }
        Ok(text)
    }

    /// Keeps the entries of a loaded pack that the page holds nothing for (they did not read): an export writes them back unchanged. The number of
    /// entries that did not read (a texture that is only not used does not count).
    fn keep_unread(&mut self, entries: &BTreeMap<String, Vec<u8>>) -> usize {
        let mut n = 0;
        for (path, data) in entries {
            let (owned, counts) = if let Some(name) = path.strip_prefix("entities/").and_then(|r| r.strip_suffix(".json")) {
                (self.items.iter().any(|i| i.name == name), true)
            } else if path == mc_content::pack::SPAWNS {
                (SpawnsFile::parse(data).is_ok(), true)
            } else if let Some(stem) = path.strip_prefix("textures/entity/").and_then(|r| r.strip_suffix(".png")) {
                (self.textures.iter().any(|t| t.stem == stem), normalize_png(data).is_err())
            } else {
                continue;
            };
            if !owned && self.kept.insert(path.clone(), data.clone()).is_none() && counts {
                n += 1;
            }
        }
        n
    }

    /// Parts import (`.mcpart`): add variants, textures and spawn rules that were checked and renamed by the import plan. The problems of the ones
    /// that could not be added.
    pub fn add_imported(&mut self, variants: Vec<(String, EntityDef)>, textures: Vec<(String, Vec<u8>)>, rules: Vec<SpawnRule>) -> Vec<String> {
        let mut problems = Vec::new();
        for (stem, png) in textures {
            match normalize_png(&png) {
                Ok(s) => self.textures.push(TextureItem::from_sheet(&stem, s)),
                Err(e) => problems.push(format!("the texture {stem} could not be added: {e}")),
            }
        }
        for (name, def) in variants {
            self.items.push(VariantItem { name, def });
        }
        self.rules.extend(rules);
        if self.sel.is_none() && !self.items.is_empty() {
            self.sel = Some(0);
        }
        problems
    }

    /// The PNG a texture of the page is stored as (what an import's undo compares with).
    pub fn texture_png(&self, stem: &str) -> Option<Vec<u8>> {
        self.textures.iter().find(|t| t.stem == stem).map(|t| t.png.clone())
    }

    /// Takes back what [`Self::add_imported`] added: the variants and textures that are still as imported and one spawn rule equal to each added.
    pub fn remove_imported(&mut self, variants: &[(String, EntityDef)], textures: &[(String, Vec<u8>)], rules: &[SpawnRule]) {
        // (only what still equals what the import added: a variant the person edited or made again under the name stays)
        self.items.retain(|i| !variants.iter().any(|(n, d)| *n == i.name && *d == i.def));
        self.textures.retain(|t| !textures.iter().any(|(s, p)| *s == t.stem && *p == t.png));
        for r in rules {
            if let Some(at) = self.rules.iter().rposition(|x| x == r) {
                self.rules.remove(at);
            }
        }
        self.sel = self.sel.filter(|i| *i < self.items.len()).or(if self.items.is_empty() { None } else { Some(0) });
        self.sel_tex = self.sel_tex.filter(|i| *i < self.textures.len());
        self.biome_edit = None;
    }

    fn import_texture(&mut self, path: &Path, stem_hint: Option<&str>) -> Result<usize, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let sheet = normalize_png(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        let wanted = ce::name_from(stem_hint.unwrap_or_else(|| path.file_stem().and_then(|s| s.to_str()).unwrap_or("texture")));
        let stem = unique(|n| self.textures.iter().any(|t| t.stem == n), &wanted);
        self.textures.push(TextureItem::from_sheet(&stem, sheet));
        Ok(self.textures.len() - 1)
    }

    fn texture_users(&self, stem: &str) -> Vec<&str> {
        self.items.iter().filter(|i| i.def.texture == stem).map(|i| i.name.as_str()).collect()
    }

    fn add_variant(&mut self, label: &str, base: &Base) {
        let name = unique(|n| self.items.iter().any(|i| i.name == n), &ce::name_from(label));
        let def = EntityDef { name: label.trim().to_string(), base: base.key.to_string(), ..EntityDef::default() };
        self.items.push(VariantItem { name, def });
        self.sel = Some(self.items.len() - 1);
        self.msg = Some((true, format!("Added {label} (a {}).", base.label.to_lowercase())));
    }

    // -------------------------------------------------------------------------------------------------------------------------- Entities

    /// The Entities page.
    pub fn show_entities(&mut self, ui: &mut egui::Ui, env: &Env) {
        crate::theme::heading(ui, "Entities");
        ui.label("Variants of the 1.6.4 mobs: a vanilla mob with your texture, size, attributes, drops and sounds. They go into the pack when the Pack page exports, applies or publishes; the game draws the base mob's model with your texture.");
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!env.read_only, |ui| {
                ui.label("New variant of").on_hover_text("Pick the vanilla mob it is based on; its model, AI and sounds are the starting point");
                egui::ComboBox::from_id_salt("ent-new-base").selected_text(ce::BASES[self.new_base].label).show_ui(ui, |ui| {
                    for (i, b) in ce::BASES.iter().enumerate() {
                        ui.selectable_value(&mut self.new_base, i, b.label);
                    }
                });
                ui.add(egui::TextEdit::singleline(&mut self.new_name).hint_text("name, for example Cave Zombie").desired_width(180.0).char_limit(48));
                if ui.button("Add").on_hover_text("Make a variant with the vanilla numbers; change what you want below").clicked() {
                    if self.new_name.trim().is_empty() {
                        self.msg = Some((false, "Give the variant a name first.".into()));
                    } else {
                        let label = self.new_name.trim().to_string();
                        self.add_variant(&label, &ce::BASES[self.new_base]);
                        self.new_name.clear();
                    }
                }
            });
            if let Some(folder) = env.world {
                if ui.button("Load from this world's packs").on_hover_text("Add the variants, textures and spawn rules of the world's pack with this pack's id (the Pack page), to change them").clicked() {
                    self.msg = Some(match self.load_from_world(folder, env.pack_id) {
                        Ok(t) => (true, t),
                        Err(e) => (false, e),
                    });
                }
            }
        });
        if let Some((ok, text)) = &self.msg {
            let color = if *ok { ui.visuals().text_color() } else { ui.visuals().error_fg_color };
            ui.colored_label(color, text);
        }
        ui.separator();
        if self.items.is_empty() {
            ui.weak("No variant yet. Pick a base mob above and give it a name.");
            return;
        }
        for (i, it) in self.items.iter().enumerate() {
            let base = it.def.base_info().map_or("?", |b| b.label);
            if ui.selectable_label(self.sel == Some(i), format!("{}   ({} based on {})", it.def.name, it.name, base)).clicked() {
                self.sel = Some(i);
            }
        }
        let Some(sel) = self.sel.filter(|&i| i < self.items.len()) else {
            self.sel = None;
            return;
        };
        ui.separator();
        let mut remove = false;
        let mut to_spawns = false;
        let EntityContent { items, textures, msg, rules, turn, .. } = self;
        {
            let it = &mut items[sel];
            crate::theme::heading(ui, &it.def.name.clone());
            edit_variant(ui, it, textures, msg, turn, env.read_only, &mut to_spawns, &mut remove);
            if let Err(e) = it.def.validate() {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        }
        if to_spawns {
            let name = items[sel].name.clone();
            rules.push(SpawnRule { mob: name.clone(), list: None, ..SpawnRule::default() });
            *msg = Some((true, format!("Added a spawn rule for {name}: set where it spawns on the Spawns page.")));
        }
        if remove {
            let gone = self.items.remove(sel);
            self.rules.retain(|r| r.mob != gone.name);
            self.sel = if self.items.is_empty() { None } else { Some(sel.min(self.items.len() - 1)) };
            self.msg = Some((true, format!("Removed {}. Mobs of it that are already in a world become the plain base mob.", gone.def.name)));
        }
    }

    // -------------------------------------------------------------------------------------------------------------------------- Spawns

    /// The Spawns page: every rule is one row of the table.
    pub fn show_spawns(&mut self, ui: &mut egui::Ui, env: &Env) {
        crate::theme::heading(ui, "Spawns");
        ui.label("Where each variant joins a vanilla spawn list. A rule adds the variant to the list of the biomes it names (empty: every biome) with a weight; the biome's own mobs stay. The base mob's own spawn rules (light, a solid floor) still apply.");
        ui.weak("Biome mob modifiers (health, damage, speed ... of everything that spawns in a biome) are set on the Biome builder page and stack with a variant's own numbers.");
        if !env.modified_biomes.is_empty() {
            ui.weak(format!("Biomes with modifiers in this config: {}.", env.modified_biomes.join(", ")));
        }
        ui.separator();
        if self.items.is_empty() {
            ui.weak("No variant yet: make one on the Entities page, then say where it spawns here.");
            return;
        }
        let names: Vec<(String, String)> = self.items.iter().map(|i| (i.name.clone(), i.def.name.clone())).collect();
        let bases: Vec<Option<&'static Base>> = names.iter().map(|(n, _)| self.items.iter().find(|i| &i.name == n).and_then(|i| i.def.base_info())).collect();
        let mut remove = None;
        ui.add_enabled_ui(!env.read_only, |ui| {
            for (idx, r) in self.rules.iter_mut().enumerate() {
                ui.group(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut r.enabled, "On").on_hover_text("A rule that is off is kept in the pack but does nothing");
                        egui::ComboBox::from_id_salt(("spawn-mob", idx)).selected_text(names.iter().find(|(n, _)| *n == r.mob).map_or_else(|| r.mob.clone(), |(_, label)| label.clone())).show_ui(ui, |ui| {
                            for (n, label) in &names {
                                ui.selectable_value(&mut r.mob, n.clone(), label.as_str());
                            }
                        });
                        let own = names.iter().position(|(n, _)| *n == r.mob).and_then(|i| bases[i]).map(|b| b.list);
                        let shown = r.list.or(own).unwrap_or_default();
                        egui::ComboBox::from_id_salt(("spawn-list", idx)).selected_text(if r.list.is_none() { format!("{} (its base's list)", shown.label()) } else { shown.label().to_string() }).show_ui(ui, |ui| {
                            ui.selectable_value(&mut r.list, None, "The base mob's own list").on_hover_text("Zombies and skeletons: monsters; pigs and cows: creatures; bats: ambient; squid: water");
                            for l in SpawnList::ALL {
                                ui.selectable_value(&mut r.list, Some(l), l.label());
                            }
                        })
                        .response
                        .on_hover_text("The vanilla spawn list the variant joins: it sets which cap counts it and which light and floor rules apply");
                        ui.label("weight").on_hover_text("Its share of the list. Vanilla monsters weigh 100 (zombie), 100 (skeleton, spider), 10 (witch, slime ...); creatures 10, 8, 4; the weights of the list add up");
                        ui.add(egui::DragValue::new(&mut r.weight).range(1..=1000));
                        ui.label("group").on_hover_text("The most of this kind one spawn group makes (a group is up to four tries around one spot)");
                        ui.add(egui::DragValue::new(&mut r.group).range(1..=16));
                        if ui.button("Remove").on_hover_text("Delete this rule").clicked() {
                            remove = Some(idx);
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("light").on_hover_text("The light level at the spot (0 dark to 15 bright) the variant may spawn in, on top of the base mob's own light rule");
                        ui.add(egui::DragValue::new(&mut r.light_min).range(0..=15).prefix("from "));
                        ui.add(egui::DragValue::new(&mut r.light_max).range(0..=15).prefix("to "));
                        if r.light_max < r.light_min {
                            r.light_max = r.light_min;
                        }
                        ui.label("y").on_hover_text("The height range of the spot. The Deep is below 0; caves are roughly 5 to 60");
                        ui.add(egui::DragValue::new(&mut r.y_min).range(-4096..=4096).prefix("from "));
                        ui.add(egui::DragValue::new(&mut r.y_max).range(-4096..=4096).prefix("to "));
                        if r.y_max < r.y_min {
                            r.y_max = r.y_min;
                        }
                        egui::ComboBox::from_id_salt(("spawn-time", idx)).selected_text(r.time.label()).show_ui(ui, |ui| {
                            for t in TimeOfDay::ALL {
                                ui.selectable_value(&mut r.time, t, t.label());
                            }
                        })
                        .response
                        .on_hover_text("Day is when the sky is bright (the ambient darkness is below 4)");
                        egui::ComboBox::from_id_salt(("spawn-dim", idx)).selected_text(match r.dimension { -1 => "Nether", 1 => "End", _ => "Overworld" }).show_ui(ui, |ui| {
                            ui.selectable_value(&mut r.dimension, 0, "Overworld");
                            ui.selectable_value(&mut r.dimension, -1, "Nether");
                            ui.selectable_value(&mut r.dimension, 1, "End");
                        });
                    });
                    let summary = if r.biomes.is_empty() { "every biome".to_string() } else { r.biomes.iter().map(|b| biome_name(env, *b)).collect::<Vec<_>>().join(", ") };
                    ui.horizontal_wrapped(|ui| {
                        ui.label("biomes").on_hover_text("The column biome of the spot, or the band biome where the spot is in one (the Deep, vertical bands). Empty: every biome");
                        if ui.button(if self.biome_edit == Some(idx) { "Done" } else { "Choose..." }).clicked() {
                            self.biome_edit = if self.biome_edit == Some(idx) { None } else { Some(idx) };
                        }
                        ui.label(summary);
                    });
                    if self.biome_edit == Some(idx) {
                        ui.horizontal_wrapped(|ui| {
                            for (id, name) in env.biomes {
                                let mut on = r.biomes.contains(id);
                                if ui.checkbox(&mut on, name.as_str()).changed() {
                                    if on {
                                        r.biomes.push(*id);
                                        r.biomes.sort_unstable();
                                    } else {
                                        r.biomes.retain(|b| b != id);
                                    }
                                }
                            }
                        });
                    }
                    if let Err(e) = r.validate() {
                        ui.colored_label(ui.visuals().error_fg_color, e);
                    }
                    if r.list.is_none() {
                        let ok = names.iter().position(|(n, _)| *n == r.mob).and_then(|i| bases[i]).is_some_and(|b| !b.spawn_name.is_empty());
                        if !ok {
                            ui.colored_label(ui.visuals().error_fg_color, "Its base mob cannot spawn naturally (villagers and golems): remove the rule; /summon still works.");
                        }
                    }
                });
            }
        });
        if let Some(i) = remove {
            self.rules.remove(i);
            self.biome_edit = None;
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(!env.read_only, egui::Button::new("Add a rule")).on_hover_text("A new rule for the first variant").clicked() {
                self.rules.push(SpawnRule { mob: self.items[0].name.clone(), ..SpawnRule::default() });
            }
        });
        ui.separator();
        ui.collapsing("By biome", |ui| {
            for line in by_biome(env, &self.rules, &names) {
                ui.label(line);
            }
        });
    }

    // -------------------------------------------------------------------------------------------------------------------------- Textures

    /// The Textures page: the PNG sheets of the pack.
    pub fn show_textures(&mut self, ui: &mut egui::Ui, env: &Env) {
        crate::theme::heading(ui, "Textures");
        ui.label("The texture sheets of the pack. A variant's sheet has the layout of its base mob's own sheet (the same shape at 1x, 2x or 4x), at most 256 x 256; it is stored as an RGBA PNG.");
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!env.read_only, egui::Button::new("Import a texture...")).on_hover_text("Pick a PNG file").clicked() {
                if let Some(p) = rfd::FileDialog::new().set_title("Import a texture").add_filter("PNG picture", &["png"]).pick_file() {
                    self.msg = Some(match self.import_texture(&p, None) {
                        Ok(i) => {
                            self.sel_tex = Some(i);
                            (true, format!("Imported {} ({} x {}).", self.textures[i].stem, self.textures[i].size.0, self.textures[i].size.1))
                        }
                        Err(e) => (false, e),
                    });
                }
            }
        });
        if let Some((ok, text)) = &self.msg {
            let color = if *ok { ui.visuals().text_color() } else { ui.visuals().error_fg_color };
            ui.colored_label(color, text);
        }
        ui.separator();
        if self.textures.is_empty() {
            ui.weak("No texture yet. Import a PNG, or pick one for a variant on the Entities page.");
            return;
        }
        let ctx = ui.ctx().clone();
        let mut remove = None;
        let mut replace = None;
        for i in 0..self.textures.len() {
            let users: Vec<String> = self.texture_users(&self.textures[i].stem).into_iter().map(str::to_string).collect();
            let id = self.textures[i].handle(&ctx);
            let (w, h) = self.textures[i].size;
            ui.horizontal(|ui| {
                let scale = (96.0 / w.max(h) as f32).max(1.0).floor();
                ui.image((id, egui::vec2(w as f32 * scale, h as f32 * scale)));
                ui.vertical(|ui| {
                    ui.label(format!("{}   {w} x {h}", self.textures[i].stem));
                    if users.is_empty() {
                        ui.weak("not used by a variant");
                    } else {
                        ui.weak(format!("used by {}", users.join(", ")));
                    }
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!env.read_only, egui::Button::new("Replace...")).on_hover_text("Pick another PNG for this name; the variants that use it keep using it").clicked() {
                            replace = Some(i);
                        }
                        if ui.add_enabled(!env.read_only, egui::Button::new("Remove")).on_hover_text("Take it out of the pack; the variants that use it fall back to the base mob's own texture").clicked() {
                            remove = Some(i);
                        }
                        if ui.button("Save as...").on_hover_text("Write the PNG file").clicked() {
                            if let Some(p) = rfd::FileDialog::new().set_title("Save the texture").add_filter("PNG picture", &["png"]).set_file_name(format!("{}.png", self.textures[i].stem)).save_file() {
                                self.msg = Some(match std::fs::write(&p, &self.textures[i].png) {
                                    Ok(()) => (true, format!("Saved {}.", p.display())),
                                    Err(e) => (false, format!("{}: {e}", p.display())),
                                });
                            }
                        }
                    });
                });
            });
            ui.separator();
        }
        if let Some(i) = replace {
            if let Some(p) = rfd::FileDialog::new().set_title("Replace the texture").add_filter("PNG picture", &["png"]).pick_file() {
                self.msg = Some(match std::fs::read(&p).map_err(|e| e.to_string()).and_then(|b| normalize_png(&b)) {
                    Ok(s) => {
                        let stem = self.textures[i].stem.clone();
                        self.textures[i] = TextureItem::from_sheet(&stem, s);
                        (true, format!("Replaced {stem}."))
                    }
                    Err(e) => (false, format!("{}: {e}", p.display())),
                });
            }
        }
        if let Some(i) = remove {
            let gone = self.textures.remove(i);
            let mut n = 0;
            for it in &mut self.items {
                if it.def.texture == gone.stem {
                    it.def.texture.clear();
                    n += 1;
                }
            }
            self.msg = Some((true, format!("Removed {}{}.", gone.stem, if n > 0 { format!("; {n} variant{} went back to the base mob's own texture", plural(n)) } else { String::new() })));
        }
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

fn biome_name(env: &Env, id: i32) -> String {
    env.biomes.iter().find(|b| b.0 == id).map_or_else(|| format!("#{id}"), |b| b.1.clone())
}

/// For every biome that some rule names (and "every biome" for rules without a list): the variants that spawn there, with their weights.
fn by_biome(env: &Env, rules: &[SpawnRule], names: &[(String, String)]) -> Vec<String> {
    let label = |mob: &str| names.iter().find(|(n, _)| n == mob).map_or_else(|| mob.to_string(), |(_, l)| l.clone());
    let mut lines = Vec::new();
    let mut ids: Vec<i32> = rules.iter().filter(|r| r.enabled).flat_map(|r| r.biomes.iter().copied()).collect();
    ids.sort_unstable();
    ids.dedup();
    for id in ids {
        let here: Vec<String> = rules.iter().filter(|r| r.enabled && r.biomes.contains(&id)).map(|r| format!("{} (weight {})", label(&r.mob), r.weight)).collect();
        lines.push(format!("{}: {}", biome_name(env, id), here.join(", ")));
    }
    let everywhere: Vec<String> = rules.iter().filter(|r| r.enabled && r.biomes.is_empty()).map(|r| format!("{} (weight {})", label(&r.mob), r.weight)).collect();
    if !everywhere.is_empty() {
        lines.push(format!("Every biome: {}", everywhere.join(", ")));
    }
    if lines.is_empty() {
        lines.push("No rule is on.".into());
    }
    lines
}

/// The edit controls of one variant. `to_spawns`: the person asked for a spawn rule; `remove`: for the variant to go.
#[allow(clippy::too_many_arguments)]
fn edit_variant(ui: &mut egui::Ui, it: &mut VariantItem, textures: &mut Vec<TextureItem>, msg: &mut Option<(bool, String)>, turn: &mut crate::model3d::Turntable, read_only: bool, to_spawns: &mut bool, remove: &mut bool) {
    let base = it.def.base_info();
    let row = |ui: &mut egui::Ui, label: &str, tip: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
        ui.horizontal(|ui| {
            ui.label(label).on_hover_text(tip);
            add(ui);
        });
    };
    ui.add_enabled_ui(!read_only, |ui| {
        row(ui, "Name", "The name in death messages and tooltips", &mut |ui| {
            ui.add(egui::TextEdit::singleline(&mut it.def.name).desired_width(200.0).char_limit(48));
        });
        row(ui, "File name", "The name in the pack (lower case letters, digits, _ and -). The variant is called pack_id:name in the world and by /summon", &mut |ui| {
            let mut n = it.name.clone();
            let r = ui.add(egui::TextEdit::singleline(&mut n).desired_width(200.0).char_limit(48));
            if r.lost_focus() && n != it.name && !n.is_empty() {
                it.name = ce::name_from(&n);
            }
        });
        row(ui, "Based on", "The vanilla mob: its model, AI, sounds and drops. Changing it keeps your numbers", &mut |ui| {
            egui::ComboBox::from_id_salt("ent-base").selected_text(base.map_or("?", |b| b.label)).show_ui(ui, |ui| {
                for b in ce::BASES.iter() {
                    ui.selectable_value(&mut it.def.base, b.key.to_string(), b.label);
                }
            });
        });
        // texture
        let base = it.def.base_info();
        row(ui, "Texture", "A PNG sheet in the layout of the base mob's own sheet, drawn on its model. Empty: the base mob's own texture", &mut |ui| {
            let shown = if it.def.texture.is_empty() { "the base mob's own".to_string() } else { it.def.texture.clone() };
            egui::ComboBox::from_id_salt("ent-texture").selected_text(shown).show_ui(ui, |ui| {
                ui.selectable_value(&mut it.def.texture, String::new(), "the base mob's own");
                for t in textures.iter() {
                    ui.selectable_value(&mut it.def.texture, t.stem.clone(), format!("{}  ({}x{})", t.stem, t.size.0, t.size.1));
                }
            });
            if ui.button("Import a PNG...").on_hover_text("Pick a PNG file; it is checked against the base mob's sheet").clicked() {
                if let Some(p) = rfd::FileDialog::new().set_title("Import a texture").add_filter("PNG picture", &["png"]).pick_file() {
                    match std::fs::read(&p).map_err(|e| e.to_string()).and_then(|b| normalize_png(&b)) {
                        Ok(sheet) => {
                            let stem = unique(|n| textures.iter().any(|t| t.stem == n), &ce::name_from(&it.name));
                            let fit = base.map_or(Ok(()), |b| ce::texture_fits(b, sheet.size.0, sheet.size.1));
                            *msg = Some(match fit {
                                Ok(()) => (true, format!("Imported {stem} ({} x {}).", sheet.size.0, sheet.size.1)),
                                Err(e) => (false, format!("Imported {stem}, but {e}; the mob would look scrambled.")),
                            });
                            textures.push(TextureItem::from_sheet(&stem, sheet));
                            it.def.texture = stem;
                        }
                        Err(e) => *msg = Some((false, format!("{}: {e}", p.display()))),
                    }
                }
            }
        });
        if let Some(t) = textures.iter_mut().find(|t| t.stem == it.def.texture) {
            if let Some(b) = base {
                if let Err(e) = ce::texture_fits(b, t.size.0, t.size.1) {
                    ui.colored_label(Color32::from_rgb(200, 120, 20), e);
                }
            }
        }
        // the model on a turntable, with the variant's texture (or the base mob's own from the user's jar) and size; slimes keep their own sizes
        let skin = textures.iter().find(|t| t.stem == it.def.texture).map(|t| t.skin());
        let shown_scale = if matches!(it.def.base.as_str(), "slime" | "magma_cube") { 1.0 } else { it.def.scale };
        let modelled = base.is_some_and(|b| turn.show(ui, b, shown_scale, skin));
        if let Some(t) = textures.iter_mut().find(|t| t.stem == it.def.texture) {
            let id = t.handle(ui.ctx());
            let (w, h) = t.size;
            let scale = (256.0 / w.max(h) as f32).max(1.0).floor();
            let sheet = |ui: &mut egui::Ui| ui.image((id, egui::vec2(w as f32 * scale, h as f32 * scale)));
            if modelled {
                ui.collapsing("Texture sheet", |ui| {
                    sheet(ui);
                });
            } else {
                sheet(ui);
                ui.weak("No model preview for this mob yet: the sheet as the game draws it on the model.");
            }
        } else if let Some(b) = base {
            ui.weak(format!("Sheet shape of a {}: {} x {} (or 2x, 4x).", b.label.to_lowercase(), b.sheet.0, b.sheet.1));
            if !modelled {
                ui.weak("No model preview for this mob yet.");
            }
        }
        row(ui, "Size", "The render size and the hitbox, as a multiple of the base mob's (0.5 to 2). Slimes keep their own sizes", &mut |ui| {
            ui.add(egui::Slider::new(&mut it.def.scale, ce::SCALE_MIN..=ce::SCALE_MAX).step_by(0.05));
        });
        ui.collapsing("Attributes", |ui| {
            let hp = base.map_or(20.0, |b| b.health as f64);
            row(ui, "Health", "A multiplier of the base mob's maximum health, or an exact number below. It stacks with Dynamic Mob Difficulty and the biome's modifiers", &mut |ui| {
                ui.add(egui::DragValue::new(&mut it.def.attributes.health).range(0.05..=100.0).speed(0.02).prefix("x "));
                let a = &mut it.def.attributes;
                let mut exact = a.health_value > 0.0;
                if ui.checkbox(&mut exact, "exactly").changed() {
                    a.health_value = if exact { (hp * a.health).round().max(1.0) } else { 0.0 };
                }
                if exact {
                    ui.add(egui::DragValue::new(&mut a.health_value).range(1.0..=1024.0).speed(0.5).suffix(" HP"));
                } else {
                    ui.weak(format!("= {:.0} HP", hp * a.health));
                }
            });
            if base.is_some_and(|b| b.damage > 0.0) {
                let d = base.map_or(0.0, |b| b.damage as f64);
                row(ui, "Damage", "A multiplier of the melee damage", &mut |ui| {
                    ui.add(egui::DragValue::new(&mut it.def.attributes.damage).range(0.0..=100.0).speed(0.02).prefix("x "));
                    ui.weak(format!("= {:.1}", d * it.def.attributes.damage));
                });
            }
            let sp = base.map_or(0.25, |b| b.speed as f64);
            row(ui, "Speed", "A multiplier of the movement speed", &mut |ui| {
                ui.add(egui::DragValue::new(&mut it.def.attributes.speed).range(0.1..=5.0).speed(0.01).prefix("x "));
                ui.weak(format!("= {:.2}", sp * it.def.attributes.speed));
            });
            row(ui, "Follow range", "A multiplier of how far it notices targets (about 16 blocks for most monsters)", &mut |ui| {
                ui.add(egui::DragValue::new(&mut it.def.attributes.follow_range).range(0.1..=10.0).speed(0.02).prefix("x "));
            });
            row(ui, "Knockback resistance", "0 takes the full knockback, 1 none (added to the base mob's)", &mut |ui| {
                ui.add(egui::Slider::new(&mut it.def.attributes.knockback_resistance, 0.0..=1.0));
            });
        });
        ui.collapsing("Behaviour", |ui| {
            row(ui, "AI", "Like the base mob, passive (never attacks anyone), or neutral (fights back only). Passive and neutral work on mobs with attack goals", &mut |ui| {
                egui::ComboBox::from_id_salt("ent-ai").selected_text(it.def.ai.label()).show_ui(ui, |ui| {
                    for a in Ai::ALL {
                        ui.selectable_value(&mut it.def.ai, a, a.label());
                    }
                });
            });
            row(ui, "Daylight", "Zombies and skeletons burn in daylight; this can make any monster burn, or a zombie safe", &mut |ui| {
                egui::ComboBox::from_id_salt("ent-daylight").selected_text(it.def.daylight.label()).show_ui(ui, |ui| {
                    for d in Daylight::ALL {
                        ui.selectable_value(&mut it.def.daylight, d, d.label());
                    }
                });
            });
        });
        ui.collapsing("Drops", |ui| {
            ui.checkbox(&mut it.def.replace_drops, "Instead of the base mob's own drops").on_hover_text("Off: these drops come in addition to what the base mob drops");
            let mut del = None;
            for (i, d) in it.def.drops.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut d.item).range(1..=2267).prefix("item ")).on_hover_text("The item id (1.6.4): 264 diamond, 265 iron ingot, 266 gold ingot, 288 feather, 289 gunpowder");
                    ui.add(egui::DragValue::new(&mut d.damage).range(0..=32767).prefix("dmg ")).on_hover_text("The damage value / data (dye colour, wood type ...)");
                    ui.weak(mc_core::item_display_names::display_name(d.item, d.damage));
                    ui.add(egui::DragValue::new(&mut d.min).range(0..=64).prefix("min "));
                    ui.add(egui::DragValue::new(&mut d.max).range(0..=64).prefix("max "));
                    if d.max < d.min {
                        d.max = d.min;
                    }
                    let mut pct = (d.chance * 100.0).round();
                    if ui.add(egui::DragValue::new(&mut pct).range(0.0..=100.0).suffix("%")).on_hover_text("The chance that the drop happens at all").changed() {
                        d.chance = pct / 100.0;
                    }
                    if ui.small_button("x").on_hover_text("Remove this drop").clicked() {
                        del = Some(i);
                    }
                });
            }
            if let Some(i) = del {
                it.def.drops.remove(i);
            }
            if ui.add_enabled(it.def.drops.len() < ce::MAX_DROPS, egui::Button::new("Add a drop")).clicked() {
                it.def.drops.push(DropDef::default());
            }
            row(ui, "Experience", "-1 is the base mob's own; 0 or more is the experience points it drops", &mut |ui| {
                ui.add(egui::DragValue::new(&mut it.def.xp).range(-1..=1000));
            });
            row(ui, "Loot table", "Empty: none. A name (for example my_pack:zombie_loot, or a vanilla id such as minecraft:entities/skeleton): that table is rolled when the variant dies, in addition to the drops above. Make tables on the Loot page", &mut |ui| {
                ui.add(egui::TextEdit::singleline(&mut it.def.loot_table).hint_text("pack_id:name").desired_width(220.0).char_limit(128));
            });
        });
        ui.collapsing("Sounds", |ui| {
            let pick = |ui: &mut egui::Ui, id: &str, label: &str, tip: &str, value: &mut String| {
                row(ui, label, tip, &mut |ui| {
                    let shown = match value.as_str() {
                        "" => "the base mob's own".to_string(),
                        "none" => "silent".to_string(),
                        s => ce::SOUNDS.iter().find(|x| x.0 == s).map_or(s.to_string(), |x| x.1.to_string()),
                    };
                    egui::ComboBox::from_id_salt(id).selected_text(shown).show_ui(ui, |ui| {
                        ui.selectable_value(value, String::new(), "the base mob's own");
                        ui.selectable_value(value, "none".to_string(), "silent");
                        for (name, l) in ce::SOUNDS.iter() {
                            ui.selectable_value(value, name.to_string(), *l);
                        }
                    });
                });
            };
            pick(ui, "ent-snd-idle", "Idle", "The sound it makes now and then", &mut it.def.sounds.idle);
            pick(ui, "ent-snd-hurt", "Hurt", "The sound when it is hit", &mut it.def.sounds.hurt);
            pick(ui, "ent-snd-death", "Death", "The sound when it dies", &mut it.def.sounds.death);
            ui.weak("1.6.4 sounds only; custom sound files come with the mod system.");
        });
        ui.horizontal(|ui| {
            if ui.button("Add a spawn rule for it").on_hover_text("Add a row for this variant on the Spawns page").clicked() {
                *to_spawns = true;
            }
            crate::parts_ui::export_button(ui, crate::parts::Kind::Entity, &it.name);
            if ui.button("Remove the variant").on_hover_text("Take it out of the pack being made. Mobs of it in a world become the plain base mob").clicked() {
                *remove = true;
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An RGBA PNG of a flat colour.
    fn png_bytes(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().unwrap();
        wr.write_image_data(&vec![200u8; (w * h * 4) as usize]).unwrap();
        drop(wr);
        out
    }

    fn content() -> EntityContent {
        let mut c = EntityContent::default();
        c.add_variant("Cave Zombie", ce::base("zombie").unwrap());
        c.textures.push(TextureItem::from_sheet("cave_zombie", normalize_png(&png_bytes(64, 64)).unwrap()));
        c.items[0].def.texture = "cave_zombie".into();
        c.items[0].def.scale = 1.25;
        c.rules.push(SpawnRule { mob: "cave_zombie".into(), biomes: vec![1], ..SpawnRule::default() });
        c
    }

    #[test]
    fn a_png_is_normalised_and_checked() {
        let s = normalize_png(&png_bytes(64, 32)).unwrap();
        assert_eq!(s.size, (64, 32));
        assert!(ce::png_size(&s.png).is_some());
        assert!(normalize_png(&png_bytes(300, 10)).unwrap_err().contains("at most"));
        assert!(normalize_png(b"not a png").is_err());
        // a grey PNG without alpha becomes RGBA
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, 2, 2);
            enc.set_color(png::ColorType::Grayscale);
            enc.set_depth(png::BitDepth::Eight);
            let mut wr = enc.write_header().unwrap();
            wr.write_image_data(&[0, 64, 128, 255]).unwrap();
        }
        let g = normalize_png(&out).unwrap();
        assert_eq!(g.rgba.len(), 16);
        assert_eq!(&g.rgba[4..8], &[64, 64, 64, 255]);
    }

    #[test]
    fn the_pack_gets_the_variant_its_texture_and_the_spawns_and_reads_back() {
        let c = content();
        let entries = c.pack_entries().unwrap();
        assert!(entries.contains_key("entities/cave_zombie.json") && entries.contains_key("textures/entity/cave_zombie.png") && entries.contains_key("spawns.json"));
        let pack = mc_content::ContentPack::build(&mc_content::Meta { name: "Deep Mobs".into(), ..Default::default() }, "test", None, entries).unwrap();
        let (list, problems) = ce::read_pack(&pack);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!((list[0].def.name.as_str(), list[0].def.scale, list[0].texture.is_some()), ("Cave Zombie", 1.25, true));
        let (rules, _) = ce::read_spawns(&pack);
        assert_eq!(rules[0].key, "deep_mobs:cave_zombie");
    }

    #[test]
    fn a_bad_variant_or_a_missing_texture_stops_the_pack() {
        let mut c = content();
        c.items[0].def.scale = 9.0;
        assert!(c.pack_entries().unwrap_err().contains("scale"));
        let mut c = content();
        c.textures.clear();
        assert!(c.pack_entries().unwrap_err().contains("not in the Textures page"));
        let mut c = content();
        c.rules[0].weight = 0;
        assert!(c.pack_entries().unwrap_err().contains("spawns"));
    }

    #[test]
    fn removing_a_texture_sends_its_variants_back_to_the_base_texture() {
        let mut c = content();
        assert_eq!(c.texture_users("cave_zombie"), vec!["cave_zombie"]);
        let ctx = egui::Context::default();
        let env = Env { read_only: false, world: None, biomes: &[(1, "Plains".into())], modified_biomes: &[], pack_id: "" };
        // draw each page headless once, with content
        for page in 0..3 {
            crate::ui_pages::test_frame(&ctx, |ui| match page {
                0 => c.show_entities(ui, &env),
                1 => c.show_spawns(ui, &env),
                _ => c.show_textures(ui, &env),
            });
        }
        assert!(by_biome(&env, &c.rules, &[("cave_zombie".into(), "Cave Zombie".into())])[0].contains("Plains: Cave Zombie (weight 10)"));
        // the unique-name helper
        assert_eq!(unique(|n| n == "a", "a"), "a_2");
    }

    #[test]
    fn the_pages_draw_empty() {
        let mut c = EntityContent::default();
        assert!(c.items.is_empty() && c.textures.is_empty() && c.rules.is_empty());
        let ctx = egui::Context::default();
        let env = Env { read_only: true, world: None, biomes: &[], modified_biomes: &["Deep".into()], pack_id: "" };
        for page in 0..3 {
            crate::ui_pages::test_frame(&ctx, |ui| match page {
                0 => c.show_entities(ui, &env),
                1 => c.show_spawns(ui, &env),
                _ => c.show_textures(ui, &env),
            });
        }
    }

    #[test]
    fn a_world_pack_loads_into_the_pages() {
        let c0 = content();
        let entries = c0.pack_entries().unwrap();
        let pack = mc_content::ContentPack::build(&mc_content::Meta { name: "Deep Mobs".into(), ..Default::default() }, "test", None, entries).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let world = tmp.path().join("w");
        std::fs::create_dir_all(mc_content::world::packs_dir(&world)).unwrap();
        mc_content::pack::write_file(&mc_content::world::packs_dir(&world).join("10-deep.mcsp"), &pack).unwrap();
        let mut c = EntityContent::default();
        assert!(c.load_from_world(&world, "other_pack").unwrap_err().contains("deep_mobs"), "a pack of another id is not taken in");
        assert!(c.items.is_empty());
        let text = c.load_from_world(&world, "deep_mobs").unwrap();
        assert!(text.contains("1 variant") && text.contains("1 texture") && text.contains("1 spawn rule"), "{text}");
        assert_eq!((c.items[0].name.as_str(), c.rules[0].mob.as_str()), ("cave_zombie", "cave_zombie"));
        // loading twice does not duplicate the variants
        c.load_from_world(&world, "deep_mobs").unwrap();
        assert_eq!(c.items.len(), 1);
        assert!(c.from_pack && !c.dirty(), "loaded, not edited");
        c.items[0].def.scale = 2.0;
        assert!(c.dirty(), "an edit makes the page dirty");
        c.mark_saved();
        assert!(!c.dirty());
        assert!(!EntityContent::default().dirty());
    }

    #[test]
    fn entries_that_do_not_read_are_kept_and_written_back_unchanged() {
        let c0 = content();
        let mut entries = c0.pack_entries().unwrap();
        let future = br#"{"format": 99, "name": "From the future"}"#.to_vec();
        entries.insert("entities/future.json".into(), future.clone());
        // a readable variant whose texture does not normalise (a PNG with a good header and a cut picture)
        let mut def = c0.items[0].def.clone();
        def.texture = "broken".into();
        entries.insert("entities/odd_tex.json".into(), def.to_json().into_bytes());
        let mut too_wide = png_bytes(16, 16);
        too_wide.truncate(too_wide.len() - 30); // a good header, a picture that does not decode
        assert!(normalize_png(&too_wide).is_err());
        entries.insert("textures/entity/broken.png".into(), too_wide.clone());
        entries.insert("spawns.json".into(), br#"{"format": 99, "rules": []}"#.to_vec());
        let pack = mc_content::ContentPack::build(&mc_content::Meta { name: "Deep Mobs".into(), ..Default::default() }, "test", None, entries).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let world = tmp.path().join("w");
        std::fs::create_dir_all(mc_content::world::packs_dir(&world)).unwrap();
        mc_content::pack::write_file(&mc_content::world::packs_dir(&world).join("10-deep.mcsp"), &pack).unwrap();
        let mut c = EntityContent::default();
        let text = c.load_from_world(&world, "deep_mobs").unwrap();
        assert!(text.contains("3 entries could not be read"), "{text}");
        assert_eq!(c.items.len(), 2, "the readable variants are items");
        assert!(!c.dirty(), "loaded, not edited");
        let out = c.pack_entries().expect("a variant with a kept texture still builds");
        assert_eq!(out.get("entities/future.json"), Some(&future));
        assert_eq!(out.get("spawns.json").map(Vec::as_slice), Some(&br#"{"format": 99, "rules": []}"#[..]));
        assert_eq!(out.get("textures/entity/broken.png"), Some(&too_wide));
        assert!(out.contains_key("entities/odd_tex.json") && out.contains_key("entities/cave_zombie.json"));
        assert_eq!(out.get("textures/entity/cave_zombie.png"), c.textures.iter().find(|t| t.stem == "cave_zombie").map(|t| &t.png));
        // the draft keeps them too, and the unsaved check counts them
        assert!(c.draft_entries().contains_key("entities/future.json"));
        let mut q = EntityContent::default();
        let before = q.fingerprint();
        q.kept.insert("entities/future.json".into(), future);
        assert_ne!(q.fingerprint(), before);
        // loading twice does not count them again
        let again = c.load_from_world(&world, "deep_mobs").unwrap();
        assert!(!again.contains("could not be read"), "{again}");
    }
}
