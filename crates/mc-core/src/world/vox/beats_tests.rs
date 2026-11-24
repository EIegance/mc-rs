//! VOX alpha 3, A3-6 tests (`beats.rs`): the children's bed and play, the nitwit's beats (it never takes a job), friends at the bell, the work visits, the
//! "no player, no work" rule and the cache builds (no allocation per tick). Plus an ignored A/B bench of the tick cost (`bench_beats_tick`).

use super::beats::BUILDS;
use super::schedule::{PHASE_BEAT, PHASE_CLAIM, PHASE_WORK};
use super::walk_tests::{at, bed, dist, flat, put, run, spawn, vox_of, with_bed};
use super::*;
use crate::entity::Goal;
use crate::vox_ext::types::flag;
use crate::vox_ext::VoxVillager;
use mc_backports::ids;

fn cfg0() -> VoxConfig {
    // (day 0 is a full moon: these tests are about the plain day, alpha 5's moon week is `day_tests.rs`)
    VoxConfig { schedule_offset: 0, moon_full_watch: false, moon_rest_day: false, ..Default::default() }
}

fn player(w: &mut World, x: f64, z: f64) -> u64 {
    let mut p = w.new_server_player("beats", (0, 60, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, x, 61.0, z, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    p.living.max_health = 1000.0;
    p.living.health = 1000.0;
    let id = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(id);
    w.players.push((x, 61.0, z));
    id
}

fn child(w: &mut World, x: f64, z: f64) -> u64 {
    let id = spawn(w, x, z, VoxVillager::fresh(-1));
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.age = -24000;
    }
    id
}

fn phase(w: &World, id: u64) -> u8 {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.goals.goals.iter().find_map(|(_, g)| if let Goal::VoxSchedule { phase, .. } = g { Some(*phase) } else { None }).unwrap_or(0),
        _ => 0,
    }
}

fn bell(w: &mut World, x: i32, z: i32) {
    put(w, x, 61, z, ids::BELL as i32, 1);
    put(w, x, 62, z, 1, 0);
}

fn builds() -> u32 {
    BUILDS.with(|c| c.get())
}

fn rt_empty(w: &World) -> bool {
    let b = &w.vox.as_ref().expect("vox").rt.beats;
    b.cur.is_empty() && b.points.is_empty() && b.homes.is_empty() && b.friends.is_empty()
}

/// A fisherman with its barrel at (20, 61, 0) and a fletching table at (20, 61, 12), which has worked today.
fn fisherman_world(cfg: VoxConfig) -> (World, u64) {
    let mut w = flat(cfg);
    put(&mut w, 20, 61, 0, ids::BARREL as i32, 0);
    put(&mut w, 20, 61, 12, ids::FLETCHING_TABLE as i32, 0);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Fisherman;
    v.locked = true;
    v.job = Some([20, 61, 0]);
    v.flags |= flag::WORKED;
    let id = spawn(&mut w, 18.5, 0.5, v);
    (w, id)
}

#[test]
fn a_child_sleeps_in_the_family_bed_at_night() {
    let mut w = flat(cfg0());
    bed(&mut w, 20, 0);
    bell(&mut w, 0, 0);
    spawn(&mut w, 22.5, 0.5, with_bed(20, 0));
    let kid = child(&mut w, 10.5, 6.5);
    player(&mut w, 0.5, 0.5);
    run(&mut w, 11900, 900);
    let v = vox_of(&w, kid);
    assert!(v.flags & flag::SLEEPING_NOW != 0, "{v:?} at {:?}", at(&w, kid));
    let p = at(&w, kid);
    assert!(dist(p, 20.5, -0.5) <= 1.6 && p.1 > 61.4 && p.1 < 61.7, "{p:?}");
    // a child never takes the bed's occupied bit or the claim of the adult
    assert_eq!(v.bed, None);
    // and it stays in bed to the end of the night, then wakes with the phase
    run(&mut w, 12800, 11000);
    assert!(vox_of(&w, kid).flags & flag::SLEEPING_NOW != 0);
    run(&mut w, 24000 + 100, 40);
    assert_eq!(vox_of(&w, kid).flags & flag::SLEEPING_NOW, 0);
}

#[test]
fn a_hit_wakes_a_sleeping_child_for_the_night() {
    let mut w = flat(cfg0());
    bed(&mut w, 3, 3);
    spawn(&mut w, 5.5, 3.5, with_bed(3, 3));
    let kid = child(&mut w, 1.5, 3.5);
    player(&mut w, 0.5, 0.5);
    run(&mut w, 12000, 300);
    assert!(vox_of(&w, kid).flags & flag::SLEEPING_NOW != 0);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&kid) {
        m.living.damaged_timer = 10;
    }
    run(&mut w, 12300, 5);
    assert_eq!(vox_of(&w, kid).flags & flag::SLEEPING_NOW, 0);
    run(&mut w, 12305, 300);
    assert_eq!(vox_of(&w, kid).flags & flag::SLEEPING_NOW, 0, "up for the rest of the night");
}

#[test]
fn a_child_without_a_family_bed_keeps_the_vanilla_night() {
    let mut w = flat(cfg0());
    bell(&mut w, 0, 0);
    let kid = child(&mut w, 4.5, 4.5);
    player(&mut w, 0.5, 0.5);
    for t in 12000..12600 {
        run(&mut w, t, 1);
        assert_ne!(phase(&w, kid), PHASE_BEAT);
    }
}

#[test]
fn children_play_near_the_bell_in_the_two_windows_only() {
    let mut w = flat(cfg0());
    bell(&mut w, 0, 0);
    let kid = child(&mut w, -14.5, 9.5);
    player(&mut w, 0.5, 0.5);
    // before the first window: a plain wander (1.6.4)
    for t in 1000..2900 {
        run(&mut w, t, 1);
        assert_ne!(phase(&w, kid), PHASE_BEAT, "tick {t}");
    }
    let mut seen = 0;
    let mut closest = f64::MAX;
    let mut spots = std::collections::BTreeSet::new();
    for t in 3000..3900 {
        run(&mut w, t, 1);
        if phase(&w, kid) == PHASE_BEAT {
            seen += 1;
        }
        let p = at(&w, kid);
        closest = closest.min(dist(p, 0.5, 0.5));
        spots.insert(((p.0 / 3.0) as i32, (p.2 / 3.0) as i32));
    }
    assert!(seen > 500, "{seen} ticks at play");
    assert!(closest < 9.5, "{closest}");
    assert!(spots.len() >= 3, "it runs from spot to spot: {spots:?}");
    // between the windows (the goal re-picks every 10 ticks: a short grace after the window's end)
    for t in 6000..8000 {
        run(&mut w, t, 1);
        if t >= 6030 {
            assert_ne!(phase(&w, kid), PHASE_BEAT, "tick {t}");
        }
    }
    // the second window
    let mut late = 0;
    for t in 10100..10400 {
        run(&mut w, t, 1);
        late += (phase(&w, kid) == PHASE_BEAT) as i32;
    }
    assert!(late > 150, "{late}");
}

#[test]
fn a_nitwit_does_its_beats_and_never_takes_a_job() {
    let mut w = flat(VoxConfig { beats_nitwit_chance: 100, beats_slot_ticks: 600, beats_min_ticks: 600, beats_max_ticks: 600, ..cfg0() });
    bell(&mut w, 0, 0);
    // a workstation right beside its path: a nitwit must not claim it
    put(&mut w, 6, 61, 6, ids::LOOM as i32, 0);
    put(&mut w, -7, 61, 5, ids::SMITHING_TABLE as i32, 0);
    let mut v = VoxVillager::fresh(5);
    v.prof = Prof::Nitwit;
    let id = spawn(&mut w, 3.5, 3.5, v);
    player(&mut w, 0.5, 0.5);
    let mut beat = 0;
    for t in 2000..8200 {
        run(&mut w, t, 1);
        let ph = phase(&w, id);
        assert!(ph != PHASE_WORK && ph != PHASE_CLAIM, "tick {t}");
        beat += (ph == PHASE_BEAT) as i32;
    }
    assert!(beat > 1500, "{beat} ticks of beats");
    let v = vox_of(&w, id);
    assert_eq!((v.prof, v.job), (Prof::Nitwit, None));
    let kinds: Vec<u8> = w.vox.as_ref().unwrap().rt.beats.cur.values().map(|c| c.kind).collect();
    assert!(kinds.iter().all(|k| matches!(*k, crate::vox_ext::beats::K_SIT | crate::vox_ext::beats::K_WATCH)), "{kinds:?}");
}

#[test]
fn a_nitwit_sits_down_at_the_bell() {
    // sit-only: find a seed whose first slots are sits (the slot's choice is its hash: scan a few villagers)
    let mut sat = false;
    for seed in 0..6 {
        let mut w = flat(VoxConfig { beats_nitwit_chance: 100, beats_slot_ticks: 600, beats_min_ticks: 600, beats_max_ticks: 600, ..cfg0() });
        bell(&mut w, 0, 0);
        let mut v = VoxVillager::fresh(5);
        v.prof = Prof::Nitwit;
        let id = spawn(&mut w, 3.5 + seed as f64, 3.5, v);
        player(&mut w, 0.5, 0.5);
        for t in 2000..5000 {
            run(&mut w, t, 1);
            if vox_of(&w, id).activity == crate::vox_ext::types::act::SIT && phase(&w, id) == PHASE_BEAT {
                // (VOX-LIFE: it sits on the meeting area, 3 to 12 blocks from the bell, not beside it)
                let d = dist(at(&w, id), 0.5, 0.5);
                assert!((2.5..12.0).contains(&d), "{d}");
                sat = true;
            }
        }
        if sat {
            break;
        }
    }
    assert!(sat, "a nitwit sat at the bell");
}

#[test]
fn friends_stand_together_at_one_spot_by_the_bell() {
    // (the alpha-4 gather at the bell: with the meeting area the friends share a group instead, see `plaza.rs`)
    let mut w = flat(VoxConfig { beats_friend_chance: 100, needs_social_villagers: 1, parts: crate::vox_ext::VoxParts { work: false, ..Default::default() }, ..cfg0() });
    bell(&mut w, 0, 0);
    let a = spawn(&mut w, 9.5, 0.5, VoxVillager::fresh(0));
    let b = spawn(&mut w, -9.5, 2.5, VoxVillager::fresh(0));
    player(&mut w, 0.5, 0.5);
    run(&mut w, 8800, 1800);
    let rt = &w.vox.as_ref().unwrap().rt.beats;
    let (sa, sb) = (rt.friends.get(&a).and_then(|f| f.1), rt.friends.get(&b).and_then(|f| f.1));
    assert!(sa.is_some() && sa == sb, "one spot for the pair: {sa:?} {sb:?}");
    let s = sa.unwrap();
    for id in [a, b] {
        let p = at(&w, id);
        assert!(dist(p, s[0] as f64 + 0.5, s[2] as f64 + 0.5) <= 1.6, "{id}: {p:?} spot {s:?}");
        assert!(dist(p, 0.5, 0.5) <= 4.5);
    }
    assert!(dist(at(&w, a), at(&w, b).0, at(&w, b).2) <= 3.2);
    // the gather goal still did its work (the social need's flag)
    assert!(vox_of(&w, a).flags & flag::MET != 0 && vox_of(&w, b).flags & flag::MET != 0);
}

/// VOX-LIFE F12: the old rule (the lowest pair hash from my side only) made some villagers the "friend" of several others; the matching is mutual and bounded.
#[test]
fn friendship_is_mutual_and_bounded_to_one_friend() {
    use crate::vox_ext::beats as b;
    let cands: Vec<(u64, u64)> = (1..=41u64).map(|id| (id, b::uuid_hash((id as i64 * 7919, 13)))).collect();
    // (the old rule: each one's lowest pair hash; count how many name the same villager)
    let mut named = std::collections::HashMap::new();
    for &(ia, ua) in &cands {
        let best = cands.iter().filter(|c| c.0 != ia).min_by_key(|c| b::pair_hash(ua, c.1)).expect("others").0;
        *named.entry(best).or_insert(0) += 1;
    }
    assert!(named.values().any(|&n| n > 1), "the one-sided rule has a popular villager");
    for chance in [100, 60, 20] {
        for day in 0..30 {
            let pairs = b::match_friends(&cands, day, chance);
            let mut count = std::collections::HashMap::new();
            for &(_, x, y) in &pairs {
                assert_ne!(x, y);
                *count.entry(x).or_insert(0) += 1;
                *count.entry(y).or_insert(0) += 1;
            }
            assert!(count.values().all(|&n| n == 1), "at most one friend each (chance {chance}, day {day}): {pairs:?}");
            if chance == 100 {
                assert_eq!(pairs.len(), 20, "41 villagers: 20 pairs and one odd one out");
            }
            // stable: the order the villagers are listed in does not matter
            let mut rev = cands.clone();
            rev.reverse();
            assert_eq!(pairs, b::match_friends(&rev, day, chance));
        }
    }
    assert!(b::match_friends(&cands, 3, 0).is_empty());
    assert!(b::match_friends(&cands[..1], 3, 100).is_empty());
    assert!(b::match_friends(&[], 3, 100).is_empty());
}

/// VOX-LIFE F12 in the world: six villagers of a bell, a player near: everybody has a friend, the friend names it back, and each pair stands at its own spot.
#[test]
fn friends_at_the_bell_are_mutual_pairs_in_the_world() {
    let mut w = flat(VoxConfig { beats_friend_chance: 100, needs_social_villagers: 1, parts: crate::vox_ext::VoxParts { work: false, ..Default::default() }, ..cfg0() });
    bell(&mut w, 0, 0);
    let ids: Vec<u64> = [(9.5, 0.5), (-9.5, 2.5), (0.5, 9.5), (2.5, -9.5), (8.5, 8.5), (-8.5, -8.5)].iter().map(|&(x, z)| spawn(&mut w, x, z, VoxVillager::fresh(0))).collect();
    player(&mut w, 0.5, 0.5);
    run(&mut w, 8800, 1800);
    let rt = &w.vox.as_ref().unwrap().rt.beats;
    let m = rt.matches.get(&[0, 61, 0]).expect("the bell's friendships");
    assert_eq!(m.friend.len(), 6, "{m:?}");
    for (&x, f) in &m.friend {
        assert_eq!(m.friend.get(&f.0).map(|g| g.0), Some(x), "{x} names {} who does not name it back", f.0);
    }
    let mut by_spot: std::collections::HashMap<[i32; 3], u32> = std::collections::HashMap::new();
    for id in &ids {
        if let Some(s) = rt.friends.get(id).and_then(|f| f.1) {
            *by_spot.entry(s).or_insert(0) += 1;
        }
    }
    assert!(by_spot.values().all(|&n| n <= 2), "a spot holds a pair at most: {by_spot:?}");
}

#[test]
fn a_lone_villager_has_no_friend_and_loiters_as_before() {
    let mut w = flat(VoxConfig { beats_friend_chance: 100, ..cfg0() });
    bell(&mut w, 0, 0);
    let a = spawn(&mut w, 9.5, 0.5, VoxVillager::fresh(0));
    player(&mut w, 0.5, 0.5);
    run(&mut w, 8800, 1500);
    assert_eq!(w.vox.as_ref().unwrap().rt.beats.friends.get(&a).map(|f| f.1), Some(None));
}

#[test]
fn a_work_beat_takes_a_fisherman_to_the_fletcher_and_back() {
    let (mut w, id) = fisherman_world(VoxConfig { beats_work_chance: 100, beats_slot_ticks: 600, beats_min_ticks: 600, beats_max_ticks: 600, ..cfg0() });
    player(&mut w, 15.5, 0.5);
    let mut visited = false;
    let mut beat = 0;
    for t in 3000..4500 {
        run(&mut w, t, 1);
        beat += (phase(&w, id) == PHASE_BEAT) as i32;
        visited |= dist(at(&w, id), 20.5, 12.5) <= 4.5;
    }
    assert!(beat > 800 && visited, "{beat} {visited} {:?}", at(&w, id));
    // the beats end with the work window: at the gather it goes to the bell (or nowhere), never on a visit
    assert_eq!(vox_of(&w, id).prof, Prof::Fisherman);
}

#[test]
fn work_beats_only_with_a_player_within_64_blocks() {
    let (mut w, id) = fisherman_world(VoxConfig { beats_work_chance: 100, beats_slot_ticks: 600, beats_min_ticks: 600, beats_max_ticks: 600, ..cfg0() });
    // 80 blocks away: out of the audience
    player(&mut w, -60.5, 0.5);
    let before = builds();
    for t in 3000..4000 {
        run(&mut w, t, 1);
        assert_ne!(phase(&w, id), PHASE_BEAT, "tick {t}");
    }
    assert!(rt_empty(&w), "nothing was computed");
    assert_eq!(builds(), before);
    // the player walks up to 40 blocks: now it goes
    if let Some(Entity::Player(p)) = w.entity_map.get_mut(&w.player_ids[0]) {
        p.base.x = -20.5;
    }
    w.players[0] = (-20.5, 61.0, 0.5);
    let mut beat = 0;
    for t in 4000..4600 {
        run(&mut w, t, 1);
        beat += (phase(&w, id) == PHASE_BEAT) as i32;
    }
    assert!(beat > 200, "{beat}");
}

#[test]
fn nothing_runs_without_a_player_and_with_the_extension_parts_off() {
    // no player at all: a child, a nitwit and a fisherman through a day and a night
    let (mut w, fish) = fisherman_world(VoxConfig { beats_work_chance: 100, beats_nitwit_chance: 100, beats_friend_chance: 100, ..cfg0() });
    bed(&mut w, 20, 8);
    bell(&mut w, 0, 0);
    let kid = child(&mut w, 14.5, 5.5);
    let mut nv = VoxVillager::fresh(5);
    nv.prof = Prof::Nitwit;
    let nit = spawn(&mut w, 3.5, 3.5, nv);
    spawn(&mut w, 22.5, 8.5, with_bed(20, 8));
    let before = builds();
    for (from, n) in [(3000, 600), (5000, 600), (8800, 800), (11900, 700)] {
        for t in from..from + n {
            run(&mut w, t, 1);
            for id in [fish, kid, nit] {
                assert_ne!(phase(&w, id), PHASE_BEAT, "tick {t}");
            }
        }
    }
    assert!(rt_empty(&w));
    assert_eq!(builds(), before, "no cache was built");

    // `beats.player-range 0`: off even with a player beside them
    let mut cfg = cfg0();
    cfg.beats_player_range = 0;
    let mut w = flat(cfg);
    bed(&mut w, 20, 0);
    bell(&mut w, 0, 0);
    spawn(&mut w, 22.5, 0.5, with_bed(20, 0));
    let kid = child(&mut w, 10.5, 6.5);
    player(&mut w, 0.5, 0.5);
    run(&mut w, 11900, 900);
    assert_ne!(phase(&w, kid), PHASE_BEAT);
    assert!(rt_empty(&w));

    // `vox_village_life` off: alpha 1, no beats at all
    let mut cfg = cfg0();
    cfg.parts.village_life = false;
    let mut w = flat(cfg);
    bed(&mut w, 20, 0);
    spawn(&mut w, 22.5, 0.5, with_bed(20, 0));
    let kid = child(&mut w, 10.5, 6.5);
    player(&mut w, 0.5, 0.5);
    run(&mut w, 11900, 900);
    assert_eq!(vox_of(&w, kid).flags & flag::SLEEPING_NOW, 0);
    assert!(rt_empty(&w));
}

#[test]
fn the_caches_are_built_once_a_day_not_per_tick() {
    let (mut w, fish) = fisherman_world(VoxConfig { beats_work_chance: 100, beats_nitwit_chance: 100, beats_friend_chance: 100, needs_social_villagers: 1, ..cfg0() });
    bell(&mut w, 0, 0);
    bed(&mut w, 20, 8);
    let kid = child(&mut w, 14.5, 5.5);
    let mut nv = VoxVillager::fresh(5);
    nv.prof = Prof::Nitwit;
    let nit = spawn(&mut w, 3.5, 3.5, nv);
    let a = spawn(&mut w, 9.5, 0.5, with_bed(20, 8));
    let b = spawn(&mut w, -9.5, 2.5, VoxVillager::fresh(0));
    player(&mut w, 0.5, 0.5);
    // the first two passes through the work window, the gather and the evening: every cache of this day is looked up (the villagers' own hashes put a beat at a
    // different place on the second pass: the clock goes back, the villagers do not)
    for _ in 0..2 {
        for from in [3000, 5000, 7000, 8800, 10000, 11900] {
            run(&mut w, from, 1200);
        }
    }
    let warm = builds();
    assert!(warm >= 5, "{warm}");
    // the same day again (the clock goes back: the beats' choices are the same hashes): nothing is rebuilt
    for from in [3000, 5000, 7000, 8800, 10000, 11900] {
        run(&mut w, from, 1200);
    }
    assert_eq!(builds(), warm, "a cache was rebuilt within the day");
    let rt = &w.vox.as_ref().unwrap().rt.beats;
    assert!(rt.cur.len() <= 5 && rt.homes.len() <= 1 && rt.friends.len() <= 3, "{} {} {}", rt.cur.len(), rt.homes.len(), rt.friends.len());
    let _ = (fish, kid, nit, a, b);
}

// ---- the A/B bench of the tick cost: a no-op unless `VOX_BEATS_BENCH=1` (`remote.py test -- --profile release -k bench_beats_tick --env VOX_BEATS_BENCH=1`);
// it then fails on purpose with the numbers as its message (the summary mode shows panics, not output) ----

#[cfg(target_os = "linux")]
mod hw {
    extern "C" {
        fn syscall(num: i64, ...) -> i64;
    }
    /// User-space instructions so far on the calling thread (`perf_event_open`; needs `kernel.perf_event_paranoid <= 2`), as `wg_gates` reads them.
    pub fn instructions() -> Option<u64> {
        use std::io::Read;
        use std::os::fd::FromRawFd;
        thread_local!(static FD: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) });
        thread_local!(static TRIED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
        if !TRIED.with(|t| t.replace(true)) {
            let mut attr = [0u64; 14];
            attr[0] = 112u64 << 32;
            attr[1] = 1;
            attr[5] = (1 << 5) | (1 << 6);
            let fd = unsafe { syscall(298, attr.as_ptr(), 0i32, -1i32, -1i32, 8u64) as i32 };
            if fd >= 0 {
                FD.with(|f| f.set(Some(fd)));
            }
        }
        let fd = FD.with(|f| f.get())?;
        let mut f = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
        let mut b = [0u8; 8];
        f.read_exact(&mut b).ok().map(|()| u64::from_ne_bytes(b))
    }
}
#[cfg(not(target_os = "linux"))]
mod hw {
    pub fn instructions() -> Option<u64> {
        None
    }
}

/// 3 villages x 30 villagers (18 workers of the 6 beat professions, 4 nitwits, 2 jobless adults, 6 children; a bed each), one player parked at the middle bell:
/// every villager is in the audience of the beats.
fn bench_world(player_range: i32) -> World {
    let cfg = VoxConfig { beats_player_range: player_range, ..Default::default() };
    let mut w = flat(cfg);
    let stations = [ids::BARREL, ids::LOOM, 116, ids::CARTOGRAPHY_TABLE, ids::STONECUTTER, ids::SMITHING_TABLE, ids::FLETCHING_TABLE];
    let profs = [Prof::Fisherman, Prof::Shepherd, Prof::Librarian, Prof::Cartographer, Prof::Mason, Prof::Toolsmith];
    let mut n = 0;
    for bx in [-40, 0, 40] {
        bell(&mut w, bx, 0);
        for (k, s) in stations.iter().enumerate() {
            put(&mut w, bx + 3 * k as i32 - 9, 61, 8, *s as i32, 0);
        }
        for i in 0..30 {
            let (gx, gz) = (bx - 12 + (i % 6) * 4, -20 + (i / 6) * 4);
            bed(&mut w, gx, gz);
            let mut v = VoxVillager::fresh(0);
            if i < 18 {
                let p = profs[(i % 6) as usize];
                v.prof = p;
                v.locked = true;
                let si = stations.iter().position(|s| Some(*s) == p.workstation()).unwrap_or(0);
                v.job = Some([bx + 3 * si as i32 - 9, 61, 8]);
                v.flags |= flag::WORKED;
                v.bed = Some([gx, 61, gz]);
            } else if i < 22 {
                v.prof = Prof::Nitwit;
            }
            let id = spawn(&mut w, gx as f64 + 0.5, gz as f64 + 2.5, v);
            if i >= 24 {
                if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
                    m.age = -24000;
                }
            }
            n += 1;
        }
    }
    assert_eq!(n, 90);
    player(&mut w, 0.5, 0.5);
    w
}

#[test]
fn bench_beats_tick() {
    if std::env::var_os("VOX_BEATS_BENCH").is_none() {
        return;
    }
    // (the window: work slots with the beats on; 600 ticks measured after 200 of warm-up; 3 rounds, A and B interleaved)
    let measure = |range: i32| -> (f64, f64, usize) {
        let mut w = bench_world(range);
        run(&mut w, 3000, 200);
        let (t0, i0) = (std::time::Instant::now(), hw::instructions());
        run(&mut w, 3200, 600);
        let i1 = hw::instructions();
        let ms = t0.elapsed().as_secs_f64() * 1000.0 / 600.0;
        (ms, i0.zip(i1).map_or(f64::NAN, |(a, b)| (b - a) as f64 / 600.0), w.vox.as_ref().map_or(0, |v| v.rt.beats.cur.len()))
    };
    let (mut off, mut on) = (Vec::new(), Vec::new());
    for _ in 0..3 {
        off.push(measure(0));
        on.push(measure(64));
    }
    let best = |v: &[(f64, f64, usize)], i: usize| v.iter().map(|x| if i == 0 { x.0 } else { x.1 }).fold(f64::INFINITY, f64::min);
    panic!(
        "BENCH beats off: {:.3} ms/tick, {:.0} insn/tick; beats on: {:.3} ms/tick, {:.0} insn/tick ({} villagers in a beat at the end); delta {:+.2} % time, {:+.2} % instructions",
        best(&off, 0),
        best(&off, 1),
        best(&on, 0),
        best(&on, 1),
        on[0].2,
        (best(&on, 0) / best(&off, 0) - 1.0) * 100.0,
        (best(&on, 1) / best(&off, 1) - 1.0) * 100.0
    );
}
