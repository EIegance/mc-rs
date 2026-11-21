//! VOX-GUARD-DEFEND-2: the two moments of the pictures (`tools/scripts/voxdefend2_shots.py` reads the `SCENE` / `SNAP` lines these print) that are also tests of the whole thing:
//! archers shooting a creeper that hunts the villagers while the swordsmen keep out of its blast, and the masons rebuilding the crater a creeper left in a house.

use super::combat_tests::{alive, guard_at, run, village_world, villager_at};
use super::defend_tests::{mob, monster, target_of};
use super::fletcher::BOW;
use super::menace_tests::{crater_world, creeper_blows_at, flat_dist, give_kit, ledger, rt, MORNING, NIGHT};
use super::walk_tests::at;
use super::*;

/// One line per mob: kind, x, y, z, yaw, head, bow in hand, child.
fn scene_dump(w: &World, ids: &[u64]) -> String {
    ids.iter()
        .filter_map(|&id| match w.entity_map.get(&id) {
            Some(Entity::PathMob(m)) if !m.base.removed && m.living.health > 0.0 => {
                let kind = match (m.kind, m.vil.vox.as_deref().map(|v| v.prof)) {
                    (MobKind::Zombie, _) => "zombie",
                    (MobKind::Creeper, _) => "creeper",
                    (_, Some(Prof::Guard)) => "guard",
                    _ => "villager",
                };
                let bow = m.living.equipment[0].as_ref().is_some_and(|s| s.id == BOW);
                Some(format!("{kind} {:.2} {:.2} {:.2} {:.0} {:.0} {} {}", m.base.x, m.base.y, m.base.z, m.base.yaw, m.living.head_yaw, u8::from(bow), u8::from(m.age < 0)))
            }
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// An armed guard of level 3 on duty at (x, z) with its own post.
fn armed_at(w: &mut World, post: [i32; 3], x: f64, z: f64) -> u64 {
    let g = guard_at(w, post, x, z, 3, None);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&g) {
        let v = std::sync::Arc::make_mut(m.vil.vox.as_mut().unwrap());
        v.duty = crate::vox_ext::types::duty::ON;
        v.guard.as_mut().unwrap().weapon_tier = 1;
        m.living.equipment = [Some(ItemStack::new(272, 1, 0)), Some(ItemStack::new(301, 1, 0)), Some(ItemStack::new(300, 1, 0)), Some(ItemStack::new(299, 1, 0)), Some(ItemStack::new(298, 1, 0))];
        m.living.attack_damage = None;
    }
    g
}

/// Two archers and two swordsmen against a creeper that hunts the villagers: the archers shoot it (`SCENE` of the moment) and the swordsmen never run up to it.
#[test]
fn two_archers_and_two_swordsmen_against_a_hunting_creeper() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    let a1 = armed_at(&mut w, [6, 61, -6], 3.5, -3.5);
    let a2 = armed_at(&mut w, [-6, 61, -6], -3.5, -3.5);
    give_kit(&mut w, [6, 61, -6]);
    give_kit(&mut w, [-6, 61, -6]);
    let s1 = armed_at(&mut w, [6, 61, 6], 4.5, 3.5);
    let s2 = armed_at(&mut w, [-6, 61, 6], -4.5, 3.5);
    let folk: Vec<u64> = (0..4).map(|i| villager_at(&mut w, f64::from(i) * 2.0 - 3.0, 1.5, i == 3, [-3 + i * 2, 61, 8])).collect();
    run(&mut w, NIGHT - 600, 600);
    let c = monster(&mut w, MobKind::Creeper, 17.5, 61.0, 0.5, true);
    let mut ids = vec![a1, a2, s1, s2, c];
    ids.extend(&folk);
    let (mut printed, mut last, mut targeted, mut end) = (0, -100, false, 0);
    let mut closest_sword = f64::MAX;
    for t in 0..900 {
        run(&mut w, NIGHT + t, 1);
        if !alive(&w, c) {
            break;
        }
        for s in [s1, s2] {
            closest_sword = closest_sword.min(flat_dist(&w, s, c));
        }
        targeted |= [a1, a2].iter().any(|&a| target_of(&w, a) == Some(c));
        let shooting = [a1, a2].iter().any(|&a| target_of(&w, a) == Some(c) && mob(&w, a).is_some_and(|m| m.living.equipment[0].as_ref().is_some_and(|s| s.id == BOW)));
        if shooting && printed < 2 && t - last >= 20 {
            eprintln!("SCENE t{t} {}", scene_dump(&w, &ids));
            printed += 1;
            last = t;
        }
        end = t;
    }
    assert!(targeted, "an archer took the creeper as its target (alive at {end}: {})", alive(&w, c));
    assert!(printed >= 1, "an archer shot at the creeper");
    assert!(folk.iter().chain([&a1, &a2, &s1, &s2]).all(|&v| alive(&w, v)), "nobody died");
    assert!(closest_sword >= 4.0, "the swordsmen never ran up to it: {closest_sword:.1}");
}

/// The blocks of the house's surroundings and the nearest mason, as one `SNAP <name> <json>` line.
fn snap(w: &mut World, name: &str, masons: &[u64]) {
    let mut cells = Vec::new();
    for x in 15..=31 {
        for y in 61..=66 {
            for z in -8..=8 {
                let b = w.get_block(x, y, z);
                if b != 0 {
                    cells.push(format!("[{x},{y},{z},{b},{}]", w.get_block_metadata(x, y, z)));
                }
            }
        }
    }
    let m = masons.iter().map(|&m| at(w, m)).min_by(|a, b| ((a.0 - 22.0).powi(2) + a.2.powi(2)).total_cmp(&((b.0 - 22.0).powi(2) + b.2.powi(2))));
    let m = m.map_or("null".to_string(), |(x, y, z)| format!("[{x:.3},{y:.3},{z:.3}]"));
    eprintln!("SNAP {name} {{\"mason\":{m},\"blocks\":[{}]}}", cells.join(","));
}

/// A creeper blows inside the house; a mason is at the hole a day later, half of it rebuilt, then all of it (the `SNAP` lines of the two pictures).
#[test]
fn the_masons_rebuild_a_crater_in_view() {
    let (mut w, masons) = crater_world();
    run(&mut w, MORNING, 40);
    creeper_blows_at(&mut w, 22.5, 0.5);
    run(&mut w, MORNING + 40, 3);
    let total = ledger(&w).len();
    assert!(total > 4, "a crater: {total}");
    snap(&mut w, "d2_crater", &masons);
    let (mut t, mut half) = (MORNING + 43, false);
    for _ in 0..90_000 {
        run(&mut w, t, 1);
        t += 1;
        if !half && ledger(&w).len() * 2 <= total {
            half = true;
            snap(&mut w, "d2_half", &masons);
        }
        if ledger(&w).is_empty() {
            break;
        }
    }
    assert!(half && ledger(&w).is_empty());
    assert!(rt(&w).recorded as usize >= total);
    snap(&mut w, "d2_rebuilt", &masons);
}
