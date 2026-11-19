//! Temporary diagnostics of the guard fix (removed before the preland).
use super::guard_fix_tests::*;
use super::walk_tests::{at, run, spawn, vox_of};
use super::*;

#[test]
fn voxguard_diag_alert2() {
    let mut w = village_world();
    let g = post_guard_at(&mut w, [0, 61, 0], 6.5, 6.5, false, Some([6, 61, 6]));
    let mut vv = VoxVillager::fresh(0);
    vv.prof = Prof::Farmer;
    let victim = spawn(&mut w, -20.5, -20.5, vv);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&victim) {
        m.living.movement_speed = 0.0;
    }
    run(&mut w, 2000, 100);
    let z = zombie_next_to(&mut w, -19.5, -20.5);
    let mut out = vec![];
    for k in 0..30 {
        run(&mut w, 2100 + k * 20, 20);
        let vox = w.vox.as_ref().unwrap();
        let p = at(&w, g);
        let zp = if w.entity_map.contains_key(&z) { let q = at(&w, z); format!("({:.1},{:.1})", q.0, q.2) } else { "gone".into() };
        out.push(format!(
            "k{k}: g ({:.1},{:.1}) hp{} {} d{} | victim hp{} | z hp{} {} | alert{:?}",
            p.0,
            p.2,
            hp(&w, g),
            phase_of(&w, g),
            vox_of(&w, g).duty,
            hp(&w, victim),
            hp(&w, z),
            zp,
            vox.rt.guard_alert
        ));
    }
    panic!("DIAG\n{}", out.join("\n"));
}
