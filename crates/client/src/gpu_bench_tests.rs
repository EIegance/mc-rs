//! MB-2: the trigger table, the crash marker, the file, the picks, the LOD seeds and the screen's model, with a fake bench (no GPU).

use std::cell::Cell;
use std::path::PathBuf;

use mc_settings::gpu_profile::{self as prof, Clock, DeviceKind, GpuEntry, GpuProfile};

use crate::gpu_bench::*;

const CURRENT: &[(&str, u32)] = &[("fill", 1), ("blend", 1), ("tex", 1), ("aniso", 1), ("alu", 1), ("bw", 1)];
const FP: &str = "10de:2803:1660893:NVIDIA_PROPRIETARY";

fn run_all(scale: f32) -> BenchRun {
    let base = [("fill", 125.0), ("blend", 125.0), ("tex", 185.0), ("aniso", 0.07), ("alu", 5.83), ("bw", 262.0)];
    BenchRun { values: base.iter().map(|(id, v)| (id.to_string(), v * scale, 1)).collect(), wall_ms: 212.4, ..BenchRun::default() }
}

fn start_in(dir: &std::path::Path, kind: DeviceKind) -> Start {
    Start { dir: Some(dir.to_path_buf()), fingerprint: FP.into(), name: "NVIDIA GeForce RTX 4060 Ti".into(), kind, switches: Switches::default(), pixels: 2560 * 1440, current: CURRENT.to_vec() }
}

fn file_in(dir: &std::path::Path) -> GpuProfile {
    GpuProfile::parse(&std::fs::read_to_string(dir.join(prof::FILE_NAME)).expect("the profile file"))
}

/// Runs `start_with` with a bench that counts its calls and gives `result`.
fn go(s: &Start, calls: &Cell<u32>, ids: &std::cell::RefCell<Vec<String>>, result: BenchRun) -> Started {
    start_with(s, 1_786_000_000, &mut |tests| {
        calls.set(calls.get() + 1);
        ids.borrow_mut().clear();
        ids.borrow_mut().extend(tests.map(|t| t.to_vec()).unwrap_or_default());
        result.clone()
    })
}

#[test]
fn the_switches_read_the_environment() {
    let env = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
    assert_eq!(Switches::from_env(&env(&[])), Switches::default());
    assert!(Switches::from_env(&env(&[("MC_GPU_BENCH", "0")])).skip);
    assert!(Switches::from_env(&env(&[("MC_GPU_BENCH", "force")])).force);
    assert!(!Switches::from_env(&env(&[("MC_GPU_BENCH", "1")])).skip);
    assert_eq!(Switches::from_env(&env(&[("MC_GPU_PROFILE", "C:/x/p.txt")])).fixture, Some(PathBuf::from("C:/x/p.txt")));
    assert_eq!(Switches::from_env(&env(&[("MC_GPU_PROFILE", " ")])).fixture, None);
}

fn full_entry() -> GpuEntry {
    let mut e = GpuEntry::bare(FP, "x", DeviceKind::Discrete);
    for (id, v, ver) in run_all(1.0).values {
        e.set_test(&id, v, ver);
    }
    e
}

#[test]
fn the_trigger_table_has_a_row_for_every_case_of_the_plan() {
    let none = Switches::default();
    let sw = |skip, force, fixture: Option<&str>| Switches { skip, force, fixture: fixture.map(PathBuf::from) };
    // a Vulkan start with no entry for this card: the whole bench
    assert_eq!(decide(None, &none, CURRENT), Decision::Run(None));
    // a complete entry: nothing
    assert_eq!(decide(Some(&full_entry()), &none, CURRENT), Decision::Use);
    // an entry with tests of an older version: only those
    let newer: &[(&str, u32)] = &[("fill", 1), ("blend", 1), ("tex", 2), ("aniso", 1), ("alu", 1), ("bw", 1)];
    assert_eq!(decide(Some(&full_entry()), &none, newer), Decision::Run(Some(vec!["tex".to_string()])));
    // a test the cap left out is run at the next start
    let mut partial = full_entry();
    partial.tests.retain(|t| t.id != "bw" && t.id != "alu");
    assert_eq!(decide(Some(&partial), &none, CURRENT), Decision::Run(Some(vec!["alu".to_string(), "bw".to_string()])));
    // every test stale: the whole bench
    let mut bare = GpuEntry::bare(FP, "x", DeviceKind::Discrete);
    assert_eq!(decide(Some(&bare), &none, CURRENT), Decision::Run(None));
    // the running marker of a bench that never finished: a crash, nothing runs
    bare.running = true;
    assert_eq!(decide(Some(&bare), &none, CURRENT), Decision::Crash);
    let mut running_full = full_entry();
    running_full.running = true;
    assert_eq!(decide(Some(&running_full), &none, CURRENT), Decision::Crash);
    // a failed entry is not retried by itself
    let mut failed = GpuEntry::bare(FP, "x", DeviceKind::Discrete);
    failed.failed = Some("timeout".into());
    assert_eq!(decide(Some(&failed), &none, CURRENT), Decision::Use);
    // the environment: skip beats everything, a fixture beats the file, force runs anyway (also past a marker or a failure)
    assert_eq!(decide(None, &sw(true, false, None), CURRENT), Decision::Skip);
    assert_eq!(decide(None, &sw(true, true, Some("p.txt")), CURRENT), Decision::Skip);
    assert_eq!(decide(Some(&full_entry()), &sw(false, false, Some("p.txt")), CURRENT), Decision::Fixture(PathBuf::from("p.txt")));
    assert_eq!(decide(Some(&full_entry()), &sw(false, true, None), CURRENT), Decision::Run(None));
    assert_eq!(decide(Some(&running_full), &sw(false, true, None), CURRENT), Decision::Run(None));
    assert_eq!(decide(Some(&failed), &sw(false, true, None), CURRENT), Decision::Run(None));
}

#[test]
fn a_run_is_folded_into_the_entry() {
    let mut e = GpuEntry::bare(FP, "x", DeviceKind::Discrete);
    e.running = true;
    let mut run = run_all(1.0);
    run.unsupported = vec!["anisoX".into()];
    run.fence_clock = true;
    apply_run(&mut e, &run, 1_700_000_000);
    assert_eq!(e.metric(mc_settings::gpu_profile::Metric::Fill), Some(125.0));
    assert_eq!(e.test("alu").map(|t| t.version), Some(1));
    assert_eq!(e.measured, "2023-11-14T22:13:20Z");
    assert_eq!((e.clock, e.running, e.bench_ms, e.failed.clone()), (Clock::Fence, false, Some(212), None));
    assert_eq!(e.unsupported, ["anisoX"]);
    // a hang is a timeout, an error keeps its text; a run with no values leaves the date alone
    let mut h = GpuEntry::bare(FP, "x", DeviceKind::Discrete);
    apply_run(&mut h, &BenchRun { hung: true, failed: Some("vkWaitForFences".into()), ..BenchRun::default() }, 5);
    assert_eq!((h.failed.as_deref(), h.measured.as_str()), (Some("timeout"), ""));
    apply_run(&mut h, &BenchRun { failed: Some("oops".into()), ..BenchRun::default() }, 5);
    assert_eq!(h.failed.as_deref(), Some("oops"));
}

#[test]
fn the_first_start_measures_writes_the_file_and_the_second_does_no_gpu_work() {
    let dir = tempfile::tempdir().unwrap();
    let (calls, ids) = (Cell::new(0), Default::default());
    let s = start_in(dir.path(), DeviceKind::Discrete);
    let first = go(&s, &calls, &ids, run_all(1.0));
    assert_eq!((calls.get(), first.decision.clone(), first.first_measure), (1, Decision::Run(None), true));
    assert!(ids.borrow().is_empty(), "the whole bench: no list of tests");
    // the file has the device, the numbers with their versions, the cleared marker and the picks
    let on_disk = file_in(dir.path());
    let e = on_disk.find(FP).expect("the entry");
    assert_eq!((e.running, e.failed.clone(), e.bench_ms), (false, None, Some(212)));
    assert_eq!(e.tests.len(), 6);
    assert_eq!(e.pick("vk_spin"), Some("spin"));
    assert_eq!(e.pick("vk_solid_split"), Some("off"));
    assert_eq!(*e, first.entry);
    assert!(std::fs::read_to_string(dir.path().join(prof::FILE_NAME)).unwrap().starts_with(prof::HEADER));
    // the second start: a complete entry, the bench is not called
    let second = go(&s, &calls, &ids, run_all(5.0));
    assert_eq!((calls.get(), second.decision, second.first_measure), (1, Decision::Use, false));
    assert_eq!(second.entry, first.entry);
}

#[test]
fn a_bench_that_never_finished_is_marked_and_not_run_again() {
    let dir = tempfile::tempdir().unwrap();
    // what a killed bench leaves: the entry with the marker set
    let mut left = GpuEntry::bare(FP, "NVIDIA GeForce RTX 4060 Ti", DeviceKind::Discrete);
    left.running = true;
    let mut file = GpuProfile::default();
    file.upsert(left);
    std::fs::write(dir.path().join(prof::FILE_NAME), file.text_of()).unwrap();
    let (calls, ids) = (Cell::new(0), Default::default());
    let s = start_in(dir.path(), DeviceKind::Discrete);
    let a = go(&s, &calls, &ids, run_all(1.0));
    assert_eq!((calls.get(), a.decision), (0, Decision::Crash));
    assert_eq!((a.entry.failed.as_deref(), a.entry.running), (Some(CRASH), false));
    // the device-type fallbacks apply: a discrete card still spins
    assert_eq!(a.entry.pick("vk_spin"), Some("spin"));
    let on_disk = file_in(dir.path());
    assert_eq!((on_disk.find(FP).unwrap().failed.as_deref(), on_disk.find(FP).unwrap().running), (Some(CRASH), false));
    // no automatic retry at the next start either
    let b = go(&s, &calls, &ids, run_all(1.0));
    assert_eq!((calls.get(), b.decision), (0, Decision::Use));
    // force measures anyway and clears the failure
    let mut forced = s.clone();
    forced.switches.force = true;
    let c = go(&forced, &calls, &ids, run_all(1.0));
    assert_eq!((calls.get(), c.entry.failed.clone(), c.entry.tests.len()), (1, None, 6));
    // an integrated card without numbers parks
    let dir2 = tempfile::tempdir().unwrap();
    let (calls2, ids2) = (Cell::new(0), Default::default());
    let weak = start_in(dir2.path(), DeviceKind::Integrated);
    let hung = go(&weak, &calls2, &ids2, BenchRun { hung: true, wall_ms: 700.0, ..BenchRun::default() });
    assert_eq!((hung.entry.failed.as_deref(), hung.entry.pick("vk_spin"), hung.entry.pick("vk_solid_split")), (Some("timeout"), Some("park"), Some("on")));
}

#[test]
fn the_marker_is_on_disk_while_the_bench_runs() {
    let dir = tempfile::tempdir().unwrap();
    let s = start_in(dir.path(), DeviceKind::Discrete);
    let seen = Cell::new(None);
    let path = dir.path().join(prof::FILE_NAME);
    start_with(&s, 1, &mut |_| {
        seen.set(Some(GpuProfile::parse(&std::fs::read_to_string(&path).unwrap()).find(FP).map(|e| e.running)));
        run_all(1.0)
    });
    assert_eq!(seen.get(), Some(Some(true)));
    assert!(!file_in(dir.path()).find(FP).unwrap().running);
}

#[test]
fn a_cut_off_run_resumes_with_the_missing_tests_and_an_old_version_runs_only_that_test() {
    let dir = tempfile::tempdir().unwrap();
    let (calls, ids) = (Cell::new(0), std::cell::RefCell::new(Vec::<String>::new()));
    let s = start_in(dir.path(), DeviceKind::Discrete);
    // the cap hit after three tests
    let mut cut = run_all(1.0);
    cut.values.truncate(3);
    let a = go(&s, &calls, &ids, cut);
    assert_eq!(a.entry.tests.len(), 3);
    assert_eq!(a.entry.failed, None);
    // the next start runs the other three and nothing else
    let b = go(&s, &calls, &ids, BenchRun { values: run_all(1.0).values.split_off(3), wall_ms: 90.0, ..BenchRun::default() });
    assert_eq!(b.decision, Decision::Run(Some(vec!["aniso".into(), "alu".into(), "bw".into()])));
    assert_eq!(*ids.borrow(), ["aniso", "alu", "bw"]);
    assert_eq!(b.entry.tests.len(), 6);
    assert!(!b.first_measure);
    // a build whose `tex` test changed: only `tex` runs
    let mut v2 = s.clone();
    v2.current = vec![("fill", 1), ("blend", 1), ("tex", 2), ("aniso", 1), ("alu", 1), ("bw", 1)];
    let c = go(&v2, &calls, &ids, BenchRun { values: vec![("tex".into(), 150.0, 2)], wall_ms: 30.0, ..BenchRun::default() });
    assert_eq!(*ids.borrow(), ["tex"]);
    assert_eq!((c.entry.test("tex").map(|t| (t.value, t.version)), c.entry.test("fill").map(|t| t.value)), (Some((150.0, 2)), Some(125.0)));
    assert_eq!(calls.get(), 3);
}

#[test]
fn a_device_without_anisotropy_is_not_asked_again() {
    let dir = tempfile::tempdir().unwrap();
    let (calls, ids) = (Cell::new(0), Default::default());
    let s = start_in(dir.path(), DeviceKind::Integrated);
    let mut run = run_all(1.0);
    run.values.retain(|(id, _, _)| id != "aniso");
    run.unsupported = vec!["aniso".into()];
    let a = go(&s, &calls, &ids, run);
    assert_eq!(a.entry.unsupported, ["aniso"]);
    let b = go(&s, &calls, &ids, run_all(1.0));
    assert_eq!((calls.get(), b.decision), (1, Decision::Use));
}

#[test]
fn skip_and_fixture_touch_no_file_and_run_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (calls, ids) = (Cell::new(0), Default::default());
    let mut s = start_in(dir.path(), DeviceKind::Integrated);
    s.switches.skip = true;
    let a = go(&s, &calls, &ids, run_all(1.0));
    assert_eq!((calls.get(), a.decision), (0, Decision::Skip));
    assert!(!dir.path().join(prof::FILE_NAME).exists());
    // the picks are the device type's
    assert_eq!(a.entry.pick("vk_spin"), Some("park"));
    // a fixture: the profile of the file, whatever the device is
    let fixture_dir = tempfile::tempdir().unwrap();
    let fixture = fixture_dir.path().join("fixture.txt");
    let mut fx = full_entry();
    fx.fingerprint = "1:2:3:FAKE".into();
    fx.name = "Fixture GPU".into();
    std::fs::write(&fixture, fx.report()).unwrap();
    let mut s2 = start_in(dir.path(), DeviceKind::Integrated);
    s2.switches.fixture = Some(fixture);
    let b = go(&s2, &calls, &ids, run_all(1.0));
    assert_eq!((calls.get(), &b.entry.name[..]), (0, "Fixture GPU"));
    assert_eq!(b.entry.metric(prof::Metric::Fill), Some(125.0));
    assert!(!dir.path().join(prof::FILE_NAME).exists(), "a fixture is never written back");
    // a missing fixture file leaves the device's bare entry
    s2.switches.fixture = Some(PathBuf::from("no/such/file.txt"));
    let c = go(&s2, &calls, &ids, run_all(1.0));
    assert_eq!((calls.get(), c.entry.tests.len()), (0, 0));
}

#[test]
fn no_directory_means_no_file() {
    let (calls, ids) = (Cell::new(0), Default::default());
    let mut s = start_in(std::path::Path::new("."), DeviceKind::Discrete);
    s.dir = None;
    let a = go(&s, &calls, &ids, run_all(1.0));
    assert_eq!((calls.get(), a.entry.tests.len()), (1, 6));
}

#[test]
fn the_lod_seeds_follow_the_class_and_never_touch_a_word_the_player_has() {
    let none = |_: &str| false;
    let rtx = full_entry();
    assert_eq!(lod_seed(&rtx, &none), [("lod_distance", "256"), ("lod_quality", "balanced")]);
    let mut weak = GpuEntry::bare("a:b:1:C", "UHD", DeviceKind::Integrated);
    for (id, v) in [("fill", 2.6), ("alu", 0.36)] {
        weak.set_test(id, v, 1);
    }
    assert_eq!(lod_seed(&weak, &none), [("lod_distance", "48"), ("lod_quality", "fast")]);
    // the player has set the distance: only the detail is seeded
    assert_eq!(lod_seed(&weak, &|k| k == "lod_distance"), [("lod_quality", "fast")]);
    assert!(lod_seed(&weak, &|_| true).is_empty());
    // no numbers: the device type
    assert_eq!(lod_seed(&GpuEntry::bare("a:b:1:C", "x", DeviceKind::Integrated), &none)[0], ("lod_distance", "48"));
    assert_eq!(lod_seed(&GpuEntry::bare("a:b:1:C", "x", DeviceKind::Discrete), &none)[0], ("lod_distance", "128"));
}

/// The one test that touches the global profile.
#[test]
fn the_games_profile_gives_auto_its_word() {
    // before any start (OpenGL): Auto is the rule's OpenGL word, a picked word is itself, a key with no rule keeps auto
    assert_eq!(word("vk_spin", "auto"), "spin");
    assert_eq!(word("vk_spin", "park"), "park");
    assert_eq!(word("no_such_key", "auto"), "auto");
    assert!(profile().is_none() && f3_line().is_none() && picks().is_empty());
    let dir = tempfile::tempdir().unwrap();
    let s = start_in(dir.path(), DeviceKind::Integrated);
    let mut e = run_all(0.01);
    e.wall_ms = 640.0;
    let (calls, ids) = (Cell::new(0), Default::default());
    let started = go(&s, &calls, &ids, e);
    publish(s.clone(), started);
    // a UHD-class card (fill 0.9, FP32 0.15): park, Early-Z on
    assert_eq!(word("vk_spin", "auto"), "park");
    assert_eq!(word("vk_solid_split", "auto"), "on");
    assert_eq!(word("vk_spin", "spin"), "spin");
    assert_eq!(f3_line().as_deref(), Some("GPU class: Low (measured 2026-08-06)"));
    assert!(picks().iter().all(|p| p.ms >= 0.0));
    // Test Again starts from the same data with the bench forced
    let again = retest_start().expect("a start");
    assert!(again.switches.force && again.fingerprint == FP);
    let faster = go(&again, &calls, &ids, run_all(1.0));
    publish_retest(&again, faster);
    assert_eq!(profile().map(|e| e.test("fill").map(|t| t.value)), Some(Some(125.0)));
    assert_eq!(f3_line().as_deref(), Some("GPU class: Ultra (measured 2026-08-06)"));
    // (the integrated type still parks: the type is a fact, not a speed)
    assert_eq!(word("vk_spin", "auto"), "park");
}

#[test]
fn the_screen_shows_the_card_the_class_the_numbers_and_the_picks() {
    use crate::gpu_bench_screen::lines;
    let dir = tempfile::tempdir().unwrap();
    let (calls, ids) = (Cell::new(0), Default::default());
    let s = start_in(dir.path(), DeviceKind::Discrete);
    let started = go(&s, &calls, &ids, run_all(1.0));
    let picks = mc_settings::gpu_tiers::resolve_all(Some(&started.entry), s.pixels);
    let text = lines(Some(&started.entry), &picks);
    assert_eq!(text[0], "NVIDIA GeForce RTX 4060 Ti (discrete)");
    assert_eq!(text[1], "Measured 2026-08-06 07:06:40, 212 ms, timestamp clock");
    assert_eq!(text[2], "Class: Ultra");
    assert!(text.contains(&"Fill 125 Gpix/s   Blend 125 Gpix/s".to_string()), "{text:?}");
    assert!(text.contains(&"Texture 185 Gtex/s   Aniso 16x keeps 7 %".to_string()), "{text:?}");
    assert!(text.contains(&"Compute 5.83 TFLOP/s   Memory 262 GB/s".to_string()), "{text:?}");
    assert!(text.iter().any(|l| l == "Auto picks:"));
    assert!(text.iter().any(|l| l == "  Render Thread Wait: Spin"), "{text:?}");
    assert!(text.iter().any(|l| l.starts_with("  Early-Z Terrain: Off")), "{text:?}");
    // a failed test says so, and nothing known says nothing about numbers
    let mut failed = GpuEntry::bare(FP, "Card", DeviceKind::Integrated);
    failed.failed = Some("timeout".into());
    let t = lines(Some(&failed), &[]);
    assert!(t.iter().any(|l| l.contains("did not finish (timeout)")) && t.iter().any(|l| l == "Not measured yet."), "{t:?}");
    assert_eq!(lines(None, &[]), ["The graphics card has not been tested."]);
}

#[test]
fn the_class_label_names_the_source() {
    assert_eq!(class_label(&full_entry()), "Ultra");
    assert_eq!(class_label(&GpuEntry::bare("a:b:1:C", "x", DeviceKind::Integrated)), "Low (from the device type)");
}
