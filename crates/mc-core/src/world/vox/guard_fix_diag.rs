//! Temporary diagnostics of the guard fix (removed before the preland).
use super::guard_fix_tests::*;
use super::walk_tests::{run, spawn, vox_of};
use super::*;

fn safe_phase(w: &World, id: u64) -> String {
    if w.entity_map.contains_key(&id) {
        phase_of(w, id)
    } else {
        "gone".into()
    }
}

fn tgt(w: &World, id: u64) -> String {
    match w.entity_map.get(&id) {
        Some(Entity::PathMob(m)) => format!("tgt{:?} tsel{:?}", m.mob.attack_target, m.targets.active),
        _ => "gone".into(),
    }
}

#[test]
fn voxguard_diag_range() {
    let mut out = vec![];
    for d in [6.0, 10.0, 14.0, 17.0, 19.0] {
        let mut w = village_world();
        let g = post_guard_at(&mut w, [0, 61, 0], 0.5, 0.5, true, None);
        let z = zombie_next_to(&mut w, 0.5, 0.5 + d);
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&z) {
            m.living.movement_speed = 0.0;
        }
        run(&mut w, 6000, 60);
        out.push(format!("d{d}: {} {} fb{}", tgt(&w, g), safe_phase(&w, g), living(&w, g).follow_base));
    }
    panic!("DIAG\n{}", out.join("\n"));
}

#[test]
fn voxguard_diag_asleep() {
    let mut out = vec![];
    for zd in [1.0, 3.0] {
        let mut w = village_world();
        let g = post_guard_at(&mut w, [0, 61, 0], 6.5, 6.5, false, Some([6, 61, 6]));
        run(&mut w, 2000, 100);
        let z = zombie_next_to(&mut w, 6.5 + zd, 6.5);
        for k in 0..12 {
            run(&mut w, 2100 + k * 10, 10);
            out.push(format!("zd{zd} k{k}: g hp{} {} {} f{:#x} | z hp{} {} atk{:?}", hp(&w, g), safe_phase(&w, g), tgt(&w, g), vox_of(&w, g).flags, hp(&w, z), tgt(&w, z), attacker_of(&w, z)));
        }
    }
    panic!("DIAG\n{}", out.join("\n"));
}

#[test]
fn voxguard_diag_alert() {
    let mut w = village_world();
    let g = post_guard_at(&mut w, [0, 61, 0], 6.5, 6.5, false, Some([6, 61, 6]));
    let mut vv = VoxVillager::fresh(0);
    vv.prof = Prof::Farmer;
    let victim = spawn(&mut w, -20.5, -20.5, vv);
    run(&mut w, 2000, 100);
    let z = zombie_next_to(&mut w, -19.5, -20.5);
    let mut out = vec![];
    for k in 0..20 {
        run(&mut w, 2100 + k * 20, 20);
        let vox = w.vox.as_ref().unwrap();
        let vil = match w.entity_map.get(&victim) {
            Some(Entity::PathMob(m)) => m.vil.village,
            _ => None,
        };
        out.push(format!(
            "k{k}: g hp{} {} d{} f{:#x} | victim hp{} atk{:?} village{:?} | z hp{} {} | alert{:?} alarm{:?}",
            hp(&w, g),
            safe_phase(&w, g),
            vox_of(&w, g).duty,
            vox_of(&w, g).flags,
            hp(&w, victim),
            attacker_of(&w, victim),
            vil,
            hp(&w, z),
            tgt(&w, z),
            vox.rt.guard_alert,
            vox.rt.alarm
        ));
    }
    panic!("DIAG\n{}", out.join("\n"));
}
