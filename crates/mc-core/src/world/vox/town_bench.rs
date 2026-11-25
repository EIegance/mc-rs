//! A4-5 town bench (runs only with the env `TOWN_BENCH=1`, and then ends by panicking with its result lines, which is what `remote.py test --summary` prints;
//! `remote.py test --summary --no-goldens -- --profile release -p mc-core -k town_bench --env TOWN_BENCH=1`): one 200-villager town with the player at its
//! heart block, and 4 villages of 50 with 4 parked players. Each layout runs four phases on a fresh world: a day, a night, an alarm night (20 zombies at the
//! plaza) and the dawn (the window tod 0..2000). Per phase: the tick thread's user-space instructions per tick (Linux `perf_event_open`, see `dawn_bench`), per
//! villager, the peak tick (instructions and thread CPU time; the CPU time where the VM has no PMU) and a hash of every villager's cell at the end (a pure optimisation keeps it).

use super::dawn_bench::{build_with, hw};
use super::*;

/// The scenario's rows: (world time, instructions, wall ns) per tick.
type Rows = Vec<(i64, u64, u128, u128)>;

fn player(w: &mut World, x: f64, z: f64) {
    let mut p = w.new_server_player("bench", (0, 60, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, x, 61.0, z, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    p.living.max_health = 1000.0;
    p.living.health = 1000.0;
    let id = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(id);
    // (the entity tick idles without a player position)
    w.players.push((x, 61.0, z));
}

fn centres(w: &World) -> Vec<(i32, i32, i32)> {
    w.vox.as_ref().expect("VOX").villages.iter().map(|v| v.center).collect()
}

/// `n` villages of `per` villagers (`cols` huts per row, `radius`), a player at each village's heart block. Each bell hangs under a stone block (the game's
/// attached bell, `BELL_CEILING`; the ground bell of `build_with` is inert): the same bell in every phase, the vanilla one included.
fn layout(n: i32, per: i32, cols: i32, radius: i32) -> World {
    let mut w = build_with(n, per, cols, radius, true);
    for c in centres(&w) {
        super::walk_tests::put(&mut w, c.0, 62, c.2, 1, 0);
        super::walk_tests::put(&mut w, c.0, 61, c.2, i32::from(mc_backports::ids::BELL), crate::bp_ext::vox_blocks::BELL_CEILING);
        player(&mut w, f64::from(c.0) + 0.5, f64::from(c.2) + 3.5);
    }
    w
}

fn zombies(w: &mut World, total: i32) {
    let cs = centres(w);
    for i in 0..total {
        let c = cs[i as usize % cs.len()];
        let (x, z) = (f64::from(c.0) - 28.5 + 3.0 * f64::from(i / cs.len() as i32), f64::from(c.2) - 3.0);
        let mut m = w.new_animal(MobKind::Zombie, x, 61.0, z);
        World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
        w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the chunk is loaded");
    }
}

/// `TOWN_PERF=1` (Linux, `sudo -n perf`): every `run` is profiled by instructions (perf record on this process) and the flat self shares go to the result lines.
static PROFS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn cg() -> bool {
    std::env::var("TOWN_PERF").as_deref() == Ok("cg")
}

fn perf_start(t0: i64) -> Option<(std::process::Child, String)> {
    std::env::var_os("TOWN_PERF")?;
    let cg = cg();
    let n = PROFS.lock().unwrap().len();
    let file = format!("/tmp/voxperf_{}_{t0}_{n}.data", std::process::id());
    PROFS.lock().unwrap().push(String::new());
    let c = std::process::Command::new("sudo")
        .args(["-n", "perf", "record", "-e", "instructions:u", "-c", if cg { "300000" } else { "20000" }, "-o", &file, "-p", &std::process::id().to_string()])
        .args(if cg { vec!["--call-graph", "dwarf,12288"] } else { vec![] })
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::inherit())
        .spawn();
    let c = match c {
        Ok(c) => c,
        Err(e) => {
            *PROFS.lock().unwrap().last_mut().unwrap() = format!("perf spawn failed: {e}");
            return None;
        }
    };
    std::thread::sleep(std::time::Duration::from_millis(1500));
    Some((c, file))
}

fn perf_stop(h: Option<(std::process::Child, String)>, t0: i64) {
    let Some((mut c, file)) = h else { return };
    let _ = std::process::Command::new("sudo").args(["-n", "pkill", "-INT", "-f", &file.replacen("voxperf", "[v]oxperf", 1)]).status();
    let _ = c.wait();
    let cg = cg();
    let r = std::process::Command::new("sudo")
        .args(["-n", "perf", "report", "-i", &file, if cg { "--children" } else { "--no-children" }, "--stdio", "--sort", "dso,symbol", "-g", "none", "--percent-limit", if cg { "1.5" } else { "0.8" }])
        .output();
    let txt = r.map(|o| String::from_utf8_lossy(&o.stdout).lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).take(60).collect::<Vec<_>>().join("
")).unwrap_or_default();
    // `TOWN_PERF_CALLERS=sym1,sym2` (with `TOWN_PERF=cg`): the callers of each symbol (perf's `-G` inverted tree, 36 lines each)
    let mut callers = String::new();
    for sym in std::env::var("TOWN_PERF_CALLERS").unwrap_or_default().split(',').filter(|s| !s.is_empty()) {
        let o = std::process::Command::new("sudo")
            .args(["-n", "perf", "report", "-i", &file, "--no-children", "--stdio", "--symbol-filter", sym, "-G", "--percent-limit", "0.3"])
            .output();
        let t = o.map(|o| String::from_utf8_lossy(&o.stdout).lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).take(36).collect::<Vec<_>>().join("\n")).unwrap_or_default();
        callers.push_str(&format!("\nCALLERS of {sym}\n{t}"));
    }
    let mut p = PROFS.lock().unwrap();
    let n = p.len();
    p[n - 1] = format!("PROFILE run from t0={t0}
{txt}{callers}");
}

fn run(w: &mut World, t0: i64, t1: i64) -> Rows {
    let ph = perf_start(t0);
    let rows = run_ticks(w, t0, t1);
    perf_stop(ph, t0);
    rows
}

fn run_ticks(w: &mut World, t0: i64, t1: i64) -> Rows {
    let mut rows = Rows::new();
    for t in t0..t1 {
        w.time = t;
        w.day_time = t;
        let i0 = hw::instructions();
        let c0 = hw::thread_cpu_ns();
        w.vox_tick();
        let vox_ns = hw::thread_cpu_ns() - c0;
        w.tick_entities();
        let ns = hw::thread_cpu_ns() - c0;
        let ins = match (i0, hw::instructions()) {
            (Some(a), Some(b)) => b - a,
            _ => 0,
        };
        rows.push((t, ins, ns, vox_ns));
    }
    rows
}

/// FNV over every villager's id and cell (an eighth of a block) in id order.
fn hash(w: &World) -> u64 {
    let mut ids: Vec<u64> = w.entity_map.iter().filter(|(_, e)| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Villager)).map(|(i, _)| *i).collect();
    ids.sort_unstable();
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for i in ids {
        let Some(Entity::PathMob(m)) = w.entity_map.get(&i) else { continue };
        for v in [i, (m.base.x * 8.0) as i64 as u64, (m.base.y * 8.0) as i64 as u64, (m.base.z * 8.0) as i64 as u64] {
            h = (h ^ v).wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

/// (villagers within 8 blocks of a village's centre, villagers with an unfinished path) now.
fn census(w: &World, cs: &[(i32, i32, i32)]) -> (usize, usize) {
    let (mut near, mut walking) = (0, 0);
    for e in w.entity_map.values() {
        let Entity::PathMob(m) = e else { continue };
        if m.kind != MobKind::Villager {
            continue;
        }
        if cs.iter().any(|c| (m.base.x - f64::from(c.0)).hypot(m.base.z - f64::from(c.2)) <= 8.0) {
            near += 1;
        }
        if !m.nav.is_done() {
            walking += 1;
        }
    }
    (near, walking)
}

/// `cs`: the villages' centres (taken before a phase turns VOX off, so the vanilla phase reads the same layout).
fn line(name: &str, w: &World, villagers: i32, rows: &[&(i64, u64, u128, u128)], cs: &[(i32, i32, i32)]) -> String {
    let n = rows.len().max(1) as f64;
    let (si, sn, sv) = rows.iter().fold((0u64, 0u128, 0u128), |(a, b, c), r| (a + r.1, b + r.2, c + r.3));
    let peak = rows.iter().max_by_key(|r| (r.1, r.2)).copied().copied().unwrap_or((0, 0, 0, 0));
    let peak_ns = rows.iter().map(|r| r.2).max().unwrap_or(0);
    let mut top: Vec<&&(i64, u64, u128, u128)> = rows.iter().collect();
    top.sort_by_key(|r| std::cmp::Reverse((r.1, r.2)));
    let top5: Vec<String> = top.iter().take(6).map(|r| format!("{}:{}:{:.1}ms", r.0 % 24000, r.1, r.2 as f64 / 1e6)).collect();
    format!(
        "{name}: top6 {} | mean {:.0} instr ({:.0} per villager) {:.0} us (vox_tick {:.0} us, {:.2} us per villager) | peak {} instr at tod {} | max cpu {:.2} ms | path searches {} | at bell {} walking {} | hash {:016x}",
        top5.join(" "),
        si as f64 / n,
        si as f64 / n / f64::from(villagers),
        sn as f64 / n / 1000.0,
        sv as f64 / n / 1000.0,
        sn as f64 / n / 1000.0 / f64::from(villagers),
        peak.1,
        peak.0 % 24000,
        peak_ns as f64 / 1e6,
        w.vox.as_ref().map_or(0, |v| v.rt.path_budget.searches),
        census(w, cs).0,
        census(w, cs).1,
        hash(w),
    )
}

/// A4-4: `TOWN_LIFE=0` turns the five `life.*` switches off (the A/B of the daily-life features in one binary); `TOWN_WEATHER=rain|thunder` sets the weather (it stays: the
/// bench does not tick the weather).
fn tuned(mut w: World) -> World {
    if std::env::var("TOWN_LIFE").as_deref() == Ok("0") {
        if let Some(v) = w.vox.as_mut() {
            let c = std::sync::Arc::make_mut(&mut v.cfg);
            (c.life_carry, c.life_rain, c.life_chatter, c.life_friends_home, c.life_dusk_watch) = (false, false, false, false, false);
        }
    }
    // A5-1: `TOWN_WORK=0` turns `vox-village-work` off (guards without the duty system: the A/B of the duty cost; with `TOWN_GUARDS=1` every fourth villager is a guard)
    if std::env::var("TOWN_WORK").as_deref() == Ok("0") {
        if let Some(v) = w.vox.as_mut() {
            std::sync::Arc::make_mut(&mut v.cfg).parts.work = false;
        }
    }
    let wx = std::env::var("TOWN_WEATHER").unwrap_or_default();
    if wx == "rain" || wx == "thunder" {
        let t = if wx == "thunder" { 1.0 } else { 0.0 };
        w.weather.raining = true;
        w.weather.thundering = wx == "thunder";
        (w.weather.rain, w.weather.prev_rain, w.weather.thunder, w.weather.prev_thunder) = (1.0, 1.0, t, t);
    }
    w
}

fn phases(tag: &str, make0: &dyn Fn() -> World, villagers: i32) {
    if std::env::var_os("TOWN_BENCH").is_none() {
        return;
    }
    let make = &|| tuned(make0());
    // (`TOWN_BENCH=dawn` runs one phase: day, vanilla, night, alarm, dawn; `1` runs all)
    let only = std::env::var("TOWN_BENCH").unwrap_or_default();
    let want = |p: &str| only == "1" || only.contains(p);
    let mut out = vec![format!("TOWN {tag} villagers={villagers}")];
    if want("day") {
        let mut w = make();
        let cs = centres(&w);
        let rows = run(&mut w, 6000, 6500);
        out.push(line("  day  ", &w, villagers, &rows.iter().filter(|r| r.0 >= 6100).collect::<Vec<_>>(), &cs));
    }
    if want("vanilla") {
        // the same day with the overhaul off (the vanilla villager ticks: what VOX adds is the difference)
        let mut w = make();
        let cs = centres(&w);
        w.vox = None;
        let rows = run(&mut w, 6000, 6500);
        out.push(line("  day, no VOX", &w, villagers, &rows.iter().filter(|r| r.0 >= 6100).collect::<Vec<_>>(), &cs));
    }
    if want("night") {
        let mut w = make();
        let cs = centres(&w);
        let rows = run(&mut w, 14000, 14500);
        out.push(line("  night", &w, villagers, &rows.iter().filter(|r| r.0 >= 14100).collect::<Vec<_>>(), &cs));
    }
    if want("alarm") {
        // 20 zombies at the plazas
        let mut w = make();
        let cs = centres(&w);
        run(&mut w, 14000, 14100);
        zombies(&mut w, 20);
        let rows = run(&mut w, 14100, 14500);
        out.push(line("  alarm", &w, villagers, &rows.iter().collect::<Vec<_>>(), &cs));
    }
    if want("gather") {
        // A4-4: the gather window with friends at the bell (chatter, the pairs found), 9300..9800
        let mut w = make();
        let cs = centres(&w);
        let rows = run(&mut w, 9300, std::env::var("TOWN_END").ok().and_then(|v| v.parse().ok()).unwrap_or(9800));
        out.push(line("  gather", &w, villagers, &rows.iter().filter(|r| r.0 >= 9400).collect::<Vec<_>>(), &cs));
    }
    if want("plaza") {
        // A5-4: the gather window of the day AFTER a dawn (the villagers have their heart block then: the meeting area, the groups, the hand-outs), 33300..33800;
        // the first row is the dawn's flood; `TOWN_WORK=0` is the alpha-4 gather for the A/B
        let mut w = make();
        let cs = centres(&w);
        let rows = run(&mut w, 23000, 33800);
        out.push(line("  plaza gather", &w, villagers, &rows.iter().filter(|r| r.0 >= 33400).collect::<Vec<_>>(), &cs));
    }
    if want("dusk") {
        // A4-4: the evening (friends walk home together, the children see the patrol off), 11500..13100
        let mut w = make();
        let cs = centres(&w);
        let rows = run(&mut w, 11500, std::env::var("TOWN_END").ok().and_then(|v| v.parse().ok()).unwrap_or(13100));
        out.push(line("  dusk  ", &w, villagers, &rows.iter().filter(|r| r.0 >= 11600).collect::<Vec<_>>(), &cs));
    }
    if want("dawn") {
        // the window tod 0..2000 (the evaluations spread over the first 100 ticks), and the tick at tod 1
        let mut w = make();
        let cs = centres(&w);
        let end = std::env::var("TOWN_END").ok().and_then(|v| v.parse().ok()).unwrap_or(26000);
        let rows = run(&mut w, 23000, end);
        let win: Vec<&(i64, u64, u128, u128)> = rows.iter().filter(|r| r.0 >= 24000).collect();
        out.push(line("  dawn ", &w, villagers, &win, &cs));
        let t1 = rows.iter().find(|r| r.0 == 24001).copied().unwrap_or((0, 0, 0, 0));
        let mut top: Vec<&(i64, u64, u128, u128)> = win.clone();
        top.sort_by_key(|r| std::cmp::Reverse((r.1, r.2)));
        let top5: Vec<String> = top.iter().take(5).map(|r| format!("{}:{}:{:.2}ms", r.0 % 24000, r.1, r.2 as f64 / 1e6)).collect();
        out.push(format!("  dawn tod-1 tick {} instr {:.2} ms | top5 {}", t1.1, t1.2 as f64 / 1e6, top5.join(" ")));
    }
    out.extend(PROFS.lock().unwrap().iter().cloned());
    panic!("{}", out.join("\n"));
}

#[test]
fn town_bench_one_town_of_200() {
    phases("1x200", &|| layout(1, 200, 14, 100), 200);
}

#[test]
fn town_bench_four_villages_of_50() {
    phases("4x50", &|| layout(4, 50, 6, 28), 200);
}

/// A4-5: the claim view of a pass answers like `vox_claimed_by_other` for every job and bed position of a town (taken, free, near and far), for every asker.
#[test]
fn the_claim_view_answers_like_the_box_scan() {
    let mut w = build_with(1, 24, 6, 28, true);
    let ids: Vec<u64> = w.entity_map.keys().copied().collect();
    let mut taken = Vec::new();
    for (k, id) in ids.iter().enumerate() {
        let Some(Entity::PathMob(m)) = w.entity_map.get_mut(id) else { continue };
        let (x, z) = (m.base.x as i32, m.base.z as i32);
        let v = std::sync::Arc::make_mut(m.vil.vox.as_mut().expect("a VOX villager"));
        v.bed = (k % 3 != 0).then_some([x - 1, 61, z]);
        if k % 4 == 1 {
            v.job = Some([x + 2, 61, z + 1]);
        }
        taken.push((v.bed, v.job));
    }
    let mut probes: Vec<[i32; 3]> = Vec::new();
    for (b, j) in &taken {
        for p in [b, j].into_iter().flatten() {
            probes.push(*p);
            probes.push([p[0] + 1, p[1], p[2]]);
            probes.push([p[0] + 70, p[1], p[2]]);
            probes.push([p[0], p[1] + 30, p[2]]);
        }
    }
    let mut asked = 0;
    for me in [0u64, ids[0], ids[5]] {
        let mut view = ClaimView::new((0, 61, 0), 48, 16);
        for p in &probes {
            for job in [false, true] {
                assert_eq!(w.vox_claimed(&mut view, job, *p, me), w.vox_claimed_by_other(job, *p, me), "job {job} at {p:?} asked by {me}");
                asked += 1;
            }
        }
    }
    assert!(asked > 100);
    assert!(probes.iter().any(|p| w.vox_claimed_by_other(false, *p, 0)), "some position is taken");
}

/// The villagers of a town have no uuid (zero), and still each its own day shift: the town does not gather, eat and go to bed in one tick.
#[test]
fn villagers_without_a_uuid_get_their_own_day_shift() {
    let w = build_with(1, 40, 6, 28, true);
    let mut offs: Vec<i32> = w
        .entity_map
        .values()
        .filter_map(|e| match e {
            Entity::PathMob(m) if m.kind == MobKind::Villager => Some(rules::offset_of(rules::vox_key(&m.base), 600)),
            _ => None,
        })
        .collect();
    assert_eq!(offs.len(), 40);
    offs.sort_unstable();
    offs.dedup();
    assert!(offs.len() >= 30, "{} different shifts of 40", offs.len());
    assert!(offs[0] < -300 && offs[offs.len() - 1] > 300, "spread over the range: {offs:?}");
    // a villager that has a uuid keeps it
    let mut b = crate::entity::EntityBase::new();
    b.uuid = (5, 6);
    assert_eq!(rules::vox_key(&b), (5, 6));
}

/// Everything a village shows after N ticks, in id order: the VOX record of each villager (Debug), its cell, age, health and the end of its path, and each zombie's cell.
fn state_hash(w: &World) -> u64 {
    let mut ids: Vec<u64> = w.entity_map.iter().filter(|(_, e)| matches!(e, Entity::PathMob(_))).map(|(i, _)| *i).collect();
    ids.sort_unstable();
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut eat = |v: u64| h = (h ^ v).wrapping_mul(0x0100_0000_01b3);
    for i in ids {
        let Some(Entity::PathMob(m)) = w.entity_map.get(&i) else { continue };
        eat(i);
        for v in [m.base.x, m.base.y, m.base.z, m.base.velocity_x, m.base.velocity_z, f64::from(m.living.health)] {
            eat(v.to_bits());
        }
        eat(m.age as i64 as u64);
        eat(u64::from(m.nav.is_done()));
        for b in format!("{:?}", m.vil.vox).bytes() {
            eat(u64::from(b));
        }
    }
    h
}

/// VOX-PERF-1: the hot-path rewrites (the goal selector's blocker test, the claim view's row test) keep every decision: the state after N ticks of a day, a dusk and a
/// night with guards and a zombie raid is a constant captured on the code before them (`VOXPERF_PRINT=1` prints the values).
#[test]
fn village_state_after_n_ticks_is_unchanged_by_the_perf_rewrites() {
    let make = || {
        let mut w = layout(1, 60, 6, 28);
        let mut ids: Vec<u64> = w.entity_map.iter().filter(|(_, e)| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Villager)).map(|(i, _)| *i).collect();
        ids.sort_unstable();
        for (k, id) in ids.iter().enumerate() {
            if k % 4 != 1 {
                continue;
            }
            let Some(Entity::PathMob(m)) = w.entity_map.get_mut(id) else { continue };
            let (x, z) = (m.base.x.floor() as i32 + 1, m.base.z.floor() as i32 + 1);
            let mut v = (**m.vil.vox.as_ref().expect("VOX")).clone();
            v.prof = Prof::Guard;
            v.job = Some([x, 61, z]);
            v.locked = true;
            v.guard = Some(crate::world::vox::guards::new_guard(&VoxConfig::default(), 0));
            m.vil.vox = Some(crate::world::vox::share(v));
            super::walk_tests::put(&mut w, x, 61, z, mc_backports::ids::GUARD_POST.into(), 0);
        }
        w
    };
    let mut got = Vec::new();
    let mut w = make();
    run_ticks(&mut w, 6000, 6300);
    got.push(state_hash(&w));
    let mut w = make();
    run_ticks(&mut w, 11600, 12100);
    got.push(state_hash(&w));
    let mut w = make();
    run_ticks(&mut w, 14000, 14100);
    zombies(&mut w, 8);
    run_ticks(&mut w, 14100, 14400);
    got.push(state_hash(&w));
    if std::env::var_os("VOXPERF_PRINT").is_some() {
        panic!("VOXPERF {got:016x?}");
    }
    assert_eq!(got, EXPECTED_STATE, "a village decided differently after the rewrite");
}

// (VOX-GUARD fix, playtest 0.7.16: re-recorded on purpose: the guards' night rounds, the alert and the combat speed change what a village decides; integ-b23: re-recorded again on the merge with life-fix, scaffold and the review fixes, on purpose; vox-guard-shifts: the day states (the first two) re-recorded on purpose: the day watch alone stands the day, the night watch rests; vox-balcony: a walk stuck 100 ticks 8+ blocks from its target takes the detour of `detour.rs` and remembers the dead end, on purpose; integ-b27: on the merge the day states are vox-guard-shifts' and the night-raid state is vox-balcony's; vox-guard-combat: all three re-recorded on purpose: detection by level, target spreading, the patrol answering the alert; integ-b28: re-recorded on the merge of vox-guard-combat and vox-life-2 on top of vox-balcony (the day state and the night-raid state moved; the night-rest state is unchanged; vox-audit-fix: the night-raid state re-recorded on purpose: a guard takes monsters up to the village radius + 16, not 0.6 x the radius; vox-guard-defend: the night-raid state re-recorded on purpose: a hit guard turns on its attacker; vox-guard-fight-3: the night-raid state re-recorded on purpose: contact first, strike in reach, the attack goal starts without a path; vox-places-p2: the day state and the night-raid state re-recorded on purpose: stations, doors, beds and the chest are places with seats, the chest takes a moment; vox-fight-rb23b: the night-raid state re-recorded on purpose: the contact rule, the threat board, the strike in front (re-recorded again on the merge with door warden, places P2 and cleric minions: the day states are main's, the night raid runs the rb1 + rb23 combat); vox-fight-polish: the night-raid state re-recorded on purpose: no path verdict off the ground, the board's range from the record, the killing blow received, a taken doorway; vox-life-f10: the two day states re-recorded on purpose: friends are a mutual matching and a walker stuck near its target searches less often; vox-places-p6: the dusk state re-recorded on purpose: the muster stands on the heart seats)
// (audit-leftovers-1125: re-recorded on purpose, nothing decided differently: the hashed Debug text of the VOX record gained `summon_cd` and the version 7)
const EXPECTED_STATE: [u64; 3] = [0xd907_f501_b769_4882, 0xc02f_0349_7d3b_1400, 0x5fe9_4cba_2992_fb0a];

/// VOX-PERF-2: the flee bit is on zombies, pigmen and ocelots (and still `MOB`; a zombie is a monster too: SRV-PERF-4), not on villagers; a column with a zombie has it, one without does not.
#[test]
fn only_the_flee_mobs_carry_the_flee_class_bit() {
    use super::super::entities::section_class as sc;
    let mut w = build_with(1, 6, 6, 28, true);
    let flee = |w: &World| w.entity_sections.values().any(|s| s.has_any(sc::FLEE));
    assert!(!flee(&w), "a village of villagers has no flee entry");
    zombies(&mut w, 2);
    assert!(flee(&w), "a zombie is one");
    let z = w.entity_map.values().find(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Zombie)).expect("a zombie");
    assert_eq!(sc::of(z), sc::MOB | sc::FLEE | sc::MONSTER);
    let v = w.entity_map.values().find(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Villager)).expect("a villager");
    assert_eq!(sc::of(v), sc::MOB);
}

#[test]
fn town_bench_sizes() {
    if std::env::var_os("TOWN_SIZES").is_none() {
        return;
    }
    use crate::entity::*;
    panic!(
        "SIZES Entity {} PathMob {} EntityBase {} LivingBase {} MobBase {} VillagerState {} GoalSelector {}",
        std::mem::size_of::<Entity>(),
        std::mem::size_of::<PathMob>(),
        std::mem::size_of::<EntityBase>(),
        std::mem::size_of::<LivingBase>(),
        std::mem::size_of::<MobBase>(),
        std::mem::size_of::<crate::village::VillagerState>(),
        std::mem::size_of::<GoalSelector>(),
    );
}

#[test]
fn town_bench_sizes_more() {
    if std::env::var_os("TOWN_SIZES").is_none() {
        return;
    }
    use crate::entity::*;
    use std::mem::size_of as z;
    panic!(
        "SIZES2 squid {} slime {} ender {} pigman {} ghast {} blaze {} tame {} witch {} dmd {} mv {} look {} path {} nav {} targets {}",
        z::<SquidState>(),
        z::<SlimeState>(),
        z::<EnderState>(),
        z::<PigmanState>(),
        z::<GhastState>(),
        z::<BlazeState>(),
        z::<TameState>(),
        z::<WitchState>(),
        z::<Option<crate::dmd_ext::DmdMobState>>(),
        z::<crate::world::ai::MoveControl>(),
        z::<crate::world::ai::LookControl>(),
        z::<Option<crate::world::ai::Path>>(),
        z::<crate::world::ai::Navigation>(),
        z::<TargetSelector>(),
    );
}

#[test]
fn town_bench_sizes_living() {
    if std::env::var_os("TOWN_SIZES").is_none() {
        return;
    }
    use crate::entity::*;
    use std::mem::size_of as z;
    panic!(
        "SIZES3 horse {} equip5 {} itemstack {} optitem {} loot {} damageflags {} effects {} jstring {} random {} leashtag {} optnbt {} held_modlist {} variant {} hazard {} damage_records {} dormancy {} vs {}",
        z::<HorseState>(),
        z::<[Option<crate::item::ItemStack>; 5]>(),
        z::<crate::item::ItemStack>(),
        z::<Option<crate::item::ItemStack>>(),
        z::<Loot>(),
        z::<DamageFlags>(),
        z::<mc_jvm::hash_map::JavaHashMap<EffectInstance, i32>>(),
        z::<mc_jvm::JString>(),
        z::<mc_jvm::JavaRandom>(),
        z::<Option<LeashTag>>(),
        z::<Option<crate::nbt::NbtCompound>>(),
        z::<Held<ModList>>(),
        z::<Option<std::sync::Arc<crate::variants::VariantTag>>>(),
        z::<Option<Vec<HazardOp>>>(),
        z::<Vec<(Option<(u64, bool)>, f32)>>(),
        z::<Dormancy>(),
        z::<crate::village::VillagerState>(),
    );
}
