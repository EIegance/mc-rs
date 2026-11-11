//! DMD-AI (`docs/extensions/dmd-ai-refresh/PLAN.md`), the pursuit: a mob that cannot reach a player of a scaled level (from level 0) walks to the
//! approach point beside them and waits there facing them (no wandering, no teleport of its own), searches on a cadence instead of every tick, resumes
//! the chase when the way opens, and keeps a target it lost sight of for `ai.memory-ticks`. The extension off, or `ai.enabled=false`, is vanilla.
use super::*;
use crate::chunk::Chunk;
use crate::dmd_ext::{DmdConfig, DmdWorld};
use crate::entity::{Entity, MobKind};
use std::sync::Arc;

const FLOOR: i32 = 60;

/// A stone floor over -40..60 at y 60 and a stone roof 12 up (no sun), a low tunnel along +x from x 4 (2 blocks of air under a roof at floor + 3,
/// walled at z -2 and 2): too low for an enderman, enough for a zombie.
fn scene(dmd: Option<DmdConfig>) -> World {
    let mut w = World::new(true);
    w.difficulty = 2;
    w.mob_griefing = false;
    if let Some(cfg) = dmd {
        w.dmd = Some(Box::new(DmdWorld::new(Arc::new(cfg), 1)));
    }
    for cx in -5..=5 {
        for cz in -5..=5 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    for x in -40..60 {
        for z in -40..60 {
            w.set_block_with_metadata(x, FLOOR, z, 1, 0, 2);
            w.set_block_with_metadata(x, FLOOR + 12, z, 1, 0, 2);
        }
    }
    for x in 4..60 {
        for z in -2..=2 {
            w.set_block_with_metadata(x, FLOOR + 3, z, 1, 0, 2);
        }
        for y in FLOOR + 1..FLOOR + 3 {
            w.set_block_with_metadata(x, y, -2, 1, 0, 2);
            w.set_block_with_metadata(x, y, 2, 1, 0, 2);
        }
    }
    w
}

/// The config with every other ability off: only the pursuit differs from vanilla.
fn only_ai(ai: bool) -> DmdConfig {
    DmdConfig {
        ai_enabled: ai,
        speed_enabled: false,
        damage_enabled: false,
        detection_enabled: false,
        tracking_enabled: false,
        parkour_enabled: false,
        lunge_enabled: false,
        aim_enabled: false,
        arrow_speed_enabled: false,
        burst_enabled: false,
        blast_enabled: false,
        ..DmdConfig::default()
    }
}

fn add_player(w: &mut World, x: f64, y: f64, level: i32) -> u64 {
    let mut p = w.new_server_player("steve", (0, y as i32, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, x, y, 0.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    p.xp_level = level;
    let pid = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(pid);
    w.players.push((x, y, 0.5));
    pid
}

fn move_player(w: &mut World, pid: u64, x: f64) {
    let Some(Entity::Player(p)) = w.entity_map.get_mut(&pid) else { panic!("the player") };
    p.base.x = x;
    w.players[0].0 = x;
}

fn add_mob(w: &mut World, kind: MobKind, x: f64, target: Option<u64>) -> u64 {
    let y = (FLOOR + 1) as f64;
    let mut m = w.new_animal(kind, x, y, 0.5);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, y, 0.5, 270.0, 0.0);
    m.base.on_ground = true;
    if kind == MobKind::Enderman {
        m.mob.walk_target = target;
        m.living.set_ender_angry(target.is_some());
    }
    w.add_entity_id(Entity::PathMob(m)).expect("the chunk is loaded")
}

/// (x, z, yaw, the target of the AI that kind uses)
fn state(w: &World, id: u64) -> (f64, f64, f32, Option<u64>) {
    let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!("the mob is gone") };
    (m.base.x, m.base.z, m.base.yaw, if m.kind == MobKind::Enderman { m.mob.walk_target } else { m.mob.attack_target })
}

/// The yaw that faces (`tx`, `tz`) from (`x`, `z`), and the signed difference to `yaw` in -180..180.
fn facing_error(yaw: f32, x: f64, z: f64, tx: f64, tz: f64) -> f32 {
    let want = ((tz - z).atan2(tx - x).to_degrees() - 90.0) as f32;
    let d = (yaw - want).rem_euclid(360.0);
    if d > 180.0 {
        d - 360.0
    } else {
        d
    }
}

fn tick(w: &mut World, n: usize) {
    for _ in 0..n {
        w.tick_entities();
    }
}

fn ai_searches(w: &World) -> u64 {
    w.dmd.as_deref().map_or(0, |d| d.ai_searches)
}

/// The user's playtest case: the player (level 0) stands 3.5 blocks inside a low tunnel, the angry enderman is 5 blocks outside it.
#[test]
fn an_enderman_goes_to_the_opening_and_waits_facing_the_player_without_wandering_or_teleporting() {
    let mut w = scene(Some(DmdConfig::default()));
    let pid = add_player(&mut w, 7.5, (FLOOR + 1) as f64, 0);
    let eid = add_mob(&mut w, MobKind::Enderman, -1.5, Some(pid));
    tick(&mut w, 150);
    let (x0, z0, ..) = state(&w, eid);
    assert!((2.5..4.6).contains(&x0) && (z0 - 0.5).abs() < 1.0, "it stands at the mouth of the tunnel, got ({x0:.2}, {z0:.2})");
    let searches0 = ai_searches(&w);
    let (mut teleports, mut drift, mut worst_facing, mut lost) = (0, 0.0f64, 0.0f32, 0);
    let mut last = (x0, z0);
    for _ in 0..450 {
        w.tick_entities();
        let (x, z, yaw, target) = state(&w, eid);
        teleports += ((x - last.0).hypot(z - last.1) > 2.0) as i32;
        drift = drift.max((x - x0).hypot(z - z0));
        worst_facing = worst_facing.max(facing_error(yaw, x, z, 7.5, 0.5).abs());
        lost += target.is_none() as i32;
        last = (x, z);
    }
    let searches = ai_searches(&w) - searches0;
    eprintln!("hold: drift {drift:.2} facing {worst_facing:.1} teleports {teleports} lost {lost} searches {searches}");
    assert_eq!((teleports, lost), (0, 0), "no teleport, and it keeps the target");
    assert!(drift < 0.6, "it waits: drift {drift:.2}");
    assert!(worst_facing < 20.0, "it faces the player: {worst_facing:.1} degrees off");
    assert!(searches <= 8, "it does not search every tick: {searches} searches in 450 ticks");
}

/// A ramp up to the tunnel's roof (steps of one block along x 5, z 5 to 3): its top is the node nearest the player in 3D, 3 blocks above them.
fn add_ramp(w: &mut World) {
    for (z, top) in [(5, FLOOR + 1), (4, FLOOR + 2), (3, FLOOR + 3)] {
        for y in FLOOR + 1..=top {
            w.set_block_with_metadata(5, y, z, 1, 0, 2);
        }
    }
}

fn mob_y(w: &World, id: u64) -> f64 {
    let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!("the mob is gone") };
    m.base.y
}

fn head_yaw(w: &World, id: u64) -> f32 {
    let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!("the mob is gone") };
    m.living.head_yaw
}

/// Vanilla goes to the node nearest in 3D: up the ramp onto the roof, above the player and out of their reach. With the extension the enderman
/// waits at the mouth of the tunnel, which sees the player.
#[test]
fn the_enderman_waits_at_the_mouth_not_on_the_roof() {
    for dmd in [false, true] {
        let mut w = scene(dmd.then(DmdConfig::default));
        add_ramp(&mut w);
        let pid = add_player(&mut w, 7.5, (FLOOR + 1) as f64, 0);
        let eid = add_mob(&mut w, MobKind::Enderman, -1.5, Some(pid));
        tick(&mut w, 250);
        let (x, z, ..) = state(&w, eid);
        let y = mob_y(&w, eid);
        eprintln!("ramp dmd {dmd}: ({x:.2}, {y:.2}, {z:.2})");
        if dmd {
            assert!(y < FLOOR as f64 + 2.0 && (2.5..4.6).contains(&x) && (z - 0.5).abs() < 1.0, "the mouth: ({x:.2}, {y:.2}, {z:.2})");
        } else {
            assert!(y > FLOOR as f64 + 3.0, "vanilla: on the roof, got ({x:.2}, {y:.2}, {z:.2})");
        }
    }
}

#[test]
fn the_chase_resumes_when_the_player_steps_out() {
    let mut w = scene(Some(DmdConfig::default()));
    let pid = add_player(&mut w, 7.5, (FLOOR + 1) as f64, 0);
    let eid = add_mob(&mut w, MobKind::Enderman, -1.5, Some(pid));
    tick(&mut w, 150);
    move_player(&mut w, pid, -12.5);
    let mut best = f64::MAX;
    for _ in 0..150 {
        w.tick_entities();
        let (x, ..) = state(&w, eid);
        best = best.min((x + 12.5).abs());
    }
    assert!(best < 3.5, "it follows the player out of the tunnel, closest {best:.2}");
}

/// A zombie fits the tunnel: it walks in to the player.
#[test]
fn a_zombie_that_can_reach_the_player_still_does() {
    let mut w = scene(Some(DmdConfig::default()));
    add_player(&mut w, 12.5, (FLOOR + 1) as f64, 0);
    let zid = add_mob(&mut w, MobKind::Zombie, 0.5, None);
    tick(&mut w, 400);
    let (x, ..) = state(&w, zid);
    assert!(x > 10.0, "the zombie went through the tunnel to the player, x {x:.2}");
}

/// The player on a 3-high pillar: no way up. The zombie waits at its foot, facing the player, and searches on its cadence.
#[test]
fn a_zombie_waits_under_the_pillar_facing_the_player() {
    let mut w = scene(Some(DmdConfig::default()));
    for y in FLOOR + 1..FLOOR + 4 {
        w.set_block_with_metadata(-12, y, 0, 1, 0, 2);
    }
    let pid = add_player(&mut w, -11.5, (FLOOR + 4) as f64, 0);
    let zid = add_mob(&mut w, MobKind::Zombie, -2.5, None);
    tick(&mut w, 150);
    let searches0 = ai_searches(&w);
    let mut worst = 0.0f32;
    let mut far = 0.0f64;
    for _ in 0..450 {
        w.tick_entities();
        let (x, z, yaw, target) = state(&w, zid);
        assert_eq!(target, Some(pid), "the zombie keeps the target");
        far = far.max((x + 11.5).hypot(z - 0.5));
        let _ = yaw;
        worst = worst.max(facing_error(head_yaw(&w, zid), x, z, -11.5, 0.5).abs());
    }
    let searches = ai_searches(&w) - searches0;
    eprintln!("pillar: farthest {far:.2} facing {worst:.1} searches {searches}");
    assert!(far < 4.0, "the zombie stays at the pillar: {far:.2} blocks away at most");
    assert!(worst < 45.0, "it faces the player: {worst:.1} degrees off");
    assert!(searches <= 25, "{searches} searches in 450 ticks");
}

/// A zombie that loses sight of its target keeps it `ai.memory-ticks` (100) instead of 60 unseen ticks.
#[test]
fn a_zombie_keeps_a_target_it_lost_sight_of_longer() {
    for (cfg, min_lost, max_lost) in [(None, 55, 75), (Some(DmdConfig::default()), 95, 120)] {
        let mut w = scene(cfg);
        let pid = add_player(&mut w, 20.5, (FLOOR + 1) as f64, 0);
        // (the player is far enough for the mob never to reach the wall's far side)
        let zid = add_mob(&mut w, MobKind::Zombie, -10.5, None);
        let mut got = None;
        for t in 0..60 {
            w.tick_entities();
            if state(&w, zid).3 == Some(pid) {
                got = Some(t);
                break;
            }
        }
        assert!(got.is_some(), "the zombie takes the player as its target");
        for x in -4..-2 {
            for z in -30..30 {
                for y in FLOOR + 1..FLOOR + 12 {
                    w.set_block_with_metadata(x, y, z, 1, 0, 2);
                }
            }
        }
        let mut lost_after = None;
        for t in 0..300 {
            w.tick_entities();
            if state(&w, zid).3.is_none() {
                lost_after = Some(t);
                break;
            }
        }
        let t = lost_after.expect("the target is dropped in the end");
        assert!((min_lost..=max_lost).contains(&t), "dmd {}: target dropped after {t} ticks", w.dmd.is_some());
    }
}

/// `ai.enabled=false` (and every other ability off) is vanilla, bit for bit.
#[test]
fn the_extension_with_the_pursuit_off_is_vanilla() {
    let run = |cfg: Option<DmdConfig>, kind: MobKind| {
        let mut w = scene(cfg);
        let pid = add_player(&mut w, 7.5, (FLOOR + 1) as f64, 0);
        let id = add_mob(&mut w, kind, -1.5, Some(pid));
        let mut trace = Vec::new();
        for _ in 0..300 {
            w.tick_entities();
            let (x, z, yaw, _) = state(&w, id);
            trace.push((x.to_bits(), z.to_bits(), yaw.to_bits()));
        }
        trace
    };
    for kind in [MobKind::Enderman, MobKind::Zombie] {
        assert_eq!(run(None, kind), run(Some(only_ai(false)), kind), "{kind:?}");
    }
    assert_ne!(run(None, MobKind::Enderman), run(Some(only_ai(true)), MobKind::Enderman), "the pursuit does change the enderman");
}

/// The pursuit unlocks at `ai.unlock-level`: below it the mob is vanilla.
#[test]
fn a_player_below_the_unlock_level_gets_vanilla_pursuit() {
    let cfg = DmdConfig { ai_unlock_level: 10, ..only_ai(true) };
    let trace = |level: i32, cfg: Option<DmdConfig>| {
        let mut w = scene(cfg);
        let pid = add_player(&mut w, 7.5, (FLOOR + 1) as f64, level);
        let id = add_mob(&mut w, MobKind::Enderman, -1.5, Some(pid));
        let mut t = Vec::new();
        for _ in 0..200 {
            w.tick_entities();
            let (x, z, ..) = state(&w, id);
            t.push((x.to_bits(), z.to_bits()));
        }
        t
    };
    assert_eq!(trace(9, Some(cfg.clone())), trace(9, None), "level 9: vanilla");
    assert_ne!(trace(10, Some(cfg)), trace(10, None), "level 10: the pursuit");
}

#[test]
fn the_pursuit_keys_parse_and_reject_bad_values() {
    let c = DmdConfig::parse("ai.enabled=false\nai.unlock-level=7\nai.node-budget-factor=0\nai.approach-sight-checks=3\nai.hold-repath-ticks=40\nai.memory-ticks=200\n").unwrap();
    assert!(!c.ai_enabled);
    assert_eq!((c.ai_unlock_level, c.ai_node_budget_factor, c.ai_approach_sight_checks, c.ai_hold_repath_ticks, c.ai_memory_ticks), (7, 0, 3, 40, 200));
    for bad in ["ai.memory-ticks=59", "ai.approach-sight-checks=65", "ai.node-budget-factor=-1", "ai.hold-repath-ticks=0", "ai.enabled=maybe"] {
        assert!(DmdConfig::parse(bad).is_err(), "{bad}");
    }
}
