//! SET-2: the settings store - format 2 (only the non-defaults), the migration of today's files, the environment, the default-change rule, the re-read.

use super::*;
use crate::ext_options::{self as ext, ExtOptions};
use crate::gfx_options::{self as gfx, GfxOptions};
use std::time::Duration;

/// The launcher's graphics file (the user's real-looking sample: every key, none at its default) and extensions file.
const GRAPHICS_SAMPLE: &str = include_str!("../testdata/rust-graphics-sample.txt");
const EXTENSIONS_SAMPLE: &str = include_str!("../testdata/rust-extensions-sample.txt");

fn no_env(_: &str) -> Option<String> {
    None
}

fn parse(text: &str) -> HashMap<String, String> {
    parse_file(text, &mut Vec::new())
}

/// The sample files as the launcher wrote them (header line first, as in the real files).
fn launcher_graphics() -> String {
    format!("# written by the launcher\n{GRAPHICS_SAMPLE}")
}

/// The options the OLD readers made of the two files: the graphics file through `gfx_options::resolve`, the extensions file through
/// `ext_options::resolve`.
fn old_views(graphics: &str, extensions: &str) -> (Vec<(String, String)>, ExtOptions) {
    let g = gfx::resolve(&parse(graphics), &no_env, &mut Vec::new());
    (gfx::entries(&g), ext::resolve(&[], &no_env, &parse(extensions)))
}

/// The options the new store gives.
fn new_views(store: &Store) -> (Vec<(String, String)>, ExtOptions) {
    (gfx::entries(&gfx::resolve_store(store, &no_env, false)), ext::resolve_store(store, &[], &no_env))
}

struct Dir {
    dir: tempfile::TempDir,
}

impl Dir {
    fn new() -> Dir {
        Dir { dir: tempfile::tempdir().unwrap() }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let p = self.path(name);
        std::fs::write(&p, text).unwrap();
        p
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap()
    }
}

/// The written keys of a format-2 text, in order.
fn keys_of(text: &str) -> Vec<String> {
    text.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split_once('=')).map(|(k, _)| k.to_string()).collect()
}

// ---- migration ---------------------------------------------------------------------------------------------------------------------

#[test]
fn the_samples_cover_every_key_of_the_code() {
    let g = parse(&launcher_graphics());
    let e = parse(EXTENSIONS_SAMPLE);
    for k in gfx::file_order() {
        assert!(g.contains_key(&k), "the graphics sample lacks {k}");
    }
    for k in ext::KEYS {
        assert!(e.contains_key(*k), "the extensions sample lacks {k}");
    }
}

#[test]
fn the_users_files_migrate_without_losing_a_changed_value() {
    let d = Dir::new();
    let g = d.write(LEGACY_GRAPHICS_FILE, &launcher_graphics());
    let e = d.write(FILE_NAME, EXTENSIONS_SAMPLE);
    let (store, opened) = open(&e, std::slice::from_ref(&g));
    let Opened::Migrated(kept) = opened else { panic!("not migrated") };
    assert_eq!(kept.len(), 2, "{kept:?}");

    // the same options as the old readers made of the two files
    assert_eq!(new_views(&store), old_views(&launcher_graphics(), EXTENSIONS_SAMPLE));
    // ... and as a later start reads from the new file alone
    let (again, opened) = open(&e, std::slice::from_ref(&g));
    assert_eq!(opened, Opened::Plain);
    assert_eq!(new_views(&again), old_views(&launcher_graphics(), EXTENSIONS_SAMPLE));
    assert_eq!(again.text(), store.text());

    // every key of the old files is either written (it differs from its default) or at its default
    let new_text = d.read(FILE_NAME);
    assert!(is_format2(&new_text), "{new_text}");
    let new_map = parse(&new_text);
    let old: HashMap<String, String> = parse(&launcher_graphics()).into_iter().chain(parse(EXTENSIONS_SAMPLE)).collect();
    let (named, runs) = renderers(&old);
    let mut at_default = 0;
    for (k, v) in &old {
        let s = mc_settings::setting(k).unwrap_or_else(|| panic!("{k} is in no registry row"));
        let default = is_default(s, v, named) && (named == runs || is_default(s, v, runs));
        match new_map.get(k) {
            Some(w) => {
                assert!(!default, "{k}={v} is a default and was written");
                assert_eq!(w, v, "{k}");
            }
            None => {
                assert!(default, "{k}={v} was lost");
                at_default += 1;
            }
        }
    }
    // (the launcher's samples keep a few keys at the default: announce_achievements=off, and in a build without the performance layer occlusion_culling=off)
    assert!(at_default >= 1, "the sample is meant to have a default or two");
    assert_eq!(new_map.len() + at_default, old.len());

    // the old files are kept: the graphics file renamed, the extensions file copied
    assert!(!g.exists());
    assert_eq!(d.read("rust-graphics.txt.old"), launcher_graphics());
    assert_eq!(d.read("rust-extensions.txt.old"), EXTENSIONS_SAMPLE);
}

#[test]
fn the_written_keys_are_in_registry_order_under_page_comments() {
    let d = Dir::new();
    let g = d.write(LEGACY_GRAPHICS_FILE, &launcher_graphics());
    let e = d.write(FILE_NAME, EXTENSIONS_SAMPLE);
    open(&e, &[g]);
    let text = d.read(FILE_NAME);
    assert!(text.starts_with(FORMAT_HEADER), "{text}");
    let order: Vec<&str> = SETTINGS.iter().map(|s| s.key).collect();
    let keys = keys_of(&text);
    let positions: Vec<usize> = keys.iter().map(|k| order.iter().position(|o| o == k).unwrap()).collect();
    assert!(positions.windows(2).all(|w| w[0] < w[1]), "{keys:?}");
    assert!(text.contains("# [Video]\n") && text.contains("# [Performance]\n"), "{text}");
}

#[test]
fn only_the_graphics_file_or_only_the_extensions_file_migrates_alone() {
    let d = Dir::new();
    let g = d.write(LEGACY_GRAPHICS_FILE, "# written by the launcher\nsky=off\nrender_distance=12\nstars=on\n");
    let e = d.path(FILE_NAME);
    let (store, opened) = open(&e, std::slice::from_ref(&g));
    assert!(matches!(opened, Opened::Migrated(_)));
    assert_eq!(keys_of(&d.read(FILE_NAME)), ["render_distance", "sky"], "stars=on is the default; the launcher's 12 is kept");
    assert_eq!(store.get("sky"), Some("off"));
    assert!(!d.path("rust-extensions.txt.old").exists(), "there was no extensions file to keep");

    let d = Dir::new();
    let e = d.write(FILE_NAME, "# written by the launcher\nctrl_sprint=on\nshare_skin=on\nstats_per_world=off\n");
    let (_, opened) = open(&e, &[d.path(LEGACY_GRAPHICS_FILE)]);
    assert!(matches!(opened, Opened::Migrated(_)));
    assert_eq!(keys_of(&d.read(FILE_NAME)), ["ctrl_sprint", "stats_per_world"]);
    assert!(d.path("rust-extensions.txt.old").exists());
}

#[test]
fn nothing_to_migrate_writes_nothing() {
    let d = Dir::new();
    let (store, opened) = open(&d.path(FILE_NAME), &[d.path(LEGACY_GRAPHICS_FILE)]);
    assert_eq!(opened, Opened::Plain);
    assert!(store.map().is_empty());
    assert!(!d.path(FILE_NAME).exists());
}

#[test]
fn what_the_game_wrote_wins_over_what_the_launcher_wrote() {
    let d = Dir::new();
    // the launcher's extensions file and a graphics file the game wrote later: both name `sky`
    let g = d.write(LEGACY_GRAPHICS_FILE, &format!("{GAME_MARKER} (Options > Video Settings > Rust Graphics...)\nsky=off\nclouds=off\n"));
    let e = d.write(FILE_NAME, "# written by the launcher\nsky=on\nctrl_sprint=on\n");
    let (store, _) = open(&e, &[g]);
    assert_eq!(store.get("sky"), Some("off"));
    assert_eq!((store.get("clouds"), store.get("ctrl_sprint")), (Some("off"), Some("on")));

    // and the other way round: the extensions file is the game's, the graphics file the launcher's
    let d = Dir::new();
    let g = d.write(LEGACY_GRAPHICS_FILE, "# written by the launcher\nsky=off\n");
    let e = d.write(FILE_NAME, &format!("{GAME_MARKER} (Options > Extensions...)\nsky=on\nctrl_sprint=on\n"));
    let (store, _) = open(&e, &[g]);
    assert_eq!(store.get("sky"), Some("on"));
    assert_eq!(keys_of(&d.read(FILE_NAME)), ["ctrl_sprint"], "sky=on is the default, ctrl_sprint is not");
}

#[test]
fn unknown_keys_survive_the_migration_and_come_last() {
    let d = Dir::new();
    let g = d.write(LEGACY_GRAPHICS_FILE, "# written by the launcher\nzzz_future=1\nsky=off\n");
    let e = d.write(FILE_NAME, "# written by the launcher\naaa_future=2\nctrl_sprint=on\n");
    open(&e, &[g]);
    assert_eq!(keys_of(&d.read(FILE_NAME)), ["sky", "ctrl_sprint", "aaa_future", "zzz_future"]);
}

#[test]
fn the_graphics_file_named_by_the_flag_or_the_variable_is_migrated_too_and_a_listed_file_once() {
    let d = Dir::new();
    let elsewhere = Dir::new();
    let g = elsewhere.write("custom-graphics.txt", "sky=off\n");
    let same = d.write(LEGACY_GRAPHICS_FILE, "stars=off\n");
    let args: Vec<String> = ["--graphics".to_string(), g.to_string_lossy().into_owned()].to_vec();
    let paths = legacy_graphics_paths(d.dir.path(), &args, Some(&same.to_string_lossy()));
    assert_eq!(paths.len(), 3);
    let (store, opened) = open(&d.path(FILE_NAME), &paths);
    let Opened::Migrated(kept) = opened else { panic!("not migrated") };
    assert_eq!(kept.len(), 2, "the file named twice is renamed once: {kept:?}");
    assert_eq!((store.get("sky"), store.get("stars")), (Some("off"), Some("off")));
    assert!(elsewhere.path("custom-graphics.txt.old").exists() && d.path("rust-graphics.txt.old").exists());
    assert!(!g.exists() && !same.exists());
}

#[test]
fn the_extensions_file_comes_from_the_flag_or_the_game_folder() {
    let dir = Path::new("game");
    assert_eq!(path_from(dir, &[]), dir.join("rust-extensions.txt"));
    let args: Vec<String> = ["--jar", "x", "--extensions", "elsewhere/ext.txt"].map(String::from).to_vec();
    assert_eq!(path_from(dir, &args), PathBuf::from("elsewhere/ext.txt"));
    assert_eq!(path_from(dir, &["--extensions".to_string()]), dir.join("rust-extensions.txt"), "a trailing flag has no value");
}

// ---- format 2 ----------------------------------------------------------------------------------------------------------------------

#[test]
fn the_store_writes_only_what_differs_from_the_default() {
    let mut store = Store::new(HashMap::new(), None);
    assert_eq!(keys_of(&store.text()), Vec::<String>::new());
    // a default (in the file's words or others) is not written, a different value is
    for (k, v) in [("sky", "on"), ("ctrl_sprint", "off"), ("entity_distance", "100"), ("fog_scale", "1.0"), ("stars", "TRUE"), ("render_scale", "100%")] {
        store.set(k, Some(v));
    }
    assert_eq!(keys_of(&store.text()), Vec::<String>::new(), "{}", store.text());
    store.set("sky", Some("off"));
    store.set("entity_distance", Some("150"));
    store.set("flight_key", Some("M"));
    let written = keys_of(&store.text());
    for k in ["sky", "entity_distance", "flight_key"] {
        assert!(written.iter().any(|w| w == k), "{k} in {written:?}");
    }
    assert!(!written.iter().any(|w| ["stars", "fog_scale", "render_scale", "ctrl_sprint"].contains(&w.as_str())));
    // a key without a default (Max FPS, Draw Distance) is a value whenever it is there
    store.set("fps_limit", Some("60"));
    store.set("render_distance", Some("12"));
    assert!(keys_of(&store.text()).contains(&"fps_limit".to_string()) && keys_of(&store.text()).contains(&"render_distance".to_string()));
}

#[test]
fn a_default_that_follows_the_renderer_is_dropped_only_where_it_is_the_default() {
    // rod_fix: off with gl, on with vulkan (the file names the renderer)
    let gl = Store::new(parse("renderer=gl\nrod_fix=off\nlazy_animation=off"), None);
    // (an explicit gl is not the default renderer since VULKAN-DEFAULT, so it is written; the two off words are GL's defaults and are not)
    assert_eq!(keys_of(&gl.text()), ["renderer"], "off is the GL default of both: {}", gl.text());
    let vk = Store::new(parse("renderer=vulkan\nrod_fix=off\nlazy_animation=off"), None);
    let written = keys_of(&vk.text());
    assert!(written.contains(&"rod_fix".to_string()) && written.contains(&"lazy_animation".to_string()), "off is not the Vulkan default: {written:?}");
    // an `on` that is the Vulkan default stays where this build cannot run Vulkan (there it is not the default of the renderer that starts)
    let vk_on = Store::new(parse("renderer=vulkan\nrod_fix=on"), None);
    assert_eq!(keys_of(&vk_on.text()).contains(&"rod_fix".to_string()), !cfg!(feature = "vulkan"));
}

#[test]
fn a_default_that_changes_later_reaches_a_player_who_never_touched_the_key() {
    // the player changed one key; every other key is absent from the file, so whatever the code's default is on the day applies
    let mut store = Store::new(HashMap::new(), None);
    store.set("fps_limit", Some("60"));
    let text = store.text();
    assert_eq!(keys_of(&text), ["fps_limit"]);
    let (g, e) = (gfx::resolve(&parse(&text), &no_env, &mut Vec::new()), ext::resolve(&[], &no_env, &parse(&text)));
    assert_eq!(gfx::entries(&g).into_iter().filter(|(k, _)| k != "fps_limit").collect::<Vec<_>>(), gfx::entries(&GfxOptions { fps_limit: None, ..g.clone() }), "everything else is the code's default");
    assert_eq!(e, ExtOptions::default());

    // a value that was the default and stops being one is written from then on, a value that becomes the default drops out
    let mut store = Store::new(parse("sky=off\nclouds=on"), None);
    assert_eq!(keys_of(&store.text()), ["sky"]);
    let moved = |s: &Setting, v: &str, vulkan: bool| match s.key {
        "sky" => v == "off",
        "clouds" => v == "off",
        _ => is_default(s, v, vulkan),
    };
    assert_eq!(keys_of(&store.text_with(&moved)), ["clouds"], "clouds=on is no longer the default, sky=off is");
    store.set("clouds", None);
    assert!(keys_of(&store.text_with(&moved)).is_empty());
}

#[test]
fn an_unlisted_key_of_the_dedicated_server_is_kept_like_any_unknown_key() {
    let store = Store::new(parse("server-relight=true\nsky=off"), None);
    assert_eq!(keys_of(&store.text()), ["sky", "server-relight"]);
}

#[test]
fn save_writes_the_file_atomically_when_an_edit_changed_it_and_a_later_start_reads_it() {
    let d = Dir::new();
    let path = d.path(FILE_NAME);
    let (mut store, _) = open(&path, &[]);
    assert!(!store.save().unwrap(), "nothing changed, nothing written");
    assert!(!path.exists());
    store.set("entity_distance", Some("300"));
    store.set("flight_key", Some("m"));
    assert!(store.save().unwrap());
    assert!(!d.path("rust-extensions.txt.tmp").exists(), "the temporary file is renamed away");
    let (again, opened) = open(&path, &[]);
    assert_eq!(opened, Opened::Plain);
    let e = ext::resolve_store(&again, &[], &no_env);
    assert_eq!((e.entity_distance, e.flight_key), (300, 'M'));
    assert!(!store.save().unwrap());
    // no path: nothing written, the edit lasts for the session
    let mut nowhere = Store::new(HashMap::new(), None);
    nowhere.set("sky", Some("off"));
    assert!(!nowhere.save().unwrap() && nowhere.dirty());
}

// ---- environment -------------------------------------------------------------------------------------------------------------------

#[test]
fn every_old_variable_still_reaches_the_view_that_reads_it_and_mc_opt_wins_over_it() {
    let store = Store::new(HashMap::new(), None);
    for s in SETTINGS.iter().filter(|s| s.side != Side::Dedicated) {
        for alias in s.env_aliases {
            let only_alias = |n: &str| (n == *alias).then(|| "x".to_string());
            assert_eq!(store.env(&only_alias)(alias).as_deref(), Some("x"), "{alias} of {}", s.key);
            let both = |n: &str| match n {
                n if n == *alias => Some("old".to_string()),
                n if n == opt_var(s.key) => Some("new".to_string()),
                _ => None,
            };
            assert_eq!(store.env(&both)(alias).as_deref(), Some("new"), "MC_OPT beats {alias}");
        }
    }
    // the name is the key in upper case
    assert_eq!(opt_var("vk_gpu_translucent"), "MC_OPT_VK_GPU_TRANSLUCENT");
    // a name that is no alias passes through
    let any = |n: &str| (n == "MC_SOUND").then(|| "off".to_string());
    assert_eq!(store.env(&any)("MC_SOUND").as_deref(), Some("off"));
}

#[test]
fn the_graphics_view_reads_mc_opt_and_the_old_mc_gfx_name() {
    let store = Store::new(parse("sky=on\nstars=on"), None);
    let env = |n: &str| match n {
        "MC_GFX_SKY" => Some("off".to_string()),
        "MC_OPT_STARS" => Some("off".to_string()),
        "MC_OPT_CLOUDS" => Some("off".to_string()),
        "MC_GFX_CLOUDS" => Some("on".to_string()),
        _ => None,
    };
    let o = gfx::resolve_store(&store, &env, false);
    assert!(!o.details.flags[0], "the old name works");
    assert!(!o.details.flags[1], "MC_OPT works");
    assert!(!o.details.flags[3], "MC_OPT wins over the old name");
    // an edit of a key frees it from both
    let mut store = store;
    store.set("sky", Some("on"));
    store.set("clouds", Some("on"));
    let o = gfx::resolve_store(&store, &env, false);
    assert!(o.details.flags[0] && o.details.flags[3]);
    assert!(!o.details.flags[1], "stars were not edited");
}

#[test]
fn the_variables_are_never_written_back() {
    let mut store = Store::new(parse("fps_limit=60"), None);
    store.set("fps_limit", Some("80"));
    let env = |n: &str| (n == "MC_OPT_SKY").then(|| "off".to_string());
    let _ = gfx::resolve_store(&store, &env, false);
    assert_eq!(keys_of(&store.text()), ["fps_limit"]);
}

// ---- the registry's lists ----------------------------------------------------------------------------------------------------------

#[test]
fn the_live_next_world_and_restart_lists_are_the_registrys() {
    let (live, next, restart) = (keys_applying(Apply::Live), keys_applying(Apply::NextWorld), keys_applying(Apply::Restart));
    assert!(restart.contains(&"renderer") && restart.contains(&"vk_tier") && restart.contains(&"perf_layer") && restart.contains(&"gl_no_error_context"));
    assert!(restart.contains(&"hdr"));
    assert_eq!(restart.len(), 5, "{restart:?}");
    assert!(next.contains(&"fill_order") && next.contains(&"simulation_distance") && next.contains(&"stats_per_world"));
    assert!(live.contains(&"sky") && live.contains(&"ctrl_sprint") && live.contains(&"render_scale"));
    // every client key is in exactly one list
    let client = SETTINGS.iter().filter(|s| s.side != Side::Dedicated).count();
    assert_eq!(live.len() + next.len() + restart.len(), client);
    // the pending list of each view is that list
    let g = GfxOptions { vk_tier: gfx::VkTier::Modern, client_relight: true, ..GfxOptions::default() };
    assert_eq!(gfx::restart_keys(&GfxOptions::default(), &g), ["vk_tier"]);
    let e = ExtOptions { perf_layer: false, simulation_distance: 3, ..ExtOptions::default() };
    assert_eq!(ExtOptions::default().restart_keys(&e), ["perf_layer"]);
}

// ---- re-reading the file --------------------------------------------------------------------------------------------------------------

fn touch_later(path: &Path, secs: u64) {
    let f = std::fs::File::options().write(true).open(path).unwrap();
    f.set_modified(SystemTime::now() + Duration::from_secs(secs)).unwrap();
}

#[test]
fn a_launcher_edit_during_play_is_taken_over_key_by_key() {
    let d = Dir::new();
    let path = d.write(FILE_NAME, &format!("{FORMAT_HEADER}\nsky=off\nctrl_sprint=on\nzzz_future=1\n"));
    let (mut store, opened) = open(&path, &[]);
    assert_eq!(opened, Opened::Plain);
    assert!(store.reload_if_changed().is_empty(), "the file is the one that was read");
    // the launcher turns sky back to the default (removes it), changes ctrl_sprint's neighbour and an unknown key
    std::fs::write(&path, format!("{FORMAT_HEADER}\nctrl_sprint=on\nentity_distance=200\nzzz_future=2\n")).unwrap();
    touch_later(&path, 10);
    let changed = store.reload_if_changed();
    assert_eq!(changed, ["entity_distance", "sky", "zzz_future"]);
    assert_eq!((store.get("sky"), store.get("entity_distance"), store.get("zzz_future")), (None, Some("200"), Some("2")));
    assert!(!store.dirty());
    assert!(store.reload_if_changed().is_empty(), "taken over once");
    // the typed views follow: sky is back on
    assert!(gfx::resolve_store(&store, &no_env, false).details.flags[0]);
    assert_eq!(ext::resolve_store(&store, &[], &no_env).entity_distance, 200);
}

#[test]
fn an_edit_that_is_not_written_yet_is_not_overwritten_by_the_re_read() {
    let d = Dir::new();
    let path = d.write(FILE_NAME, &format!("{FORMAT_HEADER}\nsky=off\n"));
    let (mut store, _) = open(&path, &[]);
    store.set("clouds", Some("off"));
    std::fs::write(&path, format!("{FORMAT_HEADER}\nstars=off\n")).unwrap();
    touch_later(&path, 10);
    assert!(store.reload_if_changed().is_empty());
    assert_eq!(store.get("clouds"), Some("off"));
}

#[test]
fn a_save_keeps_a_launcher_edit_made_while_an_edit_was_unsaved() {
    let d = Dir::new();
    let path = d.write(FILE_NAME, &format!("{FORMAT_HEADER}\nsky=off\n"));
    let (mut store, _) = open(&path, &[]);
    // an unsaved edit here, then the launcher writes the file (a key here never touched, and one changed here too)
    store.set("clouds", Some("off"));
    store.set("sky", Some("on"));
    std::fs::write(&path, format!("{FORMAT_HEADER}\nstars=off\nsky=off\nclouds=on\n")).unwrap();
    touch_later(&path, 10);
    assert!(store.reload_if_changed().is_empty(), "not re-read while the edit is unsaved");
    assert!(store.save().unwrap());
    let written = parse(&std::fs::read_to_string(&path).unwrap());
    assert_eq!(written.get("stars").map(String::as_str), Some("off"), "the launcher's key survives the save");
    assert_eq!(written.get("clouds").map(String::as_str), Some("off"), "the edit here wins on its key");
    assert!(!written.contains_key("sky"), "sky=on is the default again: not listed");
    assert_eq!(store.get("stars"), Some("off"));
    // the typed views are told about the launcher's key once
    assert_eq!(store.reload_if_changed(), ["stars"]);
    assert!(store.reload_if_changed().is_empty());
    // a save with no newer file changes nothing else
    store.set("clouds", Some("on"));
    assert!(store.save().unwrap());
    assert_eq!(store.get("stars"), Some("off"));
}

#[test]
fn a_re_read_of_a_file_that_is_not_format_2_changes_nothing() {
    let d = Dir::new();
    let path = d.write(FILE_NAME, &format!("{FORMAT_HEADER}\nsky=off\n"));
    let (mut store, _) = open(&path, &[]);
    std::fs::write(&path, "# written by the launcher\nsky=on\n").unwrap();
    touch_later(&path, 10);
    assert!(store.reload_if_changed().is_empty());
    assert_eq!(store.get("sky"), Some("off"));
}

// ---- the store, through the views ----------------------------------------------------------------------------------------
// (the store is per test thread in test builds, so tests in parallel threads cannot replace each other's store; the views (`ext_options`,
// `gfx_options`) are still process-wide, and testpar runs each test in its own process)

#[test]
fn an_extension_edit_goes_to_the_file_as_one_key_and_a_launcher_edit_is_applied() {
    let d = Dir::new();
    let path = d.path(FILE_NAME);
    install(Store::new(HashMap::new(), Some(path.clone())));
    assert!(has_file());
    assert!(!ext::current().ctrl_sprint);
    ext::edit("ctrl_sprint", "on");
    assert!(ext::current().ctrl_sprint);
    assert_eq!(keys_of(&d.read(FILE_NAME)), ["ctrl_sprint"], "one key, written at once");
    // back to the default: the key is no longer listed
    ext::edit("ctrl_sprint", "off");
    assert!(keys_of(&d.read(FILE_NAME)).is_empty());
    // a graphics edit is written on save
    gfx::edit("sky", Some("off"));
    assert!(!gfx::current().details.flags[0]);
    save_if_dirty();
    assert_eq!(keys_of(&d.read(FILE_NAME)), ["sky"]);
    // the launcher edits the file; the next look applies it: a live key at once
    std::fs::write(&path, format!("{FORMAT_HEADER}\nentity_distance=250\nsky=off\nrender_scale=50\n")).unwrap();
    touch_later(&path, 10);
    {
        let changed = with(|s| s.reload_if_changed());
        assert_eq!(changed, ["ctrl_sprint", "entity_distance", "non_native_rendering", "render_scale"], "(ctrl_sprint=off was kept in the map; the launcher dropped it; the old render_scale turns the switch on)");
        gfx::reapply();
        ext::reapply(&changed);
    }
    let e = ext::current();
    assert_eq!((e.entity_distance, e.render_scale), (250, 50));
    assert!(!gfx::current().details.flags[0]);
    // a key the launcher removed is the default again
    std::fs::write(&path, format!("{FORMAT_HEADER}\nsky=off\n")).unwrap();
    touch_later(&path, 20);
    let changed = with(|s| s.reload_if_changed());
    ext::reapply(&changed);
    let e = ext::current();
    assert_eq!((e.entity_distance, e.render_scale), (100, 100));
}

#[test]
fn option_hints_are_off_until_the_file_says_on() {
    install(Store::new(HashMap::new(), None));
    assert!(!option_hints());
    with(|s| s.set("option_hints", Some("on")));
    assert!(option_hints());
    assert_eq!(value("option_hints").as_deref(), Some("on"));
}

/// 2026-11-14: Early-Z Terrain goes back to `auto` once on the first start of the new build; the marker is written, a later `on` / `off` sticks.
#[test]
fn the_early_z_reset_runs_once_per_file_and_a_later_choice_sticks() {
    for old in ["on", "off"] {
        let d = Dir::new();
        let path = d.write(FILE_NAME, &format!("{FORMAT_HEADER}\nvk_solid_split={old}\nsky=off\n"));
        let (mut store, _) = open(&path, &[]);
        assert!(migrate_once(&mut store), "{old}");
        assert_eq!(store.get("vk_solid_split"), Some("auto"));
        let text = d.read(FILE_NAME);
        assert!(text.contains("settings_migration=2") && !text.contains("vk_solid_split") && text.contains("sky=off"), "{text}");
        // the second start: nothing runs
        let (mut second, _) = open(&path, &[]);
        assert!(!migrate_once(&mut second));
        // the player chooses the other word and it is still there on the third start
        let choice = if old == "on" { "off" } else { "on" };
        second.set("vk_solid_split", Some(choice));
        second.save().unwrap();
        let (mut third, _) = open(&path, &[]);
        assert!(!migrate_once(&mut third));
        assert_eq!(third.get("vk_solid_split"), Some(choice));
        assert_eq!(third.get("settings_migration"), Some("2"), "the marker survives later saves");
    }
}

#[test]
fn the_early_z_reset_on_a_fresh_install_only_records_the_marker_and_a_store_without_a_file_does_not_crash() {
    let d = Dir::new();
    let path = d.path(FILE_NAME);
    let (mut store, _) = open(&path, &[]);
    assert!(migrate_once(&mut store));
    assert!(d.read(FILE_NAME).contains("settings_migration=2"));
    assert!(!d.read(FILE_NAME).contains("vk_solid_split"), "auto is the default: not listed");
    // a choice made after it sticks
    store.set("vk_solid_split", Some("off"));
    store.save().unwrap();
    let (mut again, _) = open(&path, &[]);
    assert!(!migrate_once(&mut again));
    assert_eq!(again.get("vk_solid_split"), Some("off"));
    // no path (a test, a tool): the map migrates, nothing is written
    let mut nowhere = Store::new(HashMap::new(), None);
    assert!(migrate_once(&mut nowhere));
}
