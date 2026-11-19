//! VOX-GUARD fix (playtest 0.7.16, items 5-10): the night patrol leaves the gear-up post, one gear post per patrol, a guard fights back at any activity,
//! an attack wakes the guards, combat speed, the arm pose and the villagers' door sound.

use super::walk_tests::{at, flat, run, spawn, vox_of};
use super::*;

fn phase_of(w: &World, id: u64) -> String {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m
            .goals
            .active
            .iter()
            .map(|&i| match &m.goals.goals[i].1 {
                Goal::VoxSchedule { phase, target, .. } => format!("ph{phase}->{target:?}"),
                other => format!("{:?}", other).chars().take(12).collect::<String>(),
            })
            .collect::<Vec<_>>()
            .join("|"),
        _ => "?".into(),
    }
}

#[test]
fn voxguard_diag_night() {
    let mut w = flat(VoxConfig::default());
    w.vox.as_mut().unwrap().villages.push(crate::vox_ext::VoxVillage { id: 1, center: (0, 61, 0), radius: 30, ..Default::default() });
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let mut ids = vec![];
    for i in 0..6 {
        let post = [-10 + 4 * i, 61, -12];
        super::walk_tests::put(&mut w, post[0], post[1], post[2], crate::bp_ext::vox_blocks::GUARD_POST, 0);
        let mut v = VoxVillager::fresh(0);
        v.prof = Prof::Guard;
        v.job = Some(post);
        v.locked = true;
        v.bell = Some([0, 61, 0]);
        v.guard = Some(super::guards::new_guard(&cfg, 0));
        ids.push(spawn(&mut w, 8.5 + f64::from(i), 8.5, v));
    }
    let mut seen = vec![];
    for k in 0..50 {
        run(&mut w, 11800 + k * 100, 100);
        let line: Vec<String> = ids
            .iter()
            .map(|&g| {
                let p = at(&w, g);
                format!("{}:{} d{} ({:.0},{:.0})", g, phase_of(&w, g), vox_of(&w, g).duty, p.0, p.2)
            })
            .collect();
        seen.push(format!("t{} {}", 11900 + k * 100, line.join(" ; ")));
    }
    panic!("DIAG\n{}", seen.join("\n"));
}
