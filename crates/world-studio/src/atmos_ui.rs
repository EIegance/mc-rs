//! ATM-5: the Atmosphere page. Particle emitters and atmosphere profiles (where they apply, which emitters, which fog) for the biomes of the world, kept
//! in the pack's `particles/`, `atmosphere/` and `textures/particle/` sections (`mc_content::atmos`). The page is the editor and the pack's side of the
//! round trip; the 3D test bed with the live preview is [`crate::atmos_preview`].
//!
//! The page keeps what the game's files hold, so an export is a plain write of it ([`AtmosPage::pack_entries`]) and what the game reads is what the
//! page shows. A profile that lists no biome is a draft: it applies nowhere, so it is not exported (and the page says so).

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::Arc;

use egui::color_picker::{color_edit_button_rgb, color_edit_button_srgba, Alpha};
use egui::{Color32, Pos2, Rect, Sense, Ui, Vec2};
use mc_content::atmos::def::{
    normalize_biome_name, Area, Blend, Collide, ColorKey, CurveKey, EmitterDef, FogColor, FogDef, FrameMode, LightSource, ProfileDef, SpriteRef, Tint, TimeCond, Weather, WeatherCond, When, MAX_KEYS,
    MAX_PROFILE_EMITTERS,
};
use mc_content::atmos::{self, presets, AtmosSet};
use mc_worldgen_config::WorldgenConfig;

use crate::atmos_preview::{AtmosBed, BedIn, Controls, Feed};

// ------------------------------------------------------------------------------------------------------------------------------- the data

/// One emitter of the pack: the file name (without extension) and what it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct EmitterItem {
    pub name: String,
    pub def: EmitterDef,
}

/// One profile of the pack: the file name and what it holds. `from_regions` remembers which biome names came from a region pick (shown as such).
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileItem {
    pub name: String,
    pub def: ProfileDef,
    pub from_regions: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sel {
    None,
    Profile(usize),
    Emitter(usize),
}

/// What the page knows of the open config: the names it can attach a profile to.
#[derive(Clone, Debug, Default)]
pub struct WorldInfo {
    /// Id and name as a profile writes it (vanilla names, then the config's custom biomes by title).
    pub biomes: Vec<(i32, String)>,
    /// Region name and the biome names inside it (interior and edge ring), for "from region".
    pub regions: Vec<(String, Vec<String>)>,
    /// The custom biomes' names (a profile that lists one may replace the Deep's void dust).
    pub band_names: Vec<String>,
    /// (id, temperature, fog colour `0xRRGGBB`, 0 = none) of the custom biomes.
    pub band_temps: Vec<(u32, f32, u32)>,
    by_name: BTreeMap<String, u32>,
}

impl WorldInfo {
    pub fn of(cfg: &WorldgenConfig) -> WorldInfo {
        let mut info = WorldInfo::default();
        for (id, name) in mc_content::structures::StructureDef::vanilla_biomes() {
            info.biomes.push((*id, (*name).to_string()));
        }
        for b in &cfg.gen.band_biomes {
            let shown = if b.title.is_empty() { b.name.clone() } else { b.title.clone() };
            info.band_names.push(shown.clone());
            info.biomes.push((b.id, shown));
            info.band_temps.push((b.id as u32, b.temperature, b.colors.fog_or_sky() & 0xFF_FFFF));
        }
        for (i, r) in cfg.gen.layers.regions.iter().enumerate() {
            let mut ids = r.interior.biomes();
            ids.extend(r.edge_biome.as_ref().map(|e| e.biome));
            let mut names: Vec<String> = Vec::new();
            for id in ids {
                if let Some((_, n)) = info.biomes.iter().find(|(b, _)| *b == id) {
                    if !names.contains(n) {
                        names.push(n.clone());
                    }
                }
            }
            info.regions.push((if r.name.is_empty() { format!("Region {}", i + 1) } else { r.name.clone() }, names));
        }
        for (id, name) in &info.biomes {
            info.by_name.entry(normalize_biome_name(name)).or_insert(*id as u32);
        }
        // (a custom biome is known by its title, or its registry name when it has no title: the game knows no other, so neither does the page)
        info
    }

    /// The id a profile's biome name stands for in this config.
    pub fn lookup(&self, name: &str) -> Option<u32> {
        self.by_name.get(&normalize_biome_name(name)).copied()
    }

    pub fn id_of(&self, name: &str) -> Option<i32> {
        self.lookup(name).map(|i| i as i32)
    }

    fn fingerprint(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.biomes.hash(&mut h);
        for (id, t, fog) in &self.band_temps {
            id.hash(&mut h);
            t.to_bits().hash(&mut h);
            fog.hash(&mut h);
        }
        h.finish()
    }
}

/// What the page needs from the window.
pub struct Env<'a> {
    pub read_only: bool,
    pub world: Option<&'a Path>,
    /// The Studio is connected to a running server (the pack can be published live).
    pub connected: bool,
    pub pack_id: String,
    pub info: &'a WorldInfo,
}

/// What the page asks the window to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// Publish the pack to the connected server (the Pack page's Publish).
    Publish,
}

struct Cache {
    fp: u64,
    set: Arc<AtmosSet>,
    rev: u64,
    /// What was wrong with the parts that were left out of the preview, and the biome names this config does not have.
    problems: Vec<String>,
}

/// The picture caches of the editors (a strip's frames, the game's `particles.png`).
#[derive(Default)]
struct Pics {
    strips: HashMap<String, (u64, egui::TextureHandle)>,
    sheet: Option<Option<(egui::TextureHandle, [usize; 2])>>,
}

impl Pics {
    fn strip(&mut self, ctx: &egui::Context, stem: &str, png: &[u8]) -> Option<(egui::TextureId, [usize; 2])> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        png.hash(&mut h);
        let key = h.finish();
        if self.strips.get(stem).is_none_or(|(k, _)| *k != key) {
            let (w, hh, rgba) = crate::atlas3d::decode(png)?;
            let tex = ctx.load_texture(format!("atmos-ui-strip-{stem}"), egui::ColorImage::from_rgba_unmultiplied([w, hh], &rgba), egui::TextureOptions::NEAREST);
            self.strips.insert(stem.to_string(), (key, tex));
        }
        let (_, t) = self.strips.get(stem)?;
        let s = t.size();
        Some((t.id(), s))
    }

    fn sheet(&mut self, ctx: &egui::Context) -> Option<(egui::TextureId, [usize; 2])> {
        let entry = self.sheet.get_or_insert_with(|| {
            let (w, h, rgba) = crate::atlas3d::particle_sheet()?;
            Some((ctx.load_texture("atmos-ui-sheet", egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba), egui::TextureOptions::NEAREST), [w, h]))
        });
        entry.as_ref().map(|(t, s)| (t.id(), *s))
    }
}

pub struct AtmosPage {
    pub profiles: Vec<ProfileItem>,
    pub emitters: Vec<EmitterItem>,
    /// The strips of the pack by file stem (`textures/particle/<stem>.png`).
    pub textures: BTreeMap<String, Vec<u8>>,
    /// Content was loaded from the world's pack (an Apply replaces the pack's atmosphere sections rather than adding to them).
    pub from_pack: bool,
    pub controls: Controls,
    sel: Sel,
    msg: Option<(bool, String)>,
    new_name: String,
    preset_pick: usize,
    /// The filter of the biome picker.
    biome_filter: String,
    base_fp: u64,
    pics: Pics,
    cache: Option<Cache>,
    rev: u64,
    bed: Option<AtmosBed>,
    /// Entries of the world's pack that could not be read (a bad strip, a newer format): kept as they are and written back on an export, so an
    /// Apply or a Publish does not delete them.
    kept: BTreeMap<String, Vec<u8>>,
    /// The page's own undo (Ctrl+Z on this page leaves the world gen alone): the states before each change, newest last.
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    /// The state at the last settled frame.
    last: Option<Snap>,
}

/// What the page's undo keeps: the three lists of the page.
#[derive(Clone, PartialEq)]
struct Snap {
    profiles: Vec<ProfileItem>,
    emitters: Vec<EmitterItem>,
    textures: BTreeMap<String, Vec<u8>>,
}

/// How many steps the page's undo keeps.
const UNDO_DEPTH: usize = 64;

impl Default for AtmosPage {
    fn default() -> Self {
        AtmosPage {
            profiles: Vec::new(),
            emitters: Vec::new(),
            textures: BTreeMap::new(),
            from_pack: false,
            controls: Controls::default(),
            sel: Sel::None,
            msg: None,
            new_name: String::new(),
            preset_pick: 0,
            biome_filter: String::new(),
            base_fp: 0,
            pics: Pics::default(),
            cache: None,
            rev: 0,
            bed: None,
            kept: BTreeMap::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            last: None,
        }
    }
}

// ----------------------------------------------------------------------------------------------------------------------------- small helpers

/// `stem` if nothing has it, else `stem-2`, `stem-3` ...
pub fn unique(taken: impl Fn(&str) -> bool, stem: &str) -> String {
    if !taken(stem) {
        return stem.to_string();
    }
    (2..).map(|n| format!("{stem}-{n}")).find(|c| !taken(c)).expect("a free name")
}

/// A file stem from a title: lower case letters, digits, `_` and `-` (spaces become `-`), at most 40 characters, never empty.
pub fn stem_of(title: &str) -> String {
    let mut out = String::new();
    for c in title.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if c == '_' {
            out.push('_');
        } else if matches!(c, ' ' | '-') && !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').chars().take(40).collect::<String>();
    if out.is_empty() {
        "atmosphere".into()
    } else {
        out
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

/// The entries of one emitter and its strip.
fn emitter_entries(name: &str, def: &EmitterDef, textures: &BTreeMap<String, Vec<u8>>) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut m = BTreeMap::new();
    def.validate().map_err(|e| format!("emitter \"{name}\": {e}"))?;
    if let SpriteRef::Pack(stem) = def.sprite_ref()? {
        let Some(png) = textures.get(&stem) else { return Err(format!("emitter \"{name}\" uses the strip \"{stem}\", which the page does not have")) };
        atmos::check_strip(png, def.frames).map_err(|e| format!("strip \"{stem}\": {e}"))?;
        if png.len() as u64 > atmos::MAX_STRIP_BYTES {
            return Err(format!("strip \"{stem}\" is {} bytes (at most {})", png.len(), atmos::MAX_STRIP_BYTES));
        }
        m.insert(atmos::texture_path(&stem), png.clone());
    }
    m.insert(atmos::emitter_path(name), def.to_json().into_bytes());
    Ok(m)
}

fn when_text(w: &When) -> String {
    let mut v: Vec<&str> = Vec::new();
    match w.time {
        TimeCond::Any => {}
        TimeCond::Day => v.push("day"),
        TimeCond::Night => v.push("night"),
        TimeCond::DuskDawn => v.push("dusk and dawn"),
    }
    match w.weather {
        WeatherCond::Any => {}
        WeatherCond::Clear => v.push("clear"),
        WeatherCond::Rain => v.push("rain"),
        WeatherCond::Thunder => v.push("thunder"),
        WeatherCond::Snow => v.push("snow"),
    }
    if w.y.is_some() || w.depth_below_surface.is_some() {
        v.push("by height");
    }
    if w.dimension.is_some() {
        v.push("one dimension");
    }
    v.join(", ")
}

impl AtmosPage {
    // ---------------------------------------------------------------------------------------------------------------------------- the pack

    /// The pack entries of the page: every profile that lists a biome with its emitters and strips, and every emitter no exported profile uses.
    /// Strict: `Err` names the first thing that is wrong. A profile without biomes is a draft and is left out.
    pub fn pack_entries(&self) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let (m, problems) = self.entries(true);
        match problems.into_iter().next() {
            Some(p) => Err(p),
            None => Ok(m),
        }
    }

    /// What the recovery draft keeps: the parts that are valid (a part that is wrong is left out alone, not the page).
    pub fn draft_entries(&self) -> BTreeMap<String, Vec<u8>> {
        self.entries(false).0
    }

    /// The entries the preview reads: as [`pack_entries`](Self::pack_entries), but a part that is wrong is left out and named instead of stopping all.
    fn entries(&self, strict: bool) -> (BTreeMap<String, Vec<u8>>, Vec<String>) {
        let mut out = self.kept.clone();
        let mut problems = Vec::new();
        let emitters: Vec<(&str, &EmitterDef)> = self.emitters.iter().map(|e| (e.name.as_str(), &e.def)).collect();
        let textures: Vec<(&str, &[u8])> = self.textures.iter().map(|(k, v)| (k.as_str(), v.as_slice())).collect();
        let mut used: Vec<&str> = Vec::new();
        for p in &self.profiles {
            if p.def.biomes.is_empty() {
                continue;
            }
            match atmos::pack_entries(&p.name, &p.def, &emitters, &textures) {
                Ok(m) => {
                    out.extend(m);
                    used.extend(p.def.emitters.iter().map(String::as_str));
                }
                Err(e) => problems.push(format!("atmosphere \"{}\": {e}", p.name)),
            }
        }
        for e in &self.emitters {
            if used.contains(&e.name.as_str()) {
                continue;
            }
            match emitter_entries(&e.name, &e.def, &self.textures) {
                Ok(m) => out.extend(m),
                Err(err) => problems.push(err),
            }
        }
        let tex_bytes: u64 = out.iter().filter(|(k, _)| k.starts_with("textures/particle/")).map(|(_, v)| v.len() as u64).sum();
        if tex_bytes > atmos::MAX_TEXTURE_BYTES {
            problems.push(format!("the particle strips are {tex_bytes} bytes in all (at most {})", atmos::MAX_TEXTURE_BYTES));
        }
        if strict && self.emitters.len() + self.profiles.len() > 4096 {
            problems.push("more than 4096 atmosphere files".into());
        }
        (out, problems)
    }

    /// What the page would write into a pack, as one number (0: nothing).
    pub fn fingerprint(&self) -> u64 {
        let base = crate::content_ui::fingerprint(self.pack_entries());
        // a profile without biomes is a draft that no export holds: it still counts as work that closing would lose
        let drafts: Vec<&ProfileItem> = self.profiles.iter().filter(|p| p.def.biomes.is_empty()).collect();
        if drafts.is_empty() {
            return base;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        base.hash(&mut h);
        for p in drafts {
            p.name.hash(&mut h);
            p.def.to_json().hash(&mut h);
        }
        h.finish().max(1)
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

    /// The pack sections this page writes (an Apply replaces them).
    pub fn sections() -> [mc_content::pack::Section; 3] {
        use mc_content::pack::Section;
        [Section::Particles, Section::Atmosphere, Section::ParticleTextures]
    }

    /// Takes in what a pack holds (the parts the page does not have yet): the world's pack, or an imported part.
    pub fn add_read(&mut self, read: atmos::PackAtmos) -> usize {
        let mut n = 0;
        for (name, mut def, texture) in read.emitters {
            if self.emitters.iter().any(|e| e.name == name) {
                continue;
            }
            if let (SpriteRef::Pack(stem), Some(png)) = (def.sprite_ref().unwrap_or(SpriteRef::Vanilla(0)), texture) {
                // (a strip of the same name but another picture is already on the page: the incoming one gets a name of its own)
                let own = unique(|n| self.textures.get(n).is_some_and(|old| *old != png), &stem);
                if own != stem {
                    def.sprite = own.clone();
                }
                self.textures.entry(own).or_insert(png);
            }
            self.emitters.push(EmitterItem { name, def });
            n += 1;
        }
        for (name, def) in read.profiles {
            if !self.profiles.iter().any(|p| p.name == name) {
                self.profiles.push(ProfileItem { name, def, from_regions: BTreeMap::new() });
                n += 1;
            }
        }
        if self.sel == Sel::None {
            self.sel = if self.profiles.is_empty() { if self.emitters.is_empty() { Sel::None } else { Sel::Emitter(0) } } else { Sel::Profile(0) };
        }
        n
    }

    /// Add what the world's pack `pack_id` holds (the parts the page does not have yet).
    pub fn load_from_world(&mut self, folder: &Path, pack_id: &str) -> Result<String, String> {
        let Some(c) = mc_content::world::open(folder)? else { return Err("This world has no content packs.".into()) };
        crate::content_ui::pack_in(&c, pack_id)?;
        let clean = !self.dirty();
        let mut n = 0;
        let mut problems = Vec::new();
        for lp in c.active().filter(|p| p.pack.manifest.id == pack_id) {
            let mut read = atmos::read_pack(&lp.pack);
            problems.append(&mut read.problems);
            n += self.add_read(read);
            self.keep_unread(&lp.pack.entries);
        }
        self.from_pack = true;
        if clean {
            self.mark_saved();
        }
        let mut text = format!("Loaded {n} part{} from the world's pack.", plural(n));
        if let Some(p) = problems.first() {
            text.push_str(&format!(" {} part{} could not be read and stay in the pack as they are: {p}", problems.len(), plural(problems.len())));
        }
        Ok(text)
    }

    /// Keeps the atmosphere entries of a loaded pack that the page holds no item for (they did not read): an export writes them back unchanged.
    fn keep_unread(&mut self, entries: &BTreeMap<String, Vec<u8>>) {
        for (path, data) in entries {
            let owned = if let Some(n) = path.strip_prefix("particles/").and_then(|r| r.strip_suffix(".json")) {
                self.emitters.iter().any(|e| e.name == n)
            } else if let Some(n) = path.strip_prefix("atmosphere/").and_then(|r| r.strip_suffix(".json")) {
                self.profiles.iter().any(|p| p.name == n)
            } else if let Some(n) = path.strip_prefix("textures/particle/").and_then(|r| r.strip_suffix(".png")) {
                self.textures.contains_key(n)
            } else {
                continue;
            };
            if !owned {
                self.kept.insert(path.clone(), data.clone());
            }
        }
    }

    /// A new, empty profile named from `title`.
    pub fn add_profile(&mut self, title: &str) -> usize {
        let name = unique(|n| self.profiles.iter().any(|p| p.name == n), &stem_of(title));
        let def = ProfileDef { name: title.trim().chars().take(48).collect(), ..ProfileDef::default() };
        self.profiles.push(ProfileItem { name, def, from_regions: BTreeMap::new() });
        self.profiles.len() - 1
    }

    /// A new emitter (a vanilla spark frame, a short life) named from `title`.
    pub fn add_emitter(&mut self, title: &str) -> usize {
        let name = unique(|n| self.emitters.iter().any(|e| e.name == n), &stem_of(title));
        let def = EmitterDef { name: title.trim().chars().take(48).collect(), ..EmitterDef::default() };
        self.emitters.push(EmitterItem { name, def });
        self.emitters.len() - 1
    }

    /// Copies preset `i` into the page (its emitters and profile, renamed on a clash); the profile has no biomes yet. Returns the profile's index.
    pub fn add_preset(&mut self, i: usize) -> Result<usize, String> {
        let Some(p) = presets::all().get(i) else { return Err("no such preset".into()) };
        p.validate()?;
        let mut renamed: BTreeMap<String, String> = BTreeMap::new();
        for (n, e) in &p.emitters {
            let name = unique(|x| self.emitters.iter().any(|e| e.name == x), n);
            renamed.insert(n.clone(), name.clone());
            self.emitters.push(EmitterItem { name, def: e.clone() });
        }
        let mut def = p.profile.clone();
        def.emitters = def.emitters.iter().map(|e| renamed.get(e).cloned().unwrap_or_else(|| e.clone())).collect();
        if def.name.is_empty() {
            def.name = p.title.clone();
        }
        let name = unique(|n| self.profiles.iter().any(|x| x.name == n), &p.id);
        self.profiles.push(ProfileItem { name, def, from_regions: BTreeMap::new() });
        Ok(self.profiles.len() - 1)
    }

    /// Adds `names` to profile `pi`'s biomes (the ones it does not list yet); `region` says they came from a region pick.
    pub fn add_biomes(&mut self, pi: usize, names: &[String], region: Option<&str>) -> usize {
        let Some(p) = self.profiles.get_mut(pi) else { return 0 };
        let mut n = 0;
        for name in names {
            let key = normalize_biome_name(name);
            if p.def.biomes.iter().any(|b| normalize_biome_name(b) == key) || p.def.biomes.len() >= mc_content::atmos::def::MAX_PROFILE_BIOMES {
                continue;
            }
            p.def.biomes.push(name.clone());
            if let Some(r) = region {
                p.from_regions.insert(name.clone(), r.to_string());
            }
            n += 1;
        }
        n
    }

    /// The bytes of a strip file, after a look at its size (a huge file is never read).
    pub fn read_strip_file(path: &Path) -> Result<Vec<u8>, String> {
        let len = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
        if len > atmos::MAX_STRIP_BYTES {
            return Err(format!("the file is {len} bytes; a strip may be at most {}", atmos::MAX_STRIP_BYTES));
        }
        std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Imports `png` as the strip `stem`: checked, and the emitter's frames follow the strip.
    pub fn import_strip(&mut self, ei: usize, file_stem: &str, png: Vec<u8>) -> Result<String, String> {
        let Some((w, h)) = mc_content::entities::png_size(&png) else { return Err("not a PNG file".into()) };
        if h == 0 || w % h != 0 {
            return Err(format!("the picture is {w}x{h}; a strip is square frames side by side, so its width must be a multiple of its height"));
        }
        let frames = w / h;
        if frames == 0 || frames > mc_content::atmos::def::MAX_FRAMES {
            return Err(format!("the picture is {w}x{h}: {frames} frames; at most {}", mc_content::atmos::def::MAX_FRAMES));
        }
        atmos::check_strip(&png, frames)?;
        if png.len() as u64 > atmos::MAX_STRIP_BYTES {
            return Err(format!("the file is {} bytes; a strip may be at most {}", png.len(), atmos::MAX_STRIP_BYTES));
        }
        // (the header was fine; a damaged body would draw nothing, in the preview and in the game)
        if crate::atlas3d::decode(&png).is_none() {
            return Err("the PNG does not decode (the picture is damaged or in a format the game cannot read)".into());
        }
        let stem = unique(|n| self.textures.get(n).is_some_and(|old| *old != png), &stem_of(file_stem));
        self.textures.insert(stem.clone(), png);
        if let Some(e) = self.emitters.get_mut(ei) {
            e.def.sprite = stem.clone();
            e.def.frames = frames;
        }
        Ok(format!("Imported {stem}: {frames} frame{} of {h}x{h}.", plural(frames as usize)))
    }

    // -------------------------------------------------------------------------------------------------------------------------------- undo

    fn snap(&self) -> Snap {
        Snap { profiles: self.profiles.clone(), emitters: self.emitters.clone(), textures: self.textures.clone() }
    }

    fn restore(&mut self, s: Snap) {
        self.profiles = s.profiles;
        self.emitters = s.emitters;
        self.textures = s.textures;
        self.sel = Sel::None;
        self.last = Some(self.snap());
    }

    /// Records the state before a change as an undo step. A drag (the pointer is down) is one step, taken when it ends.
    fn track(&mut self, settled: bool) {
        if !settled {
            return;
        }
        let same = self.last.as_ref().is_some_and(|l| l.profiles == self.profiles && l.emitters == self.emitters && l.textures == self.textures);
        if same {
            return;
        }
        if let Some(prev) = self.last.replace(self.snap()) {
            self.undo.push(prev);
            if self.undo.len() > UNDO_DEPTH {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }

    /// Ctrl+Z on this page: back to the state before the last change. False: nothing to undo.
    pub fn undo(&mut self) -> bool {
        self.track(true);
        let Some(prev) = self.undo.pop() else { return false };
        self.redo.push(self.snap());
        self.restore(prev);
        self.msg = Some((true, "Undid the last change.".into()));
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else { return false };
        self.undo.push(self.snap());
        self.restore(next);
        self.msg = Some((true, "Redid the change.".into()));
        true
    }

    // --------------------------------------------------------------------------------------------------------------------------- the preview

    /// The set the preview runs: the page's own export, read as the game reads it, with the biome names resolved against this config. `None` when no
    /// profile lists a biome.
    pub fn feed(&mut self, info: &WorldInfo) -> Option<Feed> {
        let (entries, mut problems) = self.entries(false);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for (k, v) in &entries {
            k.hash(&mut h);
            v.hash(&mut h);
        }
        info.fingerprint().hash(&mut h);
        let fp = h.finish();
        if self.cache.as_ref().is_none_or(|c| c.fp != fp) {
            let mut set = AtmosSet::from_entries("preview", &entries);
            set.resolve_biomes(|n| info.lookup(n));
            problems.append(&mut set.problems.clone());
            self.rev += 1;
            self.cache = Some(Cache { fp, set: Arc::new(set), rev: self.rev, problems });
        }
        let c = self.cache.as_ref()?;
        (!c.set.profiles.is_empty()).then(|| Feed { set: c.set.clone(), rev: c.rev, settings: self.controls.settings })
    }

    /// The biomes the test bed can force, as ids with their names: those of the selected profile, of the profiles that run the selected emitter, or
    /// (nothing selected, or no profile runs the emitter) of every profile.
    fn preview_biomes(&self, info: &WorldInfo) -> Vec<(i32, String)> {
        let relevant: Vec<&ProfileItem> = match self.sel {
            Sel::Profile(i) => self.profiles.get(i).into_iter().collect(),
            Sel::Emitter(i) => {
                let users: Vec<&ProfileItem> = self.emitters.get(i).map(|e| self.profiles.iter().filter(|p| p.def.emitters.contains(&e.name)).collect()).unwrap_or_default();
                if users.is_empty() {
                    self.profiles.iter().collect()
                } else {
                    users
                }
            }
            Sel::None => self.profiles.iter().collect(),
        };
        let mut out: Vec<(i32, String)> = Vec::new();
        for p in relevant {
            for b in &p.def.biomes {
                if let Some(id) = info.id_of(b) {
                    if !out.iter().any(|(i, _)| *i == id) {
                        out.push((id, b.clone()));
                    }
                }
            }
        }
        out
    }

    /// The 3D preview (the Atmosphere tab of the viewport).
    pub fn show_preview(&mut self, ui: &mut Ui, input: &BedInputs, info: &WorldInfo, look: &crate::vk3d::ViewLook) {
        let feed = self.feed(info);
        let biomes = self.preview_biomes(info);
        let note = match (&feed, self.profiles.is_empty()) {
            (None, true) => Some("No profile yet: add one on the page, or start from a preset, then give it biomes."),
            (None, false) => Some("No profile lists a biome of this config yet: add biomes to a profile to see it here."),
            _ => None,
        };
        let problems: Vec<String> = self.cache.as_ref().map(|c| c.problems.clone()).unwrap_or_default();
        let bed = self.bed.get_or_insert_with(AtmosBed::new);
        bed.sync_look(look);
        bed.show(
            ui,
            &BedIn { gen: input.gen, hash: input.hash, valid: input.valid, cfg: input.cfg, map_seed: input.map_seed, feed, biomes: &biomes, bands: &info.band_temps, note, problems: &problems },
            &mut self.controls,
        );
    }

    /// The preview's view (for the screenshot hook and the status bar).
    pub fn bed_mut(&mut self) -> Option<&mut AtmosBed> {
        self.bed.as_mut()
    }

    /// For screenshots: `MC_STUDIO_ATMOS="preset=spore_forest;biome=Forest;time=18000;weather=rain;bed=<3d spec>"`. Presets are added and attached to `biome`
    /// (every `;`-separated piece may repeat).
    pub fn apply_spec(&mut self, spec: &str, info: &WorldInfo) {
        let mut last = None;
        for kv in spec.split(';') {
            let Some((k, v)) = kv.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "preset" => {
                    if let Some(i) = presets::all().iter().position(|p| p.id == v) {
                        last = self.add_preset(i).ok();
                    }
                }
                "biome" => {
                    if let Some(pi) = last {
                        self.add_biomes(pi, &[v.to_string()], None);
                        if let Some(id) = info.id_of(v) {
                            self.controls.biome = Some(id);
                        }
                        self.sel = Sel::Profile(pi);
                    }
                }
                "time" => self.controls.settings.time = v.parse().unwrap_or(6000),
                "weather" => {
                    self.controls.settings.weather = match v {
                        "rain" | "snow" => Weather::Rain,
                        "thunder" => Weather::Thunder,
                        _ => Weather::Clear,
                    }
                }
                "wind" => self.controls.settings.wind = v.parse().unwrap_or(1.0),
                // a screenshot helper: every emitter's size times this (the presets' sprites are small specks; at 3 they read in a still picture)
                "scale" => {
                    let k: f32 = v.parse().unwrap_or(1.0);
                    for e in &mut self.emitters {
                        e.def.size = [(e.def.size[0] * k).clamp(0.01, 1.0), (e.def.size[1] * k).clamp(0.01, 1.0)];
                    }
                }
                // screenshot helpers: every profile's fog "Most opaque" and "Density"
                "fog_opacity" => {
                    for f in self.profiles.iter_mut().filter_map(|p| p.def.fog.as_mut()) {
                        f.max_opacity = v.parse().unwrap_or(f.max_opacity);
                    }
                }
                "fog_density" => {
                    for f in self.profiles.iter_mut().filter_map(|p| p.def.fog.as_mut()) {
                        f.density = v.parse().unwrap_or(f.density);
                    }
                }
                "radius" => self.controls.radius_chunks = v.parse().unwrap_or(3),
                "select" => {
                    if let Some(i) = self.profiles.iter().position(|p| p.name == v) {
                        self.sel = Sel::Profile(i);
                    } else if let Some(i) = self.emitters.iter().position(|e| e.name == v) {
                        self.sel = Sel::Emitter(i);
                    }
                }
                "bed" => self.controls.bed_spec = Some(v.replace(',', ";")),
                // "border=3" starts the fly camera 3 blocks before the border, "border=20,walk" 20 blocks before it and walking on
                "border" => {
                    let mut it = v.split(',');
                    let before = it.next().and_then(|n| n.trim().parse().ok()).unwrap_or(20);
                    self.controls.start_border = Some((before, it.next().is_some_and(|w| w.trim() == "walk")));
                }
                _ => {}
            }
        }
    }

    // ---------------------------------------------------------------------------------------------------------------------------------- page

    pub fn show(&mut self, ui: &mut Ui, env: &Env) -> Option<Action> {
        let mut action = None;
        crate::theme::heading(ui, "Atmosphere");
        ui.label("Particles and haze for the biomes of the world: emitters (what is drawn and how it moves), and profiles that attach emitters and a fog to biomes. They go into the pack when the Pack page exports, applies or publishes. The viewport's Atmosphere tab shows them live in a test bed, with the biome border to cross.");
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!env.read_only, |ui| {
                ui.label("New profile").on_hover_text("A profile attaches emitters and a fog to biomes. Name it, then pick its biomes and emitters");
                ui.add(egui::TextEdit::singleline(&mut self.new_name).hint_text("name, for example Spore forest").desired_width(170.0).char_limit(48));
                if ui.button("Add profile").on_hover_text("An empty profile: it applies nowhere until it has biomes").clicked() {
                    if self.new_name.trim().is_empty() {
                        self.msg = Some((false, "Give the profile a name first.".into()));
                    } else {
                        let i = self.add_profile(&self.new_name.clone());
                        self.sel = Sel::Profile(i);
                        self.msg = Some((true, "Added the profile: give it biomes and emitters below.".into()));
                        self.new_name.clear();
                    }
                }
                if ui.button("Add emitter").on_hover_text("An empty emitter with the name on the left; a profile uses it by name").clicked() {
                    if self.new_name.trim().is_empty() {
                        self.msg = Some((false, "Give the emitter a name first.".into()));
                    } else {
                        let i = self.add_emitter(&self.new_name.clone());
                        self.sel = Sel::Emitter(i);
                        self.new_name.clear();
                    }
                }
                ui.separator();
                ui.label("Preset").on_hover_text("Ready-made atmospheres. A preset is copied into the page (nothing is attached to a biome until you pick biomes)");
                let all = presets::all();
                self.preset_pick = self.preset_pick.min(all.len().saturating_sub(1));
                egui::ComboBox::from_id_salt("atmos-preset").selected_text(all[self.preset_pick].title.as_str()).width(150.0).show_ui(ui, |ui| {
                    for (i, p) in all.iter().enumerate() {
                        ui.selectable_value(&mut self.preset_pick, i, p.title.as_str()).on_hover_text(p.description.as_str());
                    }
                });
                if ui.button("Add from preset").on_hover_text(all[self.preset_pick].description.as_str()).clicked() {
                    match self.add_preset(self.preset_pick) {
                        Ok(i) => {
                            self.sel = Sel::Profile(i);
                            self.msg = Some((true, format!("Added {}: pick the biomes it applies to.", all[self.preset_pick].title)));
                        }
                        Err(e) => self.msg = Some((false, e)),
                    }
                }
            });
            if let Some(folder) = env.world {
                if ui.button("Load from this world's packs").on_hover_text("Add the atmosphere of the world's pack with this pack's id (the Pack page), to change it").clicked() {
                    self.msg = Some(match self.load_from_world(folder, &env.pack_id) {
                        Ok(t) => (true, t),
                        Err(e) => (false, e),
                    });
                }
            }
            if env.connected && ui.button("Publish to the server").on_hover_text("Publish this page's content to the server's pack with this pack's id (the world gen is not touched)").clicked() {
                action = Some(Action::Publish);
            }
        });
        if let Some((ok, text)) = &self.msg {
            let color = if *ok { ui.visuals().text_color() } else { ui.visuals().error_fg_color };
            ui.colored_label(color, text);
        }
        if let Err(e) = self.pack_entries() {
            ui.colored_label(ui.visuals().error_fg_color, format!("The pack cannot be built yet: {e}"));
        }
        ui.separator();
        self.list(ui, env);
        ui.separator();
        match self.sel {
            Sel::Profile(i) if i < self.profiles.len() => ui.add_enabled_ui(!env.read_only, |ui| self.profile_editor(ui, i, env)).inner,
            Sel::Emitter(i) if i < self.emitters.len() => ui.add_enabled_ui(!env.read_only, |ui| self.emitter_editor(ui, i)).inner,
            _ => {
                self.sel = Sel::None;
                ui.weak("Select a profile or an emitter, or add one.");
            }
        }
        let settled = !ui.ctx().input(|i| i.pointer.any_down());
        self.track(settled);
        action
    }

    fn list(&mut self, ui: &mut Ui, env: &Env) {
        let _ = env;
        if self.profiles.is_empty() && self.emitters.is_empty() {
            ui.weak("Nothing yet. Start from a preset, or add a profile and an emitter.");
            return;
        }
        ui.strong("Profiles");
        let mut pick = None;
        for (i, p) in self.profiles.iter().enumerate() {
            let mut what = format!("{} biome{}, {} emitter{}", p.def.biomes.len(), plural(p.def.biomes.len()), p.def.emitters.len(), plural(p.def.emitters.len()));
            if p.def.fog.is_some() {
                what.push_str(", fog");
            }
            if p.def.biomes.is_empty() {
                what.push_str(" - not exported until it has a biome");
            }
            if ui.selectable_label(self.sel == Sel::Profile(i), format!("{}   {what}", if p.def.name.is_empty() { &p.name } else { &p.def.name })).clicked() {
                pick = Some(Sel::Profile(i));
            }
        }
        if self.profiles.is_empty() {
            ui.weak("No profile: the emitters below are written to the pack but apply nowhere.");
        }
        ui.strong("Emitters");
        for (i, e) in self.emitters.iter().enumerate() {
            let used = self.profiles.iter().filter(|p| p.def.emitters.contains(&e.name)).count();
            let what = if used == 0 { "not in a profile".to_string() } else { format!("in {used} profile{}", plural(used)) };
            if ui.selectable_label(self.sel == Sel::Emitter(i), format!("{}   {what}", if e.def.name.is_empty() { &e.name } else { &e.def.name })).clicked() {
                pick = Some(Sel::Emitter(i));
            }
        }
        if let Some(p) = pick {
            self.sel = p;
        }
    }

    // ---------------------------------------------------------------------------------------------------------------------------- profile

    fn profile_editor(&mut self, ui: &mut Ui, pi: usize, env: &Env) {
        let info = env.info;
        let emitter_names: Vec<String> = self.emitters.iter().map(|e| e.name.clone()).collect();
        let mut remove = false;
        let mut jump = None;
        let mut add_names: Vec<String> = Vec::new();
        let mut add_region: Option<(String, Vec<String>)> = None;
        {
            let p = &mut self.profiles[pi];
            crate::theme::heading(ui, &format!("Profile: {}", p.name));
            egui::Grid::new(("atmos-profile", pi)).num_columns(2).spacing([10.0, 5.0]).show(ui, |ui| {
                ui.label("Title").on_hover_text("The name shown in the Studio (the file is atmosphere/<name>.json)");
                ui.add(egui::TextEdit::singleline(&mut p.def.name).desired_width(240.0).char_limit(48));
                ui.end_row();
            });
            // biomes
            ui.add_space(4.0);
            ui.strong("Biomes").on_hover_text("Where this profile applies: by biome name, vertical (band) biomes included. A region expands to the biomes inside it");
            let mut drop = None;
            for (i, b) in p.def.biomes.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(b);
                    if let Some(r) = p.from_regions.get(b) {
                        ui.weak(format!("from region {r}"));
                    }
                    if info.lookup(b).is_none() {
                        ui.colored_label(crate::theme::warn(ui), "not a biome of this config: the game ignores it with a warning");
                    }
                    if ui.small_button("Remove").clicked() {
                        drop = Some(i);
                    }
                });
            }
            if let Some(i) = drop {
                let gone = p.def.biomes.remove(i);
                p.from_regions.remove(&gone);
            }
            if p.def.biomes.is_empty() {
                ui.colored_label(crate::theme::warn(ui), "No biome yet: this profile applies nowhere and is not written to the pack.");
            }
            let draft = p.def.biomes.is_empty();
            let filter = &mut self.biome_filter;
            egui::CollapsingHeader::new("Add biomes").id_salt(("atmos-add-biomes", pi)).default_open(draft).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Filter");
                    ui.add(egui::TextEdit::singleline(&mut *filter).desired_width(170.0).hint_text("part of a name"));
                });
                let f = filter.trim().to_lowercase();
                ui.horizontal_wrapped(|ui| {
                    for (_, name) in &info.biomes {
                        let listed = p.def.biomes.iter().any(|b| normalize_biome_name(b) == normalize_biome_name(name));
                        if listed || (!f.is_empty() && !name.to_lowercase().contains(&f)) {
                            continue;
                        }
                        if ui.button(name).on_hover_text("Add this biome to the profile").clicked() {
                            add_names.push(name.clone());
                        }
                    }
                });
                if !info.regions.is_empty() {
                    ui.label("Regions").on_hover_text("A region of the world gen config: its biomes (inside and the edge ring) are added, and the profile then applies in those biomes everywhere");
                    ui.horizontal_wrapped(|ui| {
                        for (name, biomes) in &info.regions {
                            let label = format!("{name} ({} biome{})", biomes.len(), plural(biomes.len()));
                            if ui.button(label).on_hover_text(biomes.join(", ")).clicked() {
                                add_region = Some((name.clone(), biomes.clone()));
                            }
                        }
                    });
                }
            });
            // emitters
            ui.add_space(4.0);
            ui.strong("Emitters").on_hover_text("The emitters this profile runs (at most 8 per profile, 8 running at once)");
            if emitter_names.is_empty() {
                ui.weak("No emitter yet: add one with the button at the top.");
            }
            for name in &emitter_names {
                let mut on = p.def.emitters.contains(name);
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut on, name.as_str()).changed() {
                        if on {
                            if p.def.emitters.len() < MAX_PROFILE_EMITTERS {
                                p.def.emitters.push(name.clone());
                            }
                        } else {
                            p.def.emitters.retain(|e| e != name);
                        }
                    }
                    if ui.small_button("Edit").clicked() {
                        jump = Some(name.clone());
                    }
                });
            }
            // fog
            ui.add_space(4.0);
            let mut fog_on = p.def.fog.is_some();
            if ui.checkbox(&mut fog_on, "Fog").on_hover_text("A haze over the biome. The preview shows the Simple tier (a tint and a nearer fog end); the volumetric tier is not built yet").changed() {
                p.def.fog = fog_on.then(FogDef::default);
            }
            if let Some(f) = p.def.fog.as_mut() {
                fog_editor(ui, pi, f);
            }
            // the Deep's dust
            let has_band = p.def.biomes.iter().any(|b| info.band_names.iter().any(|n| normalize_biome_name(n) == normalize_biome_name(b)));
            if has_band {
                ui.add_space(4.0);
                ui.checkbox(&mut p.def.replaces_void_dust, "Replace the Deep's void dust").on_hover_text("In these biomes the vanilla dust that floats below y 0 is switched off, so this profile's particles are the only ones there (when they are drawn)");
            }
            ui.add_space(4.0);
            let check = if p.def.biomes.is_empty() { p.def.validate_template() } else { p.def.validate() };
            if let Err(e) = check {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            if ui.button("Remove this profile").on_hover_text("The emitters stay").clicked() {
                remove = true;
            }
        }
        if !add_names.is_empty() {
            self.add_biomes(pi, &add_names, None);
        }
        if let Some((name, names)) = add_region {
            let n = self.add_biomes(pi, &names, Some(&name));
            self.msg = Some((true, format!("Added {n} biome{} from region {name}.", plural(n))));
        }
        if let Some(name) = jump {
            if let Some(i) = self.emitters.iter().position(|e| e.name == name) {
                self.sel = Sel::Emitter(i);
            }
        }
        if remove {
            self.profiles.remove(pi);
            self.sel = Sel::None;
            self.msg = Some((true, "Removed the profile. Ctrl+Z brings it back.".into()));
        }
    }

    // ---------------------------------------------------------------------------------------------------------------------------- emitter

    fn emitter_editor(&mut self, ui: &mut Ui, ei: usize) {
        let ctx = ui.ctx().clone();
        let mut remove = false;
        let mut import = false;
        let strips: Vec<String> = self.textures.keys().cloned().collect();
        let preview = {
            let e = &self.emitters[ei];
            match e.def.sprite_ref() {
                Ok(SpriteRef::Pack(stem)) => self.textures.get(&stem).cloned().map(|png| (stem, png)),
                _ => None,
            }
        };
        let strip_pic = preview.and_then(|(stem, png)| self.pics.strip(&ctx, &stem, &png).map(|t| (stem, t)));
        let sheet = self.pics.sheet(&ctx);
        let users: Vec<String> = self.profiles.iter().filter(|p| p.def.emitters.contains(&self.emitters[ei].name)).map(|p| p.name.clone()).collect();
        {
            let item = &mut self.emitters[ei];
            crate::theme::heading(ui, &format!("Emitter: {}", item.name));
            if !users.is_empty() {
                ui.weak(format!("Used by {}", users.join(", ")));
            }
            let d = EmitterDef::default();
            let e = &mut item.def;
            egui::CollapsingHeader::new("Look").default_open(true).show(ui, |ui| {
                egui::Grid::new(("atmos-look", ei)).num_columns(2).spacing([10.0, 5.0]).show(ui, |ui| {
                    ui.label("Title").on_hover_text("The name shown in the Studio");
                    ui.add(egui::TextEdit::singleline(&mut e.name).desired_width(200.0).char_limit(48));
                    ui.end_row();
                    pair_f32(ui, "Size", "Edge length in blocks, a random value between the two for each particle (at most 1)", &mut e.size, 0.01, 1.0, 0.005, " blocks", d.size);
                    combo(ui, "atmos-tint", "Tint", "A colour that multiplies the sprite, taken from the biome at the particle (the preview uses typical colours)", &mut e.tint, &[(Tint::None, "None"), (Tint::BiomeGrass, "Biome grass"), (Tint::BiomeFoliage, "Biome foliage"), (Tint::BiomeWater, "Biome water"), (Tint::BiomeFog, "Biome fog")]);
                    combo(ui, "atmos-blend", "Blend", "Alpha: an ordinary sprite. Additive: it only adds light (glowing motes); it counts double against the particle cap", &mut e.blend, &[(Blend::Alpha, "Alpha"), (Blend::Additive, "Additive")]);
                    flag(ui, "Emissive", "Drawn full-bright, whatever the light of its cell (the game's lit layer)", &mut e.emissive, d.emissive);
                });
                ui.label("Colour over life").on_hover_text("RGBA at points of the particle's life (0 = born, 1 = gone); between points it blends. No point = opaque white");
                gradient_editor(ui, &mut e.color_over_life);
                ui.label("Size over life").on_hover_text("A multiplier of the size at points of the life (0 to 4); no point = 1");
                curve_editor(ui, &mut e.size_over_life);
            });
            egui::CollapsingHeader::new("Sprite").default_open(true).show(ui, |ui| {
                let mut vanilla = matches!(e.sprite_ref(), Ok(SpriteRef::Vanilla(_)));
                ui.horizontal(|ui| {
                    if ui.radio_value(&mut vanilla, true, "Frame of the game's particles.png").on_hover_text("The sprites vanilla particles use (a 16 x 16 sheet of 16 px cells)").clicked() && !matches!(e.sprite_ref(), Ok(SpriteRef::Vanilla(_))) {
                        e.sprite = "vanilla:0".into();
                    }
                    if ui.radio_value(&mut vanilla, false, "Own strip").on_hover_text("A PNG of square frames side by side, 8 to 32 px high, at most 16 frames").clicked() && matches!(e.sprite_ref(), Ok(SpriteRef::Vanilla(_))) {
                        e.sprite = strips.first().cloned().unwrap_or_default();
                    }
                });
                if vanilla {
                    vanilla_picker(ui, e, sheet);
                } else {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Strip");
                        egui::ComboBox::from_id_salt(("atmos-strip", ei)).selected_text(if e.sprite.is_empty() { "none" } else { e.sprite.as_str() }).show_ui(ui, |ui| {
                            for s in &strips {
                                ui.selectable_value(&mut e.sprite, s.clone(), s.as_str());
                            }
                        });
                        if ui.button("Import a PNG strip...").on_hover_text("Pick a PNG: its frames are squares as wide as the picture is high").clicked() {
                            import = true;
                        }
                    });
                    if let Some((stem, (tex, size))) = &strip_pic {
                        ui.weak(format!("{stem}: {}x{} px", size[0], size[1]));
                        let h = size[1].max(1) as f32;
                        let scale = (48.0 / h).max(1.0).floor();
                        let sz = Vec2::new(size[0] as f32 * scale, h * scale);
                        ui.add(egui::Image::new((*tex, sz)));
                    }
                }
                egui::Grid::new(("atmos-sprite", ei)).num_columns(2).spacing([10.0, 5.0]).show(ui, |ui| {
                    u32_row(ui, "Frames", "How many frames the sprite has", &mut e.frames, 1, 16, d.frames, "");
                    combo(ui, "atmos-frame-mode", "Frame choice", "Random: one frame, picked when the particle spawns. Over life: the strip plays through the particle's life", &mut e.frame_mode, &[(FrameMode::Random, "Random"), (FrameMode::OverLife, "Over life")]);
                    f32_row(ui, "Frames per second", "The speed of Over life", &mut e.fps, 0.1, 60.0, 0.1, " fps", d.fps);
                });
            });
            ui.collapsing("Life and spawn", |ui| {
                egui::Grid::new(("atmos-life", ei)).num_columns(2).spacing([10.0, 5.0]).show(ui, |ui| {
                    pair_u32(ui, "Lifetime", "How long a particle lives, in ticks (20 a second), at most 600", &mut e.lifetime, 1, 600, d.lifetime, " ticks");
                    u32_row(ui, "Fade in", "Ticks over which it fades in (on top of the colour curve)", &mut e.fade_in, 0, 600, d.fade_in, " ticks");
                    u32_row(ui, "Fade out", "Ticks over which it fades out at the end of its life", &mut e.fade_out, 0, 600, d.fade_out, " ticks");
                    f32_row(ui, "Rate", "Particles per second at full weight (the blend at a biome border scales it)", &mut e.rate, 0.0, 400.0, 0.2, " /s", d.rate);
                    combo(
                        ui,
                        "atmos-area",
                        "Where",
                        "Air: a random air cell near the camera. Surface: the top of a column. Ceiling: air with a block at most 4 above. Water: a water cell. Leaves: under a leaf block. Sky: a slab above the camera where the sky is open",
                        &mut e.area,
                        &[(Area::Air, "Air"), (Area::Surface, "Surface"), (Area::Ceiling, "Under a ceiling"), (Area::Water, "Water"), (Area::Leaves, "Under leaves"), (Area::Sky, "Sky")],
                    );
                    f32_row(ui, "Radius", "Blocks around the camera the spawn cells are picked in", &mut e.radius, 1.0, 32.0, 0.1, " blocks", d.radius);
                    if e.area == Area::Sky {
                        f32_row(ui, "Height", "Sky: how far above the camera the slab is", &mut e.height, 1.0, 32.0, 0.1, " blocks", d.height);
                    }
                    if e.area == Area::Surface {
                        f32_row(ui, "Offset", "Surface: blocks above the top of the column", &mut e.offset, -16.0, 64.0, 0.1, " blocks", d.offset);
                    }
                    pair_u8(ui, "Light", "The light level of the spawn cell, 0 to 15", &mut e.light, d.light);
                    combo(ui, "atmos-lightsrc", "Light from", "Which light the level above is read from", &mut e.light_source, &[(LightSource::Any, "Sky or block"), (LightSource::Sky, "Sky"), (LightSource::Block, "Block")]);
                });
            });
            ui.collapsing("Motion", |ui| {
                egui::Grid::new(("atmos-motion", ei)).num_columns(2).spacing([10.0, 5.0]).show(ui, |ui| {
                    for (i, axis) in ["x (east)", "y (up)", "z (south)"].into_iter().enumerate() {
                        let mut v = [e.velocity[0][i], e.velocity[1][i]];
                        pair_f32(ui, &format!("Velocity {axis}"), "Blocks per tick at the start, a random value between the two for each particle", &mut v, -2.0, 2.0, 0.001, " b/tick", [d.velocity[0][i], d.velocity[1][i]]);
                        e.velocity[0][i] = v[0];
                        e.velocity[1][i] = v[1];
                    }
                    f32_row(ui, "Gravity", "Blocks per tick squared, downwards; negative rises", &mut e.gravity, -0.1, 0.1, 0.0005, "", d.gravity);
                    f32_row(ui, "Drag", "A multiplier of the speed each tick (1 = none, vanilla particles use 0.98)", &mut e.drag, 0.5, 1.0, 0.001, "", d.drag);
                    f32_row(ui, "Wind", "The share of the world's wind this particle takes (0 = none)", &mut e.wind, 0.0, 2.0, 0.01, "", d.wind);
                    f32_row(ui, "Turbulence", "How hard a swirling noise field pushes it, blocks per tick at most (0 = off)", &mut e.turbulence.strength, 0.0, 0.5, 0.001, " b/tick", d.turbulence.strength);
                    f32_row(ui, "Turbulence scale", "Blocks per cell of the noise field", &mut e.turbulence.scale, 0.5, 64.0, 0.1, " blocks", d.turbulence.scale);
                    f32_row(ui, "Turbulence speed", "How fast the field moves, blocks per second", &mut e.turbulence.speed, 0.0, 16.0, 0.05, " b/s", d.turbulence.speed);
                    f32_row(ui, "Spin", "Degrees per tick", &mut e.spin, -45.0, 45.0, 0.1, " deg/tick", d.spin);
                    combo(ui, "atmos-collide", "On hitting a block", "Die: the particle ends when it enters a solid cell", &mut e.collide, &[(Collide::None, "Pass through"), (Collide::Die, "Die")]);
                });
            });
            ui.collapsing("When", |ui| {
                egui::Grid::new(("atmos-when", ei)).num_columns(2).spacing([10.0, 5.0]).show(ui, |ui| when_editor(ui, "atmos-emitter-when", &mut e.when));
            });
            if let Err(err) = e.validate() {
                ui.colored_label(ui.visuals().error_fg_color, err);
            } else if let Ok(SpriteRef::Pack(stem)) = e.sprite_ref() {
                match self.textures.get(&stem) {
                    None => {
                        ui.colored_label(ui.visuals().error_fg_color, format!("There is no strip named \"{stem}\": import one or pick another."));
                    }
                    Some(png) => {
                        if let Err(err) = atmos::check_strip(png, e.frames) {
                            ui.colored_label(ui.visuals().error_fg_color, err);
                        }
                    }
                }
            }
            if ui.button("Remove this emitter").on_hover_text("It is taken out of every profile that runs it").clicked() {
                remove = true;
            }
        }
        if import {
            let pick = rfd::FileDialog::new().set_title("Pick a PNG strip").add_filter("PNG picture", &["png"]).pick_file();
            if let Some(path) = pick {
                let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                self.msg = Some(match Self::read_strip_file(&path).and_then(|b| self.import_strip(ei, &stem, b)) {
                    Ok(t) => (true, t),
                    Err(e) => (false, e),
                });
            }
        }
        if remove {
            let gone = self.emitters.remove(ei);
            for p in &mut self.profiles {
                p.def.emitters.retain(|e| *e != gone.name);
            }
            self.sel = Sel::None;
            self.msg = Some((true, "Removed the emitter. Ctrl+Z brings it back.".into()));
        }
    }
}

/// What the Atmosphere tab needs from the window (the 3D view's inputs).
pub struct BedInputs<'a> {
    pub gen: &'a mc_worldgen_config::GenConfig,
    pub hash: &'a str,
    pub valid: bool,
    pub cfg: &'a WorldgenConfig,
    pub map_seed: i64,
}

// ------------------------------------------------------------------------------------------------------------------------------- widgets

fn flag(ui: &mut Ui, label: &str, tip: &str, v: &mut bool, default: bool) {
    ui.label(label).on_hover_text(tip);
    ui.horizontal(|ui| {
        ui.checkbox(v, "").on_hover_text(tip);
        if *v != default && ui.small_button("Reset").clicked() {
            *v = default;
        }
    });
    ui.end_row();
}

fn combo<T: Copy + PartialEq>(ui: &mut Ui, id: &str, label: &str, tip: &str, v: &mut T, options: &[(T, &str)]) -> bool {
    ui.label(label).on_hover_text(tip);
    let before = *v;
    egui::ComboBox::from_id_salt(id).selected_text(options.iter().find(|o| o.0 == *v).map_or("?", |o| o.1)).width(170.0).show_ui(ui, |ui| {
        for (o, name) in options {
            ui.selectable_value(v, *o, *name);
        }
    });
    ui.end_row();
    before != *v
}

fn reset_button<T: PartialEq + Copy + std::fmt::Display>(ui: &mut Ui, v: &mut T, default: T, unit: &str) {
    if *v != default && ui.small_button("Reset").on_hover_text(format!("Back to {default}{unit}")).clicked() {
        *v = default;
    }
}

#[allow(clippy::too_many_arguments)]
fn f32_row(ui: &mut Ui, label: &str, tip: &str, v: &mut f32, lo: f32, hi: f32, speed: f64, unit: &str, default: f32) {
    ui.label(label).on_hover_text(tip);
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(v).range(lo..=hi).speed(speed).suffix(unit)).on_hover_text(tip);
        reset_button(ui, v, default, unit);
    });
    ui.end_row();
}

#[allow(clippy::too_many_arguments)]
fn u32_row(ui: &mut Ui, label: &str, tip: &str, v: &mut u32, lo: u32, hi: u32, default: u32, unit: &str) {
    ui.label(label).on_hover_text(tip);
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(v).range(lo..=hi).suffix(unit)).on_hover_text(tip);
        reset_button(ui, v, default, unit);
    });
    ui.end_row();
}

#[allow(clippy::too_many_arguments)]
fn pair_f32(ui: &mut Ui, label: &str, tip: &str, v: &mut [f32; 2], lo: f32, hi: f32, speed: f64, unit: &str, default: [f32; 2]) {
    ui.label(label).on_hover_text(tip);
    ui.horizontal(|ui| {
        let a = ui.add(egui::DragValue::new(&mut v[0]).range(lo..=hi).speed(speed).prefix("from ").suffix(unit)).on_hover_text(tip).changed();
        let b = ui.add(egui::DragValue::new(&mut v[1]).range(lo..=hi).speed(speed).prefix("to ").suffix(unit)).on_hover_text(tip).changed();
        // the low end never passes the high end: the end that was not touched follows
        if v[0] > v[1] {
            if a && !b {
                v[1] = v[0];
            } else {
                v[0] = v[1];
            }
        }
        if *v != default && ui.small_button("Reset").on_hover_text(format!("Back to {} to {}{unit}", default[0], default[1])).clicked() {
            *v = default;
        }
    });
    ui.end_row();
}

#[allow(clippy::too_many_arguments)]
fn pair_u32(ui: &mut Ui, label: &str, tip: &str, v: &mut [u32; 2], lo: u32, hi: u32, default: [u32; 2], unit: &str) {
    ui.label(label).on_hover_text(tip);
    ui.horizontal(|ui| {
        let a = ui.add(egui::DragValue::new(&mut v[0]).range(lo..=hi).prefix("from ").suffix(unit)).on_hover_text(tip).changed();
        let b = ui.add(egui::DragValue::new(&mut v[1]).range(lo..=hi).prefix("to ").suffix(unit)).on_hover_text(tip).changed();
        if v[0] > v[1] {
            if a && !b {
                v[1] = v[0];
            } else {
                v[0] = v[1];
            }
        }
        if *v != default && ui.small_button("Reset").on_hover_text(format!("Back to {} to {}{unit}", default[0], default[1])).clicked() {
            *v = default;
        }
    });
    ui.end_row();
}

fn pair_u8(ui: &mut Ui, label: &str, tip: &str, v: &mut [u8; 2], default: [u8; 2]) {
    ui.label(label).on_hover_text(tip);
    ui.horizontal(|ui| {
        let a = ui.add(egui::DragValue::new(&mut v[0]).range(0..=15).prefix("from ")).on_hover_text(tip).changed();
        let b = ui.add(egui::DragValue::new(&mut v[1]).range(0..=15).prefix("to ")).on_hover_text(tip).changed();
        if v[0] > v[1] {
            if a && !b {
                v[1] = v[0];
            } else {
                v[0] = v[1];
            }
        }
        if *v != default && ui.small_button("Reset").on_hover_text(format!("Back to {} to {}", default[0], default[1])).clicked() {
            *v = default;
        }
    });
    ui.end_row();
}

fn opt_range(ui: &mut Ui, label: &str, tip: &str, v: &mut Option<[i32; 2]>, lo: i32, hi: i32, default: [i32; 2]) {
    ui.label(label).on_hover_text(tip);
    ui.horizontal(|ui| {
        let mut on = v.is_some();
        if ui.checkbox(&mut on, "").on_hover_text(tip).changed() {
            *v = on.then_some(default);
        }
        if let Some(r) = v.as_mut() {
            let a = ui.add(egui::DragValue::new(&mut r[0]).range(lo..=hi).prefix("from ")).changed();
            let b = ui.add(egui::DragValue::new(&mut r[1]).range(lo..=hi).prefix("to ")).changed();
            if r[0] > r[1] {
                if a && !b {
                    r[1] = r[0];
                } else {
                    r[0] = r[1];
                }
            }
        } else {
            ui.weak("any");
        }
    });
    ui.end_row();
}

/// The conditions of an emitter or a fog (time, weather, height, depth, dimension): rows of a two-column grid.
fn when_editor(ui: &mut Ui, id: &str, w: &mut When) {
    combo(ui, &format!("{id}-time"), "Time of day", "Day 0 to 12000, dusk and dawn 12000 to 13800 and 22200 to 24000, night between", &mut w.time, &[(TimeCond::Any, "Any time"), (TimeCond::Day, "Day"), (TimeCond::Night, "Night"), (TimeCond::DuskDawn, "Dusk and dawn")]);
    combo(
        ui,
        &format!("{id}-weather"),
        "Weather",
        "Snow means rain or a storm in a cold biome (where it snows)",
        &mut w.weather,
        &[(WeatherCond::Any, "Any weather"), (WeatherCond::Clear, "Clear"), (WeatherCond::Rain, "Rain or storm"), (WeatherCond::Thunder, "Thunderstorm"), (WeatherCond::Snow, "Snow")],
    );
    opt_range(ui, "Height (y)", "Only where the spawn cell is between these world heights", &mut w.y, -1024, 4096, [0, 256]);
    opt_range(ui, "Below the surface", "How far under the surface (the heightmap) the spawn cell is; negative = above it", &mut w.depth_below_surface, -4096, 4096, [0, 16]);
    ui.label("Dimension").on_hover_text("Only in this dimension");
    ui.horizontal(|ui| {
        let mut on = w.dimension.is_some();
        if ui.checkbox(&mut on, "").changed() {
            w.dimension = on.then_some(0);
        }
        if let Some(d) = w.dimension.as_mut() {
            for (v, n) in [(-1, "Nether"), (0, "Overworld"), (1, "End")] {
                ui.selectable_value(d, v, n);
            }
        } else {
            ui.weak("any");
        }
    });
    ui.end_row();
}

fn fog_editor(ui: &mut Ui, pi: usize, f: &mut FogDef) {
    let d = FogDef::default();
    egui::Grid::new(("atmos-fog", pi)).num_columns(2).spacing([10.0, 5.0]).show(ui, |ui| {
        ui.label("Colour").on_hover_text("The haze's colour, or the fog colour of the biome at the camera");
        ui.horizontal(|ui| {
            let mut biome = f.color.is_biome();
            if ui.checkbox(&mut biome, "Biome fog colour").changed() {
                f.color = if biome { FogColor::Named("biome_fog".into()) } else { FogColor::Rgb(match f.color { FogColor::Rgb(c) => c, FogColor::Named(_) => [0.7, 0.7, 0.7] }) };
            }
            if let FogColor::Rgb(c) = &mut f.color {
                color_edit_button_rgb(ui, c);
            }
        });
        ui.end_row();
        f32_row(ui, "Density", "How thick the haze is at its base height: the share of light lost per block (0.02 sees about 100 blocks)", &mut f.density, 0.0, 1.0, 0.0005, "", d.density);
        f32_row(ui, "Base height", "The world y where the density above is exact", &mut f.base_y, -512.0, 1024.0, 0.5, " y", d.base_y);
        f32_row(ui, "Height falloff", "How fast the haze thins going up (and thickens going down): density x exp(-falloff x (y - base)). 0 = the same at every height", &mut f.falloff, 0.0, 2.0, 0.005, "", d.falloff);
        f32_row(ui, "Clear distance", "Blocks of clear air in front of the camera before the haze begins", &mut f.start, 0.0, 512.0, 0.5, " blocks", d.start);
        f32_row(ui, "Noise amount", "How much the density swings with a slowly moving noise (0 to 1)", &mut f.noise.amount, 0.0, 1.0, 0.005, "", d.noise.amount);
        f32_row(ui, "Noise scale", "Blocks per cell of the noise", &mut f.noise.scale, 1.0, 256.0, 0.5, " blocks", d.noise.scale);
        f32_row(ui, "Noise speed", "Blocks per second the noise moves", &mut f.noise.speed, 0.0, 16.0, 0.05, " b/s", d.noise.speed);
        f32_row(ui, "Noise wind", "The share of the world's wind that moves the noise", &mut f.noise.wind, 0.0, 2.0, 0.01, "", d.noise.wind);
        f32_row(ui, "Sky tint", "How far the sky's horizon takes the haze colour (0 to 1)", &mut f.sky_tint, 0.0, 1.0, 0.005, "", d.sky_tint);
        f32_row(ui, "Most opaque", "The thickest the haze gets: 0.2 stays see-through, 1 can hide distant land. The distance is set by the density (0.05 to 1)", &mut f.max_opacity, 0.05, 1.0, 0.005, "", d.max_opacity);
        f32_row(ui, "Fade", "Seconds the haze takes to fade in or out when its conditions change", &mut f.fade, 0.0, 30.0, 0.05, " s", d.fade);
        when_editor(ui, &format!("atmos-fog-when-{pi}"), &mut f.when);
    });
    let t = when_text(&f.when);
    if !t.is_empty() {
        ui.weak(format!("The fog applies: {t}"));
    }
}

/// The colour-over-life keys: a bar of the result and one row per key (at most four).
fn gradient_editor(ui: &mut Ui, keys: &mut Vec<ColorKey>) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(240.0, 16.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2.0, Color32::from_gray(60));
    let steps = 48;
    for i in 0..steps {
        let t = (i as f32 + 0.5) / steps as f32;
        let c = atmos::def::gradient_at(keys, t);
        let a = c[3].clamp(0.0, 1.0);
        let px = |v: f32| (v.clamp(0.0, 1.0) * a * 255.0 + 0.5) as u8;
        let x0 = rect.min.x + rect.width() * i as f32 / steps as f32;
        let x1 = rect.min.x + rect.width() * (i + 1) as f32 / steps as f32;
        painter.rect_filled(Rect::from_min_max(Pos2::new(x0, rect.min.y), Pos2::new(x1, rect.max.y)), 0.0, Color32::from_rgba_premultiplied(px(c[0]), px(c[1]), px(c[2]), (a * 255.0 + 0.5) as u8));
    }
    let mut drop = None;
    for (i, k) in keys.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut k.t).range(0.0..=1.0).speed(0.005).prefix("at ")).on_hover_text("0 = born, 1 = gone; each point must be after the one before");
            let mut c = Color32::from_rgba_unmultiplied((k.color[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8, (k.color[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8, (k.color[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8, (k.color[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
            if color_edit_button_srgba(ui, &mut c, Alpha::OnlyBlend).changed() {
                let [r, g, b, a] = c.to_srgba_unmultiplied();
                k.color = [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, f32::from(a) / 255.0];
            }
            ui.weak(format!("alpha {:.2}", k.color[3]));
            if ui.small_button("Remove").clicked() {
                drop = Some(i);
            }
        });
    }
    if let Some(i) = drop {
        keys.remove(i);
    }
    ui.horizontal(|ui| {
        if keys.len() < MAX_KEYS && ui.button("Add colour point").on_hover_text("At the middle of the widest gap").clicked() {
            let t = widest_gap(keys.iter().map(|k| k.t));
            let color = atmos::def::gradient_at(keys, t);
            keys.push(ColorKey { t, color });
            keys.sort_by(|a, b| a.t.total_cmp(&b.t));
        }
        if !keys.is_empty() && ui.button("Clear").on_hover_text("No points: opaque white").clicked() {
            keys.clear();
        }
    });
}

/// The size-over-life keys: a small plot and one row per key (at most four).
fn curve_editor(ui: &mut Ui, keys: &mut Vec<CurveKey>) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(240.0, 40.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2.0, Color32::from_gray(40));
    let y_of = |v: f32| rect.max.y - (v / 4.0).clamp(0.0, 1.0) * rect.height();
    painter.line_segment([Pos2::new(rect.min.x, y_of(1.0)), Pos2::new(rect.max.x, y_of(1.0))], egui::Stroke::new(1.0, Color32::from_gray(90)));
    let pts: Vec<Pos2> = (0..=48).map(|i| i as f32 / 48.0).map(|t| Pos2::new(rect.min.x + rect.width() * t, y_of(atmos::def::curve_at(keys, t, 1.0)))).collect();
    painter.add(egui::Shape::line(pts, egui::Stroke::new(1.5, Color32::from_rgb(120, 200, 255))));
    let mut drop = None;
    for (i, k) in keys.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut k.t).range(0.0..=1.0).speed(0.005).prefix("at "));
            ui.add(egui::DragValue::new(&mut k.v).range(0.0..=4.0).speed(0.01).prefix("x "));
            if ui.small_button("Remove").clicked() {
                drop = Some(i);
            }
        });
    }
    if let Some(i) = drop {
        keys.remove(i);
    }
    ui.horizontal(|ui| {
        if keys.len() < MAX_KEYS && ui.button("Add size point").clicked() {
            let t = widest_gap(keys.iter().map(|k| k.t));
            let v = atmos::def::curve_at(keys, t, 1.0);
            keys.push(CurveKey { t, v });
            keys.sort_by(|a, b| a.t.total_cmp(&b.t));
        }
        if !keys.is_empty() && ui.button("Clear").on_hover_text("No points: the size stays as it is").clicked() {
            keys.clear();
        }
    });
}

/// The middle of the widest gap between the points (and the ends 0 and 1).
fn widest_gap(ts: impl Iterator<Item = f32>) -> f32 {
    let mut v: Vec<f32> = vec![0.0];
    v.extend(ts);
    v.push(1.0);
    v.sort_by(f32::total_cmp);
    let mut best = (0.0f32, 0.5f32);
    for w in v.windows(2) {
        if w[1] - w[0] > best.0 {
            best = (w[1] - w[0], (w[0] + w[1]) * 0.5);
        }
    }
    best.1
}

/// The picker of a vanilla `particles.png` frame: the sheet as a clickable grid (when the jar is there), else a number.
fn vanilla_picker(ui: &mut Ui, e: &mut EmitterDef, sheet: Option<(egui::TextureId, [usize; 2])>) {
    let first = match e.sprite_ref() {
        Ok(SpriteRef::Vanilla(n)) => n,
        _ => 0,
    };
    let mut n = first;
    ui.horizontal(|ui| {
        ui.label("Frame");
        ui.add(egui::DragValue::new(&mut n).range(0..=255)).on_hover_text("The first frame: 0 to 255, read row by row (16 to a row)");
        ui.weak(format!("row {}, column {}", n / 16, n % 16));
    });
    if let Some((tex, _)) = sheet {
        let side = 256.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_gray(48));
        painter.image(tex, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        let cell = side / 16.0;
        for f in 0..e.frames {
            let c = n + f;
            if c > 255 {
                break;
            }
            let r = Rect::from_min_size(rect.min + Vec2::new((c % 16) as f32 * cell, (c / 16) as f32 * cell), Vec2::splat(cell));
            painter.rect_stroke(r, 0.0, egui::Stroke::new(2.0, Color32::from_rgb(255, 200, 60)), egui::StrokeKind::Inside);
        }
        if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                let (cx, cy) = (((p.x - rect.min.x) / cell) as u32, ((p.y - rect.min.y) / cell) as u32);
                n = (cy.min(15) * 16 + cx.min(15)).min(255);
            }
        }
    } else {
        ui.weak("The grid of the game's particles.png needs your own 1.6.4 client.jar (vendor-private/1.6.4/client.jar, or MC_STUDIO_JAR).");
    }
    if n != first {
        e.sprite = format!("vanilla:{n}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_content::atmos::read_pack;
    use mc_content::{ContentPack, Meta};

    fn info() -> WorldInfo {
        WorldInfo::of(&mc_worldgen_config::WorldgenConfig::vanilla())
    }

    fn build(entries: BTreeMap<String, Vec<u8>>) -> ContentPack {
        ContentPack::build(&Meta { name: "Atmos Studio Test".into(), author: "t".into(), version: "1".into(), ..Meta::default() }, "test 1", None, entries).unwrap()
    }

    fn strip(frames: u32, h: u32) -> Vec<u8> {
        let w = frames * h;
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut wr = enc.write_header().unwrap();
            let px: Vec<u8> = (0..w * h).flat_map(|i| [(i % w / h * 40) as u8, 120, 200, 255]).collect();
            wr.write_image_data(&px).unwrap();
        }
        out
    }

    /// A page with a profile of two emitters (one on a strip of its own, one on a vanilla frame), a fog, and a loose emitter.
    fn page() -> AtmosPage {
        let mut p = AtmosPage::default();
        let a = p.add_emitter("Leaf drift");
        p.emitters[a].def = EmitterDef { name: "Leaf drift".into(), sprite: "leaf".into(), frames: 4, rate: 12.0, color_over_life: vec![ColorKey { t: 0.0, color: [1.0, 1.0, 1.0, 0.0] }, ColorKey { t: 0.3, color: [0.4, 0.8, 0.3, 0.9] }], ..EmitterDef::default() };
        p.textures.insert("leaf".into(), strip(4, 8));
        let b = p.add_emitter("Motes");
        p.emitters[b].def.blend = Blend::Additive;
        p.add_emitter("Loose one");
        let pr = p.add_profile("Swamp haze");
        p.profiles[pr].def.emitters = vec!["leaf-drift".into(), "motes".into()];
        p.add_biomes(pr, &["Swampland".to_string(), "Forest".to_string()], None);
        p.profiles[pr].def.fog = Some(FogDef { density: 0.04, color: FogColor::Named("biome_fog".into()), ..FogDef::default() });
        p
    }

    #[test]
    fn the_page_exports_and_reads_back_equal() {
        let p = page();
        let entries = p.pack_entries().unwrap();
        assert!(entries.contains_key("atmosphere/swamp-haze.json") && entries.contains_key("particles/loose-one.json") && entries.contains_key("textures/particle/leaf.png"));
        // through a real pack file and back
        let bytes = build(entries).to_bytes().unwrap();
        let back = mc_content::pack::read(&bytes).unwrap();
        let read = read_pack(&back);
        assert!(read.problems.is_empty(), "{:?}", read.problems);
        let mut q = AtmosPage::default();
        assert_eq!(q.add_read(read), 4);
        let mut want: Vec<_> = p.emitters.iter().map(|e| (e.name.clone(), e.def.clone())).collect();
        let mut got: Vec<_> = q.emitters.iter().map(|e| (e.name.clone(), e.def.clone())).collect();
        want.sort_by(|a, b| a.0.cmp(&b.0));
        got.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(got, want);
        assert_eq!(q.profiles.len(), 1);
        assert_eq!((q.profiles[0].name.as_str(), &q.profiles[0].def), (p.profiles[0].name.as_str(), &p.profiles[0].def));
        assert_eq!(q.textures, p.textures);
        // and the same bytes again: the export is a pure function of the page
        assert_eq!(q.pack_entries().unwrap(), p.pack_entries().unwrap());
        // dirty tracking
        let mut q = q;
        q.mark_saved();
        assert!(!q.dirty());
        q.emitters[0].def.rate += 1.0;
        assert!(q.dirty());
    }

    #[test]
    fn a_preset_is_added_renamed_on_a_clash_and_exports_valid() {
        let mut p = AtmosPage::default();
        for i in 0..presets::all().len() {
            let pi = p.add_preset(i).unwrap();
            // none is attached to any biome by default (user decision 5): a draft, so it is not written until it has a biome
            assert!(p.profiles[pi].def.biomes.is_empty());
        }
        assert_eq!(p.pack_entries().unwrap().keys().filter(|k| k.starts_with("atmosphere/")).count(), 0);
        // adding the first preset again renames both the profile and its emitters
        let again = p.add_preset(0).unwrap();
        assert!(p.profiles[again].name.ends_with("-2"), "{}", p.profiles[again].name);
        assert!(p.profiles[again].def.emitters.iter().all(|e| p.emitters.iter().any(|x| x.name == *e) && e.ends_with("-2")), "{:?}", p.profiles[again].def.emitters);
        // attach every profile to a biome: the export validates and reads back
        for i in 0..p.profiles.len() {
            p.add_biomes(i, &["Forest".to_string()], None);
        }
        let entries = p.pack_entries().unwrap();
        let bytes = build(entries).to_bytes().unwrap();
        let read = read_pack(&mc_content::pack::read(&bytes).unwrap());
        assert!(read.problems.is_empty(), "{:?}", read.problems);
        assert_eq!(read.profiles.len(), presets::all().len() + 1);
    }

    #[test]
    fn a_region_pick_expands_to_its_biomes_once_and_remembers_where_they_came_from() {
        let mut cfg = mc_worldgen_config::WorldgenConfig::vanilla();
        cfg.gen.layers.regions.push(mc_worldgen_config::RegionDef::new("Oasis", mc_worldgen_config::RegionInterior::Rings { rings: vec![mc_worldgen_config::RingBand { biome: 2, from: 0.0, to: 0.5 }, mc_worldgen_config::RingBand { biome: 4, from: 0.5, to: 1.0 }], wobble: 0.0 }));
        let info = WorldInfo::of(&cfg);
        assert_eq!(info.regions, vec![("Oasis".to_string(), vec!["Desert".to_string(), "Forest".to_string()])]);
        let mut p = page();
        let n = p.add_biomes(0, &info.regions[0].1, Some("Oasis"));
        assert_eq!(n, 1, "Forest was already listed");
        assert_eq!(p.profiles[0].def.biomes, vec!["Swampland", "Forest", "Desert"]);
        assert_eq!(p.profiles[0].from_regions.get("Desert").map(String::as_str), Some("Oasis"));
        assert_eq!(p.add_biomes(0, &info.regions[0].1, Some("Oasis")), 0, "a second pick adds nothing");
        // names resolve the way the game resolves them
        assert_eq!(info.lookup("Extreme Hills"), Some(3));
        assert_eq!(info.lookup("extreme_hills"), Some(3));
        assert_eq!(info.lookup("nowhere"), None);
    }

    #[test]
    fn a_strip_is_checked_and_a_bad_one_is_refused_with_the_size_message() {
        let mut p = page();
        let e = p.add_emitter("New");
        // a good strip: the frames follow its width
        let msg = p.import_strip(e, "My Sparks", strip(6, 16)).unwrap();
        assert!(msg.contains("6 frames"), "{msg}");
        assert_eq!((p.emitters[e].def.sprite.as_str(), p.emitters[e].def.frames), ("my-sparks", 6));
        assert!(p.pack_entries().is_ok());
        // not square frames
        let mut bad = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bad, 20, 8);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&[0u8; 20 * 8 * 4]).unwrap();
        }
        let err = p.import_strip(e, "bad", bad).unwrap_err();
        assert!(err.contains("20x8") && err.contains("multiple"), "{err}");
        // a frame side outside 8 to 32
        let err = p.import_strip(e, "tiny", strip(2, 4)).unwrap_err();
        assert!(err.contains("8 to 32"), "{err}");
        assert!(p.import_strip(e, "x", b"not a png".to_vec()).unwrap_err().contains("not a PNG"));
        // an emitter whose strip is missing stops the export with its name
        p.emitters[e].def.sprite = "gone".into();
        assert!(p.pack_entries().unwrap_err().contains("gone"));
    }

    #[test]
    fn an_invalid_part_stops_the_export_but_only_drops_that_part_from_the_preview() {
        let mut p = page();
        p.emitters[1].def.rate = 9999.0;
        let err = p.pack_entries().unwrap_err();
        assert!(err.contains("rate"), "{err}");
        // the preview keeps what is fine: the profile that lists the bad emitter is left out, the loose emitter stays
        let (entries, problems) = p.entries(false);
        assert_eq!(problems.len(), 2, "the profile, then the bad emitter itself: {problems:?}");
        assert!(!entries.contains_key("atmosphere/swamp-haze.json") && entries.contains_key("particles/loose-one.json"));
        let feed = p.feed(&info());
        assert!(feed.is_none(), "no profile is left");
    }

    #[test]
    fn the_preview_set_is_the_exported_one_and_resolves_biome_names() {
        let mut p = page();
        let i = info();
        let feed = p.feed(&i).expect("a profile with biomes previews");
        assert_eq!(feed.set.profiles.len(), 1);
        assert_eq!(feed.set.profiles[0].biome_ids, vec![4, 6], "Forest and Swampland");
        assert_eq!(feed.set.emitters.len(), 3);
        // the same page again: the same rev (the preview's simulation keeps running); an edit makes a new one
        let again = p.feed(&i).unwrap();
        assert_eq!(again.rev, feed.rev);
        p.emitters[0].def.rate = 3.0;
        assert!(p.feed(&i).unwrap().rev > feed.rev);
        // an unknown biome name is a warning of the set, not a failure
        p.add_biomes(0, &["Atlantis".to_string()], None);
        let f = p.feed(&i).unwrap();
        assert!(f.set.problems.iter().any(|m| m.contains("Atlantis")), "{:?}", f.set.problems);
    }

    #[test]
    fn the_bed_offers_the_biomes_of_what_is_selected() {
        let mut p = page();
        let i = info();
        let names = |v: Vec<(i32, String)>| v.into_iter().map(|(id, n)| format!("{id}:{n}")).collect::<Vec<_>>();
        p.sel = Sel::Profile(0);
        assert_eq!(names(p.preview_biomes(&i)), ["6:Swampland", "4:Forest"]);
        // an emitter of the profile, an emitter no profile runs, nothing selected: the same biomes
        for sel in [Sel::Emitter(0), Sel::Emitter(2), Sel::None] {
            p.sel = sel;
            assert_eq!(names(p.preview_biomes(&i)), ["6:Swampland", "4:Forest"]);
        }
        let other = p.add_profile("Other");
        p.add_biomes(other, &["Desert".to_string(), "Forest".to_string()], None);
        p.profiles[other].def.emitters = vec!["motes".into()];
        p.sel = Sel::Profile(other);
        assert_eq!(names(p.preview_biomes(&i)), ["2:Desert", "4:Forest"]);
        p.sel = Sel::None;
        assert_eq!(names(p.preview_biomes(&i)), ["6:Swampland", "4:Forest", "2:Desert"]);
        // an emitter of two profiles offers both profiles' biomes
        p.sel = Sel::Emitter(1);
        assert_eq!(names(p.preview_biomes(&i)), ["6:Swampland", "4:Forest", "2:Desert"]);
    }

    #[test]
    fn names_and_stems_are_clean() {
        assert_eq!(stem_of("Spore Forest!"), "spore-forest");
        assert_eq!(stem_of("  "), "atmosphere");
        assert_eq!(stem_of("a_b - c"), "a_b-c");
        assert!(mc_content::pack::valid_item_name(&stem_of(&"x".repeat(200))));
        assert_eq!(unique(|n| n == "a" || n == "a-2", "a"), "a-3");
        assert_eq!(widest_gap([0.5f32].into_iter()), 0.25);
        assert_eq!(widest_gap(std::iter::empty()), 0.5);
    }

    #[test]
    fn a_draft_profile_without_biomes_counts_as_unsaved() {
        let mut p = AtmosPage::default();
        assert!(!p.dirty());
        let i = p.add_profile("Draft");
        assert!(p.dirty(), "a profile with no biomes is still work that closing would lose");
        p.mark_saved();
        assert!(!p.dirty());
        p.profiles[i].def.fog = Some(FogDef::default());
        assert!(p.dirty());
        // a draft is still not written
        assert!(p.pack_entries().unwrap().is_empty());
    }

    #[test]
    fn parts_that_do_not_read_are_kept_and_written_back_unchanged() {
        let mut entries = page().pack_entries().unwrap();
        entries.insert("atmosphere/future.json".into(), br#"{"format": 99}"#.to_vec());
        entries.insert("particles/odd.json".into(), br#"{"format": 99, "sprite": "gone"}"#.to_vec());
        let strip_bytes = strip(2, 8);
        entries.insert("textures/particle/lonely.png".into(), strip_bytes.clone());
        let pack = build(entries);
        let read = read_pack(&pack);
        assert!(!read.problems.is_empty(), "the future profile does not read");
        let mut p = AtmosPage::default();
        p.add_read(read);
        p.keep_unread(&pack.entries);
        assert_eq!(p.profiles.len(), 1, "the readable profile is an item");
        let out = p.pack_entries().unwrap();
        assert_eq!(out.get("atmosphere/future.json").map(Vec::as_slice), Some(&br#"{"format": 99}"#[..]));
        assert!(out.contains_key("particles/odd.json"));
        assert_eq!(out.get("textures/particle/lonely.png"), Some(&strip_bytes));
        // what the page reads is not duplicated by the kept copy, and an item of the same name wins
        assert!(out.contains_key("atmosphere/swamp-haze.json") && p.kept.len() == 3, "{:?}", p.kept.keys().collect::<Vec<_>>());
        let f = p.add_profile("Future");
        p.profiles[f].def.fog = Some(FogDef::default());
        p.add_biomes(f, &["Forest".to_string()], None);
        assert_ne!(p.pack_entries().unwrap().get("atmosphere/future.json").map(Vec::as_slice), Some(&br#"{"format": 99}"#[..]));
        // the kept parts count for the unsaved check too
        let mut q = AtmosPage::default();
        q.add_read(read_pack(&pack));
        let before = q.fingerprint();
        q.keep_unread(&pack.entries);
        assert_ne!(q.fingerprint(), before);
    }

    #[test]
    fn a_strip_that_does_not_decode_is_refused() {
        let mut p = page();
        let e = p.add_emitter("Broken");
        // a good header (signature and IHDR of a 4 x 8 strip) with a body that is not a picture
        let mut bad = strip(1, 8)[..33].to_vec();
        bad.extend([7u8; 40]);
        let before = p.textures.clone();
        let err = p.import_strip(e, "broken", bad).unwrap_err();
        assert!(!err.is_empty());
        assert_eq!(p.textures, before, "nothing was imported");
        assert_eq!(p.emitters[e].def.sprite, EmitterDef::default().sprite);
    }

    #[test]
    fn a_huge_strip_file_is_refused_before_it_is_read() {
        let dir = std::env::temp_dir().join(format!("studioatm_strip_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let big = dir.join("big.png");
        let f = std::fs::File::create(&big).unwrap();
        f.set_len(atmos::MAX_STRIP_BYTES + 1).unwrap();
        let err = AtmosPage::read_strip_file(&big).unwrap_err();
        assert!(err.contains("at most"), "{err}");
        let small = dir.join("small.png");
        std::fs::write(&small, strip(2, 8)).unwrap();
        assert_eq!(AtmosPage::read_strip_file(&small).unwrap(), strip(2, 8));
        assert!(AtmosPage::read_strip_file(&dir.join("missing.png")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_loaded_strip_that_clashes_with_another_picture_gets_its_own_name() {
        let mut p = AtmosPage::default();
        p.textures.insert("leaf".into(), strip(4, 8));
        let incoming = strip(4, 16);
        let def = EmitterDef { sprite: "leaf".into(), frames: 4, ..EmitterDef::default() };
        let read = atmos::PackAtmos { emitters: vec![("other".into(), def, Some(incoming.clone()))], ..Default::default() };
        assert_eq!(p.add_read(read), 1);
        assert_eq!(p.textures.get("leaf"), Some(&strip(4, 8)), "the page's own strip stays");
        assert_eq!(p.emitters[0].def.sprite, "leaf-2");
        assert_eq!(p.textures.get("leaf-2"), Some(&incoming));
        // the same picture under the same name is shared, not renamed
        let same = atmos::PackAtmos { emitters: vec![("third".into(), EmitterDef { sprite: "leaf".into(), frames: 4, ..EmitterDef::default() }, Some(strip(4, 8)))], ..Default::default() };
        p.add_read(same);
        assert_eq!(p.emitters[1].def.sprite, "leaf");
    }

    #[test]
    fn the_page_has_its_own_undo() {
        let mut p = page();
        p.track(true);
        // a remove is one step, and it comes back
        p.profiles.remove(0);
        p.track(true);
        assert_eq!(p.undo.len(), 1);
        assert!(p.undo());
        assert_eq!(p.profiles.len(), 1);
        assert!(p.redo());
        assert!(p.profiles.is_empty());
        assert!(p.undo());
        // a drag (the pointer is down) is one step taken when it ends
        let n = p.undo.len();
        p.emitters[0].def.rate = 3.0;
        p.track(false);
        p.emitters[0].def.rate = 4.0;
        p.track(false);
        assert_eq!(p.undo.len(), n);
        p.track(true);
        assert_eq!(p.undo.len(), n + 1);
        assert!(p.undo());
        assert_eq!(p.emitters[0].def.rate, 12.0);
        // nothing to undo on a fresh page; an edit after an undo drops the redo steps
        assert!(!AtmosPage::default().undo() && !AtmosPage::default().redo());
        p.emitters[0].def.rate = 9.0;
        p.track(true);
        assert!(!p.redo());
        // the depth is bounded
        for i in 0..(UNDO_DEPTH + 10) {
            p.emitters[0].def.rate = 20.0 + i as f32;
            p.track(true);
        }
        assert_eq!(p.undo.len(), UNDO_DEPTH);
    }

    #[test]
    fn the_sections_this_page_writes_are_the_ones_a_publish_names() {
        // `merge.replace` carries the labels; the server reads them back with `Section::from_key`
        for s in AtmosPage::sections() {
            assert_eq!(mc_content::pack::Section::from_key(s.label()), Some(s), "{}", s.label());
        }
    }

    #[test]
    fn a_custom_biome_is_known_by_its_title_only_as_the_game_knows_it() {
        let mut cfg = mc_worldgen_config::WorldgenConfig::vanilla();
        let mut b = mc_worldgen_config::BandBiome::the_deep(201);
        b.id = 201;
        b.name = "crystal_caves".into();
        b.title = "Glow Caves".into();
        let mut untitled = b.clone();
        untitled.id = 202;
        untitled.name = "mossy_pit".into();
        untitled.title = String::new();
        cfg.gen.band_biomes = vec![b, untitled];
        let info = WorldInfo::of(&cfg);
        assert_eq!(info.lookup("Glow Caves"), Some(201));
        assert_eq!(info.lookup("crystal_caves"), None, "the game never reads the registry name of a titled biome");
        assert_eq!(info.lookup("mossy_pit"), Some(202), "without a title the name is what the game shows");
    }

    #[test]
    fn an_empty_page_exports_nothing_and_is_not_dirty() {
        let p = AtmosPage::default();
        assert!(p.pack_entries().unwrap().is_empty());
        assert!(!p.dirty());
        assert_eq!(p.fingerprint(), 0);
        let mut p = p;
        assert!(p.feed(&info()).is_none());
    }
}
