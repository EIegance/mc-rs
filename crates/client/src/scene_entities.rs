//! Entities of a screenshot-oracle scene (D170): the scene file lists them as `e1=<kind> <x> <y> <z> key=value ...`
//! lines, the same lines `tools/screens/SceneEntities.java` builds the original's entities from. Each line becomes the
//! port's entity with exactly the fields the renderers read set from it (position, rotations, limb swing, ticks,
//! hurt / death timers, the kind's own state); nothing ticks, so the pose is the line's.

use mc_core::entity::{Entity, Loot, MobKind};
use mc_core::world::World;
use std::collections::HashMap;

/// One `e<N>` line.
pub struct Spec {
    pub index: usize,
    pub kind: String,
    pub pos: (f64, f64, f64),
    pub kv: HashMap<String, String>,
}

impl Spec {
    pub fn parse(index: usize, line: &str) -> Spec {
        let mut t = line.split_whitespace();
        let kind = t.next().unwrap_or_else(|| panic!("scene entity e{index}: empty line")).to_string();
        let mut num = || -> f64 { t.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| panic!("scene entity e{index}: coordinates")) };
        let pos = (num(), num(), num());
        let kv = t
            .filter_map(|p| p.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
            .collect();
        Spec { index, kind, pos, kv }
    }

    pub fn f(&self, k: &str, d: f32) -> f32 {
        self.kv.get(k).and_then(|v| v.parse().ok()).unwrap_or(d)
    }

    pub fn i(&self, k: &str, d: i32) -> i32 {
        self.kv.get(k).and_then(|v| v.parse().ok()).unwrap_or(d)
    }

    pub fn b(&self, k: &str) -> bool {
        self.kv.get(k).is_some_and(|v| v != "0" && v != "false")
    }
}

/// The `e<N>` lines of a scene file, in order.
pub fn lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for n in 1.. {
        let key = format!("e{n}");
        let found = text.lines().find_map(|l| {
            let (k, v) = l.trim().split_once('=')?;
            (k.trim() == key).then(|| v.trim().to_string())
        });
        match found {
            Some(v) => out.push(v),
            None => break,
        }
    }
    out
}

/// Builds the entities of a scene. Each gets the world id `index` (the renderers key per-entity values by it).
pub fn build(lines: &[String]) -> Vec<Entity> {
    let mut w = World::new(true);
    let mut out = Vec::new();
    for (n, line) in lines.iter().enumerate() {
        let s = Spec::parse(n + 1, line);
        let mut e = make(&mut w, &s);
        pin(&mut e, &s);
        e.base_mut().id = s.index as u64;
        out.push(e);
    }
    out
}

fn make(w: &mut World, s: &Spec) -> Entity {
    let (x, y, z) = s.pos;
    let animal = |w: &mut World, k: MobKind| Entity::PathMob(w.new_animal(k, x, y, z));
    match s.kind.as_str() {
        "pig" => animal(w, MobKind::Pig),
        "cow" => animal(w, MobKind::Cow),
        "mooshroom" => animal(w, MobKind::MushroomCow),
        "sheep" => animal(w, MobKind::Sheep),
        "chicken" => animal(w, MobKind::Chicken),
        k => panic!("scene entity kind {k} is not ported"),
    }
}

/// Everything the renderers read, set from the line.
fn pin(e: &mut Entity, s: &Spec) {
    let (x, y, z) = s.pos;
    let yaw = s.f("yaw", 0.0);
    if let Entity::PathMob(m) = e {
        // PassiveEntity.setBreedingAge: a baby is half the size (a foal grows with its age)
        m.age = s.i("age", 0);
        if m.age < 0 {
            m.living.baby = true;
            let mut scale = 0.5f32;
            if m.kind == MobKind::Horse {
                scale = 0.5f32 + (-24000 - m.age) as f32 / -24000.0f32 * 0.5f32;
            }
            let (w, h) = (m.base.width, m.base.height);
            m.base.set_size(w * scale, h * scale);
        }
    }
    {
        let b = e.base_mut();
        b.x = x;
        b.y = y;
        b.z = z;
        b.set_position(x, y, z);
        b.velocity_x = 0.0;
        b.velocity_y = 0.0;
        b.velocity_z = 0.0;
        b.yaw = yaw;
        b.ticks = s.i("ticks", 100);
        b.on_ground = !s.b("air");
        b.fall_distance = 0.0;
    }
    let l = match e {
        Entity::PathMob(m) => Some(&mut m.living),
        Entity::Bat(m) => Some(&mut m.living),
        Entity::Player(p) => Some(&mut p.living),
        _ => None,
    };
    if let Some(l) = l {
        l.last_x = x;
        l.last_y = y;
        l.last_z = z;
        l.pitch = s.f("pitch", 0.0);
        l.last_pitch = l.pitch;
        l.last_yaw = yaw;
        l.body_yaw = s.f("body", yaw);
        l.last_body_yaw = l.body_yaw;
        l.head_yaw = s.f("head", yaw);
        l.last_head_yaw = l.head_yaw;
        l.walk_animation_progress = s.f("swing", 0.0);
        l.walk_animation_speed = s.f("amount", 0.0);
        l.last_walk_animation_speed = l.walk_animation_speed;
        l.damaged_timer = s.i("hurt", 0);
        l.death_ticks = s.i("death", 0);
        l.attack_animation_progress = s.f("attack", 0.0);
        l.last_attack_animation_progress = l.attack_animation_progress;
    }
    if let Entity::PathMob(m) = e {
        match m.kind {
            MobKind::Pig => m.living.loot = Loot::Pig { saddled: s.b("saddled") },
            MobKind::Sheep => {
                m.living.loot = Loot::Sheep { sheared: s.b("sheared"), color: s.i("color", 0) };
                m.eat_grass_timer = s.i("eat", 0);
            }
            MobKind::Chicken => {
                m.flap_progress = s.f("flap", 0.0);
                m.last_flap_progress = m.flap_progress;
                m.flap_speed = s.f("flapspeed", 0.0);
                m.last_flap_speed = m.flap_speed;
            }
            _ => {}
        }
    }
}
