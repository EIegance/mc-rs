//! Throwaway probe (never landed): the lane village's gather positions as JSON for the screenshot script.

use super::super::walk_tests::{at, flat, put, run};
use super::big_tests::{bell, cfg0, villager};
use super::*;

fn house(w: &mut World, x0: i32, x1: i32, z0: i32, z1: i32, hollow: bool, doorway: Option<(i32, i32)>) {
    for x in x0..=x1 {
        for z in z0..=z1 {
            for y in 61..=65 {
                let wall = x == x0 || x == x1 || z == z0 || z == z1 || y == 65;
                if !hollow || wall {
                    put(w, x, y, z, 5, 0);
                }
            }
        }
    }
    if let Some((dx, dz)) = doorway {
        for y in 61..=62 {
            put(w, dx, y, dz, 0, 0);
        }
    }
}

fn rows(hanging: bool) -> String {
    let mut w = flat(cfg0());
    if hanging {
        put(&mut w, 0, 63, 0, mc_backports::ids::BELL as i32, 1);
        put(&mut w, 0, 64, 0, 1, 0);
        put(&mut w, 0, 62, 0, 85, 0);
    } else {
        bell(&mut w);
    }
    house(&mut w, -15, -11, 2, 8, false, None);
    house(&mut w, -8, -4, 2, 8, true, Some((-6, 2)));
    house(&mut w, -1, 4, 2, 8, false, None);
    house(&mut w, 7, 12, 2, 8, false, None);
    house(&mut w, -14, -10, -8, -2, false, None);
    house(&mut w, -7, -3, -8, -2, false, None);
    house(&mut w, 0, 5, -8, -2, false, None);
    house(&mut w, 8, 13, -8, -2, false, None);
    let ids: Vec<u64> = (0..20)
        .map(|i| {
            let id = villager(&mut w, -22.5 + (i % 30) as f64 * 1.5, 18.5, Prof::Unemployed);
            if hanging {
                if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
                    if let Some(v) = m.vil.vox.as_mut() {
                        std::sync::Arc::make_mut(v).bell = Some([0, 63, 0]);
                    }
                }
            }
            id
        })
        .collect();
    run(&mut w, 8800, 1700);
    let r: Vec<String> = ids
        .iter()
        .map(|id| {
            let a = at(&w, *id);
            format!("[{:.2},{:.2},{:.0}]", a.0, a.2, w.entity_map[id].base().yaw)
        })
        .collect();
    format!("[{}]", r.join(","))
}

#[test]
fn bellspread_probe_positions() {
    panic!("PROBE {{\"lane\":{},\"hang\":{}}}", rows(false), rows(true));
}
