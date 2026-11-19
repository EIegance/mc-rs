//! VOX-SCAFFOLD end to end: a real ticking mason (the schedule's pick, the goal tick, the entity physics) repairs a hole high in a 7-high wall from a
//! dirt pillar and takes the pillar away afterwards. The wiring of `schedule.rs` / `threat.rs` is only reached through here.
//!
//! `VOXSCAF_SNAP_DIR=<dir>` (a developer's switch for the screenshots, `tools/scripts/voxscaf_shots.py`) also writes the two moments as block lists.

use super::walk_tests::{at, flat, put, run, spawn, vox_of};
use super::*;
use crate::vox_ext::threat::damage;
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

fn snapshot(w: &mut World, id: u64, name: &str) {
    let Ok(dir) = std::env::var("VOXSCAF_SNAP_DIR") else { return };
    let (mx, my, mz) = at(w, id);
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
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(format!("{dir}/{name}.json"), format!("{{\"mason\":[{mx:.3},{my:.3},{mz:.3}],\"blocks\":[{}]}}", cells.join(",")));
}

#[test]
fn a_ticking_mason_repairs_a_hole_in_a_seven_high_wall_from_a_dirt_pillar_and_takes_the_pillar_away() {
    let (mut w, id) = setup();
    let mut trace: Vec<String> = Vec::new();
    let (mut on_pillar, mut repaired_at, mut clean_at, mut max_list) = (None, None, None, 0usize);
    for t in T0..T0 + 12_000 {
        run(&mut w, t, 1);
        let list = rec(&w).threat.scaffold.cells.len();
        max_list = max_list.max(list);
        let p = at(&w, id);
        let ph = match &w.entity_map[&id] {
            Entity::PathMob(m) => m.goals.goals.iter().find_map(|(_, g)| if let crate::entity::Goal::VoxSchedule { phase, target, .. } = g { Some((*phase, *target)) } else { None }).unwrap_or((0, (0, 0, 0))),
            _ => (0, (0, 0, 0)),
        };
        let key = format!("phase {} target {:?} ledger {} scaffold {list} jobs {}", ph.0, ph.1, rec(&w).threat.ledger.entries.len(), w.vox.as_ref().unwrap().rt.threat.scaf.jobs.len());
        if trace.last().map(|l: &String| l.split(" @ ").next() != Some(key.as_str())).unwrap_or(true) && trace.len() < 24 {
            trace.push(format!("{key} @ t+{} pos {:.1} {:.1} {:.1}", t - T0, p.0, p.1, p.2));
        }
        // on top of the pillar and the hole still open: the moment of the first picture
        if on_pillar.is_none() && p.1 > 63.9 && rec(&w).threat.ledger.has([0, 66, WALL_Z]) && list >= 3 {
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
    for l in &trace {
        eprintln!("TRACE {l}");
    }
    super::scaffold::REASONS.with(|r| r.borrow().iter().for_each(|m| eprintln!("REASON {m}")));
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
