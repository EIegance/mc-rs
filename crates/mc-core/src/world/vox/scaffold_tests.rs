//! VOX-SCAFFOLD end to end: a real ticking mason (the schedule's pick, the goal tick, the entity physics) repairs a hole high in a 7-high wall from a
//! dirt pillar and takes the pillar away afterwards. The wiring of `schedule.rs` / `threat.rs` is only reached through here.
//!
//! The two moments of the screenshots (`tools/scripts/voxscaf_shots.py`) are printed as `SNAP` lines.

use super::walk_tests::{at, flat, put, run, spawn, vox_of};
use super::*;
use crate::vox_ext::threat::damage;
use crate::vox_ext::threat::scaffold as sc;
use crate::vox_ext::types::{flag, tier};
use crate::vox_ext::{VoxVillage, VoxVillager};

const T0: i64 = 24_000 * 20 + 3_000;
/// The wall: z = 10, x -8..=8, y 61..=67 (7 high); the hole: (0, 66..=67, 10).
const WALL_Z: i32 = 10;

fn rec(w: &World) -> &VoxVillage {
    &w.vox.as_ref().expect("VOX").villages[0]
}

fn setup() -> (World, u64) {
    let mut w = flat(VoxConfig { schedule_offset: 0, ..Default::default() });
    let a = w.villages.new_village();
    w.villages.list.push(a);
    w.villages.arena[a].center = (0, 61, 0);
    w.villages.arena[a].radius = 40;
    w.vox.as_mut().unwrap().villages.push(VoxVillage { id: 1, center: (0, 61, 0), radius: 40, adults: 24, guards: 4, tier: tier::TOWN, ..Default::default() });
    for x in -8..=8 {
        for y in 61..=67 {
            put(&mut w, x, y, WALL_Z, 98, 0);
        }
    }
    for y in 66..=67 {
        assert!(w.vox_threat_break(0, 0, y, WALL_Z, damage::Cause::Beaten));
    }
    let station = [6, 61, 3];
    put(&mut w, station[0], station[1], station[2], i32::from(Prof::Mason.workstation().expect("a workstation")), 0);
    let mut v = VoxVillager::fresh(0);
    (v.prof, v.job, v.locked) = (Prof::Mason, Some(station), true);
    v.flags |= flag::WORKED;
    let id = spawn(&mut w, 3.5, 6.5, v);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.vil.village = Some(a);
    }
    (w, id)
}

/// The block list of the wall's surroundings and the mason's feet, as one `SNAP <name> <json>` line (the per-test log of the VM keeps it; the
/// screenshots of `tools/scripts/voxscaf_shots.py` are built from it).
fn snapshot(w: &mut World, id: u64, name: &str) {
    let m = at(w, id);
    snapshot_of(w, Some(m), name);
}

/// As `snapshot`, with the mason's feet or none (`"mason":null`: the picture of an abandoned pillar has nobody on it).
fn snapshot_of(w: &mut World, mason: Option<(f64, f64, f64)>, name: &str) {
    let mut cells = Vec::new();
    for x in -12..=12 {
        for y in 61..=75 {
            for z in 0..=14 {
                let b = w.get_block(x, y, z);
                if b != 0 {
                    cells.push(format!("[{x},{y},{z},{b}]"));
                }
            }
        }
    }
    let m = mason.map_or("null".to_string(), |(x, y, z)| format!("[{x:.3},{y:.3},{z:.3}]"));
    eprintln!("SNAP {name} {{\"mason\":{m},\"blocks\":[{}]}}", cells.join(","));
}

#[test]
fn a_ticking_mason_repairs_a_hole_in_a_seven_high_wall_from_a_dirt_pillar_and_takes_the_pillar_away() {
    let (mut w, id) = setup();
    let (mut on_pillar, mut repaired_at, mut clean_at, mut max_list) = (None, None, None, 0usize);
    let mut end = T0;
    for t in T0..T0 + 12_000 {
        end = t;
        run(&mut w, t, 1);
        let list = rec(&w).threat.scaffold.cells.len();
        max_list = max_list.max(list);
        let p = at(&w, id);
        // on top of the pillar and the hole still open: the moment of the first picture
        if on_pillar.is_none() && p.1 > 63.95 && p.1 < 64.01 && !rec(&w).threat.ledger.is_empty() && list >= 3 {
            on_pillar = Some(t);
            snapshot(&mut w, id, "a_on_pillar");
        }
        if repaired_at.is_none() && rec(&w).threat.ledger.is_empty() {
            repaired_at = Some(t);
        }
        if repaired_at.is_some() && list == 0 && p.1 < 61.5 {
            clean_at = Some(t);
            break;
        }
    }
    // (a few ticks more: the goal of the mason ends and its last job is dropped)
    run(&mut w, end + 1, 100);
    eprintln!("on the pillar {on_pillar:?}, repaired {repaired_at:?}, clean {clean_at:?}, most blocks {max_list}");
    assert!(on_pillar.is_some(), "the mason pillared up to the hole");
    assert!(repaired_at.is_some(), "the hole is repaired");
    assert_eq!((w.get_block(0, 66, WALL_Z), w.get_block(0, 67, WALL_Z)), (98, 98));
    assert!(clean_at.is_some(), "the scaffold is gone and the mason is on the ground: {:?} {}", at(&w, id), rec(&w).threat.scaffold.cells.len());
    snapshot(&mut w, id, "b_finished");
    // no dirt left anywhere near the wall
    for x in -12..=12 {
        for y in 61..=75 {
            for z in 0..=14 {
                assert_ne!(w.get_block(x, y, z), 3, "no dirt at {x} {y} {z}");
            }
        }
    }
    assert!(w.vox.as_ref().unwrap().rt.threat.scaf.jobs.is_empty());
    assert!(vox_of(&w, id).prof == Prof::Mason);
}

// ---------------------------------------------------------------- round 2: an abandoned pillar is always cleaned up

/// A second mason of the village (the first one's replacement).
fn spawn_mason(w: &mut World) -> u64 {
    let station = [6, 61, 3];
    let mut v = VoxVillager::fresh(0);
    (v.prof, v.job, v.locked) = (Prof::Mason, Some(station), true);
    v.flags |= flag::WORKED;
    let id = spawn(w, 3.5, 6.5, v);
    let a = w.villages.list[0];
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.vil.village = Some(a);
    }
    id
}

fn dirt_anywhere(w: &mut World) -> usize {
    let mut n = 0;
    for x in -12..=12 {
        for y in 61..=75 {
            for z in 0..=14 {
                n += usize::from(w.get_block(x, y, z) == 3);
            }
        }
    }
    n
}

/// The first mason pillars up to the hole; returns the tick it stands on its pillar (3 or more blocks).
fn pillar_up(w: &mut World, id: u64) -> i64 {
    for t in T0..T0 + 6_000 {
        run(w, t, 1);
        let p = at(w, id);
        if p.1 > 63.95 && p.1 < 64.01 && rec(w).threat.scaffold.cells.len() >= 3 {
            return t;
        }
    }
    panic!("no pillar: {:?}", at(w, id));
}

/// The mason dies on its pillar, the player fills the hole (nobody is left to repair it or to take the dirt away).
fn mason_dies_and_the_player_repairs(w: &mut World, id: u64) {
    assert!(w.remove_entity_now(id).is_some());
    for y in 66..=67 {
        w.set_block_with_metadata(0, y, WALL_Z, 98, 0, 3);
    }
    assert!(rec(w).threat.ledger.is_empty(), "the player's repair is the ledger's end");
    snapshot_of(w, None, "c_abandoned");
}

#[test]
fn a_new_mason_takes_the_dirt_of_a_pillar_whose_mason_died() {
    let (mut w, id) = setup();
    let t = pillar_up(&mut w, id);
    let n = rec(&w).threat.scaffold.cells.len();
    mason_dies_and_the_player_repairs(&mut w, id);
    // (a day of the village's life with no mason: the dirt stands, under the wait for a mason)
    let mut now = t + 1;
    run(&mut w, now, 1_000);
    now += 1_000;
    assert_eq!(rec(&w).threat.scaffold.cells.len(), n, "nothing crumbles while a mason may still come");
    let new = spawn_mason(&mut w);
    let mut clean_at = None;
    for k in 0..8_000 {
        run(&mut w, now + k, 1);
        if k % 400 == 0 && k <= 1200 {
            let v = vox_of(&w, new);
            let goals: Vec<String> = match &w.entity_map[&new] {
                Entity::PathMob(m) => m.goals.goals.iter().filter_map(|(_, g)| if let crate::entity::Goal::VoxSchedule { phase, target, .. } = g { Some(format!("phase {phase} target {target:?}")) } else { None }).collect(),
                _ => vec![],
            };
            eprintln!("DIAG prof {:?} job {:?} flags {} unreach {} goals {goals:?} id {new}", v.prof, v.job, v.flags, w.vox_unreach_mask(new));
        }
        if k % 400 == 0 {
            let jobs: Vec<_> = w.vox.as_ref().unwrap().rt.threat.scaf.jobs.values().map(|j| (j.phase, j.placed, j.want, j.target)).collect();
            eprintln!("k {k} tod {} list {} mason {:?} jobs {jobs:?} fails {:?}", w.day_time, rec(&w).threat.scaffold.cells.len(), at(&w, new), w.vox.as_ref().unwrap().rt.threat.scaf.fails);
        }
        if rec(&w).threat.scaffold.is_empty() && dirt_anywhere(&mut w) == 0 && at(&w, new).1 < 61.5 {
            clean_at = Some(k);
            break;
        }
    }
    eprintln!("a new mason cleaned {n} blocks in {clean_at:?} ticks");
    assert!(clean_at.is_some(), "the pillar is gone: {:?}", rec(&w).threat.scaffold.cells);
    assert_eq!(dirt_anywhere(&mut w), 0);
    assert!(w.vox.as_ref().unwrap().rt.threat.scaf.jobs.is_empty() || at(&w, new).1 < 61.5);
    snapshot(&mut w, new, "d_cleaned");
}

#[test]
fn a_village_with_no_mason_at_all_lets_the_dirt_crumble_top_down_after_the_wait() {
    let (mut w, id) = setup();
    let t = pillar_up(&mut w, id);
    let n = rec(&w).threat.scaffold.cells.len();
    mason_dies_and_the_player_repairs(&mut w, id);
    let start = t + 1;
    // the first sight of the village without a mason is the next 20-tick step: the wait runs from there
    run(&mut w, start, sc::NO_MASON_TICKS - 100);
    assert_eq!(rec(&w).threat.scaffold.cells.len(), n, "the wait is not over");
    let mut tops = Vec::new();
    let mut last = n;
    for k in 0..(sc::NO_MASON_TICKS / 2) {
        run(&mut w, start + sc::NO_MASON_TICKS - 100 + k, 1);
        let c = &rec(&w).threat.scaffold.cells;
        if c.len() < last {
            tops.push(c.len());
            last = c.len();
        }
        if c.is_empty() {
            break;
        }
    }
    assert!(rec(&w).threat.scaffold.is_empty(), "everything crumbled: {:?}", rec(&w).threat.scaffold.cells);
    assert_eq!(dirt_anywhere(&mut w), 0);
    assert_eq!(tops, (0..n).rev().collect::<Vec<_>>(), "one block at a time");
    snapshot_of(&mut w, None, "d_crumbled");
}
