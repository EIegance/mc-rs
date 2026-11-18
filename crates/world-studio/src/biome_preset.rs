//! "New from preset" and "Import preset" of the biome editor: a biome made of another biome's settings.
//!
//! The sources are every biome of the open document, every custom biome of the packs saved next to the one being worked on (the folders of
//! the recent packs; read only, a file that does not read is skipped) and the biomes the built-in presets bring. A source is a plain JSON
//! biome; nothing of it is checked here: what the open pack does not have (a custom block, a texture) is copied as it is and the Problems
//! list shows it as usual.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::ui_pages::Op;
use crate::vertical::{arr, next_band_id, unique_name};

/// Group titles of the picker.
pub const GROUP_THIS: &str = "This pack";
pub const GROUP_BUILTIN: &str = "Built-in presets";

/// One biome to copy from.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// The picker's group: [`GROUP_THIS`], a pack file's name or [`GROUP_BUILTIN`].
    pub group: String,
    /// "Title (name, id 40)".
    pub label: String,
    pub biome: Value,
}

fn source_of(group: &str, biome: &Value) -> Option<Source> {
    let name = biome.get("name")?.as_str()?;
    let title = biome.get("title").and_then(Value::as_str).filter(|t| !t.is_empty()).unwrap_or(name);
    let id = biome.get("id").and_then(Value::as_i64).map_or(String::new(), |i| format!(", id {i}"));
    Some(Source { group: group.to_string(), label: format!("{title} ({name}{id})"), biome: biome.clone() })
}

/// Every biome of the open document.
pub fn this_pack(cur: &Value) -> Vec<Source> {
    arr(cur, "band_biomes").iter().filter_map(|b| source_of(GROUP_THIS, b)).collect()
}

/// The custom biomes of one config as sources of `group`.
fn config_sources(group: &str, cfg: &mc_worldgen_config::WorldgenConfig) -> Vec<Source> {
    let gen = crate::model::gen_value(&cfg.gen);
    arr(&gen, "band_biomes").iter().filter_map(|b| source_of(group, b)).collect()
}

/// The biomes of the packs (`.json` config packs and `.mcwg` packs) in `dirs`, at most 200 files; `skip` (the open file) is left out because
/// the open document is the "This pack" group. A file that does not read is skipped.
pub fn other_packs(dirs: &[PathBuf], skip: Option<&Path>) -> Vec<Source> {
    let mut files: Vec<PathBuf> = Vec::new();
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(d) else { continue };
        for p in rd.filter_map(|e| e.ok().map(|e| e.path())) {
            let ext = p.extension().and_then(|x| x.to_str()).map(str::to_ascii_lowercase);
            if p.is_file() && matches!(ext.as_deref(), Some("json" | "mcwg")) && !files.contains(&p) {
                files.push(p);
            }
        }
    }
    files.sort();
    let mut out = Vec::new();
    for p in files.into_iter().take(200) {
        if skip.is_some_and(|s| same_file(s, &p)) {
            continue;
        }
        let cfg = if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("mcwg")) { mc_worldgen_config::pack::config_from_pack_file(&p).ok() } else { crate::model::load_pack(&p).ok() };
        let Some(cfg) = cfg else { continue };
        let group = p.file_name().and_then(|n| n.to_str()).unwrap_or("pack").to_string();
        out.extend(config_sources(&group, &cfg));
    }
    out
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// The biomes the built-in presets bring, once each (the same biome in several presets is listed once).
pub fn builtin() -> &'static [Source] {
    static LIST: OnceLock<Vec<Source>> = OnceLock::new();
    LIST.get_or_init(|| {
        let mut out: Vec<Source> = Vec::new();
        for id in mc_worldgen_config::preset_ids() {
            let Some(cfg) = mc_worldgen_config::preset(id) else { continue };
            for s in config_sources(GROUP_BUILTIN, &cfg) {
                if !out.iter().any(|o| o.biome == s.biome) {
                    out.push(s);
                }
            }
        }
        out
    })
}

/// Where the editor looks for other packs (published once a frame by the app).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PackFolders {
    pub dirs: Vec<PathBuf>,
    /// The open pack file.
    pub current: Option<PathBuf>,
}

const FOLDERS_KEY: &str = "studio-pack-folders";
const CACHE_KEY: &str = "studio-preset-sources";
const CACHE_AGE: Duration = Duration::from_secs(10);

pub fn publish_folders(ctx: &egui::Context, f: PackFolders) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(FOLDERS_KEY), f));
}

/// The sources outside the open document (other packs, built-in presets), read from disk at most every 10 seconds.
pub fn outside_sources(ctx: &egui::Context) -> Arc<Vec<Source>> {
    let key = egui::Id::new(CACHE_KEY);
    if let Some((at, list)) = ctx.data(|d| d.get_temp::<(Instant, Arc<Vec<Source>>)>(key)) {
        if at.elapsed() < CACHE_AGE {
            return list;
        }
    }
    let f = ctx.data(|d| d.get_temp::<PackFolders>(egui::Id::new(FOLDERS_KEY))).unwrap_or_default();
    let mut list = other_packs(&f.dirs, f.current.as_deref());
    list.extend(builtin().iter().cloned());
    let list = Arc::new(list);
    ctx.data_mut(|d| d.insert_temp(key, (Instant::now(), list.clone())));
    list
}

/// Points the biome's own references at `id`.
fn set_identity(biome: &mut Value, id: i64, name: &str, title: &str) {
    biome["id"] = json!(id);
    biome["name"] = json!(name);
    biome["title"] = json!(title);
    if let Some(dec) = biome.get_mut("decorator").and_then(Value::as_object_mut) {
        dec.insert("biome".into(), json!(id));
    }
}

fn with_item(cur: &Value, path: &str, item: Value) -> Value {
    let mut v = arr(cur, path).to_vec();
    v.push(item);
    Value::Array(v)
}

/// A new biome with all the settings of `src`: the next free id, the name "<source>_copy" (made unique; a registry name has no spaces) and the
/// title "<source title> copy". With `placed` (the Surface page) it gets the usual weighted row. One undo step. Returns the edit and the new name.
pub fn new_from(cur: &Value, reg: &[(String, i32)], src: &Value, placed: bool) -> Option<(Op, String)> {
    let id = next_band_id(cur, reg)?;
    let src_name = src.get("name").and_then(Value::as_str).unwrap_or("biome");
    let src_title = src.get("title").and_then(Value::as_str).filter(|t| !t.is_empty()).unwrap_or(src_name);
    let name = unique_name(cur, &format!("{src_name}_copy"), reg);
    let mut biome = src.clone();
    set_identity(&mut biome, id, &name, &format!("{src_title} copy"));
    let mut edits = vec![("band_biomes".to_string(), with_item(cur, "band_biomes", biome))];
    if placed {
        edits.push(("layers.placements".to_string(), with_item(cur, "layers.placements", json!({"biome": id, "climate": "temperate", "weight": 1}))));
    }
    Some((Op::Many(edits, format!("biome-from-preset:{id}")), name))
}

/// The edit that gives band biome `idx` all the settings of `src`, keeping its id, name and title (the placement rows name the biome by id, so they
/// stay). One undo step.
pub fn import_over(cur: &Value, idx: usize, src: &Value) -> Option<Op> {
    let mut list = arr(cur, "band_biomes").to_vec();
    let old = list.get(idx)?;
    let id = old.get("id").and_then(Value::as_i64)?;
    let name = old.get("name").and_then(Value::as_str)?.to_string();
    let title = old.get("title").and_then(Value::as_str).unwrap_or(&name).to_string();
    let mut biome = src.clone();
    set_identity(&mut biome, id, &name, &title);
    list[idx] = biome;
    Some(Op::Set("band_biomes".into(), Value::Array(list)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Editor;
    use mc_worldgen_config::WorldgenConfig;

    fn apply(e: &mut Editor, op: Op, now: f64) {
        match op {
            Op::Set(p, v) => {
                e.set(&p, v, now).unwrap();
            }
            Op::Many(m, k) => {
                e.set_many(&m, &k, now).unwrap();
            }
            Op::Focus(_) => {}
        }
    }

    /// An editor with a tall custom biome (shape, colours, a title) and a plain one.
    fn two_biomes() -> Editor {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        for t in [0.0, 1.0] {
            let (op, _) = crate::surface::add_surface_biome(e.doc(), &[]).unwrap();
            apply(&mut e, op, t);
        }
        e.set("band_biomes[0].base_height", json!(1.2), 2.0).unwrap();
        e.set("band_biomes[0].temperature", json!(0.1), 3.0).unwrap();
        e.set("band_biomes[0].colors.sky", json!(0x112233), 4.0).unwrap();
        e.set("band_biomes[0].title", json!("Tall One"), 5.0).unwrap();
        e
    }

    #[test]
    fn new_from_copies_the_settings_under_a_new_id_and_name() {
        let mut e = two_biomes();
        let src = e.doc()["band_biomes"][0].clone();
        let (op, name) = new_from(e.doc(), &[], &src, true).unwrap();
        assert_eq!(name, "surface_biome_copy");
        apply(&mut e, op, 10.0);
        let list = e.cfg().gen.band_biomes.clone();
        assert_eq!(list.len(), 3);
        let b = &list[2];
        assert_eq!((b.id, b.name.as_str(), b.title.as_str()), (42, "surface_biome_copy", "Tall One copy"));
        assert_eq!(b.decorator.biome, 42, "the decorator row names the new id");
        assert_eq!((b.base_height, b.temperature, b.colors.sky), (list[0].base_height, list[0].temperature, list[0].colors.sky));
        assert_eq!(e.doc()["layers"]["placements"].as_array().unwrap().iter().filter(|r| r["biome"] == 42).count(), 1, "the Surface page's weighted row");
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        // a second copy of the same source gets another name; without `placed` there is no row
        let (op, name2) = new_from(e.doc(), &[], &src, false).unwrap();
        assert_eq!(name2, "surface_biome_copy_2");
        apply(&mut e, op, 11.0);
        assert_eq!(e.doc()["layers"]["placements"].as_array().unwrap().iter().filter(|r| r["biome"] == 43).count(), 0);
        // one undo step each
        assert!(e.undo());
        assert_eq!(e.cfg().gen.band_biomes.len(), 3);
    }

    #[test]
    fn import_keeps_the_id_name_and_placements_and_one_undo_restores() {
        let mut e = two_biomes();
        let before = e.doc().clone();
        let src = e.doc()["band_biomes"][0].clone();
        let op = import_over(e.doc(), 1, &src).unwrap();
        apply(&mut e, op, 10.0);
        let (a, b) = (&e.cfg().gen.band_biomes[0], &e.cfg().gen.band_biomes[1]);
        assert_eq!((b.id, b.name.as_str(), b.title.as_str()), (41, "surface_biome_2", "Surface Biome 2"), "its own identity");
        assert_eq!((b.base_height, b.temperature, b.colors.sky), (a.base_height, a.temperature, a.colors.sky), "the source's settings");
        assert_eq!(b.decorator.biome, 41);
        assert_eq!(e.doc()["layers"]["placements"], before["layers"]["placements"], "the placement rows stay");
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert!(e.undo());
        assert_eq!(e.doc()["band_biomes"], before["band_biomes"], "one undo restores the biome");
        assert!(import_over(e.doc(), 9, &src).is_none(), "no such biome");
    }

    #[test]
    fn a_source_from_another_pack_file_is_read_and_a_broken_one_skipped() {
        let dir = std::env::temp_dir().join(format!("studio-lod-presets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let other = two_biomes();
        crate::model::save_pack(&dir.join("other.json"), other.cfg()).unwrap();
        std::fs::write(dir.join("broken.json"), "{ not json").unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        let found = other_packs(&[dir.clone(), dir.join("missing")], None);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().all(|s| s.group == "other.json"));
        assert!(found[0].label.contains("Tall One"), "{}", found[0].label);
        // the open file itself is left out (it is the "This pack" group)
        assert!(other_packs(std::slice::from_ref(&dir), Some(&dir.join("other.json"))).is_empty());
        // the source copies into a document that is not the one it came from
        let mut e = Editor::new(WorldgenConfig::vanilla());
        let (op, _) = new_from(e.doc(), &[], &found[0].biome, true).unwrap();
        apply(&mut e, op, 0.0);
        assert_eq!(e.cfg().gen.band_biomes[0].base_height, other.cfg().gen.band_biomes[0].base_height);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_built_in_presets_bring_biomes_and_this_pack_lists_its_own() {
        let e = two_biomes();
        let own = this_pack(e.doc());
        assert_eq!(own.len(), 2);
        assert!(own[0].label.starts_with("Tall One (surface_biome, id 40"));
        // a built-in source (if the presets bring any) copies too
        if let Some(first) = builtin().first() {
            let mut e2 = Editor::new(WorldgenConfig::vanilla());
            let (op, _) = new_from(e2.doc(), &[], &first.biome, false).unwrap();
            apply(&mut e2, op, 0.0);
            assert_eq!(e2.cfg().gen.band_biomes.len(), 1);
        }
    }
}
