//! VOX-UI (playtest 0.7.16, item 4): the workstation screen's view (`World::vox_station_view`): the store, the villager working there, each level's requirements
//! with the counts `vox_role` judges; nothing for a block that is no such station or with the overhaul off.

use super::super::walk_tests::{flat, put, spawn};
use super::*;
use crate::item::ItemStack;
use crate::vox_ext::station::req;
use crate::vox_ext::VoxVillager;

const JOB: [i32; 3] = [2, 61, 0];

fn rows(v: &crate::vox_ext::station::StationView, level: u8) -> Vec<(u8, i32, i32)> {
    v.reqs.iter().filter(|r| r.level == level).map(|r| (r.kind, r.have, r.want)).collect()
}

#[test]
fn vox_ui_a_composter_shows_its_store_its_farmer_and_each_levels_requirements() {
    let cfg = VoxConfig::default();
    let mut w = flat(cfg.clone());
    put(&mut w, JOB[0], JOB[1], JOB[2], i32::from(Prof::Farmer.workstation().unwrap()), 0);
    for x in 4..=8 {
        for z in -1..=1 {
            put(&mut w, x, 60, z, 60, 7);
        }
    }
    w.vox.as_mut().unwrap().store_put(JOB, Prof::Farmer.id(), &ItemStack::new(296, 20, 0));
    let v = w.vox_station_view(JOB).expect("a composter is a station");
    assert_eq!((v.prof, v.worker, v.store.clone()), (Prof::Farmer.id(), None, vec![(296, 0, 20)]));
    // the basic tier is level 2's, the advanced one level 4's: the same counts and targets `vox_role` judges
    let role = w.vox_role(&cfg, Prof::Farmer, JOB, 1);
    let l2 = rows(&v, 2);
    assert_eq!(l2[0], (req::FARMLAND, role.have, cfg.role_farmer_farmland));
    assert_eq!(l2[1].0, req::PLANTED);
    let l4 = rows(&v, 4);
    assert_eq!(l4.iter().map(|r| r.0).take(3).collect::<Vec<_>>(), vec![req::FARMLAND, req::CROP_KINDS, req::CHEST]);
    assert_eq!(l2.iter().take(2).all(|r| r.1 >= r.2), role.basic, "the rows say what vox_role says");
    // the XP thresholds (XP levelling) and the Master's happiness
    let xp = super::super::rules::xp_mode(&cfg, Prof::Farmer);
    for level in 2..=5u8 {
        let has_xp = rows(&v, level).iter().any(|r| r.0 == req::XP && r.2 == crate::vox_ext::work::level_xp(&cfg, i32::from(level)));
        assert_eq!(has_xp, xp, "level {level}");
    }
    assert!(rows(&v, 5).iter().any(|r| r.0 == req::HAPPINESS && r.2 == cfg.levels_happiness_l5));
    assert!(rows(&v, 3).iter().all(|r| r.0 == req::XP), "level 3 asks nothing of the station");
    // a farmer that works here
    let mut f = VoxVillager::fresh(0);
    f.prof = Prof::Farmer;
    f.job = Some(JOB);
    f.level = 2;
    f.xp = 34;
    spawn(&mut w, 0.5, 0.5, f);
    let v = w.vox_station_view(JOB).unwrap();
    assert_eq!(v.worker, Some((2, 34)));
    if xp {
        assert!(rows(&v, 3).contains(&(req::XP, 34, crate::vox_ext::work::level_xp(&cfg, 3))));
    }
    // no station, an empty cell, the overhaul off: nothing
    assert!(w.vox_station_view([0, 60, 0]).is_none(), "stone");
    assert!(w.vox_station_view([0, 200, 0]).is_none(), "air");
    w.vox = None;
    assert!(w.vox_station_view(JOB).is_none());
}

#[test]
fn vox_ui_a_guard_post_asks_for_morale_and_a_barracks_bed() {
    let cfg = VoxConfig::default();
    let mut w = flat(cfg.clone());
    put(&mut w, JOB[0], JOB[1], JOB[2], i32::from(Prof::Guard.workstation().unwrap()), 0);
    let v = w.vox_station_view(JOB).unwrap();
    assert_eq!(v.prof, Prof::Guard.id());
    assert!(rows(&v, 2).contains(&(req::MORALE, 0, cfg.role_guard_morale)));
    assert!(rows(&v, 4).contains(&(req::MORALE, 0, cfg.role_guard_morale_adv)) && rows(&v, 4).contains(&(req::BARRACKS, 0, 1)));
    // stations with a use of their own (the barrel) show no screen
    put(&mut w, 5, 61, 5, i32::from(Prof::Fisherman.workstation().unwrap()), 0);
    assert!(w.vox_station_view([5, 61, 5]).is_none());
}
