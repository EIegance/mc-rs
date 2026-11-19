//! DEEP-HUNT (`world/deep_hunt.rs`): hostile mobs below y 0 hunt the players in the Deep, through walls (a path round them, never a noclip) and through
//! light; `dormant-mobs` never sleeps them; with the row off, in a world without a Deep or above it, nothing changes.
use super::dormant::MobPerf;
use super::*;
use crate::chunk::Chunk;
use crate::entity::{Entity, MobKind};

const FLOOR: i32 = -61;

/// A deep world with a stone floor at `floor` and a roof 6 above it over -40..60 (no sky: nothing burns), chunks -5..=5 loaded. At vanilla height
/// (`deep` false) the scene sits at `floor` 43. A wall across x 14..=15 (3 high) with a gap at z 10..=11, so the way round is 40 blocks long and
/// the two sides cannot see each other.
fn room(deep: bool, floor: i32, rules: DeepRules) -> World {
    let mut w = World::new(true);
    if deep {
        w.set_bounds(mc_worldgen_config::WorldBounds::TALL);
    }
    w.set_deep_rules(rules);
    w.difficulty = 2;
    for cx in -5..=5 {
        for cz in -5..=5 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    for x in -40..60 {
        for z in -40..60 {
            w.set_block_with_metadata(x, floor, z, 1, 0, 2);
            w.set_block_with_metadata(x, floor + 6, z, 1, 0, 2);
        }
    }
    for z in -40..60 {
        if !(10..=11).contains(&z) {
            for y in floor + 1..floor + 5 {
                w.set_block_with_metadata(14, y, z, 1, 0, 2);
                w.set_block_with_metadata(15, y, z, 1, 0, 2);
            }
        }
    }
    w
}

fn add_player(w: &mut World, x: f64, y: f64, z: f64) -> u64 {
    let mut p = w.new_server_player("deep", (0, y as i32, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, x, y, z, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    let pid = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(pid);
    w.players.push((x, y, z));
    pid
}

fn add_mob(w: &mut World, kind: MobKind, x: f64, y: f64, z: f64) -> u64 {
    let mut m = w.new_animal(kind, x, y, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
    m.base.on_ground = true;
    w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the chunk is loaded")
}

fn dist(w: &World, a: u64, b: u64) -> Option<f64> {
    let (a, b) = (w.entity_map.get(&a)?.base(), w.entity_map.get(&b)?.base());
    Some(((a.x - b.x).powi(2) + (a.z - b.z).powi(2)).sqrt())
}

/// The least horizontal distance between the mob and the player over `ticks` ticks (the mob may leave the world: a creeper blows up).
fn closest(w: &mut World, mob: u64, player: u64, ticks: usize) -> f64 {
    let mut best = f64::MAX;
    for _ in 0..ticks {
        w.tick_entities();
        let Some(d) = dist(w, mob, player) else { break };
        best = best.min(d);
    }
    best
}

fn deep_scene(rules: DeepRules, kind: MobKind, player_x: f64) -> (World, u64, u64) {
    let mut w = room(true, FLOOR, rules);
    let feet = (FLOOR + 1) as f64;
    let pid = add_player(&mut w, player_x, feet, 2.5);
    let mid = add_mob(&mut w, kind, 2.5, feet, 2.5);
    (w, pid, mid)
}

#[test]
fn a_zombie_28_blocks_away_behind_a_wall_reaches_the_player() {
    let (mut w, pid, mid) = deep_scene(DeepRules::ON, MobKind::Zombie, 30.5);
    // (no line of sight: the wall is between them)
    let d = closest(&mut w, mid, pid, 900);
    assert!(d < 2.5, "the hunting zombie gets round the wall to the player (closest {d:.2})");
}

#[test]
fn with_the_row_off_the_same_zombie_never_comes() {
    let (mut w, pid, mid) = deep_scene(DeepRules::OFF, MobKind::Zombie, 30.5);
    let d = closest(&mut w, mid, pid, 900);
    assert!(d > 8.0, "vanilla: a zombie that cannot see the player does not hunt (closest {d:.2})");
}

#[test]
fn the_hunt_does_not_pass_through_the_wall() {
    // the same room with the gap shut: the zombie hunts, finds no way and stays on its side (a path round the wall, not a noclip)
    let (mut w, pid, mid) = deep_scene(DeepRules::ON, MobKind::Zombie, 30.5);
    for z in 10..=11 {
        for y in FLOOR + 1..FLOOR + 5 {
            w.set_block_with_metadata(14, y, z, 1, 0, 3);
            w.set_block_with_metadata(15, y, z, 1, 0, 3);
        }
    }
    let mut max_x = f64::MIN;
    for _ in 0..600 {
        w.tick_entities();
        max_x = max_x.max(w.entity_map[&mid].base().x);
    }
    assert!(max_x < 14.0, "the zombie never got past the wall (x {max_x:.2})");
    let d = dist(&w, mid, pid).unwrap();
    assert!(d > 10.0);
}

#[test]
fn a_skeleton_and_a_creeper_hunt_too() {
    let (mut w, pid, mid) = deep_scene(DeepRules::ON, MobKind::Skeleton, 30.5);
    let d = closest(&mut w, mid, pid, 900);
    assert!(d < 15.3, "a skeleton comes within its range once past the wall (closest {d:.2})");
    let (mut w, pid, mid) = deep_scene(DeepRules::ON, MobKind::Creeper, 30.5);
    let d = closest(&mut w, mid, pid, 900);
    assert!(d < 4.0, "a creeper reaches the player (closest {d:.2})");
}

/// Light in every section of the Deep room (block light 15).
fn light_up(w: &mut World) {
    for cx in -5..=5 {
        for cz in -5..=5 {
            let c = w.chunks.get_mut(&(cx, cz)).expect("loaded");
            for sy in -8..0 {
                if let Some(s) = c.section_at_light_mut(sy << 4) {
                    s.block_light.fill(0xFF);
                }
            }
        }
    }
}

#[test]
fn a_lit_area_does_not_stop_a_spider_or_a_zombie() {
    // a zombie behind the wall, the room lit
    let (mut w, pid, mid) = deep_scene(DeepRules::ON, MobKind::Zombie, 30.5);
    light_up(&mut w);
    let e = w.entity_map[&mid].base().clone();
    assert!(w.entity_brightness(&e) > 0.5, "the room is lit");
    let d = closest(&mut w, mid, pid, 900);
    assert!(d < 3.5, "a lit room does not make the Deep safe from a zombie (closest {d:.2})");
    // a spider needs the dark to look for a player and gives up in the light: in the open room (wall taken out) 24 blocks from the player it comes
    // when the hunt is on, and stays put in vanilla
    for (rules, comes) in [(DeepRules::ON, true), (DeepRules::OFF, false)] {
        let (mut w, pid, mid) = deep_scene(rules, MobKind::Spider, 26.5);
        for z in -40..60 {
            for y in FLOOR + 1..FLOOR + 5 {
                w.set_block_with_metadata(14, y, z, 0, 0, 2);
                w.set_block_with_metadata(15, y, z, 0, 0, 2);
            }
        }
        light_up(&mut w);
        let e = w.entity_map[&mid].base().clone();
        assert!(w.entity_brightness(&e) > 0.5, "the room is lit");
        let d = closest(&mut w, mid, pid, 600);
        if comes {
            assert!(d < 3.5, "a lit room does not make the Deep safe from a spider (closest {d:.2})");
        } else {
            assert!(d > 8.0, "vanilla spider in the light (closest {d:.2})");
        }
    }
}

#[test]
fn a_target_beyond_32_blocks_is_not_hunted_and_a_player_above_the_deep_is_not_either() {
    // 40 blocks away through the gap: out of the 32 block hunt range
    let (mut w, pid, mid) = deep_scene(DeepRules::ON, MobKind::Zombie, 42.5);
    let d = closest(&mut w, mid, pid, 300);
    assert!(d > 25.0, "out of range: no hunt (closest {d:.2})");
    // a player at y 10 (above the Deep) 28 blocks away: no hunt, whatever the mob's depth
    let mut w = room(true, FLOOR, DeepRules::ON);
    w.set_block_with_metadata(30, 9, 2, 1, 0, 2);
    let pid = add_player(&mut w, 30.5, 10.0, 2.5);
    let mid = add_mob(&mut w, MobKind::Zombie, 2.5, (FLOOR + 1) as f64, 2.5);
    let d = closest(&mut w, mid, pid, 300);
    assert!(d > 20.0, "a player above the Deep is not hunted (closest {d:.2})");
}

#[test]
fn a_creative_player_is_not_hunted() {
    let (mut w, pid, mid) = deep_scene(DeepRules::ON, MobKind::Zombie, 30.5);
    if let Some(Entity::Player(p)) = w.entity_map.get_mut(&pid) {
        p.abilities.invulnerable = true;
    }
    let d = closest(&mut w, mid, pid, 600);
    assert!(d > 8.0, "creative / spectator players are left alone (closest {d:.2})");
}

#[test]
fn the_hunt_repaths_on_a_cadence_not_every_tick() {
    // a zombie behind a sealed wall hunts but cannot get there: its searches are one per HUNT_REPLAN ticks (plus the first), memo hits included
    let (mut w, _pid, _mid) = deep_scene(DeepRules::ON, MobKind::Zombie, 30.5);
    for z in 10..=11 {
        for y in FLOOR + 1..FLOOR + 5 {
            w.set_block_with_metadata(14, y, z, 1, 0, 3);
            w.set_block_with_metadata(15, y, z, 1, 0, 3);
        }
    }
    for _ in 0..40 {
        w.tick_entities();
    }
    let s0 = w.path_memo.searches;
    for _ in 0..200 {
        w.tick_entities();
    }
    let n = w.path_memo.searches - s0;
    assert!(n <= 200 / super::deep_hunt::HUNT_REPLAN as u64 * 2 + 4, "{n} searches in 200 ticks");
}

// ---- DMD: dormant-mobs ----

/// A pen of 40 zombies in the Deep (interior x, z 0..=2, y -60..=-58, a slit at eye level in the west wall) and a player 14 blocks outside.
fn pen(rules: DeepRules) -> World {
    let mut w = World::new(true);
    w.set_bounds(mc_worldgen_config::WorldBounds::TALL);
    w.set_mob_perf(MobPerf::ON);
    w.set_deep_rules(rules);
    w.difficulty = 2;
    for cx in -5..=5 {
        for cz in -5..=5 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    for x in -40..40 {
        for z in -40..40 {
            w.set_block_with_metadata(x, FLOOR, z, 1, 0, 2);
            w.set_block_with_metadata(x, FLOOR + 8, z, 1, 0, 2);
        }
    }
    for x in -1..=3 {
        for z in -1..=3 {
            for y in FLOOR + 1..=FLOOR + 4 {
                let wall = x == -1 || x == 3 || z == -1 || z == 3;
                let slit = x == -1 && y == FLOOR + 2 && (0..=2).contains(&z);
                if y == FLOOR + 4 || (wall && !slit) {
                    w.set_block_with_metadata(x, y, z, 1, 0, 2);
                }
            }
        }
    }
    let feet = (FLOOR + 1) as f64;
    for i in 0..40usize {
        let x = 0.4 + (i % 3) as f64 * 0.9 + (i / 9) as f64 * 0.07;
        let z = 0.4 + ((i / 3) % 3) as f64 * 0.9 + (i / 9) as f64 * 0.05;
        add_mob(&mut w, MobKind::Zombie, x, feet, z);
    }
    add_player(&mut w, -14.0, feet, 1.5);
    w
}

fn asleep(w: &World) -> usize {
    w.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.mob.dorm.asleep)).count()
}

#[test]
fn dormant_mobs_never_sleep_a_deep_hunter() {
    // the control: with the hunt off the crammed zombies of the Deep pen go to sleep (the memo works in the Deep, so dormant mobs do too)
    let mut w = pen(DeepRules { hunt: false, no_portals: false });
    for _ in 0..500 {
        w.tick_entities();
    }
    assert!(asleep(&w) >= 3, "{} asleep, {:?}", asleep(&w), w.mob_perf_stats);
    // with the hunt on, none of them ever sleeps
    let mut w = pen(DeepRules::ON);
    for _ in 0..500 {
        w.tick_entities();
        assert_eq!(asleep(&w), 0);
    }
    assert_eq!(w.mob_perf_stats.sleeps + w.mob_perf_stats.sleeps_chasing, 0, "{:?}", w.mob_perf_stats);
    let targeted = w.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.mob.attack_target.is_some())).count();
    assert!(targeted > 30, "they all hold the player as their target ({targeted})");
}

// ---- vanilla ----

/// What a player can see of every mob, bit for bit.
fn digest(w: &World) -> Vec<u64> {
    let mut ids: Vec<u64> = w.entity_map.iter().filter(|(_, e)| matches!(e, Entity::PathMob(_))).map(|(id, _)| *id).collect();
    ids.sort_unstable();
    let mut v = Vec::new();
    for id in ids {
        let b = w.entity_map[&id].base();
        for f in [b.x, b.y, b.z, b.velocity_x, b.velocity_y, b.velocity_z] {
            v.push(f.to_bits());
        }
    }
    v
}

fn run_digests(deep: bool, floor: i32, rules: DeepRules, kinds: &[MobKind]) -> Vec<Vec<u64>> {
    let mut w = room(deep, floor, rules);
    let feet = (floor + 1) as f64;
    add_player(&mut w, 30.5, feet, 2.5);
    for (i, k) in kinds.iter().enumerate() {
        add_mob(&mut w, *k, 2.5 + i as f64 * 2.0, feet, 2.5);
    }
    (0..120)
        .map(|_| {
            w.tick_entities();
            digest(&w)
        })
        .collect()
}

#[test]
fn vanilla_height_and_the_surface_of_a_deep_world_are_unchanged_by_the_rule() {
    let kinds = [MobKind::Zombie, MobKind::Skeleton, MobKind::Creeper, MobKind::Spider];
    // vanilla bounds: the rule on is the rule off, tick for tick
    assert_eq!(run_digests(false, 43, DeepRules::ON, &kinds), run_digests(false, 43, DeepRules::OFF, &kinds));
    // a deep world, the mobs above y 0: the same
    assert_eq!(run_digests(true, 43, DeepRules::ON, &kinds), run_digests(true, 43, DeepRules::OFF, &kinds));
}

// ---- the cost: `cargo test --release -p mc-core --lib deep_hunt_bench -- --ignored --nocapture` (DEEP_N mobs, DEEP_TICKS ticks, DEEP_ROUNDS rounds) ----

/// CPU time of this thread in ns (Linux: the scheduler's own count; elsewhere wall time).
fn thread_ns() -> u64 {
    if let Some(v) = std::fs::read_to_string("/proc/thread-self/schedstat").ok().and_then(|s| s.split_whitespace().next()?.parse().ok()) {
        return v;
    }
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_nanos() as u64
}

/// `n` hunters (zombies, skeletons, creepers, spiders in turn) in the Deep room, the player 28 blocks away behind the wall (`gap`: the way round
/// through z 10..=11; else no way at all).
fn bench_world(rules: DeepRules, memo: bool, gap: bool, n: usize) -> (World, u64) {
    let mut w = room(true, FLOOR, rules);
    w.path_memo.enabled = memo;
    if !gap {
        for z in 10..=11 {
            for y in FLOOR + 1..FLOOR + 5 {
                w.set_block_with_metadata(14, y, z, 1, 0, 2);
                w.set_block_with_metadata(15, y, z, 1, 0, 2);
            }
        }
    }
    let feet = (FLOOR + 1) as f64;
    let pid = add_player(&mut w, 30.5, feet, 2.5);
    for i in 0..n {
        let (x, z) = (-4.0 + (i % 12) as f64, -6.0 + (i / 12) as f64 * 1.1);
        let kind = [MobKind::Zombie, MobKind::Skeleton, MobKind::Creeper, MobKind::Spider][i % 4];
        add_mob(&mut w, kind, x, feet, z);
    }
    (w, pid)
}

#[test]
fn deep_hunt_bench() {
    // (a plain test that does nothing unless DEEP_BENCH is set; then it prints the table and ends in a panic that carries it, so testpar shows it)
    let flag = std::env::var("DEEP_BENCH").is_ok();
    if !flag {
        return;
    }
    let mut table = String::new();
    let env = |k: &str, d: usize| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let (n, ticks, rounds) = (env("DEEP_N", 60), env("DEEP_TICKS", 400), env("DEEP_ROUNDS", 3));
    let configs: [(&str, DeepRules, bool); 3] = [("vanilla (row off)", DeepRules::OFF, true), ("hunt on, memo on", DeepRules::ON, true), ("hunt on, memo off", DeepRules::ON, false)];
    for (scene, gap) in [("way round", true), ("sealed", false)] {
        let mut sums = [0u64; 3];
        let mut notes = [String::new(), String::new(), String::new()];
        for _ in 0..rounds {
            for (ci, (_, rules, memo)) in configs.iter().enumerate() {
                let (mut w, pid) = bench_world(*rules, *memo, gap, n);
                // (the player is kept alive: the mobs keep their target)
                let heal = |w: &mut World| {
                    if let Some(Entity::Player(p)) = w.entity_map.get_mut(&pid) {
                        p.living.health = 20.0;
                    }
                };
                for _ in 0..100 {
                    heal(&mut w);
                    w.tick_entities();
                }
                let (s0, h0) = (w.path_memo.searches, w.path_memo.hits);
                let t0 = thread_ns();
                for _ in 0..ticks {
                    heal(&mut w);
                    w.tick_entities();
                }
                sums[ci] += thread_ns() - t0;
                let targeted = w.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.mob.attack_target.is_some())).count();
                notes[ci] = format!("{} searches, {} hits, {targeted} with a target", w.path_memo.searches - s0, w.path_memo.hits - h0);
            }
        }
        for (ci, (name, ..)) in configs.iter().enumerate() {
            let line = format!("{scene:10} {name:20} {:8.1} us/tick   ({})", sums[ci] as f64 / 1e3 / (ticks * rounds) as f64, notes[ci]);
            println!("{line}");
            table += &format!("{line}\n");
        }
    }
    if flag {
        panic!("BENCH RESULT ({n} mobs, {ticks} ticks, {rounds} rounds)\n{table}");
    }
}
