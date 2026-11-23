//! VOX-LIFE-2 (playtest 0717 item 18) tests: the meeting area grows with the crowd, and in a big village nobody targets, looks at or stands in the bell.

use super::super::schedule::PHASE_CHEST;
use super::super::walk_tests::{at, flat, put, run, spawn, with_bed};
use super::*;
use crate::block_entity::BlockEntity;
use crate::entity::Goal;
use crate::vox_ext::work::{in_plaza_range, plaza_keep_out};
use mc_backports::ids;

pub(super) fn cfg0() -> VoxConfig {
    VoxConfig { schedule_offset: 0, beats_friend_chance: 0, ..Default::default() }
}

pub(super) fn bell(w: &mut World) {
    put(w, 0, 61, 0, ids::BELL as i32, 1);
    put(w, 0, 62, 0, 1, 0);
}

/// (the test world gives every villager the same uuid: each one gets its own, as the game does)
pub(super) fn villager(w: &mut World, x: f64, z: f64, prof: Prof) -> u64 {
    let mut v = with_bed(24, 10);
    v.bell = Some([0, 61, 0]);
    v.prof = prof;
    let id = spawn(w, x, z, v);
    let n = (x * 31.0 + z * 17.0) as i64;
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.base.uuid = (n.wrapping_mul(0x9E37_79B9) ^ 0x5151, n.wrapping_mul(0x85EB_CA6B) ^ (0x7777 + id as i64));
    }
    id
}

fn player(w: &mut World) {
    let mut p = w.new_server_player("plaza", (0, 60, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 0.5, 61.0, 14.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    p.living.max_health = 1000.0;
    p.living.health = 1000.0;
    let id = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(id);
    w.players.push((0.5, 61.0, 14.5));
}

pub(super) fn phase(w: &World, id: u64) -> u8 {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.goals.goals.iter().find_map(|(_, g)| if let Goal::VoxSchedule { phase, .. } = g { Some(*phase) } else { None }).unwrap_or(0),
        _ => 0,
    }
}

type Cell3 = (i32, i32, i32);

fn goal_cells(w: &World, id: u64) -> Option<(Cell3, Cell3)> {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.goals.goals.iter().find_map(|(_, g)| if let Goal::VoxSchedule { target, goto, phase, .. } = g { (*phase != 0).then_some((*target, *goto)) } else { None }),
        _ => None,
    }
}

pub(super) fn chest_with_bread(w: &mut World, c: [i32; 3]) {
    put(w, c[0], c[1], c[2], 54, 0);
    if let Some(BlockEntity::Chest(ch)) = w.get_block_entity(c[0], c[1], c[2]) {
        for s in 0..27 {
            ch.inventory[s] = Some(ItemStack::new(297, 32, 0));
        }
    }
}

/// A village of `n` adults on two rows south of the bell (the bell beside a bread chest), as the game's gather and meal run it at dusk. Every tenth tick from `from` to `to`
/// it counts what the playtest saw in a big village: a goal that targets a cell within 4 blocks of the bell, a villager that looks at the bell, a villager that stands
/// idle for 80 ticks within 3 blocks of it (the chest walk of a hungry villager is the bell chest's, not the bell's). Returns the world, the ids and the counts.
pub(super) fn big_village(n: usize, from: i64, to: i64) -> (World, Vec<u64>, std::collections::BTreeMap<String, u32>) {
    let mut w = flat(VoxConfig { hours_late_start: 2000, moon_full_watch: false, ..cfg0() });
    bell(&mut w);
    chest_with_bread(&mut w, [3, 61, 1]);
    let ids: Vec<u64> = (0..n).map(|i| villager(&mut w, -22.5 + (i % 30) as f64 * 1.5, 18.5 + (i / 30) as f64 * 2.0, if i % 5 == 4 { Prof::Nitwit } else { Prof::Unemployed })).collect();
    player(&mut w);
    let mut report = std::collections::BTreeMap::<String, u32>::new();
    let mut prev = std::collections::HashMap::<u64, (f64, f64, u32)>::new();
    for t in from..to {
        run(&mut w, t, 1);
        if t % 10 != 0 {
            continue;
        }
        for id in &ids {
            let ph = phase(&w, *id);
            let Entity::PathMob(m) = &w.entity_map[id] else { continue };
            let (px, pz) = (m.base.x, m.base.z);
            let mut tag = |what: &str| *report.entry(format!("{what} in phase {ph}")).or_default() += 1;
            if let Some((target, goto)) = goal_cells(&w, *id) {
                if ph != PHASE_CHEST && ((target.0.pow(2) + target.2.pow(2)) < 16 || (goto.0.pow(2) + goto.2.pow(2)) < 16) {
                    tag("goal at the bell");
                }
            }
            if m.look.active && (m.look.x - 0.5).hypot(m.look.z - 0.5) < 2.5 && (m.look.y - 61.5).abs() < 2.5 {
                tag("looks at the bell");
            }
            // (idle: on the same spot for 80 ticks; a villager that walks across the area past the bell, or waits for a repath, is no crowd at it)
            let (qx, qz, streak) = prev.get(id).copied().unwrap_or((px, pz, 0));
            let streak = if (px - qx).hypot(pz - qz) < 0.2 && (px - 0.5).hypot(pz - 0.5) < 3.0 { streak + 1 } else { 0 };
            prev.insert(*id, (px, pz, streak));
            if streak >= 8 && ph != PHASE_CHEST {
                tag(&format!("idles at the bell at ({px:.1},{pz:.1}) goal {:?} t{t}", goal_cells(&w, *id)));
            }
        }
    }
    (w, ids, report)
}

#[test]
fn voxlife2_the_area_scales_with_the_crowd_and_a_small_village_keeps_the_settings() {
    let cfg = VoxConfig::default();
    let (r12, c12, s12, g12) = plaza_scale(&cfg, 12);
    assert_eq!((r12, c12, s12, g12), (cfg.plaza_radius, cfg.plaza_max_cells, cfg.plaza_max_spots, cfg.plaza_spot_spacing), "12 villagers: the settings");
    let mut last = (0, 0, 0);
    for n in [12, 24, 40, 60, 80, 200] {
        let (r, c, s, _) = plaza_scale(&cfg, n);
        assert!(r >= last.0 && c >= last.1 && s >= last.2 && r <= 32 && c <= 4096, "{n}: {r} {c} {s}");
        last = (r, c, s);
    }
    let (r60, _, s60, g60) = plaza_scale(&cfg, 60);
    assert!(r60 >= 15 && s60 >= 40 && g60 >= 4, "{r60} {s60} {g60}");
}

#[test]
fn voxlife2_sixty_villagers_get_a_wide_area_with_a_spot_for_every_group() {
    let mut w = flat(cfg0());
    bell(&mut w);
    for i in 0..60 {
        villager(&mut w, -22.5 + (i % 30) as f64 * 1.5, 18.5 + (i / 30) as f64 * 2.0, Prof::Unemployed);
    }
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    w.plaza_ensure(&cfg, [0, 61, 0], 0);
    let p = w.vox.as_ref().unwrap().rt.plazas.values().next().expect("an area");
    assert!(p.radius >= 15, "{}", p.radius);
    assert_eq!(p.members.len(), 20, "60 gatherers: 20 groups of about 3");
    assert!(p.spots.len() >= 20 && p.round == 20, "a spot for every group in a round: {} {}", p.spots.len(), p.round);
    // the spots reach across the wide area, none beside the bell, none closer than 4 blocks to another
    let far = p.spots.iter().map(|s| (d2xz(*s, [0, 61, 0]) as f64).sqrt()).fold(0.0, f64::max);
    assert!(far >= 12.0, "the farthest spot is {far:.1} blocks from the bell");
    assert!(p.spots.iter().all(|s| d2xz(*s, [0, 61, 0]) >= 16 && d2xz(*s, [0, 61, 0]) <= i64::from(p.radius) * i64::from(p.radius)));
    for (i, a) in p.spots.iter().enumerate() {
        for b in &p.spots[..i] {
            assert!(d2xz(*a, *b) >= 16, "{a:?} {b:?}");
        }
    }
    // the first round's 20 spots: the groups stand all over the area
    let mean = p.spots.iter().take(20).map(|s| (d2xz(*s, [0, 61, 0]) as f64).sqrt()).sum::<f64>() / 20.0;
    assert!(mean >= 8.0, "mean {mean:.1}");
    // the Social flag counts the whole wide area, not only the old radius
    assert!(in_plaza_radius(&cfg, p.radius, (0, 61, 0), (13, 61, 0)) && !in_plaza_range(&cfg, (0, 61, 0), (13, 61, 0)));
}

#[test]
fn voxlife2_forty_sixty_and_eighty_villagers_gather_and_eat_without_anyone_at_the_bell() {
    for n in [40, 60, 80] {
        let (w, ids, report) = big_village(n, 9300, 11800);
        assert!(report.is_empty(), "{n} villagers: {report:?}");
        // the groups stand all over the (wider) area, not in a ring round the bell: the last sample is the meal
        let ds: Vec<f64> = ids.iter().map(|id| { let a = at(&w, *id); (a.0 - 0.5).hypot(a.2 - 0.5) }).collect();
        let mean = ds.iter().sum::<f64>() / ds.len() as f64;
        assert!(mean >= 6.0, "{n} villagers: mean {mean:.1} blocks from the bell");
        let plaza = w.vox.as_ref().unwrap().rt.plazas.values().next().expect("an area");
        assert!(plaza.radius >= 10 + (n as i32 - 40) / 8, "{n}: radius {}", plaza.radius);
    }
}

#[test]
fn voxlife2_a_small_village_keeps_the_old_keep_out_and_a_crowd_gets_a_wider_one() {
    let cfg = VoxConfig::default();
    assert_eq!(plaza_keep_out(&cfg, cfg.plaza_radius), 2);
    assert_eq!((plaza_keep_out(&cfg, 12), plaza_keep_out(&cfg, 16), plaza_keep_out(&cfg, 30)), (4, 5, 6));
}
