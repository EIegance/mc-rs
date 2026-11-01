use super::*;
use std::time::{Duration, Instant};

struct FakeMachine {
    drives: Vec<PathBuf>,
    home: Option<PathBuf>,
}

impl Machine for FakeMachine {
    fn fixed_drives(&self) -> Vec<PathBuf> {
        self.drives.clone()
    }

    fn home(&self) -> Option<PathBuf> {
        self.home.clone()
    }
}

fn w(p: &Path, data: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, data).unwrap();
}

/// An unpacked personal zip with `world_bytes` of world data.
fn portable(root: &Path, world_bytes: usize) {
    w(&root.join("mc-launcher.exe"), b"MZ");
    w(&root.join("run/launcher.json"), b"{\"build\":\"Rust\",\"username\":\"Old\"}");
    w(&root.join("run/client-rust/saves/World1/level.dat"), &vec![7u8; world_bytes]);
    w(&root.join("run/client-rust/options.txt"), b"fov:90");
}

/// A folder the setup made (it has `install-info.json`) with an empty data folder.
fn setup_install(root: &Path) {
    w(&root.join("install-info.json"), b"{}");
    w(&root.join("mc-launcher.exe"), b"MZ");
    std::fs::create_dir_all(root.join("data")).unwrap();
}

fn machine(t: &Path) -> FakeMachine {
    FakeMachine { drives: vec![t.join("U")], home: Some(t.join("home")) }
}

fn snapshot(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(p: &Path, root: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in std::fs::read_dir(p).unwrap().flatten() {
            let q = e.path();
            if q.is_dir() {
                walk(&q, root, out);
            } else {
                out.push((q.strip_prefix(root).unwrap().to_string_lossy().into_owned(), std::fs::read(&q).unwrap()));
            }
        }
    }
    let mut v = Vec::new();
    walk(root, root, &mut v);
    v.sort();
    v
}

fn wait_for(p: &mut ImportPrompt, name: &str) {
    let start = Instant::now();
    while p.state_name() != name {
        assert!(start.elapsed() < Duration::from_secs(20), "stuck in {} (wanted {name})", p.state_name());
        p.tick();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_offer_applies_only_to_a_setup_install_without_worlds_and_without_never() {
    let t = tempfile::tempdir().unwrap();
    // a portable / source folder (no install-info.json) is never asked
    let portable_dir = t.path().join("portable");
    std::fs::create_dir_all(&portable_dir).unwrap();
    assert_eq!(offer_target(&portable_dir), None);
    assert_eq!(offer_target(&t.path().join("missing")), None, "a folder that is not there does not crash");
    let inst = t.path().join("inst");
    setup_install(&inst);
    assert_eq!(offer_target(&inst), Some(inst.join("data")));
    // an empty saves folder is still "no worlds yet"
    std::fs::create_dir_all(inst.join("data/client-rust/saves")).unwrap();
    assert_eq!(offer_target(&inst), Some(inst.join("data")));
    // Never is remembered (also over a restart: it is a file)
    set_never(&inst.join("data"));
    assert_eq!(offer_target(&inst), None);
    assert!(inst.join("data").join(FLAG_FILE).is_file());
    // a damaged flag file counts as "not set"
    w(&inst.join("data").join(FLAG_FILE), b"{not json");
    assert_eq!(offer_target(&inst), Some(inst.join("data")));
    // a world makes the offer pointless
    w(&inst.join("data/client-rust/saves/Mine/level.dat"), b"x");
    assert!(has_worlds(&inst.join("data")));
    assert_eq!(offer_target(&inst), None);
}

#[test]
fn the_best_old_install_is_chosen_and_the_new_one_is_never_offered() {
    let t = tempfile::tempdir().unwrap();
    portable(&t.path().join("U/Small"), 10);
    portable(&t.path().join("U/Big"), 5000);
    // no worlds, only settings: ranks below one with worlds even if it is bigger
    w(&t.path().join("U/Settings/mc-launcher.exe"), b"MZ");
    w(&t.path().join("U/Settings/run/profiles/P/skin.png"), &vec![1u8; 100_000]);
    // the new install is a made one (never offered, and excluded by path as well)
    let inst = t.path().join("U/Minecraft 1.6.4 RS");
    setup_install(&inst);
    let best = find_best(&inst, &machine(t.path())).expect("an old install is there");
    assert_eq!(best.root, t.path().join("U/Big"));
    assert!(best.items.iter().any(|i| i.label.starts_with("Worlds")));
    assert!(selected_bytes(&best) >= 5000);
}

#[test]
fn nothing_found_means_no_offer_and_a_missing_drive_does_not_crash() {
    let t = tempfile::tempdir().unwrap();
    let inst = t.path().join("U/inst");
    setup_install(&inst);
    assert!(find_best(&inst, &machine(t.path())).is_none());
    let none = FakeMachine { drives: vec![t.path().join("Z-not-there")], home: None };
    assert!(find_best(&inst, &none).is_none());
    // a portable folder with nothing in it to import is not offered
    w(&t.path().join("U/Empty/mc-launcher.exe"), b"MZ");
    std::fs::create_dir_all(t.path().join("U/Empty/run")).unwrap();
    assert!(find_best(&inst, &machine(t.path())).is_none());
}

#[test]
fn import_copies_into_data_once_and_leaves_the_old_folder_alone() {
    let t = tempfile::tempdir().unwrap();
    let old = t.path().join("U/Old");
    portable(&old, 300);
    let before = snapshot(&old);
    let inst = t.path().join("U/inst");
    setup_install(&inst);
    w(&inst.join("data/launcher.json"), portable_import::INITIAL_LAUNCHER_JSON.as_bytes());
    let ctx = egui::Context::default();
    let mut p = ImportPrompt::new(&inst, true, &ctx, Arc::new(machine(t.path())));
    assert_eq!(p.state_name(), "searching");
    wait_for(&mut p, "offer");
    assert!(!p.is_busy());
    p.start_import(&ctx);
    assert!(p.is_busy() || p.state_name() == "done");
    wait_for(&mut p, "done");
    let State::Done(rep) = &p.state else { unreachable!() };
    assert!(rep.failed.is_empty(), "{:?}", rep.failed);
    assert_eq!(std::fs::read(inst.join("data/client-rust/saves/World1/level.dat")).unwrap().len(), 300);
    assert_eq!(std::fs::read(inst.join("data/client-rust/options.txt")).unwrap(), b"fov:90");
    assert_eq!(std::fs::read(inst.join("data/launcher.json")).unwrap(), b"{\"build\":\"Rust\",\"username\":\"Old\"}");
    assert_eq!(snapshot(&old), before, "the old folder is untouched");
    // with worlds in, the next start does not ask again
    assert_eq!(offer_target(&inst), None);
    assert_eq!(ImportPrompt::new(&inst, true, &ctx, Arc::new(machine(t.path()))).state_name(), "off");
}

#[test]
fn disabled_or_not_applicable_prompts_stay_off_and_a_never_stays_never() {
    let t = tempfile::tempdir().unwrap();
    portable(&t.path().join("U/Old"), 50);
    let inst = t.path().join("U/inst");
    setup_install(&inst);
    let ctx = egui::Context::default();
    // the screenshot mode
    assert_eq!(ImportPrompt::new(&inst, false, &ctx, Arc::new(machine(t.path()))).state_name(), "off");
    // a portable folder
    let port = t.path().join("U/Portable");
    portable(&port, 5);
    assert_eq!(ImportPrompt::new(&port, true, &ctx, Arc::new(machine(t.path()))).state_name(), "off");
    // "Never" in an earlier session
    set_never(&inst.join("data"));
    assert_eq!(ImportPrompt::new(&inst, true, &ctx, Arc::new(machine(t.path()))).state_name(), "off");
    // a search that finds nothing ends silently
    let inst2 = t.path().join("elsewhere/inst");
    setup_install(&inst2);
    let nothing = FakeMachine { drives: vec![], home: None };
    let mut p = ImportPrompt::new(&inst2, true, &ctx, Arc::new(nothing));
    wait_for(&mut p, "off");
}
