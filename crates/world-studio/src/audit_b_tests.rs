//! World Studio audit, slice B: Ctrl+S and "Save as" on a world, the registry names after an apply, and the page jump of the Decoration page. The
//! pure parts (the reference walker, the page reset, the routing of problems) have their tests beside them.

use super::*;
use serde_json::json;

fn bare_app() -> App {
    App {
            vanilla: vanilla_for(BaseKind::VanillaDefault),
            editor: Editor::new(WorldgenConfig::vanilla()),
            source: Source::Untitled("vanilla".into()),
            page: Page::Biomes,
            dark: true,
            applied_dark: None,
            message: None,
            confirm: None,
            allow_close: false,
            last_title: String::new(),
            draft: crate::draft::DraftState::default(),
            framelog: framelog::FrameLog::from_env(),
            shot: None,
            map: map_ui::MapView::new(),
            view3d: view3d::View3d::new(),
            side: side_ui::SideView::new(),
            builder: builder::BuilderView::new(),
            profile_gen: (String::new(), std::sync::Arc::new(mc_worldgen_config::GenConfig::default())),
            reg_names: Vec::new(),
            tab: PreviewTab::Map,
            follow_page: true,
            focus_ore: None,
            gizmo_carver: None,
            last_page: Page::Biomes,
            layers_prompt: None,
            fly: None,
            fly_status: flythrough::Status::Idle,
            fly_keep: false,
            fly_view_distance: flythrough::DEFAULT_VIEW_DISTANCE,
            fly_shot: None,
            live: None,
            deferred_sets: None,
            live_hook: None,
            upgrade: UpgradeUi::Idle,
            wg: WorldWg::default(),
            pack: pack_ui::PackUi::Idle,
            pack_author: String::new(),
            pack_page: content_ui::PackPage::default(),
            structs: structures_ui::StructuresPage::default(),
            ents: entities_ui::EntityContent::default(),
            loot: loot_ui::LootPage::default(),
            atmos: atmos_ui::AtmosPage::default(),
            stamps: stamps_ui::StampsPage::default(),
        parts: crate::parts_ui::PartsUi::default(),
            export_to: None,
            shell: Shell::default(),
            tools: tools::Tools::default(),
            tour: tour::Tour::default(),
            advice: (String::new(), Vec::new()),
        }
}

/// A closed world with custom world gen enabled (version 0 = vanilla).
fn world_with_worldgen(dir: &std::path::Path) -> PathBuf {
    use mc_core::nbt::{self, NamedCompound, Nbt, NbtCompound};
    let w = dir.join("w");
    std::fs::create_dir_all(&w).unwrap();
    let mut data = NbtCompound::new();
    data.put("LevelName", Nbt::String(mc_jvm::JString::from("w")));
    data.put("RandomSeed", Nbt::Long(5));
    data.put("version", Nbt::Int(19133));
    let mut root = NbtCompound::new();
    root.put("Data", Nbt::Compound(data));
    let bytes = nbt::write(&NamedCompound { name: mc_jvm::JString::new(), compound: root }).unwrap();
    std::fs::write(w.join("level.dat"), mc_core::compression::gzip_compress(&bytes)).unwrap();
    mc_worldgen_config::WorldGenStore::create(&w, &WorldgenConfig::vanilla()).unwrap();
    w
}

fn opened(w: &std::path::Path) -> App {
    let (summary, cfg) = open::open_world(w, SystemTime::now()).unwrap();
    let mut app = bare_app();
    app.wg = WorldWg::read(w);
    app.replace(cfg, Source::World(Box::new(summary)));
    app
}

fn versions(w: &std::path::Path) -> (u32, usize) {
    let store = mc_worldgen_config::WorldGenStore::open(w).unwrap().unwrap();
    (store.active_number(), store.versions().len())
}

#[test]
fn ctrl_s_on_a_world_applies_in_place_and_keeps_the_world_as_the_source() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world_with_worldgen(tmp.path());
    let mut app = opened(&w);
    assert_eq!(app.save_label(), "Apply to this world");
    app.apply(vec![Op::Set("terrain.sea_level".into(), json!(70))], 0.0);
    assert!(app.editor.dirty() && app.can_save());
    // (a save dialog would block the test: Save runs the apply of the world)
    app.save();
    assert!(matches!(app.source, Source::World(_)), "still attached to the world");
    assert!(!app.editor.dirty());
    assert_eq!(versions(&w), (1, 2));
    assert!(matches!(&app.message, Some((true, m)) if m.contains("Version 1")), "{:?}", app.message);
    // a draft with problems is not applied by Ctrl+S
    app.apply(vec![Op::Set("layers.placements".into(), json!([{"biome": 99, "climate": "temperate", "weight": 1}]))], 1.0);
    assert!(!app.editor.issues().is_empty());
    app.save();
    assert!(matches!(&app.message, Some((false, m)) if m.contains("Not applied")), "{:?}", app.message);
    assert_eq!(versions(&w), (1, 2));
}

#[test]
fn save_as_on_a_world_writes_a_copy_and_leaves_the_source_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world_with_worldgen(tmp.path());
    let mut app = opened(&w);
    app.apply(vec![Op::Set("terrain.sea_level".into(), json!(70))], 0.0);
    let copy = tmp.path().join("copy.json");
    app.save_to(copy.clone());
    assert!(copy.is_file());
    assert!(matches!(app.source, Source::World(_)), "Apply to this world stays");
    assert!(app.editor.dirty(), "the copy is not the world: the draft is still unsaved there");
    // an untitled preset becomes the pack it was saved as
    let mut preset_app = bare_app();
    preset_app.apply(vec![Op::Set("terrain.sea_level".into(), json!(70))], 0.0);
    preset_app.save_to(tmp.path().join("pack.json"));
    assert!(matches!(preset_app.source, Source::Pack(_)) && !preset_app.editor.dirty());
}

#[test]
fn the_registry_is_read_again_after_an_apply_so_a_recreated_biome_never_clashes() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world_with_worldgen(tmp.path());
    let mut app = opened(&w);
    assert!(app.reg_names.is_empty());
    let (op, name) = surface::add_surface_biome(app.editor.doc(), &app.reg_names).unwrap();
    assert_eq!(name, "surface_biome");
    app.apply(vec![op], 0.0);
    app.save();
    assert!(matches!(&app.message, Some((true, _))), "{:?}", app.message);
    assert_eq!(app.reg_names, [("surface_biome".to_string(), 40)], "re-read after the apply");
    // delete it and make another: the old name and id are the world's for ever, so the new biome gets a fresh pair and applies
    let remove = vertical::remove_biome(app.editor.doc(), 0).unwrap();
    app.apply(vec![remove], 1.0);
    let (op, name) = surface::add_surface_biome(app.editor.doc(), &app.reg_names).unwrap();
    assert_eq!(name, "surface_biome_2");
    app.apply(vec![op], 2.0);
    assert_eq!(app.editor.cfg().gen.band_biomes[0].id, 41);
    app.save();
    assert!(matches!(&app.message, Some((true, _))), "{:?}", app.message);
    assert_eq!(app.reg_names.len(), 2);
    // a rename of a biome the world knows is a problem on its name (the apply would refuse), named in the editor
    let rename = vertical::rename_biome(app.editor.doc(), 0, "renamed").unwrap();
    app.apply(vec![rename], 3.0);
    let issues = biome_refs::registry_issues(app.editor.doc(), &app.reg_names);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].path, "band_biomes[0].name");
}

#[test]
fn the_decoration_page_links_to_the_surface_page() {
    let mut app = bare_app();
    assert_eq!(app.page, Page::Biomes);
    app.apply(vec![Op::Focus("goto:surface".into())], 0.0);
    assert_eq!(app.page, Page::Surface);
    assert!(!app.editor.dirty(), "a jump changes no value");
}
