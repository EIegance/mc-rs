//! VOX-GUARD-DEFEND-2 tests (`menace.rs`): creepers (archers shoot, the others keep out of the blast, villagers flee a hissing one), the crater the masons rebuild, the
//! house with a monster in it. The scenario numbers are `defend_tests` (`voxdefend_report_creeper`, `DEFEND_OFF=1` for the run without these rules).

use super::combat_tests::{alive, guard_at, house, run, village_world, villager_at};
use super::defend_tests::{armed_guard, hold, mob, monster, target_of};
use super::fletcher::{ARROW, BOW};
use super::menace::{self, MenaceRt};
use super::walk_tests::{at, put, spawn};
use super::*;
use crate::vox_ext::threat::damage;
use crate::vox_ext::types::flag;

pub(super) const NIGHT: i64 = 13_490;
pub(super) const MORNING: i64 = 24_000 * 20 + 3_000;

pub(super) fn rt(w: &World) -> &MenaceRt {
    &w.vox.as_ref().unwrap().rt.menace
}

pub(super) fn give_kit(w: &mut World, post: [i32; 3]) {
    let v = w.vox.as_mut().unwrap();
    v.store_put(post, Prof::Guard.id(), &ItemStack::new(BOW, 1, 0));
    v.store_put(post, Prof::Guard.id(), &ItemStack::new(ARROW, 64, 0));
}

pub(super) fn flat_dist(w: &World, a: u64, b: u64) -> f64 {
    let (p, q) = (at(w, a), at(w, b));
    ((p.0 - q.0).powi(2) + (p.2 - q.2).powi(2)).sqrt()
}

#[test]
fn the_retreat_direction_is_away_from_the_creeper_and_never_degenerate() {
    let d = menace::away((10.0, 0.0), (4.0, 0.0), 0.0);
    assert!((d.0 - 1.0).abs() < 1e-9 && d.1.abs() < 1e-9);
    let d = menace::away((0.0, 0.0), (0.0, 0.0), 0.0);
    assert!((d.0 - 1.0).abs() < 1e-9, "standing on it: east, not NaN");
    let d = menace::away((0.0, 0.0), (0.0, 5.0), 0.7);
    assert!((d.0.hypot(d.1) - 1.0).abs() < 1e-9);
}

#[test]
fn an_archer_guard_takes_a_creeper_as_its_target_and_a_melee_guard_does_not() {
    for archer in [true, false] {
        let mut w = village_world();
        w.ambient_darkness = 11;
        let g = armed_guard(&mut w, 0.5, 0.5);
        if archer {
            give_kit(&mut w, [6, 61, -6]);
        }
        let c = monster(&mut w, MobKind::Creeper, 12.5, 61.0, 0.5, false);
        let mut got = None;
        for t in 0..120 {
            hold(&mut w, c, 12.5, 0.5);
            run(&mut w, NIGHT + t, 1);
            got = got.or(target_of(&w, g).filter(|x| *x == c));
        }
        assert_eq!(got.is_some(), archer, "archer {archer}: the creeper is its target only with a bow kit");
        if archer {
            let v = vox_of_guard(&w, g);
            assert!(v.flags & flag::ARCHER != 0);
        }
    }
}

fn vox_of_guard(w: &World, g: u64) -> VoxVillager {
    super::walk_tests::vox_of(w, g)
}

#[test]
fn a_guard_without_a_bow_backs_off_from_a_creeper_and_never_runs_up_to_it() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    let g = armed_guard(&mut w, 0.5, 0.5);
    let c = monster(&mut w, MobKind::Creeper, 4.5, 61.0, 0.5, false);
    let start = flat_dist(&w, g, c);
    let mut most_near = start;
    for t in 0..160 {
        hold(&mut w, c, 4.5, 0.5);
        run(&mut w, NIGHT + t, 1);
        most_near = most_near.min(flat_dist(&w, g, c));
    }
    let end = flat_dist(&w, g, c);
    assert!(end >= menace::KEEP, "out of the blast range: {end:.1} (from {start:.1})");
    assert!(most_near >= start - 0.8, "it never came closer: {most_near:.1} from {start:.1}");
    assert!(target_of(&w, g).is_none(), "no creeper target without a kit");
    assert!(rt(&w).backoffs >= 1);
}

#[test]
fn a_guard_fighting_a_zombie_still_keeps_out_of_a_creepers_blast_range() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    let g = armed_guard(&mut w, 0.5, 0.5);
    let c = monster(&mut w, MobKind::Creeper, 5.5, 61.0, 0.5, false);
    let z = monster(&mut w, MobKind::Zombie, -2.5, 61.0, 0.5, true);
    let _ = z;
    let start = flat_dist(&w, g, c);
    let mut most_near = start;
    for t in 0..200 {
        hold(&mut w, c, 5.5, 0.5);
        run(&mut w, NIGHT + t, 1);
        most_near = most_near.min(flat_dist(&w, g, c));
    }
    assert!(most_near >= start - 1.0, "the guard fighting the zombie never walks at the creeper: {most_near:.1} from {start:.1}");
}

#[test]
fn a_villager_flees_a_hissing_creeper_and_stays_put_without_the_rules() {
    let mut ends = vec![];
    for off in [false, true] {
        let mut w = village_world();
        w.ambient_darkness = 4;
        w.vox.as_mut().unwrap().rt.menace.off = off;
        let v = villager_at(&mut w, 0.5, 0.5, false, [9, 61, 9]);
        let c = monster(&mut w, MobKind::Creeper, 4.5, 61.0, 0.5, false);
        for t in 0..60 {
            hold(&mut w, c, 4.5, 0.5);
            if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&c) {
                m.living.creeper_fuse = Some(5);
                m.living.creeper_last_fuse = 5;
                m.living.creeper_dir = 1;
            }
            run(&mut w, MORNING + t, 1);
        }
        ends.push(flat_dist(&w, v, c));
    }
    assert!(ends[0] >= 7.0, "it ran from the hissing creeper: {:.1}", ends[0]);
    assert!(ends[1] < ends[0], "without the rules it did less: on {:.1} off {:.1}", ends[0], ends[1]);
}

/// The creeper's blast of the crater test: the house of `house()` (planks, roof at y 64, a door at x 19), a guard of the village and two masons.
pub(super) fn crater_world() -> (World, Vec<u64>) {
    let mut w = village_world();
    house(&mut w);
    guard_at(&mut w, [6, 61, -6], 12.5, -3.5, 3, None);
    let a = w.villages.list[0];
    let mut masons = vec![];
    for (i, st) in [[6, 61, 3], [8, 61, 3]].into_iter().enumerate() {
        put(&mut w, st[0], st[1], st[2], i32::from(Prof::Mason.workstation().expect("a workstation")), 0);
        let mut v = VoxVillager::fresh(0);
        (v.prof, v.job, v.locked) = (Prof::Mason, Some(st), true);
        v.flags |= flag::WORKED;
        v.bell = Some([0, 61, 0]);
        let id = spawn(&mut w, 3.5 + i as f64, 6.5, v);
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
            m.vil.village = Some(a);
        }
        masons.push(id);
    }
    (w, masons)
}

pub(super) fn creeper_blows_at(w: &mut World, x: f64, z: f64) {
    let mut m = w.new_animal(MobKind::Creeper, x, 61.0, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
    m.living.creeper_fuse = Some(m.creeper_fuse_time - 1);
    m.living.creeper_last_fuse = m.creeper_fuse_time - 1;
    m.living.creeper_dir = 1;
    w.add_loaded_entity(Entity::PathMob(Box::new(m)));
}

fn snapshot(w: &mut World) -> Vec<((i32, i32, i32), i32, i32)> {
    let mut v = vec![];
    for x in 17..=29 {
        for y in 58..=65 {
            for z in -6..=6 {
                v.push(((x, y, z), w.get_block(x, y, z), w.get_block_metadata(x, y, z)));
            }
        }
    }
    v
}

pub(super) fn ledger(w: &World) -> Vec<damage::Entry> {
    w.vox.as_ref().unwrap().villages[0].threat.ledger.entries.clone()
}

fn items(w: &World) -> usize {
    w.entity_map.values().filter(|e| matches!(e, Entity::Item(_))).count()
}

#[test]
fn a_creeper_that_blows_in_the_village_with_a_guard_near_is_recorded_and_the_masons_rebuild_it() {
    let (mut w, _masons) = crater_world();
    let before = snapshot(&mut w);
    run(&mut w, MORNING, 40);
    creeper_blows_at(&mut w, 22.5, 0.5);
    run(&mut w, MORNING + 40, 3);
    let after = snapshot(&mut w);
    let gone: Vec<_> = before.iter().zip(&after).filter(|(b, a)| b.1 != a.1).map(|(b, _)| b.0).collect();
    let entries = ledger(&w);
    assert!(!gone.is_empty(), "the blast destroyed blocks");
    assert!(!entries.is_empty() && entries.len() <= damage::MAX_PER_EVENT, "recorded {} of {} destroyed", entries.len(), gone.len());
    assert_eq!(rt(&w).recorded as usize, entries.len());
    for e in &entries {
        assert!(gone.contains(&(e.pos[0], e.pos[1], e.pos[2])), "an entry is a destroyed block: {:?}", e.pos);
        assert_eq!(e.cause, damage::Cause::Blast);
    }
    // a recorded block drops no item (the ledger is where it is): at most the unrecorded blocks' share
    assert!(items(&w) <= gone.len() - entries.len() + 1, "items {} destroyed {} recorded {}", items(&w), gone.len(), entries.len());
    // the masons: a work window is a day; two masons do 16 blocks each a day
    let mut t = MORNING + 43;
    let mut windows = 0;
    while !ledger(&w).is_empty() && windows < 4 {
        run(&mut w, t, 24_000);
        t += 24_000;
        windows += 1;
    }
    assert!(ledger(&w).is_empty(), "rebuilt within {windows} work windows: {} left", ledger(&w).len());
    let rebuilt = snapshot(&mut w);
    for e in &entries {
        let cell = (e.pos[0], e.pos[1], e.pos[2]);
        let was = before.iter().find(|b| b.0 == cell).unwrap();
        let now = rebuilt.iter().find(|b| b.0 == cell).unwrap();
        assert_eq!((now.1, now.2), (was.1, was.2), "block at {cell:?} is back as it was");
    }
    assert!(windows <= 3, "{windows} windows for {} blocks", entries.len());
}

#[test]
fn a_creeper_blast_without_a_guard_or_with_the_rules_off_or_far_from_a_door_records_nothing() {
    // no guard of the village near
    let (mut w, _) = crater_world();
    for e in w.entity_map.values_mut() {
        if let Entity::PathMob(m) = e {
            if m.vil.vox.as_deref().is_some_and(|v| v.prof == Prof::Guard) {
                m.living.health = 0.0;
                m.base.removed = true;
            }
        }
    }
    creeper_blows_at(&mut w, 22.5, 0.5);
    run(&mut w, MORNING, 3);
    assert!(ledger(&w).is_empty(), "nobody guards: vanilla");
    // switched off
    let (mut w, _) = crater_world();
    w.vox.as_mut().unwrap().rt.menace.off = true;
    creeper_blows_at(&mut w, 22.5, 0.5);
    run(&mut w, MORNING, 3);
    assert!(ledger(&w).is_empty(), "off: vanilla");
    // a player's build away from every door is not a village structure
    let (mut w, _) = crater_world();
    for x in 40..=44 {
        for y in 61..=63 {
            put(&mut w, x, y, 0, 4, 0);
        }
    }
    creeper_blows_at(&mut w, 42.5, 0.5);
    run(&mut w, MORNING, 3);
    assert!(ledger(&w).is_empty(), "far from every door of the village: the player's own, never rebuilt");
    assert_eq!(w.get_block(42, 61, 0), 0, "and the blast itself was vanilla");
}

#[test]
fn the_recorded_crater_survives_a_save_and_a_load_and_never_exceeds_the_caps() {
    let (mut w, _) = crater_world();
    // a bigger build than one event may take: a block field round the door
    for x in 19..=27 {
        for z in -4..=4 {
            for y in 61..=63 {
                if x == 19 || z == -4 || z == 4 || x == 27 {
                    put(&mut w, x, y, z, 5, 0);
                }
            }
        }
    }
    run(&mut w, MORNING, 20);
    for i in 0..6 {
        creeper_blows_at(&mut w, 21.5 + f64::from(i), 0.5);
    }
    run(&mut w, MORNING + 20, 3);
    let n = ledger(&w).len();
    assert!(n > 0 && n <= damage::MAX_PER_EVENT, "the ledger took {n}");
    let saved = ledger(&w);
    let nbt = w.vox_villages_nbt().expect("a village record");
    w.vox.as_mut().unwrap().villages[0].threat.ledger.entries.clear();
    assert!(w.vox_villages_load(&nbt));
    let loaded = ledger(&w);
    assert_eq!(loaded.len(), saved.len());
    for e in &saved {
        assert!(loaded.iter().any(|l| l.pos == e.pos && l.id == e.id && l.meta == e.meta), "entry {:?} survives the save", e.pos);
    }
}

#[test]
fn a_blast_with_no_village_no_doors_or_no_vox_does_nothing_and_the_scan_survives_an_empty_world() {
    let mut w = village_world();
    // no door registered: not a structure anywhere
    assert!(!w.vox_menace_blast_begin(22.5, 61.0, 0.5));
    assert!(!w.vox_menace_blast_record(22, 61, 0, 5, 0));
    // the scan with nothing in the world
    run(&mut w, NIGHT, 30);
    assert!(rt(&w).creepers.is_empty() && rt(&w).houses.is_empty());
    // a world without villages
    let mut w2 = super::walk_tests::flat(VoxConfig::default());
    assert!(!w2.vox_menace_blast_begin(0.5, 61.0, 0.5));
    run(&mut w2, NIGHT, 30);
}

#[test]
fn nobody_goes_into_a_house_with_a_zombie_in_it_and_the_guards_are_called_to_it() {
    let mut reached = vec![];
    for off in [false, true] {
        let mut w = village_world();
        house(&mut w);
        w.ambient_darkness = 11;
        w.vox.as_mut().unwrap().rt.menace.off = off;
        let v = villager_at(&mut w, 8.5, 0.5, false, [22, 61, 2]);
        guard_at(&mut w, [6, 61, -6], 5.5, -5.5, 3, None);
        let z = monster(&mut w, MobKind::Zombie, 23.5, 61.0, 0.5, false);
        let mut max_x = f64::MIN;
        let (mut alerted, mut first, mut blocked) = (false, false, false);
        for t in 0..900 {
            hold(&mut w, z, 23.5, 0.5);
            // (the zombie of the house stays: the guards that come cannot kill it)
            if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&z) {
                m.living.health = 20.0;
            }
            run(&mut w, NIGHT + t, 1);
            max_x = max_x.max(at(&w, v).0);
            alerted |= w.vox.as_ref().unwrap().rt.guard_alert.contains_key(&1);
            first |= w.vox_menace_house_mob(z);
            blocked |= w.vox_menace_house_blocked((22, 61, 2));
            assert!(alive(&w, v));
        }
        if !off {
            assert!(alerted, "the guards are alerted to the house");
            assert!(first, "the zombie of the house comes first in the guards' choice");
            assert!(blocked, "the bed is in an infested house");
            assert!(rt(&w).diverted > 0, "a pick was moved out of the house");
        }
        reached.push(max_x);
    }
    assert!(reached[0] < 19.0, "it never went through the door of the infested house: {:.1}", reached[0]);
    assert!(reached[1] > 19.0, "(the control: without the rules it walks in) {:.1}", reached[1]);
}

#[test]
fn a_clear_house_is_not_blocked() {
    let mut w = village_world();
    house(&mut w);
    run(&mut w, NIGHT, 20);
    assert!(!w.vox_menace_house_blocked((22, 61, 2)));
    let z = monster(&mut w, MobKind::Zombie, 23.5, 61.0, 0.5, false);
    hold(&mut w, z, 23.5, 0.5);
    run(&mut w, NIGHT + 20, 12);
    assert!(w.vox_menace_house_blocked((22, 61, 2)));
    // it leaves (killed): clear again at the next scan
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&z) {
        m.living.health = 0.0;
        m.base.removed = true;
    }
    run(&mut w, NIGHT + 32, 12);
    assert!(!w.vox_menace_house_blocked((22, 61, 2)));
    assert!(mob(&w, z).is_none());
}

// ---------------------------------------------------------------- PREBUILD-0719-FIX

/// M1: a monster outside the closed door or on an outer wall is no infestation: a villager asleep in its bed stays there all night. A zombie inside is (the control).
#[test]
fn a_sleeping_villager_stays_in_bed_with_a_zombie_outside_the_door_or_on_the_wall() {
    for (zx, zz, infested) in [(17.5, 0.5, false), (18.5, 0.5, false), (28.5, 0.5, false), (23.5, -5.5, false), (23.5, 0.5, true)] {
        let mut w = village_world();
        house(&mut w);
        w.ambient_darkness = 11;
        let v = villager_at(&mut w, 22.5, 2.5, false, [22, 61, 2]);
        let z = monster(&mut w, MobKind::Zombie, zx, 61.0, zz, false);
        let mut min_x = f64::MAX;
        let mut any = false;
        for t in 0..300 {
            hold(&mut w, z, zx, zz);
            if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&z) {
                m.living.health = 20.0;
            }
            run(&mut w, NIGHT + t, 1);
            min_x = min_x.min(at(&w, v).0);
            any |= !rt(&w).houses.is_empty();
        }
        assert_eq!(any, infested, "zombie at ({zx}, {zz}): the house is infested only by one inside");
        if !infested {
            assert_eq!(rt(&w).diverted, 0, "zombie at ({zx}, {zz}): nobody was sent out");
            assert!(!w.vox_menace_house_blocked((22, 61, 2)));
            assert!(min_x > 19.5, "zombie at ({zx}, {zz}): the villager never left the house: {min_x:.1}");
            assert!(alive(&w, v));
        }
    }
}

/// L1: TNT and a spawner in a blast are never recorded (they prime / drop as in vanilla, the masons would duplicate them).
#[test]
fn a_creeper_blast_never_records_tnt_or_a_spawner() {
    let (mut w, _) = crater_world();
    put(&mut w, 22, 61, 1, 46, 0);
    put(&mut w, 22, 61, 2, 52, 0);
    run(&mut w, MORNING, 40);
    assert!(w.vox_menace_blast_begin(22.5, 61.0, 0.5));
    assert!(!w.vox_menace_blast_record(22, 61, 1, 46, 0), "TNT: vanilla");
    assert!(!w.vox_menace_blast_record(22, 61, 2, 52, 0), "a spawner: vanilla");
    assert!(w.vox_menace_blast_record(22, 62, 1, 5, 0), "(planks are)");
    w.vox_menace_blast_end();
    assert!(ledger(&w).iter().all(|e| e.id != 46 && e.id != 52));
}

/// L2: a village with a guard but no mason records nothing: the blast drops its items as in vanilla.
#[test]
fn a_village_without_a_mason_does_not_record_the_crater_and_its_blocks_drop() {
    let (mut w, masons) = crater_world();
    for id in masons {
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
            m.living.health = 0.0;
            m.base.removed = true;
        }
    }
    run(&mut w, MORNING, 40);
    creeper_blows_at(&mut w, 22.5, 0.5);
    run(&mut w, MORNING + 40, 3);
    assert!(ledger(&w).is_empty(), "no mason: nothing is recorded");
    assert_eq!(rt(&w).recorded, 0);
    assert!(items(&w) > 0, "the destroyed planks dropped");
}

/// L3: a cell still waiting for its repair keeps the original entry, but a different block the player put there is not recorded: it drops as usual.
#[test]
fn a_blast_over_a_cell_waiting_for_repair_keeps_the_entry_and_the_players_block_drops() {
    let (mut w, _) = crater_world();
    run(&mut w, MORNING, 40);
    let e = damage::Entry::broken([21, 61, 1], 5, 0, damage::Cause::Blast);
    assert!(w.vox.as_mut().unwrap().villages[0].threat.ledger.record(e, 20, 0));
    put(&mut w, 21, 61, 1, 4, 0);
    assert!(w.vox_menace_blast_begin(22.5, 61.0, 0.5));
    assert!(!w.vox_menace_blast_record(21, 61, 1, 4, 0), "the player's cobblestone drops");
    assert!(w.vox_menace_blast_record(21, 61, 1, 5, 0), "(the original block is covered by its entry)");
    w.vox_menace_blast_end();
    let l = ledger(&w);
    assert_eq!(l.iter().filter(|e| e.pos == [21, 61, 1]).count(), 1);
    assert_eq!(l.iter().find(|e| e.pos == [21, 61, 1]).unwrap().id, 5, "the original entry is kept");
}

// ---------------------------------------------------------------- VOX-HOUSE-SAFETY

/// A second plank house like [`house`], its room z `zc-3..zc+3`, door (19, 61, zc) opening to the west (a registered village door).
fn house_at(w: &mut World, zc: i32) {
    for x in 19..=27 {
        for z in zc - 4..=zc + 4 {
            for y in 61..=64 {
                if y == 64 || x == 19 || x == 27 || z == zc - 4 || z == zc + 4 {
                    put(w, x, y, z, 5, 0);
                }
            }
        }
    }
    put(w, 19, 61, zc, 64, 0);
    put(w, 19, 62, zc, 64, 8);
    let a = w.villages.list[0];
    let d = w.villages.new_door(crate::village::VillageDoor::new(19, 61, zc, 1, 0, 0));
    w.villages.village_add_door(a, d);
}

fn set_bell(w: &mut World, id: u64) {
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        std::sync::Arc::make_mut(m.vil.vox.as_mut().unwrap()).bell = Some([0, 61, 0]);
    }
}

fn pin(w: &mut World, id: u64, x: f64, z: f64) {
    hold(w, id, x, z);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.living.health = 20.0;
    }
}

/// W1: a villager in the infested house goes to the nearest safe house, not the bell; by day and with the alarm ringing.
#[test]
fn a_villager_in_an_infested_house_goes_to_the_nearest_safe_house_and_never_to_the_bell() {
    for alarm in [false, true] {
        let mut w = village_world();
        house(&mut w);
        house_at(&mut w, 14);
        w.ambient_darkness = 11;
        let v = villager_at(&mut w, 21.5, 2.5, false, [22, 61, 2]);
        set_bell(&mut w, v);
        if alarm {
            w.vox.as_mut().unwrap().rt.alarm.insert(1, (NIGHT + 5_000, 0));
        }
        let z = monster(&mut w, MobKind::Zombie, 24.5, 61.0, -1.5, false);
        let (mut near_bell, mut safe) = (f64::MAX, false);
        let mut trail = vec![];
        for t in 0..900 {
            pin(&mut w, z, 24.5, -1.5);
            run(&mut w, NIGHT + t, 1);
            let p = at(&w, v);
            near_bell = near_bell.min((p.0 * p.0 + p.2 * p.2).sqrt());
            safe |= p.0 > 20.0 && p.2 > 10.0 && p.2 < 18.0;
            if t % 60 == 0 {
                trail.push(format!("t{t}@{:.0},{:.0}", p.0, p.2));
            }
        }
        assert!(alive(&w, v));
        assert!(rt(&w).refuged > 0, "alarm {alarm}: a refuge was chosen");
        assert!(safe, "alarm {alarm}: it reached the second house: {}", trail.join(" "));
        assert!(near_bell > 12.0, "alarm {alarm}: it never went to the bell: {near_bell:.1}");
    }
}

/// W1: a safe house with a monster at its door is no refuge; the alarm never sends a villager to the bell.
#[test]
fn a_house_with_a_monster_at_its_door_is_no_refuge_and_the_alarm_never_sends_a_villager_to_the_bell() {
    for alarm in [false, true] {
        let mut w = village_world();
        house(&mut w);
        house_at(&mut w, 14);
        w.ambient_darkness = 11;
        let v = villager_at(&mut w, 21.5, 2.5, false, [22, 61, 2]);
        set_bell(&mut w, v);
        if alarm {
            w.vox.as_mut().unwrap().rt.alarm.insert(1, (NIGHT + 5_000, 0));
        }
        let z = monster(&mut w, MobKind::Zombie, 24.5, 61.0, -1.5, false);
        let z2 = monster(&mut w, MobKind::Zombie, 17.5, 61.0, 14.5, false);
        let mut near_bell = f64::MAX;
        for t in 0..300 {
            pin(&mut w, z, 24.5, -1.5);
            pin(&mut w, z2, 17.5, 14.5);
            run(&mut w, NIGHT + t, 1);
            let p = at(&w, v);
            near_bell = near_bell.min((p.0 * p.0 + p.2 * p.2).sqrt());
        }
        assert_eq!(rt(&w).refuged, 0, "alarm {alarm}: the only other house has a zombie at its door");
        if alarm {
            assert!(near_bell > 12.0, "the alarm never sends it to the bell: {near_bell:.1}");
        }
    }
}

/// W3: a monster hammering a village door alerts the guards at once (once per `HOUSE_ALERT_EVERY` ticks per door), and the two nearest free guards answer first.
#[test]
fn a_monster_breaking_a_village_door_alerts_the_guards_and_the_two_nearest_answer_first() {
    let mut w = village_world();
    house(&mut w);
    w.ambient_darkness = 11;
    let gs: Vec<u64> = [(10.5, 0.5), (-8.5, 0.5), (4.5, 12.5)].iter().map(|&(x, z)| armed_guard(&mut w, x, z)).collect();
    run(&mut w, NIGHT, 5);
    assert!(!w.vox.as_ref().unwrap().rt.guard_alert.contains_key(&1));
    // (an empty house: no alert, nobody is behind the door)
    w.vox_menace_door_break([17.5, 61.0, 0.5], (19, 61, 0));
    assert!(!w.vox.as_ref().unwrap().rt.guard_alert.contains_key(&1), "nobody behind the door: no alert");
    assert_eq!(rt(&w).door_breaks, 0);
    w.time += menace::HOUSE_ALERT_EVERY;
    // (a villager inside the house)
    let v = villager_at(&mut w, 22.5, 0.5, false, [22, 61, 2]);
    hold(&mut w, v, 22.5, 0.5);
    w.vox_menace_door_break([17.5, 61.0, 0.5], (19, 61, 0));
    assert!(w.vox.as_ref().unwrap().rt.guard_alert.contains_key(&1), "the guards are alert");
    assert_eq!(rt(&w).door_breaks, 1);
    let who: Vec<bool> = gs.iter().map(|&g| w.vox_menace_answer_cell(w.entity_map[&g].base()).is_some()).collect();
    assert_eq!(who, vec![true, false, true], "the two nearest to the door, not the far west one");
    // (rate limit: the same door within the window is no new alert; a later hammering is)
    w.vox_menace_door_break([17.5, 61.0, 0.5], (19, 61, 0));
    assert_eq!(rt(&w).door_breaks, 1);
    w.time += menace::HOUSE_ALERT_EVERY;
    w.vox_menace_door_break([17.5, 61.0, 0.5], (19, 61, 0));
    assert_eq!(rt(&w).door_breaks, 2);
    // (a door of no village, and the rules off: nothing)
    w.time += 1000;
    w.vox_menace_door_break([40.5, 61.0, 0.5], (41, 61, 30));
    assert_eq!(rt(&w).door_breaks, 2);
    w.vox.as_mut().unwrap().rt.menace.off = true;
    w.vox_menace_door_break([17.5, 61.0, 0.5], (19, 61, 0));
    assert_eq!(rt(&w).door_breaks, 2);
}

/// W3, through the real goal: a Hard zombie that hammers the door of a house with a villager inside alerts the guards within a second of starting.
#[test]
fn a_zombie_hammering_a_door_on_hard_alerts_the_guards_within_a_second() {
    let mut w = village_world();
    house(&mut w);
    w.difficulty = 3;
    w.ambient_darkness = 11;
    armed_guard(&mut w, 6.5, 6.5);
    let v = villager_at(&mut w, 23.5, 0.5, false, [22, 61, 2]);
    let z = monster(&mut w, MobKind::Zombie, 17.5, 61.0, 0.5, false);
    let mut first = None;
    for t in 0..400 {
        hold(&mut w, v, 23.5, 0.5);
        run(&mut w, NIGHT + t, 1);
        if first.is_none() && w.vox.as_ref().unwrap().rt.guard_alert.contains_key(&1) {
            first = Some(t);
        }
    }
    assert!(rt(&w).door_breaks >= 1, "the hammering was seen (door breaks {})", rt(&w).door_breaks);
    assert!(first.is_some_and(|t| t <= 100), "alerted within 100 ticks: {first:?}");
}

/// W2: an adult that a monster of its house has held within reach swings the item in its hand (1 damage, one swing per cooldown); a villager with room to get away, and a child, do not.
#[test]
fn a_cornered_adult_strikes_the_monster_with_its_tool_and_one_with_a_way_out_does_not() {
    for (case, vx, child) in [("cornered", 24.0, false), ("a way out: the monster is far", 21.0, false), ("a child", 24.0, true)] {
        let mut w = village_world();
        house(&mut w);
        w.ambient_darkness = 11;
        let v = villager_at(&mut w, vx, 0.5, child, [22, 61, 2]);
        let z = monster(&mut w, MobKind::Zombie, 25.0, 61.0, 0.5, false);
        let mut held = false;
        for t in 0..120 {
            hold(&mut w, z, 25.0, 0.5);
            // (the cornered villager cannot move: the closet; the other is as free as it is)
            if case == "cornered" || child {
                hold(&mut w, v, vx, 0.5);
            }
            run(&mut w, NIGHT + t, 1);
            if let Some(Entity::PathMob(m)) = w.entity_map.get(&v) {
                held |= m.living.equipment[0].is_some();
            }
        }
        let hp = mob(&w, z).map_or(0.0, |m| m.living.health);
        match case {
            "cornered" => {
                assert!(rt(&w).swings >= 2, "{case}: it struck (swings {})", rt(&w).swings);
                assert!(hp <= 18.5 && hp > 10.0, "{case}: small damage: {hp}");
                assert!(held, "{case}: its tool was in its hand");
            }
            _ => assert_eq!(rt(&w).swings, 0, "{case}: no swing"),
        }
        assert!(alive(&w, v), "{case}");
    }
}

/// W2: the rules off: a held villager next to the zombie of its house never strikes.
#[test]
fn a_cornered_villager_does_not_strike_with_the_rules_off() {
    let mut w = village_world();
    house(&mut w);
    w.ambient_darkness = 11;
    w.vox.as_mut().unwrap().rt.menace.off = true;
    let v = villager_at(&mut w, 24.0, 0.5, false, [22, 61, 2]);
    let z = monster(&mut w, MobKind::Zombie, 25.0, 61.0, 0.5, false);
    for t in 0..120 {
        hold(&mut w, z, 25.0, 0.5);
        hold(&mut w, v, 24.0, 0.5);
        run(&mut w, NIGHT + t, 1);
    }
    assert_eq!(rt(&w).swings, 0);
    assert!(mob(&w, z).is_some_and(|m| m.living.health > 19.0));
}

/// W2: a child with the monster between it and the door goes to the far side of the room and does not strike.
#[test]
fn a_child_with_the_monster_between_it_and_the_door_goes_to_the_far_side() {
    let mut w = village_world();
    house(&mut w);
    w.ambient_darkness = 11;
    // (the door is on the west: the zombie at x 22 is nearer it than the child at x 24)
    let c = villager_at(&mut w, 24.5, 0.5, true, [22, 61, 2]);
    let z = monster(&mut w, MobKind::Zombie, 22.0, 61.0, 0.5, false);
    let start = at(&w, c);
    let mut min_gap = f64::MAX;
    for t in 0..200 {
        hold(&mut w, z, 22.0, 0.5);
        run(&mut w, NIGHT + t, 1);
        min_gap = min_gap.min((at(&w, c).0 - 22.0).abs());
    }
    assert!(rt(&w).fled_far > 0, "a far-side cell was chosen");
    assert_eq!(rt(&w).swings, 0, "a child never strikes");
    let end = at(&w, c);
    assert!(end.0 >= start.0 - 0.5, "it did not run past the monster toward the door: {end:?}");
    assert!(min_gap > 1.0, "it kept away from the zombie: {min_gap:.1}");
    assert!(alive(&w, c));
}

/// An empty village, no guards, no doors and a zombie that goes away: the new paths do nothing and do not panic.
#[test]
fn the_house_safety_paths_survive_no_guards_no_doors_and_a_removed_zombie() {
    let mut w = village_world();
    w.vox_menace_dispatch(0, (1, 61, 1));
    w.vox_menace_door_break([0.0, 61.0, 0.0], (0, 61, 0));
    assert!(rt(&w).answer.is_empty());
    house(&mut w);
    let v = villager_at(&mut w, 24.0, 0.5, false, [22, 61, 2]);
    let z = monster(&mut w, MobKind::Zombie, 25.0, 61.0, 0.5, false);
    for t in 0..40 {
        hold(&mut w, z, 25.0, 0.5);
        run(&mut w, NIGHT + t, 1);
    }
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&z) {
        m.base.removed = true;
    }
    run(&mut w, NIGHT + 40, 60);
    assert!(alive(&w, v));
}
