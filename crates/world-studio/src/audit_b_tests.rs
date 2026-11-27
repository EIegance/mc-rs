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

// ---------------------------------------------------------------------------------------------------------------- audit 1125

fn poll_until(app: &mut App, ctx: &egui::Context, what: &str, done: impl Fn(&App) -> bool) {
    let start = std::time::Instant::now();
    while !done(app) {
        assert!(start.elapsed() < std::time::Duration::from_secs(10), "{what}: {:?}", app.message);
        app.poll_live(ctx);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn connected_app(dir: &std::path::Path) -> (App, egui::Context, impl Sized) {
    let server = live::tests::fake_server(dir, true);
    let ctx = egui::Context::default();
    let mut app = bare_app();
    app.pack_page.name = "t".into();
    app.connect_server(&ctx, dir.to_path_buf());
    poll_until(&mut app, &ctx, "the connection", |a| matches!(a.source, Source::Live(_)));
    (app, ctx, server)
}

/// M1: a publish saves the pages as they were when it was sent; a table added while it ran stays modified (title, draft, close question).
#[test]
fn edits_made_while_a_publish_runs_stay_modified() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut app, ctx, _server) = connected_app(tmp.path());
    app.loot.copy_vanilla(0).unwrap();
    assert!(app.loot.dirty());
    app.run_pack_action(content_ui::PackAction::PublishContent);
    assert!(matches!(&app.message, Some((true, m)) if m.contains("Publishing")), "{:?}", app.message);
    // the person goes on editing while the server answers
    app.loot.copy_vanilla(1).unwrap();
    poll_until(&mut app, &ctx, "the answer", |a| a.live.as_ref().is_some_and(|l| l.pending == 0));
    assert!(app.loot.dirty(), "the second table is not on the server");
    assert_eq!(app.unsaved_parts(), vec!["loot tables"]);
    // nothing edited after this one: it saves everything
    app.run_pack_action(content_ui::PackAction::PublishContent);
    poll_until(&mut app, &ctx, "the second answer", |a| a.live.as_ref().is_some_and(|l| l.pending == 0));
    assert!(!app.has_unsaved(), "{:?}", app.unsaved_parts());
}

/// M1, for "Apply to this world" (a worker answers later): the same rule.
#[test]
fn edits_made_while_an_apply_runs_stay_modified() {
    let ctx = egui::Context::default();
    let mut app = bare_app();
    // (a send fixes the pack id: the fingerprint it carries is the one with the id)
    app.pack_page.id = "t".into();
    app.pack_page.mark_saved();
    app.loot.copy_vanilla(0).unwrap();
    let sent = app.page_gens();
    app.pack_page.fake_task(Ok("Added t".into()), Some(sent));
    app.loot.copy_vanilla(1).unwrap();
    app.poll_apply(&ctx);
    assert!(app.loot.dirty(), "the table added while the worker ran is not in the world");
    assert!(matches!(&app.message, Some((true, m)) if m == "Added t"));
    // an answer with nothing edited since saves the pages; a failed one saves nothing
    let sent = app.page_gens();
    app.pack_page.fake_task(Err("no".into()), Some(sent));
    app.poll_apply(&ctx);
    assert!(app.loot.dirty(), "a failed apply saves nothing");
    app.pack_page.fake_task(Ok("Added t".into()), Some(sent));
    app.poll_apply(&ctx);
    assert!(!app.has_unsaved(), "{:?}", app.unsaved_parts());
}

/// S4: a lost connection says so instead of sending into the void.
#[test]
fn a_publish_to_a_lost_connection_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut app, ctx, _server) = connected_app(tmp.path());
    assert!(app.can_save());
    // the fake server hangs up on this one
    app.live.as_mut().unwrap().send(live::Cmd::Activate(99));
    poll_until(&mut app, &ctx, "the loss", |a| a.live.as_ref().is_some_and(|l| matches!(l.status, live::Status::Lost(_))));
    assert!(!app.can_save(), "Ctrl+S on a lost connection has nothing to send to");
    app.loot.copy_vanilla(0).unwrap();
    app.run_pack_action(content_ui::PackAction::PublishContent);
    assert!(matches!(&app.message, Some((false, m)) if m.contains("Not connected")), "{:?}", app.message);
    assert_eq!(app.live.as_ref().unwrap().pending, 0, "nothing is waiting for an answer that never comes");
    app.message = None;
    app.publish_live();
    assert!(matches!(&app.message, Some((false, m)) if m.contains("Not published")), "{:?}", app.message);
    assert!(app.loot.dirty());
}

/// S8: edits made while "Connecting ..." ran are kept; the server's version is offered, not forced.
#[test]
fn edits_made_while_connecting_are_not_replaced_silently() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = live::tests::fake_server(tmp.path(), true);
    let ctx = egui::Context::default();
    let mut app = bare_app();
    app.apply(vec![Op::Set("terrain.sea_level".into(), json!(66))], 0.0);
    app.connect_server(&ctx, tmp.path().to_path_buf());
    poll_until(&mut app, &ctx, "the connection", |a| matches!(a.source, Source::Live(_)));
    assert_eq!(app.editor.cfg().gen.terrain.sea_level, 66, "the edit is still there");
    assert!(app.editor.dirty());
    let Some(Action::LoadVersion(n, cfg)) = app.confirm.clone() else { panic!("no question: {:?}", app.confirm) };
    assert_eq!(cfg.gen.terrain.sea_level, 63);
    // "Discard" opens the server's version
    app.confirm = None;
    app.perform(&ctx, Action::LoadVersion(n, cfg));
    assert_eq!(app.editor.cfg().gen.terrain.sea_level, 63);
    assert!(matches!(app.source, Source::Live(_)));
}

/// S3: while a worker writes the world, nothing else may write it.
#[test]
fn nothing_writes_the_world_while_the_pack_worker_runs() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world_with_worldgen(tmp.path());
    let mut app = opened(&w);
    app.apply(vec![Op::Set("terrain.sea_level".into(), json!(70))], 0.0);
    assert!(app.can_apply());
    app.pack_page.fake_task(Ok("Added t".into()), None);
    assert!(!app.can_apply(), "no second world gen version while the worker runs");
    app.save();
    assert!(matches!(&app.message, Some((false, m)) if m.contains("still being added")), "{:?}", app.message);
    app.apply_to_world();
    assert_eq!(versions(&w), (0, 1), "nothing was written");
    app.activate_previous();
    assert_eq!(versions(&w), (0, 1));
}

/// S2: Ctrl+Z belongs to the page it is pressed on.
#[test]
fn undo_belongs_to_the_page_on_screen() {
    assert_eq!(undo_target(true, None), UndoTarget::Editor);
    assert_eq!(undo_target(true, Some(shell::ATMOSPHERE_ENTRY)), UndoTarget::Atmos);
    for i in [shell::PACK_ENTRY, shell::STRUCTURES_ENTRY, shell::LOOT_ENTRY, shell::ENTITIES_ENTRY, shell::SPAWNS_ENTRY, shell::TEXTURES_ENTRY, shell::STAMPS_ENTRY] {
        assert_eq!(undo_target(true, Some(i)), UndoTarget::Nothing, "page {i}");
    }
    // (a search result list shows world gen pages)
    assert_eq!(undo_target(false, Some(shell::LOOT_ENTRY)), UndoTarget::Editor);
}

/// M2: a restored draft owns only what it had; the pages do not claim the whole pack.
#[test]
fn a_restored_draft_does_not_claim_the_whole_pack() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("draft");
    let restore = |a: &App| {
        draft::write(&dir, &a.draft_snapshot()).unwrap();
        let found = draft::read(&dir).unwrap();
        let mut b = bare_app();
        b.draft = draft::DraftState::from_dir(Some(dir.clone()));
        b.draft.offer = None;
        b.draft_restore(&found);
        b
    };
    // loot tables added to an empty page (nothing was loaded from the pack): the draft owns no section
    let mut a = bare_app();
    a.loot.copy_vanilla(0).unwrap();
    let b = restore(&a);
    assert_eq!(b.loot.items.len(), 1);
    assert!(b.replace_sections().is_empty(), "an Apply would delete the pack's structures, entities, spawns and atmosphere: {:?}", b.replace_sections());
    // a page that was loaded from the pack owns its section when restored too
    a.loot.from_pack = true;
    let b = restore(&a);
    assert_eq!(b.replace_sections(), vec![mc_content::pack::Section::Loot]);
    // (also when the page is empty now: its tables were removed on purpose)
    a.loot.items.clear();
    let b = restore(&a);
    assert_eq!(b.replace_sections(), vec![mc_content::pack::Section::Loot]);
}

/// S1: one half-typed item does not take its page (or the draft's good pages file) out of the draft.
#[test]
fn an_invalid_item_does_not_empty_the_draft() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("draft");
    let mut a = bare_app();
    a.ents.items.push(entities_ui::VariantItem { name: "ok".into(), def: mc_content::entities::EntityDef { name: "Ok".into(), base: "zombie".into(), ..Default::default() } });
    let half = mc_content::entities::EntityDef::default();
    assert!(half.validate().is_err());
    a.ents.items.push(entities_ui::VariantItem { name: "half".into(), def: half });
    assert!(a.ents.pack_entries().is_err());
    a.loot.copy_vanilla(0).unwrap();
    draft::write(&dir, &a.draft_snapshot()).unwrap();
    let found = draft::read(&dir).unwrap();
    assert!(found.snapshot.pages.is_some(), "the valid items are in the draft");
    let mut b = bare_app();
    b.draft = draft::DraftState::from_dir(Some(dir.clone()));
    b.draft.offer = None;
    b.draft_restore(&found);
    assert_eq!(b.ents.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["ok"]);
    assert_eq!(b.loot.items.len(), 1);
    // only an invalid item left: the last good pages file stays
    a.ents.items.remove(0);
    a.loot.items.clear();
    let snap = a.draft_snapshot();
    assert!(snap.pages.is_none() && snap.keep_pages);
    draft::write(&dir, &snap).unwrap();
    assert!(draft::read(&dir).unwrap().snapshot.pages.is_some(), "the previous good draft of the pages is not deleted");
    // nothing on the pages at all: no pages
    a.ents.items.clear();
    draft::write(&dir, &a.draft_snapshot()).unwrap();
    assert!(draft::read(&dir).unwrap().snapshot.pages.is_none());
}

/// M4: a draft whose config does not read still restores its pages, is moved to `failed-*/` (both files), and the next tick removes nothing.
#[test]
fn a_draft_that_fails_to_restore_is_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().to_path_buf();
    let mut a = bare_app();
    a.loot.copy_vanilla(0).unwrap();
    let mut snap = a.draft_snapshot();
    assert!(snap.pages.is_some());
    snap.cfg_json = "{bad".into();
    draft::write(&base.join("1-2-3"), &snap).unwrap();
    let mut b = bare_app();
    b.draft = draft::DraftState::from_dir(Some(base.clone()));
    let found = b.draft.offer.take().expect("the draft of a window that is gone is offered");
    b.draft_restore(&found);
    assert_eq!(b.loot.items.len(), 1, "the pages come back although the config does not read");
    b.draft.written = true;
    b.draft_tick(100.0, false);
    let failed: Vec<_> = std::fs::read_dir(&base).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("failed-")).collect();
    assert_eq!(failed.len(), 1);
    assert!(failed[0].path().join("draft.json").is_file() && failed[0].path().join("pages.mcsp").is_file(), "the tick removed nothing");
    assert!(b.message.as_ref().is_some_and(|(ok, t)| !ok && t.contains("failed-")), "the message names the folder: {:?}", b.message);
    // a good draft restores, and its folder goes once this window has written its own
    draft::write(&base.join("4-5-6"), &a.draft_snapshot()).unwrap();
    let mut c = bare_app();
    c.draft = draft::DraftState::from_dir(Some(base.clone()));
    let found = c.draft.offer.take().unwrap();
    c.draft_restore(&found);
    assert!(base.join("4-5-6").join("draft.json").is_file(), "the old draft stays until the new one is written");
    let snap = c.draft_snapshot();
    c.draft.write(&snap).unwrap();
    assert!(!base.join("4-5-6").exists());
}

/// S5: a worker that ended without an answer is an error, not a window that waits for ever.
#[test]
fn a_dead_upgrade_worker_is_an_error() {
    let (tx, rx) = std::sync::mpsc::channel::<Result<String, String>>();
    assert!(upgrade_poll(&rx).is_none());
    drop(tx);
    assert!(upgrade_poll(&rx).is_some_and(|r| r.is_err()));
}
