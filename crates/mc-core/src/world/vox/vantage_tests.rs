//! VOX-GUARD-TACTICS (`vantage.rs`): an archer walks to a line of sight on a creeper, an archer shoots what no swordsman can reach, a swordsman takes cover from it. The numbers of
//! the scenarios (creeper, complex, night, siege, house) are in `defend_tests.rs` (`voxdefend_report_*`).

use super::combat_tests::{run, village_world};
use super::defend_tests::{armed_guard, mob, monster, target_of};
use super::fletcher::{ARROW, BOW};
use super::walk_tests::put;
use super::*;

/// Puts a monster at an exact spot and holds it there.
fn hold_at(w: &mut World, id: u64, x: f64, y: f64, z: f64) {
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
        (m.base.velocity_x, m.base.velocity_y, m.base.velocity_z) = (0.0, 0.0, 0.0);
    }
}

/// An armed guard of level 3 with a bow kit in its post store.
fn archer(w: &mut World, x: f64, z: f64) -> u64 {
    let g = armed_guard(w, x, z);
    let v = w.vox.as_mut().unwrap();
    v.store_put([6, 61, -6], Prof::Guard.id(), &ItemStack::new(BOW, 1, 0));
    v.store_put([6, 61, -6], Prof::Guard.id(), &ItemStack::new(ARROW, 64, 0));
    g
}

thread_local! {
    static SCENE: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// With `VOXTACT_SCENE` set a test ends with a panic that prints the lines (a passing test's output is hidden).
fn flush_scene() {
    if std::env::var("VOXTACT_SCENE").is_ok() {
        let lines = SCENE.with(|s| s.borrow().join("\n"));
        panic!("SCENE\n{lines}");
    }
}

/// One line per mob for the screenshot script (`voxtact_shots.py`, scratch): the scene name, the moment, kind, position, body yaw, head yaw, whether the guard holds the bow.
fn dump(w: &World, name: &str, tag: &str, ids: &[(&str, u64)]) {
    for (kind, id) in ids {
        if let Some(m) = mob(w, *id) {
            let bow = m.living.equipment[0].as_ref().is_some_and(|s| s.id == BOW);
            let line = format!("VOXTACT {name} {tag} {kind} {:.2} {:.2} {:.2} {:.0} {:.0} {}", m.base.x, m.base.y, m.base.z, m.base.yaw, m.living.head_yaw, u8::from(bow));
            SCENE.with(|s| s.borrow_mut().push(line));
        }
    }
}

fn sees(w: &mut World, from: u64, to: u64) -> bool {
    let (a, b) = (mob(w, from).unwrap(), mob(w, to).unwrap());
    let (f, t) = ((a.base.x, a.base.y + 1.62, a.base.z), (b.base.x, b.base.y + 1.62, b.base.z));
    w.vec3_pool.create_n(2);
    w.ray_trace(f, t).is_none()
}

fn health(w: &World, id: u64) -> f32 {
    mob(w, id).map_or(0.0, |m| m.living.health)
}

fn dist(w: &World, a: u64, b: u64) -> f64 {
    let (a, b) = (mob(w, a).unwrap(), mob(w, b).unwrap());
    (a.base.x - b.base.x).hypot(a.base.z - b.base.z)
}

/// A wall across x -3..3 at z = 7, 4 high (the creeper stands behind it, the archer in front).
fn wall(w: &mut World) {
    for x in -3..=3 {
        for y in 61..=64 {
            put(w, x, y, 7, 1, 0);
        }
    }
}

/// A mound 7 x 7 and 4 high around (0, -14) with a skeleton on its middle: no way up for a swordsman, and no cell on the ground within a block and a half of it (the path
/// check of the pick lets a goal end that close to its target).
fn pillar(w: &mut World) {
    for x in -3..=3 {
        for z in -17..=-11 {
            for y in 61..=64 {
                put(w, x, y, z, 1, 0);
            }
        }
    }
}

#[test]
fn voxtact_an_archer_with_no_line_to_a_creeper_walks_to_a_cell_with_one_and_shoots_it_out_of_the_blast_range() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    wall(&mut w);
    let g = archer(&mut w, 0.5, 0.5);
    // (the creeper behind the wall, 12 blocks away: no sight from the guard's cell)
    let c = monster(&mut w, MobKind::Creeper, 0.5, 61.0, 12.5, true);
    let mut min_d: f64 = 99.0;
    let (mut targeted, mut line) = (false, false);
    let mut trace = vec![];
    dump(&w, "creeper", "start", &[("guard", g), ("creeper", c)]);
    for t in 0..700 {
        hold_at(&mut w, c, 0.5, 61.0, 12.5);
        run(&mut w, 13000 + t, 1);
        if t % 25 == 0 {
            trace.push(format!(
                "t{t} g {:?} tgt {:?} c {} kit {} go {:?} creepers {}",
                mob(&w, g).map(|m| (m.base.x.round(), m.base.z.round())),
                target_of(&w, g),
                health(&w, c),
                mob(&w, g).is_some_and(|m| m.vil.vox.as_deref().is_some_and(|v| v.flags & crate::vox_ext::types::flag::ARCHER != 0)),
                w.vox.as_ref().unwrap().rt.tactics.fights.get(&g).and_then(|f| f.go),
                w.vox.as_ref().unwrap().rt.menace.creepers.len()
            ));
        }
        if mob(&w, g).is_none() || mob(&w, c).is_none() {
            break;
        }
        min_d = min_d.min(dist(&w, g, c));
        targeted |= target_of(&w, g) == Some(c);
        if !line && sees(&mut w, g, c) {
            line = true;
            dump(&w, "creeper", "end", &[("guard", g), ("creeper", c)]);
        }
    }
    assert!(targeted, "the archer took the creeper it could not see");
    assert!(line, "it walked to a cell with a line of sight");
    assert!(min_d >= super::menace::KEEP - 0.5, "it kept out of the blast range: {min_d:.1}");
    assert!(health(&w, c) < 20.0, "it shot the creeper: {}", health(&w, c));
    assert!(w.vox.as_ref().unwrap().rt.vantage.vantage_found >= 1, "{}", trace.join(" | "));
    flush_scene();
}

#[test]
fn voxtact_an_archer_takes_the_skeleton_no_swordsman_can_walk_to_and_shoots_it() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    pillar(&mut w);
    let g = archer(&mut w, 0.5, -3.5);
    let s = monster(&mut w, MobKind::Skeleton, 0.5, 65.0, -13.5, false);
    let mut took = false;
    for t in 0..700 {
        hold_at(&mut w, s, 0.5, 65.0, -13.5);
        run(&mut w, 13000 + t, 1);
        took |= target_of(&w, g) == Some(s);
        if mob(&w, s).is_none() {
            break;
        }
    }
    assert!(took, "the archer took the skeleton on the pillar");
    assert!(mob(&w, s).is_none_or(|m| m.living.health < 20.0), "it shot it: {}", health(&w, s));
}

#[test]
fn voxtact_a_swordsman_takes_cover_from_the_skeleton_it_cannot_reach() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    pillar(&mut w);
    // (a wall between the pillar and the guard's side of the yard)
    for x in -4..=4 {
        for y in 61..=70 {
            put(&mut w, x, y, -6, 1, 0);
        }
    }
    let g = armed_guard(&mut w, 10.5, -3.5);
    let s = monster(&mut w, MobKind::Skeleton, 0.5, 65.0, -13.5, false);
    assert!(sees(&mut w, g, s), "in the open at the start");
    dump(&w, "cover", "start", &[("guard", g), ("skeleton", s)]);
    for t in 0..400 {
        hold_at(&mut w, s, 0.5, 65.0, -13.5);
        run(&mut w, 13000 + t, 1);
    }
    assert_ne!(target_of(&w, g), Some(s), "no swordsman chases what it cannot reach");
    dump(&w, "cover", "end", &[("guard", g), ("skeleton", s)]);
    assert!(!sees(&mut w, g, s), "the guard stands where the skeleton cannot see it");
    assert!(w.vox.as_ref().unwrap().rt.vantage.cover_taken >= 1);
    flush_scene();
}

#[test]
fn voxtact_the_cover_is_let_go_when_the_skeleton_is_dead() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    pillar(&mut w);
    let g = armed_guard(&mut w, 10.5, -3.5);
    let s = monster(&mut w, MobKind::Skeleton, 0.5, 65.0, -13.5, false);
    for t in 0..200 {
        hold_at(&mut w, s, 0.5, 65.0, -13.5);
        run(&mut w, 13000 + t, 1);
    }
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&s) {
        m.living.health = 0.0;
        m.base.removed = true;
    }
    run(&mut w, 13200, 400);
    let expired = w.vox.as_ref().unwrap().rt.vantage.cover.get(&g).is_none_or(|c| c.1 <= w.time);
    assert!(expired, "the cover expired with the skeleton");
}

/// An archer in the open takes a creeper 17 and 28 blocks away, in plain sight (the creeper scenario's leftovers sat out there).
#[test]
fn voxtact_an_archer_takes_a_creeper_in_the_open_at_any_distance_in_its_detection() {
    for (cz, name) in [(-17.5, "17"), (-28.5, "28")] {
        let mut w = village_world();
        w.ambient_darkness = 11;
        let g = archer(&mut w, 0.5, 0.5);
        let c = monster(&mut w, MobKind::Creeper, 0.5, 61.0, cz, true);
        let mut took = false;
        let mut trace = vec![];
        for t in 0..600 {
            hold_at(&mut w, c, 0.5, 61.0, cz);
            run(&mut w, 13000 + t, 1);
            if t % 50 == 0 {
                trace.push(format!("t{t} g {:?} tgt {:?} c {} go {:?}", mob(&w, g).map(|m| (m.base.x.round(), m.base.z.round())), target_of(&w, g), health(&w, c), w.vox.as_ref().unwrap().rt.tactics.fights.get(&g).and_then(|f| f.go)));
            }
            took |= target_of(&w, g) == Some(c);
            if mob(&w, c).is_none() {
                took = true;
                break;
            }
        }
        assert!(took, "{name}: {}", trace.join(" | "));
    }
}

/// A skeleton on the very edge of the mound: the path check lets a guard end within a block and a half of it, at the foot of the mound, 4 blocks under it.
#[test]
fn voxtact_a_swordsman_under_a_skeleton_it_cannot_hit_gives_it_up_and_an_archer_shoots_it_from_further_away() {
    for kit in [false, true] {
        let mut w = village_world();
        w.ambient_darkness = 11;
        pillar(&mut w);
        let g = if kit { archer(&mut w, 5.5, -13.5) } else { armed_guard(&mut w, 5.5, -13.5) };
        let s = monster(&mut w, MobKind::Skeleton, 3.5, 65.0, -13.5, false);
        for t in 0..600 {
            hold_at(&mut w, s, 3.5, 65.0, -13.5);
            run(&mut w, 13000 + t, 1);
        }
        let c = &w.vox.as_ref().unwrap().rt.combat;
        if kit {
            assert!(w.vox_vantage_marked(g, s) || mob(&w, s).is_none_or(|m| m.living.health < 20.0), "the archer shoots it");
        } else {
            // (VOX-GUARD-FIGHT-3: the pathless chase may give it up first, recording it unreachable)
            assert!(c.shun.contains_key(&(g, s)) || c.unreach.contains_key(&(g, s)), "the swordsman gave it up");        }
    }
}

/// A swordsman takes a spider at the edge of the village (the complex scenario's leftover).
#[test]
fn voxtact_a_swordsman_takes_a_spider_at_the_village_edge() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    let g = armed_guard(&mut w, 0.5, 0.5);
    let s = monster(&mut w, MobKind::Spider, -36.5, 61.0, 1.5, false);
    let mut trace = vec![];
    let mut took = false;
    for t in 0..600 {
        hold_at(&mut w, s, -36.5, 61.0, 1.5);
        run(&mut w, 13000 + t, 1);
        if t % 50 == 0 {
            let un = w.vox.as_ref().unwrap().rt.combat.unreach.get(&(g, s)).copied();
            trace.push(format!("t{t} g {:?} tgt {:?} unreach {:?} cover {:?}", mob(&w, g).map(|m| (m.base.x.round(), m.base.z.round())), target_of(&w, g), un.map(|u| u.0), w.vox.as_ref().unwrap().rt.vantage.cover.get(&g)));
        }
        took |= target_of(&w, g) == Some(s);
    }
    assert!(took, "{}", trace.join(" | "));
}

#[test]
fn voxtact_with_the_rules_off_the_archer_leaves_the_unreachable_skeleton_alone() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    w.vox.as_mut().unwrap().rt.menace.off = true;
    pillar(&mut w);
    let g = archer(&mut w, 0.5, -3.5);
    let s = monster(&mut w, MobKind::Skeleton, 0.5, 65.0, -13.5, false);
    for t in 0..300 {
        hold_at(&mut w, s, 0.5, 65.0, -13.5);
        run(&mut w, 13000 + t, 1);
        assert_ne!(target_of(&w, g), Some(s));
    }
    let rt = &w.vox.as_ref().unwrap().rt.vantage;
    assert_eq!(rt.vantage_found + rt.cover_taken, 0);
}

#[test]
fn voxtact_a_world_without_the_overhaul_runs_none_of_it() {
    let w = World::new(true);
    assert!(w.vox.is_none());
    assert!(!w.vox_vantage_marked(1, 2));
    assert!(!w.vox_vantage_walking(1, 2));
}
