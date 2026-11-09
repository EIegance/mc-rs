//! DEEP-AUDIT: the same scene at y 64 in a world with vanilla bounds (the control) and at y -64 in a deep & tall world behaves the same: every block in
//! the scene's box (id, metadata, block light) and every entity (kind, place less the 128 blocks of the shift, velocity, health), tick by tick.
//! Where the two differ the code assumes y >= 0 (or y < 256) somewhere. Random ticks are driven by hand (`random_tick_block`) where the section
//! walk of the world would draw differently over the Deep's extra sections.
use super::*;
use crate::chunk::Chunk;
use crate::entity::{Entity, ItemEntity, MobKind};
use crate::item::ItemStack;

const SHIFT: f64 = 128.0;
/// The box compared: x, z in -14..=14 and the rows `base - 2..=base + 14`.
const R: i32 = 14;

/// A room: stone floor at the row `base - 1` and a stone roof at `base + 15` (no sky: the same light in both worlds), x, z -30..30, the chunks
/// -5..=5 loaded.
fn room(base: i32, deep: bool) -> World {
    // (no sky: the same light in both worlds, whatever the vanilla-bounds world's lazy sky light says of the roof)
    let mut w = World::new(false);
    if deep {
        w.set_bounds(mc_worldgen_config::WorldBounds::TALL);
    }
    w.difficulty = 2;
    w.do_mob_spawning = false;
    for cx in -8..=8 {
        for cz in -8..=8 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    for x in -30..30 {
        for z in -30..30 {
            w.set_block_with_metadata(x, base - 1, z, 1, 0, 2);
            w.set_block_with_metadata(x, base + 15, z, 1, 0, 2);
        }
    }
    // (the cave sounds draw the world's Random where the Deep has no row to look at, see the test of the sounds; none here)
    w.ambient_sound_cooldown = 1 << 30;
    // (the bands of the Deep wake on the first sweeps)
    for _ in 0..12 {
        w.tick_sandbox(vec![(0.5, f64::from(base), 0.5)]);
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
    w.add_entity_id(Entity::PathMob(m)).expect("the chunk is loaded")
}

type Ent = (u64, String, [f64; 7], bool);

fn entities(w: &World, shift: f64) -> Vec<Ent> {
    let mut v: Vec<Ent> = w
        .entity_map
        .iter()
        .filter(|(_, e)| !matches!(e, Entity::Player(_)))
        .map(|(&id, e)| {
            let b = e.base();
            let (name, health) = match e {
                Entity::PathMob(m) => (format!("{:?}", m.kind), f64::from(m.living.health)),
                Entity::Bat(m) => ("Bat".to_string(), f64::from(m.living.health)),
                other => (format!("{:?}", std::mem::discriminant(other)), 0.0),
            };
            (id, name, [b.x, b.y + shift, b.z, b.velocity_x, b.velocity_y, b.velocity_z, health], b.removed)
        })
        .collect();
    v.sort_by_key(|r| r.0);
    v
}

/// (x, y - base, z, block, metadata, block light) of every cell of the box that is not air.
fn cells(w: &mut World, base: i32) -> Vec<(i32, i32, i32, i32, i32, i32)> {
    let mut out = Vec::new();
    for x in -R..=R {
        for z in -R..=R {
            for dy in -2..=14 {
                let y = base + dy;
                let id = w.get_block(x, y, z);
                let light = w.get_light(LightType::Block, x, y, z);
                if id != 0 || light != 0 {
                    out.push((x, dy, z, id, w.get_block_metadata(x, y, z), light));
                }
            }
        }
    }
    out
}

struct Run {
    ents: Vec<Vec<Ent>>,
    cells: Vec<(i32, i32, i32, i32, i32, i32)>,
}

fn run(base: i32, deep: bool, ticks: usize, with_player: bool, setup: &dyn Fn(&mut World, i32), each: &dyn Fn(&mut World, i32, usize)) -> Run {
    let mut w = room(base, deep);
    let shift = if deep { SHIFT } else { 0.0 };
    let at = (8.5, f64::from(base), 8.5);
    if with_player {
        add_player(&mut w, at.0, at.1, at.2);
    }
    setup(&mut w, base);
    let mut ents = Vec::new();
    for t in 0..ticks {
        each(&mut w, base, t);
        w.tick_sandbox(if with_player { vec![at] } else { vec![(0.5, f64::from(base), 0.5)] });
        ents.push(entities(&w, shift));
    }
    let cells = cells(&mut w, base);
    Run { ents, cells }
}

fn assert_same(a: &Run, b: &Run, what: &str) {
    for (t, (ra, rb)) in a.ents.iter().zip(&b.ents).enumerate() {
        assert_eq!(
            ra.len(),
            rb.len(),
            "{what}: tick {t}: {} entities at vanilla height, {} in the Deep: {:?} against {:?}",
            ra.len(),
            rb.len(),
            ra.iter().map(|e| (e.0, e.1.clone(), e.3)).collect::<Vec<_>>(),
            rb.iter().map(|e| (e.0, e.1.clone(), e.3)).collect::<Vec<_>>()
        );
        for (ea, eb) in ra.iter().zip(rb) {
            assert_eq!((ea.0, &ea.1, ea.3), (eb.0, &eb.1, eb.3), "{what}: tick {t}: the entity set differs");
            for k in 0..7 {
                assert!((ea.2[k] - eb.2[k]).abs() < 1e-6, "{what}: tick {t}: {} {} field {k}: {} at vanilla height, {} in the Deep", ea.1, ea.0, ea.2[k], eb.2[k]);
            }
        }
    }
    // (the blocks first, then the light)
    let solid = |r: &Run| r.cells.iter().filter(|c| c.3 != 0).cloned().collect::<Vec<_>>();
    let (sa, sb) = (solid(a), solid(b));
    if sa != sb {
        let first = sa.iter().zip(&sb).position(|(x, y)| x != y).unwrap_or(sa.len().min(sb.len()));
        panic!("{what}: the blocks differ ({} at vanilla height, {} in the Deep); the first difference at index {first}: {:?} against {:?}", sa.len(), sb.len(), sa.get(first), sb.get(first));
    }
    if a.cells != b.cells {
        let first = a.cells.iter().zip(&b.cells).position(|(x, y)| x != y).unwrap_or(a.cells.len().min(b.cells.len()));
        panic!(
            "{what}: the LIGHT differs ({} cells at vanilla height, {} in the Deep); the first difference at index {first}: {:?} against {:?}",
            a.cells.len(),
            b.cells.len(),
            a.cells.get(first),
            b.cells.get(first)
        );
    }
}

/// The scene at both heights; `still` asserts that something happened (the control is not an empty scene).
fn table(what: &str, ticks: usize, with_player: bool, setup: impl Fn(&mut World, i32), each: impl Fn(&mut World, i32, usize)) -> (Run, Run) {
    table_with(what, ticks, with_player, setup, each, |_| true)
}

/// [`table`] comparing only the entities `keep` lets through (the blocks all the same).
fn table_with(what: &str, ticks: usize, with_player: bool, setup: impl Fn(&mut World, i32), each: impl Fn(&mut World, i32, usize), keep: fn(&Ent) -> bool) -> (Run, Run) {
    let mut vanilla = run(64, false, ticks, with_player, &setup, &each);
    let mut deep = run(-64, true, ticks, with_player, &setup, &each);
    for r in [&mut vanilla, &mut deep] {
        for row in &mut r.ents {
            row.retain(keep);
        }
    }
    assert_same(&vanilla, &deep, what);
    (vanilla, deep)
}

fn none(_: &mut World, _: i32, _: usize) {}

fn put(w: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) {
    w.set_block_with_metadata(x, y, z, id, meta, 3);
}

fn count(r: &Run, id: i32) -> usize {
    r.cells.iter().filter(|c| c.3 == id).count()
}

#[test]
fn tnt_blows_a_mound_and_hurts_what_stands_by_as_above() {
    // (the drops are left out: the blocks a blast destroys are the set of its rays, but the order they are visited in is the order of the Java
    // `HashMap` of their positions, whose hash depends on y, and each block's drop chance draws the world's Random in that order)
    let (v, _) = table_with(
        "tnt",
        90,
        false,
        |w, b| {
            for x in 2..=7 {
                for z in -3..=3 {
                    for y in b..b + 3 {
                        put(w, x, y, z, if (x + z) % 3 == 0 { 3 } else { 1 }, 0);
                    }
                }
            }
            put(w, 0, b, 0, 46, 0);
            put(w, 0, b, 1, 46, 0);
            put(w, 0, b + 1, 0, 46, 0);
            add_mob(w, MobKind::Cow, -3.5, f64::from(b), 0.5);
            add_mob(w, MobKind::Zombie, 0.5, f64::from(b), -3.5);
            let it = ItemEntity::new(1.5, f64::from(b) + 0.5, 3.5, ItemStack::new(264, 1, 0));
            w.add_entity_id(Entity::Item(it)).unwrap();
            w.light_tnt_block(0, b, 0);
        },
        none,
        |e| e.1 == "Cow" || e.1 == "Zombie",
    );
    assert!(count(&v, 46) < 3, "the control's TNT went off");
}

#[test]
fn water_and_lava_flow_meet_and_turn_to_stone_as_above() {
    let (v, _) = table(
        "liquids",
        160,
        false,
        |w, b| {
            put(w, 0, b + 2, 0, 9, 0);
            put(w, 5, b + 2, 0, 11, 0);
            // a wall and a step to flow over
            for z in -3..=3 {
                put(w, 3, b, z, 1, 0);
                put(w, 3, b + 1, z, 1, 0);
            }
            put(w, -6, b, 0, 9, 0);
            put(w, -6, b, 4, 11, 0);
            put(w, 1, b + 2, 0, 1, 0);
            put(w, 1, b + 3, 0, 8, 3);
        },
        none,
    );
    assert!(count(&v, 4) + count(&v, 49) > 0, "the control made cobblestone or obsidian");
}

#[test]
fn fire_spreads_over_planks_and_burns_out_as_above() {
    let (v, _) = table(
        "fire",
        400,
        false,
        |w, b| {
            for x in 2..=5 {
                for z in 2..=5 {
                    for y in b..b + 3 {
                        put(w, x, y, z, 5, 0);
                    }
                }
            }
            for x in -6..-2 {
                put(w, x, b - 1, 0, 87, 0);
                put(w, x, b, 3, 35, 0);
                put(w, x, b, 4, 17, 0);
                put(w, x, b + 1, 4, 18, 0);
            }
            put(w, -4, b, 0, 51, 0);
            put(w, 1, b, 3, 51, 0);
            put(w, 5, b + 3, 5, 51, 0);
        },
        none,
    );
    assert!(count(&v, 5) < 48, "the control's planks burned");
}

#[test]
fn sand_and_gravel_fall_and_land_as_above() {
    let (v, _) = table(
        "falling blocks",
        120,
        false,
        |w, b| {
            put(w, 0, b + 4, 0, 12, 0);
            put(w, 0, b + 5, 0, 12, 0);
            put(w, 3, b + 6, 3, 13, 0);
            put(w, 3, b + 7, 3, 13, 0);
            // a torch under a sand block: the sand falls on its item
            put(w, -4, b, -4, 50, 5);
            put(w, -4, b + 1, -4, 12, 0);
            // sand over a pit that ends in a hole to the bottom of the room
            put(w, 6, b, -6, 12, 0);
            w.set_block_with_metadata(6, b - 1, -6, 0, 0, 3);
        },
        none,
    );
    assert!(count(&v, 12) >= 1 && count(&v, 13) == 2, "the control's blocks landed");
}

#[test]
fn redstone_pistons_and_lamps_work_as_above() {
    let (v, _) = table(
        "redstone",
        60,
        false,
        |w, b| {
            put(w, 0, b, 0, 69, 5);
            for x in 1..=5 {
                put(w, x, b, 0, 55, 0);
            }
            put(w, 6, b, 0, 93, 1);
            put(w, 7, b, 0, 55, 0);
            put(w, 8, b, 0, 55, 0);
            put(w, 9, b, 0, 123, 0);
            // a sticky piston pushing two stone blocks east, driven by a redstone block put on it
            put(w, 0, b, 4, 29, 5);
            put(w, 1, b, 4, 1, 0);
            put(w, 2, b, 4, 1, 0);
            // a piston pushing up with a wool block and a lamp row
            put(w, 0, b, -4, 33, 1);
            put(w, 0, b + 1, -4, 35, 0);
            // a torch inverter
            put(w, -3, b, 0, 76, 5);
            put(w, -3, b, 1, 123, 0);
            put(w, -4, b, 0, 1, 0);
            put(w, -4, b, 1, 1, 0);
            put(w, -4, b, 2, 55, 0);
            put(w, -3, b, 2, 123, 0);
        },
        |w, b, t| {
            if t == 3 {
                w.use_block(0, b, 0);
            }
            if t == 6 {
                put(w, 0, b + 1, 4, 152, 0);
                put(w, 1, b, -4, 152, 0);
                put(w, 0, b - 1, -4, 152, 0);
            }
            if t == 30 {
                w.use_block(0, b, 0);
                w.set_block_with_metadata(0, b + 1, 4, 0, 0, 3);
            }
        },
    );
    assert!(count(&v, 124) + count(&v, 123) > 0, "the control has its lamps");
}

#[test]
fn arrows_fly_and_stick_as_above() {
    let (v, _) = table(
        "arrows",
        60,
        false,
        |w, b| {
            for z in -4..=4 {
                for y in b..b + 5 {
                    put(w, 9, y, z, 1, 0);
                }
            }
            for (i, (vx, vy, vz)) in [(1.5, 0.1, 0.0), (1.2, 0.5, 0.3), (0.3, -0.5, 0.0), (1.4, 0.0, -0.4), (0.0, 1.5, 0.0)].into_iter().enumerate() {
                let mut a = crate::entity::ArrowEntity::new(-4.0 + i as f64 * 0.5, f64::from(b) + 1.6, 0.5, 100 + i as i64);
                a.base.velocity_x = vx;
                a.base.velocity_y = vy;
                a.base.velocity_z = vz;
                w.add_entity_id(Entity::Arrow(a)).unwrap();
            }
            add_mob(w, MobKind::Cow, 5.5, f64::from(b), 0.5);
        },
        none,
    );
    assert!(v.ents.last().unwrap().iter().any(|e| e.1.contains("Discriminant")), "the control's arrows are in the world");
}

#[test]
fn mobs_wander_fight_and_chase_as_above() {
    let (v, _) = table(
        "mobs",
        240,
        true,
        |w, b| {
            let y = f64::from(b);
            for (i, k) in [
                MobKind::Zombie,
                MobKind::Skeleton,
                MobKind::Creeper,
                MobKind::Spider,
                MobKind::Cow,
                MobKind::Pig,
                MobKind::Sheep,
                MobKind::Chicken,
                MobKind::Villager,
                MobKind::Wolf,
                MobKind::Ocelot,
                MobKind::Slime,
                MobKind::Enderman,
                MobKind::IronGolem,
                MobKind::Witch,
                MobKind::Silverfish,
                MobKind::CaveSpider,
                MobKind::Horse,
            ]
            .into_iter()
            .enumerate()
            {
                add_mob(w, k, -8.5 + (i % 6) as f64 * 3.0, y, -8.5 + (i / 6) as f64 * 3.0);
            }
            let bat = w.new_bat(-2.5, y + 4.0, -2.5);
            w.add_entity_id(Entity::Bat(bat)).unwrap();
            for i in 0..4 {
                put(w, 12, b + i, 8, 1, 0);
            }
        },
        none,
    );
    assert!(v.ents.last().unwrap().len() >= 8, "the control's mobs live");
}

#[test]
fn mobs_that_fall_take_the_same_damage_as_above() {
    let (v, _) = table(
        "falls",
        80,
        false,
        |w, b| {
            for (i, k) in [MobKind::Cow, MobKind::Pig, MobKind::Zombie, MobKind::Sheep].into_iter().enumerate() {
                add_mob(w, k, -3.5 + i as f64 * 2.0, f64::from(b) + 12.0, 0.5);
            }
            put(w, 10, b, 10, 9, 0);
            add_mob(w, MobKind::Cow, 10.5, f64::from(b) + 6.0, 10.5);
        },
        none,
    );
    assert!(v.ents.last().unwrap().iter().any(|e| e.2[6] < 10.0) || v.ents.last().unwrap().iter().any(|e| e.3), "the control's fall hurt");
}

/// The random ticks of crops, saplings, cane, cactus, stems, mushrooms, vines, grass, leaves, farmland, driven by hand: a plant and what
/// it needs, in a lit room.
#[test]
fn plants_grow_and_die_as_above() {
    let cells: Vec<(i32, i32, i32, i32)> = vec![
        (0, 0, 0, 59),
        (1, 0, 0, 59),
        (2, 0, 0, 141),
        (3, 0, 0, 142),
        (0, 0, 3, 83),
        (2, 0, 3, 81),
        (4, 0, 3, 104),
        (6, 0, 3, 115),
        (8, 0, 3, 39),
        (10, 0, 3, 40),
        (-3, 0, 0, 6),
        (-6, 0, 0, 6),
        (-9, 0, 0, 6),
        (-3, 0, 6, 18),
        (-1, 0, 6, 60),
        (-6, 0, 6, 106),
        (-8, 0, 6, 3),
        (-8, 1, 6, 2),
    ];
    let (v, _) = table(
        "plants",
        1,
        false,
        |w, b| {
            // the soil of every plant, water for the cane and the farmland, light from glowstone in the roof of the room
            for x in -12..=12 {
                for z in -2..=9 {
                    put(w, x, b - 1, z, 3, 0);
                }
                // (a wall of glowstone beside each row: light for the plants, nothing over them)
                for z in [1, 4, 7] {
                    put(w, x, b, z, 89, 0);
                }
            }
            for x in -1..=3 {
                put(w, x, b - 1, 0, 60, 7);
            }
            put(w, 0, b - 1, 1, 9, 0);
            put(w, 4, b - 1, 0, 9, 0);
            for x in [0, 2] {
                put(w, x, b - 1, 3, if x == 0 { 12 } else { 12 }, 0);
            }
            put(w, 1, b - 1, 3, 9, 0);
            put(w, 3, b - 1, 3, 9, 0);
            put(w, 4, b - 1, 3, 60, 7);
            put(w, 6, b - 1, 3, 88, 0);
            put(w, 8, b - 1, 3, 3, 0);
            put(w, 10, b - 1, 3, 3, 0);
            put(w, -1, b - 1, 6, 60, 0);
            put(w, -3, b - 1, 6, 17, 0);
            for x in -9..=-3 {
                if x % 3 == 0 {
                    put(w, x, b - 1, 0, 2, 0);
                }
            }
            put(w, -6, b + 2, 6, 3, 0);
            for &(x, dy, z, id) in &cells {
                if id == 6 {
                    put(w, x, b, z, 6, ((x + 9) / 3).clamp(0, 3));
                } else if id == 59 || id == 141 || id == 142 {
                    put(w, x, b, z, id, 0);
                } else if id == 106 {
                    put(w, x, b, z, id, 0);
                } else if dy == 0 && id != 3 && id != 60 {
                    put(w, x, b, z, id, 0);
                } else if id == 60 {
                    // (the farmland's own row is the soil; nothing on it)
                }
            }
            // a grass block next to dirt, lit
            put(w, -8, b, 6, 2, 0);
        },
        |w, b, _| {
            for _ in 0..1500 {
                for &(x, dy, z, id) in &cells {
                    let y = b + dy;
                    let here = w.get_block(x, y, z);
                    if here != 0 {
                        w.random_tick_block(here, x, y, z);
                    }
                }
                // the soil too
                for &(x, z) in &[(-1, 0), (0, 0), (1, 0), (2, 0), (3, 0), (4, 3), (-1, 6), (-8, 6)] {
                    let here = w.get_block(x, b - 1, z);
                    if here == 60 || here == 2 || here == 3 {
                        w.random_tick_block(here, x, b - 1, z);
                    }
                }
            }
        },
    );
    // (the control grew and changed things: wheat 7, a sapling that became a tree)
    assert!(count(&v, 17) > 1 || count(&v, 59) > 0, "the control's plants did something");
    assert!(count(&v, 17) > 3, "a tree grew in the control");
}

/// The world's Random is drawn the same number of times a tick at both heights (the scenes above, fire, TNT, drops, all depend on it).
#[test]
fn the_world_random_is_drawn_alike_at_both_heights() {
    let mut firsts = Vec::new();
    for (base, deep) in [(64, false), (-64, true)] {
        let mut w = room(base, deep);
        let mut v = Vec::new();
        for _ in 0..60 {
            w.tick_sandbox(vec![(8.5, f64::from(base), 8.5)]);
            v.push(w.random.next_int_bounded(1_000_000));
        }
        firsts.push(v);
    }
    let first = firsts[0].iter().zip(&firsts[1]).position(|(a, b)| a != b);
    assert_eq!(first, None, "the world's Random is drawn differently from tick {first:?} on");
}

/// `tickAmbienceAndLight` only looked at the rows 0..127: the dark caves of the Deep were silent. A player in a dark room at y 64 and at y -64 hears
/// the cave sound within a few hundred ticks.
#[test]
fn the_cave_sound_plays_below_zero_as_above() {
    for (base, deep) in [(64, false), (-64, true)] {
        let mut w = room(base, deep);
        w.ambient_sound_cooldown = 0;
        add_player(&mut w, 8.5, f64::from(base), 8.5);
        let mut played = false;
        for _ in 0..1500 {
            w.tick_sandbox(vec![(8.5, f64::from(base), 8.5)]);
            if w.ambient_sound_cooldown > 0 {
                played = true;
                break;
            }
        }
        assert!(played, "base {base}: the cave sound played");
    }
}

/// `LivingEntity.dismountRider` reads the rider's row with `(int) posY`: a floor in a world with a Deep. A rider of a boat that floats a tenth over
/// the floor steps off onto it (feet row + 1) at y 64 and at y -64 alike.
#[test]
fn a_rider_steps_off_a_boat_onto_the_floor_below_zero_as_above() {
    let mut out = Vec::new();
    for (base, deep) in [(64, false), (-64, true)] {
        let mut w = room(base, deep);
        let pid = add_player(&mut w, 0.5, f64::from(base) + 0.5, 0.5);
        let mut boat = crate::entity::BoatEntity::bare(5);
        boat.base.set_position(0.5, f64::from(base) + 0.1, 0.5);
        let bid = w.add_entity_id(Entity::Boat(boat)).unwrap();
        let Some(Entity::Player(mut p)) = w.entity_map.remove(&pid) else { panic!("the player") };
        w.player_dismount_rider(&mut p, bid);
        out.push((p.base.x, p.base.y - f64::from(base), p.base.z));
    }
    assert_eq!(out[0], out[1], "the rider lands in the same place: {out:?}");
    assert!(out[0].1 > 0.9, "the control steps off onto the floor beside the boat, a row up: {out:?}");
}
