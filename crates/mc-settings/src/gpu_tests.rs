//! MB-0: the GPU micro-bench's data model and tier rules against fake profiles (no GPU): the golden table, monotonicity, the file round trip, the list of
//! eight, the hysteresis, the shared budget, and the rules against the registry.

use crate::gpu_profile::*;
use crate::gpu_tiers::*;
use crate::Control;

fn entry(fp: &str, name: &str, kind: DeviceKind, tests: &[(&str, f32)]) -> GpuEntry {
    let mut e = GpuEntry::bare(fp, name, kind);
    e.measured = "2026-11-12T18:03:11Z".into();
    for (id, v) in tests {
        e.set_test(id, *v, 1);
    }
    e
}

fn rtx_4060_ti() -> GpuEntry {
    entry("10de:2803:1660893:NVIDIA_PROPRIETARY", "NVIDIA GeForce RTX 4060 Ti", DeviceKind::Discrete, &[("fill", 125.0), ("blend", 125.0), ("tex", 185.0), ("aniso", 0.07), ("alu", 5.83), ("bw", 262.0)])
}

fn uhd_620() -> GpuEntry {
    entry("8086:5917:1660893:INTEL_PROPRIETARY_WINDOWS", "Intel(R) UHD Graphics 620", DeviceKind::Integrated, &[("fill", 2.6), ("blend", 1.9), ("tex", 10.0), ("aniso", 0.7), ("alu", 0.36), ("bw", 21.5)])
}

fn iris_xe() -> GpuEntry {
    entry("8086:9a49:1660893:INTEL_PROPRIETARY_WINDOWS", "Intel(R) Iris(R) Xe Graphics", DeviceKind::Integrated, &[("fill", 10.0), ("blend", 8.0), ("tex", 30.0), ("aniso", 0.8), ("alu", 1.3), ("bw", 35.0)])
}

fn lavapipe() -> GpuEntry {
    entry("10005:0:1:MESA_LLVMPIPE", "llvmpipe (LLVM 17)", DeviceKind::Cpu, &[("fill", 0.4), ("blend", 0.3), ("tex", 0.5), ("aniso", 0.6), ("alu", 0.05), ("bw", 5.0)])
}

/// A discrete card whose queue has no timestamps: the fence clock timed it (a little slower than the truth).
fn no_timestamps() -> GpuEntry {
    let mut e = entry("1002:73ff:1:AMD_PROPRIETARY", "AMD Radeon RX 6600", DeviceKind::Discrete, &[("fill", 30.0), ("blend", 25.0), ("tex", 90.0), ("aniso", 0.85), ("alu", 8.0), ("bw", 200.0)]);
    e.clock = Clock::Fence;
    e
}

/// The cap cut the bench off: only the first test is there.
fn partial() -> GpuEntry {
    entry("1002:73ff:2:AMD_PROPRIETARY", "AMD Radeon RX 6600", DeviceKind::Discrete, &[("fill", 8.0)])
}

/// The bench timed out: nothing is measured, the device type is known.
fn failed() -> GpuEntry {
    let mut e = entry("10de:2803:3:NVIDIA_PROPRIETARY", "NVIDIA GeForce RTX 4060 Ti", DeviceKind::Discrete, &[]);
    e.failed = Some("timeout".into());
    e
}

fn all() -> Vec<(&'static str, GpuEntry)> {
    vec![("rtx", rtx_4060_ti()), ("uhd", uhd_620()), ("iris", iris_xe()), ("lavapipe", lavapipe()), ("no_timestamps", no_timestamps()), ("partial", partial()), ("failed", failed())]
}

fn word(key: &str, e: &GpuEntry) -> &'static str {
    resolve(rule(key).unwrap(), Some(e), REFERENCE_PIXELS, None)
}

#[test]
fn the_golden_table_key_by_profile() {
    // (profile, vk_spin, vk_solid_split)
    let table = [
        ("rtx", "spin", "off"),
        ("uhd", "park", "on"),
        ("iris", "park", "on"),
        ("lavapipe", "park", "on"),
        ("no_timestamps", "spin", "off"),
        // fill 8 Gpix/s is under the 10 of the Early-Z rule
        ("partial", "spin", "on"),
        // nothing measured: the device type's fallback
        ("failed", "spin", "off"),
    ];
    let profiles = all();
    for (name, spin, split) in table {
        let e = &profiles.iter().find(|(n, _)| *n == name).unwrap().1;
        assert_eq!(word("vk_spin", e), spin, "{name} vk_spin");
        assert_eq!(word("vk_solid_split", e), split, "{name} vk_solid_split");
    }
    // OpenGL: no entry at all
    for r in TIER_RULES {
        assert_eq!(resolve(r, None, REFERENCE_PIXELS, None), r.gl, "{}", r.key);
    }
}

#[test]
fn the_classes_of_the_two_machines_and_the_fallbacks() {
    assert_eq!(class_of(&rtx_4060_ti()), Some(GpuClass::Ultra));
    assert_eq!(class_of(&uhd_620()), Some(GpuClass::Low));
    assert_eq!(class_of(&iris_xe()), Some(GpuClass::Medium));
    assert_eq!(class_of(&no_timestamps()), Some(GpuClass::High));
    assert_eq!(class_of(&lavapipe()), Some(GpuClass::Low));
    // the lower of fill and FP32 decides
    assert_eq!(class_of_numbers(200.0, 0.3), GpuClass::Low);
    assert_eq!(class_of_numbers(1.0, 30.0), GpuClass::Low);
    // not measured: no class from numbers, the type decides
    assert_eq!(class_of(&partial()), None);
    assert_eq!(class_of(&failed()), None);
    assert_eq!(class_by_type(DeviceKind::Integrated), GpuClass::Low);
    assert_eq!(class_by_type(DeviceKind::Discrete), GpuClass::High);
    assert_eq!(class_lod_defaults(GpuClass::Low), ("48", "fast"));
    assert_eq!(class_lod_defaults(GpuClass::Ultra), ("256", "balanced"));
}

/// The rules of the real table and test rules that use every kind of need.
static TEST_RULES: &[TierRule] = &[
    TierRule { key: "t_fill", ladder: &[("hi", Need::AtLeast(Metric::Fill, 40.0)), ("mid", Need::AtLeast(Metric::Fill, 8.0)), ("lo", Need::Always)], no_bench_discrete: "mid", no_bench_integrated: "lo", gl: "lo" },
    TierRule { key: "t_all", ladder: &[("hi", Need::All(&[Need::Discrete, Need::AtLeast(Metric::Alu, 5.0), Need::AtLeast(Metric::Bw, 100.0)])), ("lo", Need::Always)], no_bench_discrete: "hi", no_bench_integrated: "lo", gl: "lo" },
    TierRule {
        key: "t_pass",
        ladder: &[
            ("hi", Need::PassMs { pass: Pass::Fog, scales_with_pixels: true, budget_ms: 0.8 }),
            ("mid", Need::PassMs { pass: Pass::FroxelS, scales_with_pixels: false, budget_ms: 2.0 }),
            ("lo", Need::Always),
        ],
        no_bench_discrete: "mid",
        no_bench_integrated: "lo",
        gl: "lo",
    },
];

fn rung(rule: &'static TierRule, e: &GpuEntry) -> usize {
    let w = resolve(rule, Some(e), REFERENCE_PIXELS, None);
    rule.ladder.iter().position(|(l, _)| *l == w).unwrap()
}

/// A copy of `e` that is `k` times faster in one test (throughputs times k, milliseconds divided by k); `None` scales every test.
fn faster(e: &GpuEntry, only: Option<&str>, k: f32) -> GpuEntry {
    let mut out = e.clone();
    for t in &mut out.tests {
        if only.is_some_and(|id| id != t.id) {
            continue;
        }
        let is_ms = Pass::ALL.iter().any(|p| p.id() == t.id);
        t.value = if is_ms { t.value / k } else { t.value * k };
    }
    out
}

#[test]
fn a_faster_card_never_gets_a_lower_rung() {
    let mut with_passes = all();
    for (_, e) in with_passes.iter_mut() {
        e.set_test("fog", 3.0, 1);
        e.set_test("froxel_s", 2.5, 1);
    }
    let rules: Vec<&'static TierRule> = TIER_RULES.iter().chain(TEST_RULES.iter()).collect();
    for (name, e) in &with_passes {
        for r in &rules {
            let base = rung(r, e);
            for k in [1.1f32, 1.5, 3.0, 20.0] {
                let ids: Vec<Option<&str>> = std::iter::once(None).chain(test_ids().map(Some)).collect();
                for only in ids {
                    let quicker = faster(e, only, k);
                    let now = rung(r, &quicker);
                    assert!(now <= base, "{name} {} x{k} {only:?}: rung {base} -> {now}", r.key);
                }
            }
        }
    }
    // and in a chain of doublings the rung never goes back down
    for r in &rules {
        let mut e = faster(&uhd_620(), None, 1.0);
        e.set_test("fog", 40.0, 1);
        e.set_test("froxel_s", 40.0, 1);
        let mut last = rung(r, &e);
        for _ in 0..12 {
            e = faster(&e, None, 2.0);
            let now = rung(r, &e);
            assert!(now <= last, "{} doubling: {last} -> {now}", r.key);
            last = now;
        }
    }
}

#[test]
fn every_ladder_ends_in_always_and_its_fallbacks_are_its_words() {
    for r in TIER_RULES.iter().chain(TEST_RULES.iter()) {
        assert_eq!(r.ladder.last().map(|(_, n)| *n), Some(Need::Always), "{}", r.key);
        let words: Vec<&str> = r.ladder.iter().map(|(w, _)| *w).collect();
        for w in [r.no_bench_discrete, r.no_bench_integrated, r.gl] {
            assert!(words.contains(&w), "{}: fallback {w} is not a ladder word", r.key);
        }
        let mut seen = std::collections::HashSet::new();
        assert!(words.iter().all(|w| seen.insert(*w)), "{}: a word twice", r.key);
    }
}

/// Rules whose registry row does not exist yet (MB-3 adds the row and SPIN-UMA's reading of it).
const PENDING_ROWS: &[&str] = &["vk_spin"];
/// Rules whose row exists but has no `auto` word yet (MB-3).
const PENDING_AUTO: &[&str] = &["vk_solid_split"];

#[test]
fn every_rule_names_a_registry_row_with_auto_and_its_words() {
    for r in TIER_RULES {
        match crate::setting(r.key) {
            None => assert!(PENDING_ROWS.contains(&r.key), "{}: no registry row (add it, or list the key in PENDING_ROWS)", r.key),
            Some(s) => match s.control {
                Control::Choice(words) => {
                    let has = |w: &str| words.iter().any(|(v, _)| *v == w);
                    assert!(has("auto"), "{}: the choice list has no auto", r.key);
                    for (w, _) in r.ladder {
                        assert!(has(w), "{}: the ladder word {w} is not in the row's list", r.key);
                    }
                    assert!(!PENDING_AUTO.contains(&r.key) && !PENDING_ROWS.contains(&r.key), "{} is done: remove it from the pending list", r.key);
                }
                _ => assert!(PENDING_AUTO.contains(&r.key), "{}: the row is not a choice list with auto yet (list it in PENDING_AUTO)", r.key),
            },
        }
    }
}

#[test]
fn the_choice_row_of_the_screen_exists_only_as_an_editor() {
    // (the screen's row holds no value: the file never has it)
    if let Some(s) = crate::setting("gpu_bench_screen") {
        assert!(matches!(s.control, Control::Editor("gpu_bench")));
    }
}

#[test]
fn the_file_round_trips() {
    let mut p = GpuProfile::default();
    let mut rtx = rtx_4060_ti();
    rtx.bench_ms = Some(212);
    rtx.picks = vec![("vk_solid_split".into(), "off".into()), ("vk_spin".into(), "spin".into())];
    p.upsert(rtx);
    p.upsert(uhd_620());
    let mut nt = no_timestamps();
    nt.failed = Some("timeout".into());
    nt.running = true;
    p.upsert(nt);
    p.upsert(failed());
    let mut lp = lavapipe();
    lp.unsupported = vec!["aniso".into()];
    p.upsert(lp);
    let text = p.text_of();
    assert!(text.starts_with(HEADER));
    assert!(text.contains("[gpu 10de:2803:1660893:NVIDIA_PROPRIETARY]\nname=NVIDIA GeForce RTX 4060 Ti\ntype=discrete\n"), "{text}");
    assert!(text.contains("fill=125 v1\n") && text.contains("aniso=0.07 v1\n") && text.contains("picks=vk_solid_split:off,vk_spin:spin\n"), "{text}");
    assert_eq!(GpuProfile::parse(&text), p);
    // one device's report is a whole file of one section
    let report = p.entries[0].report();
    assert_eq!(GpuProfile::parse(&report).entries, vec![p.entries[0].clone()]);
    // every value keeps its bits through the text
    let mut e = uhd_620();
    e.set_test("alu", 0.358_123_46, 3);
    let back = GpuProfile::parse(&e.report()).entries.remove(0);
    assert_eq!(back.metric(Metric::Alu), Some(0.358_123_46));
    assert_eq!(back.test("alu").unwrap().version, 3);
}

#[test]
fn a_damaged_or_newer_file_never_fails() {
    let p = GpuProfile::parse("");
    assert!(p.entries.is_empty());
    let text = "garbage before any section\nfill=5 v1\n# comment\n[gpu a:b:1:C]\nname=X\nfill=abc v1\nblend=2.5 vx\ntex=-3 v1\nalu=nan v1\nbw=12 v2\nfuture_key=1 2 3\nrunning=1\n[gpu a:b:1:C]\ntype=cpu\n";
    let p = GpuProfile::parse(text);
    // the second section of one fingerprint replaces the first
    assert_eq!(p.entries.len(), 1);
    assert!(p.entries[0].tests.is_empty() && p.entries[0].kind == DeviceKind::Cpu && !p.entries[0].running);
    let p = GpuProfile::parse(&text.replace("[gpu a:b:1:C]\ntype=cpu", "[gpu z:z:1:C]\ntype=cpu"));
    assert_eq!(p.entries.len(), 2);
    let a = p.find("a:b:1:C").unwrap();
    // the bad lines are gone, the good one stays
    assert_eq!(a.tests, vec![TestValue { id: "bw".into(), value: 12.0, version: 2 }]);
    assert!(a.running);
}

#[test]
fn the_ninth_device_drops_the_oldest() {
    let mut p = GpuProfile::default();
    for i in 0..9 {
        p.upsert(GpuEntry::bare(&format!("1:{i}:1:X"), "gpu", DeviceKind::Discrete));
    }
    assert_eq!(p.entries.len(), MAX_ENTRIES);
    assert!(p.find("1:0:1:X").is_none() && p.find("1:1:1:X").is_some() && p.find("1:8:1:X").is_some());
    // a known device is replaced and becomes the newest
    let mut again = GpuEntry::bare("1:1:1:X", "gpu", DeviceKind::Discrete);
    again.set_test("fill", 5.0, 1);
    p.upsert(again);
    assert_eq!(p.entries.len(), MAX_ENTRIES);
    assert_eq!(p.entries.last().unwrap().fingerprint, "1:1:1:X");
    assert_eq!(p.entries.iter().filter(|e| e.fingerprint == "1:1:1:X").count(), 1);
    // a file with eleven sections keeps the newest eight
    let text: String = (0..11).map(|i| format!("[gpu 2:{i}:1:X]\n")).collect();
    let q = GpuProfile::parse(&text);
    assert_eq!(q.entries.len(), MAX_ENTRIES);
    assert_eq!(q.entries[0].fingerprint, "2:3:1:X");
}

#[test]
fn fingerprint_and_time_text() {
    assert_eq!(fingerprint(0x10de, 0x2803, 1_660_893, "NVIDIA_PROPRIETARY"), "10de:2803:1660893:NVIDIA_PROPRIETARY");
    assert_eq!(fingerprint(1, 2, 3, ""), "1:2:3:UNKNOWN");
    assert_eq!(fingerprint(1, 2, 3, "a b]"), "1:2:3:a_b_");
    assert_ne!(fingerprint(1, 2, 3, "X"), fingerprint(1, 2, 4, "X"));
    assert_eq!(utc_text(0), "1970-01-01T00:00:00Z");
    assert_eq!(utc_text(1_700_000_000), "2023-11-14T22:13:20Z");
    assert_eq!(utc_text(1_782_000_000), "2026-06-21T00:00:00Z");
    assert_eq!(DeviceKind::from_vk("INTEGRATED_GPU"), DeviceKind::Integrated);
    assert_eq!(DeviceKind::from_vk("CPU"), DeviceKind::Cpu);
    assert!(DeviceKind::Cpu.weak_by_type() && !DeviceKind::Discrete.weak_by_type());
}

#[test]
fn old_test_versions_are_found() {
    let e = rtx_4060_ti();
    assert!(e.stale_tests(&[("fill", 1), ("alu", 1)]).is_empty());
    assert_eq!(e.stale_tests(&[("fill", 2), ("alu", 1)]), ["fill"]);
    assert_eq!(e.stale_tests(&[("fill", 1), ("fog", 1)]), ["fog"]);
    assert_eq!(partial().stale_tests(&[("fill", 1), ("alu", 1)]), ["alu"]);
    // a test the device cannot run is not stale
    let mut no_af = partial();
    no_af.unsupported = vec!["aniso".into()];
    assert_eq!(no_af.stale_tests(&[("fill", 1), ("aniso", 1), ("alu", 1)]), ["alu"]);
}

#[test]
fn a_test_again_moves_a_pick_only_when_the_number_is_ten_percent_past() {
    static R: TierRule = TierRule { key: "h", ladder: &[("hi", Need::AtLeast(Metric::Fill, 10.0)), ("lo", Need::Always)], no_bench_discrete: "hi", no_bench_integrated: "lo", gl: "lo" };
    let at = |fill: f32, last: Option<&str>| {
        let e = entry("a:b:1:C", "x", DeviceKind::Discrete, &[("fill", fill)]);
        resolve(&R, Some(&e), REFERENCE_PIXELS, last)
    };
    // a first measurement has no last pick
    assert_eq!(at(10.5, None), "hi");
    assert_eq!(at(9.5, None), "lo");
    // up: only past 11
    assert_eq!(at(10.5, Some("lo")), "lo");
    assert_eq!(at(10.99, Some("lo")), "lo");
    assert_eq!(at(11.01, Some("lo")), "hi");
    // down: only below 9
    assert_eq!(at(9.5, Some("hi")), "hi");
    assert_eq!(at(9.01, Some("hi")), "hi");
    assert_eq!(at(8.99, Some("hi")), "lo");
    // a last word the ladder no longer has is no memory
    assert_eq!(at(9.5, Some("gone")), "lo");
    // the entry's own picks are the memory of `resolve_all`
    let mut e = entry("a:b:1:C", "x", DeviceKind::Discrete, &[("fill", 9.5)]);
    e.picks = vec![("t_fill".into(), "mid".into())];
    let rules = [TierRule { key: "t_fill", ladder: &[("hi", Need::AtLeast(Metric::Fill, 40.0)), ("mid", Need::AtLeast(Metric::Fill, 10.0)), ("lo", Need::Always)], no_bench_discrete: "mid", no_bench_integrated: "lo", gl: "lo" }];
    let last = |k: &str| e.pick(k).map(str::to_string);
    assert_eq!(resolve_all_with(&rules, Some(&e), REFERENCE_PIXELS, &last, 4.0)[0].word, "mid");
}

#[test]
fn the_picks_together_stay_inside_the_budget_and_the_last_rules_step_down_first() {
    // two rules whose top rung costs the pass's milliseconds on the player's pixels
    static RULES: &[TierRule] = &[
        TierRule { key: "a", ladder: &[("hi", Need::PassMs { pass: Pass::Fog, scales_with_pixels: true, budget_ms: 3.0 }), ("lo", Need::Always)], no_bench_discrete: "hi", no_bench_integrated: "lo", gl: "lo" },
        TierRule { key: "b", ladder: &[("hi", Need::PassMs { pass: Pass::Lod, scales_with_pixels: true, budget_ms: 3.0 }), ("lo", Need::Always)], no_bench_discrete: "hi", no_bench_integrated: "lo", gl: "lo" },
    ];
    let none = |_: &str| None;
    let e = entry("a:b:1:C", "x", DeviceKind::Discrete, &[("fog", 1.5), ("lod", 2.0)]);
    let at = |px: u32, budget: f32| resolve_all_with(RULES, Some(&e), px, &none, budget).into_iter().map(|p| (p.word, p.ms)).collect::<Vec<_>>();
    // 1.5 + 2.0 = 3.5 ms at the reference size: inside 4 ms
    assert_eq!(at(REFERENCE_PIXELS, 4.0), [("hi", 1.5), ("hi", 2.0)]);
    // 2x the pixels: 3 + 4 would be 7 ms, but "b" (4 ms) does not hold its own budget of 3, so it is "lo"; "a" costs 3 ms
    assert_eq!(at(REFERENCE_PIXELS * 2, 4.0), [("hi", 3.0), ("lo", 0.0)]);
    // a tighter shared budget: the later rule "b" steps down first
    assert_eq!(at(REFERENCE_PIXELS, 3.0), [("hi", 1.5), ("lo", 0.0)]);
    // nothing fits: everything ends on its cheapest rung and the loop stops
    assert_eq!(at(REFERENCE_PIXELS, 0.1), [("lo", 0.0), ("lo", 0.0)]);
    // without a measurement the picks cost nothing and the device type decides
    let bare = GpuEntry::bare("a:b:1:C", "x", DeviceKind::Integrated);
    assert_eq!(resolve_all_with(RULES, Some(&bare), REFERENCE_PIXELS, &none, 4.0).iter().map(|p| p.word).collect::<Vec<_>>(), ["lo", "lo"]);
    // OpenGL
    assert_eq!(resolve_all_with(RULES, None, REFERENCE_PIXELS, &none, 4.0).iter().map(|p| p.word).collect::<Vec<_>>(), ["lo", "lo"]);
    // the real table fits the budget on every fake profile and gives one pick per rule
    for (name, e) in all() {
        let picks = resolve_all(Some(&e), 2560 * 1440);
        assert_eq!(picks.len(), TIER_RULES.len(), "{name}");
        assert!(picks.iter().map(|p| p.ms).sum::<f32>() <= TOTAL_BUDGET_MS, "{name}");
    }
}

#[test]
fn the_prediction_scales_with_the_pixels() {
    let mut e = rtx_4060_ti();
    e.set_test("fog", 0.5, 1);
    e.set_test("froxel_l", 3.0, 1);
    assert_eq!(predicted(&e, Pass::Fog, true, REFERENCE_PIXELS), Some(0.5));
    assert_eq!(predicted(&e, Pass::Fog, true, REFERENCE_PIXELS * 4), Some(2.0));
    assert_eq!(predicted(&e, Pass::FroxelL, false, REFERENCE_PIXELS * 4), Some(3.0));
    assert_eq!(predicted(&e, Pass::Lod, true, REFERENCE_PIXELS), None);
    assert_eq!(pixels_for(2560, 1440, None), 3_686_400);
    assert_eq!(pixels_for(1920, 1080, Some(50)), 518_400);
    assert_eq!(pixels_for(1920, 1080, Some(100)), REFERENCE_PIXELS);
}
