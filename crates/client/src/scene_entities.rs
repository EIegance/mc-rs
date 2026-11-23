//! Entities of a screenshot-oracle scene (D170): the scene file lists them as `e1=<kind> <x> <y> <z> key=value ...`
//! lines, the same lines `tools/screens/SceneEntities.java` builds the original's entities from. Each line becomes the
//! port's entity with exactly the fields the renderers read set from it (position, rotations, limb swing, ticks,
//! hurt / death timers, the kind's own state); nothing ticks, so the pose is the line's.

use mc_core::entity::{Entity, Loot, MobKind};
use mc_core::item::ItemStack;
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

    pub fn has(&self, k: &str) -> bool {
        self.kv.contains_key(k)
    }

    pub fn f(&self, k: &str, d: f32) -> f32 {
        self.kv.get(k).and_then(|v| v.parse().ok()).unwrap_or(d)
    }

    pub fn f64(&self, k: &str, d: f64) -> f64 {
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
    // (the constructors that look at the ground - a player's spawn search - need the chunks to exist)
    for cx in 0..4 {
        for cz in 0..4 {
            w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
        }
    }
    let mut out = Vec::new();
    for (n, line) in lines.iter().enumerate() {
        let s = Spec::parse(n + 1, line);
        let mut e = make(&mut w, &s);
        pin(&mut e, &s);
        e.base_mut().id = s.index as u64;
        // `ride=<N>`: startRiding(entity N)
        if s.has("ride") {
            e.base_mut().vehicle = Some(s.i("ride", 0) as u64);
        }
        // `leash=<N>`: attachLeash(entity N, false)
        if s.has("leash") {
            if let Entity::PathMob(m) = &mut e {
                m.living.leashed = true;
                m.living.leash_holder = Some(s.i("leash", 0) as u64);
                m.living.leash_holder_nid = s.i("leash", 0);
            }
        }
        out.push(e);
    }
    // a bobber is its thrower's `fishingBobber` (the constructor sets it; `thrower=me` is the camera's player, id 0)
    let hooks: Vec<(u64, u64)> = out.iter().filter_map(|e| if let Entity::Bobber(b) = e { Some((b.thrower, b.base.id)) } else { None }).collect();
    for (thrower, bobber) in hooks {
        if let Some(Entity::Player(p)) = out.iter_mut().find(|e| e.base().id == thrower) {
            p.fish_hook = Some(bobber);
        }
    }
    // the vehicles know their riders (`startRiding` sets `vehicle.rider`)
    let riders: Vec<(u64, u64)> = out.iter().filter_map(|e| e.base().vehicle.map(|v| (v, e.base().id))).collect();
    for (vehicle, rider) in riders {
        if let Some(v) = out.iter_mut().find(|e| e.base().id == vehicle) {
            v.base_mut().rider = Some(rider);
        }
    }
    out
}

pub(crate) fn make(w: &mut World, s: &Spec) -> Entity {
    let (x, y, z) = s.pos;
    let animal = |w: &mut World, k: MobKind| Entity::PathMob(Box::new(w.new_animal(k, x, y, z)));
    match s.kind.as_str() {
        "pig" => animal(w, MobKind::Pig),
        "cow" => animal(w, MobKind::Cow),
        "mooshroom" => animal(w, MobKind::MushroomCow),
        "sheep" => animal(w, MobKind::Sheep),
        "chicken" => animal(w, MobKind::Chicken),
        "wolf" => animal(w, MobKind::Wolf),
        "zombie" => animal(w, MobKind::Zombie),
        "pigman" => animal(w, MobKind::ZombiePigman),
        "skeleton" => animal(w, MobKind::Skeleton),
        "creeper" => animal(w, MobKind::Creeper),
        "spider" => animal(w, MobKind::Spider),
        "cavespider" => animal(w, MobKind::CaveSpider),
        "silverfish" => animal(w, MobKind::Silverfish),
        "witch" => animal(w, MobKind::Witch),
        "ocelot" => animal(w, MobKind::Ocelot),
        "slime" => animal(w, MobKind::Slime),
        "magmacube" => animal(w, MobKind::MagmaCube),
        "enderman" => animal(w, MobKind::Enderman),
        "ghast" => animal(w, MobKind::Ghast),
        "blaze" => animal(w, MobKind::Blaze),
        "villager" => Entity::PathMob(Box::new(w.new_villager(s.i("profession", 0), x, y, z))),
        "irongolem" => Entity::PathMob(Box::new(w.new_iron_golem(x, y, z))),
        "snowgolem" => Entity::PathMob(Box::new(w.new_snow_golem(x, y, z))),
        "squid" => animal(w, MobKind::Squid),
        "bat" => Entity::Bat(w.new_bat(x, y, z)),
        "horse" => animal(w, MobKind::Horse),
        "snowball" | "egg" | "pearl" | "xpbottle" | "potion" => {
            use mc_core::entity::ThrownKind;
            let kind = match s.kind.as_str() {
                "snowball" => ThrownKind::Snowball,
                "egg" => ThrownKind::Egg,
                "pearl" => ThrownKind::EnderPearl,
                "xpbottle" => ThrownKind::XpBottle,
                _ => ThrownKind::Potion,
            };
            let mut t = mc_core::entity::ThrownEntity::new(kind, x, y, z, 0);
            t.potion = s.i("potion", 16385);
            Entity::Thrown(t)
        }
        "fireball" | "smallfireball" => {
            let mut f = mc_core::entity::FireballEntity::new(s.kind == "smallfireball", 0);
            // (`new SmallFireballEntity(world, x, y, z, dx, dy, dz)` sets the size 0.3125 after the 1 x 1 of `ProjectileEntity`)
            if f.small {
                f.base.set_size(0.3125f32, 0.3125f32);
            }
            f.base.set_position(x, y, z);
            Entity::Fireball(f)
        }
        "item" => Entity::Item(mc_core::entity::ItemEntity::new(x, y, z, ItemStack::new(s.i("id", 1), s.i("count", 1), s.i("dmg", 0)))),
        "xporb" => Entity::XpOrb(mc_core::entity::XpOrbEntity::new(x, y, z, s.i("xp", 1), 0)),
        "arrow" => Entity::Arrow(mc_core::entity::ArrowEntity::new(x, y, z, 0)),
        "tnt" => Entity::PrimedTnt(mc_core::entity::PrimedTntEntity::new(x, y, z)),
        // `MinecartEntity.create(world, x, y, z, variant)`: 0 rideable, 1 chest, 2 furnace, 3 TNT, 4 spawner, 5 hopper
        "minecart" => w.new_minecart(s.i("variant", 0), x, y, z),
        // `new BoatEntity(world, x, y, z)` (its shadow offset is the vehicles' 0, like the cart's)
        "boat" => w.new_boat(x, y, z),
        // (x y z: the entity's position, its middle; `block=<id> dmg=<metadata>`)
        "crystal" => {
            let mut c = mc_core::entity::CrystalEntity::new(0);
            c.base.set_position(x, y, z);
            c.render_ticks = s.i("rt", 0);
            Entity::Crystal(c)
        }
        // (x y z: the fence post's block; the knot is hung on it)
        "knot" => {
            let mut h = mc_core::entity::HangingEntity::leash_knot(x as i32, y as i32, z as i32, 0);
            let b = &mut h.base;
            (b.prev_x, b.prev_y, b.prev_z) = (b.x, b.y, b.z);
            Entity::Hanging(h)
        }
        "eye" => Entity::EnderEye(mc_core::entity::EnderEyeEntity::new(x, y, z, 0)),
        "dragon" => Entity::PathMob(Box::new(w.new_animal(MobKind::EnderDragon, x, y, z))),
        "wither" => Entity::PathMob(Box::new(w.new_animal(MobKind::Wither, x, y, z))),
        "witherskull" => {
            let mut f = mc_core::entity::FireballEntity::new(false, 0);
            f.wither = true;
            f.charged = s.b("charged");
            f.base.set_size(0.3125f32, 0.3125f32);
            f.base.set_position(x, y, z);
            Entity::Fireball(f)
        }
        "fallingblock" => Entity::FallingBlock(mc_core::entity::FallingBlockEntity::new(x, y, z, s.i("block", 12), s.i("dmg", 0))),
        "painting" => {
            let name = s.kv.get("motive").map_or("Kebab", |m| m.as_str());
            let motive = mc_core::entity::MOTIVES.iter().position(|m| m.0 == name).unwrap_or_else(|| panic!("painting motive {name}"));
            let mut h = mc_core::entity::HangingEntity::bare(true, 0);
            h.kind = mc_core::entity::HangingKind::Painting { motive: Some(motive) };
            (h.block_x, h.block_y, h.block_z) = (x as i32, y as i32, z as i32);
            h.set_direction(s.i("dir", 2));
            Entity::Hanging(h)
        }
        // CUSTOM-ART (EASEL-SHAPES; x y z: the wall block like a painting's; `picture=<file>`, `w` / `h` blocks, `clear=1` for a transparent one)
        "custompainting" => {
            let (w, h) = (s.i("w", 3), s.i("h", 3));
            let clear = s.b("clear");
            let picture = s.kv.get("picture").map_or("", |m| m.as_str());
            let hash = crate::custom_painting::scene_picture(std::path::Path::new(picture), (w, h), clear).unwrap_or_else(|| panic!("custompainting picture {picture}"));
            let art = mc_core::custom_art::tag::PaintingTag { hash, w, h, title: String::new(), author: String::new(), clear };
            let mut e = mc_core::entity::HangingEntity::bare(true, 0);
            e.kind = mc_core::entity::HangingKind::CustomPainting { art };
            (e.block_x, e.block_y, e.block_z) = (x as i32, y as i32, z as i32);
            e.set_direction(s.i("dir", 2));
            Entity::Hanging(e)
        }
        // (x y z: the wall block; `dir` default 2, `id` / `dmg` the item shown, `rot` its rotation)
        "itemframe" => {
            let mut h = mc_core::entity::HangingEntity::bare(false, 0);
            (h.block_x, h.block_y, h.block_z) = (x as i32, y as i32, z as i32);
            h.set_direction(s.i("dir", 2));
            if s.i("id", 0) > 0 {
                h.kind = mc_core::entity::HangingKind::ItemFrame { item: Some(ItemStack::new(s.i("id", 0), 1, s.i("dmg", 0))), rotation: s.i("rot", 0) % 4, drop_chance: 1.0, item_version: 0 };
            }
            Entity::Hanging(h)
        }
        "bobber" => {
            // `thrower=me`: the camera's own player (id 0, which no scene entity has); `thrower=<N>`: the player of entity N
            let thrower = match s.kv.get("thrower").map(String::as_str) {
                None | Some("me") => 0,
                Some(n) => n.parse().unwrap_or_else(|_| panic!("scene entity e{}: thrower {n}", s.index)),
            };
            let mut b = mc_core::entity::BobberEntity::new(thrower, 0, 0);
            b.base.set_position(x, y, z);
            Entity::Bobber(b)
        }
        "player" => {
            // RemoteClientPlayerEntity: yOffset 0
            let mut p = w.new_server_player(&s.kv.get("name").cloned().unwrap_or_else(|| "oracle_nobody_01".into()), (x as i32, y as i32, z as i32), 10, 0);
            p.base.eye_height = 0.0;
            p.base.step_height = 0.0;
            if let Some(bed) = s.kv.get("sleep") {
                // `trySleep` on the client (P7-9): 0.2 x 0.2, eyes 0.2 up, asleep at the bed's head block; drawn where the line says
                let n: Vec<i32> = bed.split(':').map(|v| v.parse().expect("sleep=<x>:<y>:<z>")).collect();
                p.base.set_size(0.2, 0.2);
                p.base.eye_height = 0.2;
                p.base.set_position(x, y, z);
                p.living.sleeping = true;
                p.sleeping_pos = Some((n[0], n[1], n[2]));
            }
            Entity::Player(Box::new(p))
        }
        k => panic!("scene entity kind {k} is not ported"),
    }
}

/// The camera's own player asleep in the bed whose head block is `bed` (a `sleep=` scene): what `trySleep` leaves - 0.2 x 0.2 with the
/// eyes 0.2 up - looking where the camera does, the tick counter of the oracle's pin.
pub fn sleeping_player(camera: (f64, f64, f64, f32, f32), bed: (i32, i32, i32)) -> Entity {
    let mut w = World::new(true);
    let mut p = w.new_server_player("Oracle", (0, 0, 0), 10, 2);
    p.base.set_size(0.2, 0.2);
    p.base.eye_height = 0.2;
    p.base.set_position(camera.0, camera.1, camera.2);
    p.base.yaw = camera.3;
    p.base.ticks = 200;
    p.living.pitch = camera.4;
    p.living.last_pitch = camera.4;
    p.living.head_yaw = camera.3;
    p.living.last_head_yaw = camera.3;
    p.living.body_yaw = camera.3;
    p.living.last_body_yaw = camera.3;
    (p.living.last_x, p.living.last_y, p.living.last_z) = (camera.0, camera.1, camera.2);
    p.living.sleeping = true;
    p.sleeping_pos = Some(bed);
    Entity::Player(Box::new(p))
}

/// The camera's own player standing where the camera is (a `view=` scene; the local player's `yOffset` is 1.62 and its y the eye's):
/// pinned as the oracle's pin leaves it - at rest, the tick counter 200, looking where the camera does.
pub fn own_player(camera: (f64, f64, f64, f32, f32)) -> Entity {
    own_player_at(camera, (camera.3, camera.4), (camera.0, camera.1, camera.2))
}

/// The same drawn between the previous tick's `(yaw, pitch)` and place and the camera's (a `lastyaw` / `lastx` scene, or a frame of
/// the game): the model's head yaw (`lastHeadYaw`) and pitch (`lastPitch`) are the last ones, and so are `lastYaw` and `lastX / Y / Z`
/// (the thrower of a fishing line reads them); the body stands settled.
pub fn own_player_at(camera: (f64, f64, f64, f32, f32), last: (f32, f32), last_pos: (f64, f64, f64)) -> Entity {
    let mut w = World::new(true);
    // (the constructor's spawn search needs the chunks around the origin)
    for cx in -1..2 {
        for cz in -1..2 {
            w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
        }
    }
    let mut p = w.new_server_player("Oracle", (0, 0, 0), 10, 0);
    p.base.eye_height = 1.62;
    p.base.set_position(camera.0, camera.1, camera.2);
    p.base.yaw = camera.3;
    p.base.ticks = 200;
    p.base.on_ground = false;
    p.living.pitch = camera.4;
    p.living.last_pitch = camera.4;
    p.living.head_yaw = camera.3;
    p.living.last_head_yaw = camera.3;
    // the body started facing 0 and turned towards the pinned yaw at most 75 degrees behind it (`bodyMovement`): the ticks of the
    // oracle's wait leave it settled
    p.living.body_yaw = 0.0;
    p.living.last_body_yaw = 0.0;
    (p.living.last_x, p.living.last_y, p.living.last_z) = (camera.0, camera.1, camera.2);
    for _ in 0..60 {
        crate::game::third_person::pose_before(&mut p);
        crate::game::third_person::pose_after(&mut p);
    }
    p.base.ticks = 200;
    p.living.last_head_yaw = last.0;
    p.living.last_pitch = last.1;
    p.living.last_yaw = last.0;
    (p.living.last_x, p.living.last_y, p.living.last_z) = last_pos;
    Entity::Player(Box::new(p))
}

/// `setSize(width, height)` of a mob (the shape follows the position set afterwards).
fn resize(m: &mut mc_core::entity::PathMob, w: f32, h: f32) {
    m.base.set_size(w, h);
}

/// Everything the renderers read, set from the line.
pub(crate) fn pin(e: &mut Entity, s: &Spec) {
    let (x, y, z) = s.pos;
    let yaw = s.f("yaw", 0.0);
    if let Entity::Hanging(_) = e {
        // a hanging entity's place comes from its block position and direction
        return;
    }
    match e {
        Entity::Item(it) => {
            it.age = s.i("age", 0);
            it.hover_start = s.f("hover", 0.0);
        }
        Entity::XpOrb(o) => o.render_ticks = s.i("rt", 0),
        Entity::Arrow(a) => {
            a.shake = s.i("shake", 0);
            a.pitch = s.f("pitch", 0.0);
            a.last_pitch = s.f("lpitch", a.pitch);
            a.last_yaw = s.f("lyaw", yaw);
        }
        Entity::PrimedTnt(t) => t.fuse = s.i("fuse", 40),
        // (`fuse=<ticks>`: a TNT cart's `fuseTicks`, -1 unprimed)
        Entity::Minecart(m) => {
            m.pitch = s.f("pitch", 0.0);
            m.last_pitch = s.f("lpitch", m.pitch);
            m.last_yaw = s.f("lyaw", yaw);
            (m.last_x, m.last_y, m.last_z) = (s.f64("px", x), s.f64("py", y), s.f64("pz", z));
            if m.variant == 3 {
                m.fuse_ticks = s.i("fuse", -1);
            }
        }
        Entity::Boat(b) => {
            b.pitch = s.f("pitch", 0.0);
            b.last_pitch = s.f("lpitch", b.pitch);
            b.last_yaw = s.f("lyaw", yaw);
            (b.last_x, b.last_y, b.last_z) = (s.f64("px", x), s.f64("py", y), s.f64("pz", z));
        }
        Entity::Fireball(f) if f.wither => {
            f.charged = s.b("charged");
            f.pitch = s.f("pitch", 0.0);
            f.last_pitch = s.f("lpitch", f.pitch);
            f.last_yaw = s.f("lyaw", yaw);
        }
        Entity::FallingBlock(f) => {
            f.last_x = s.f64("px", x);
            f.last_y = s.f64("py", y);
            f.last_z = s.f64("pz", z);
        }
        _ => {}
    }
    if let Entity::PathMob(m) = e {
        // PassiveEntity.setBreedingAge: a baby is half the size (a foal grows with its age)
        m.age = s.i("age", 0);
        if m.age < 0 && !matches!(m.kind, MobKind::Zombie | MobKind::ZombiePigman) {
            m.living.baby = true;
            let mut scale = 0.5f32;
            if m.kind == MobKind::Horse {
                scale = 0.5f32 + (-24000 - m.age) as f32 / -24000.0f32 * 0.5f32;
            }
            let (w, h) = (m.base.width, m.base.height);
            m.base.set_size(w * scale, h * scale);
        }
        match m.kind {
            MobKind::Slime | MobKind::MagmaCube => {
                // SlimeEntity.setSize(size)
                let size = s.i("size", 1);
                m.slime.size = size;
                resize(m, 0.6 * size as f32, 0.6 * size as f32);
            }
            MobKind::Wither => {
                // WitherEntity: the summoning timer, and the side heads turned to the body by the ticks the client ran
                let body = s.f("body", yaw);
                if let Some(w) = m.living.wither.as_mut() {
                    w.invulnerability = s.i("invul", 0);
                    w.side_head_yaws = [body; 2];
                    w.prev_side_head_yaws = [body; 2];
                    w.side_head_pitches = [0.0; 2];
                    w.prev_side_head_pitches = [0.0; 2];
                }
            }
            MobKind::Skeleton if s.i("wither", 0) == 1 => {
                // SkeletonEntity.setType(1)
                m.skeleton_type = 1;
                m.base.immune_to_fire = true;
                resize(m, 0.72, 2.34);
            }
            _ => {}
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
        if s.has("nid") {
            b.network_id = s.i("nid", 0);
        }
        b.on_ground = !s.b("air");
        b.fall_distance = 0.0;
        b.invisible = s.b("invisible");
        if s.has("onfire") {
            b.on_fire_timer = s.i("onfire", 0);
        }
        // (a remote entity's burning is the synced flag 0 bit 0: `Entity.isOnFire` reads `getFlag(0)` on a client, and its timer is 0)
        if s.has("burning") {
            b.fire_flag = s.b("burning");
        }
    }
    // the previous tick's position (`prevX`: what every entity is drawn from, `partial` towards its position)
    {
        let b = e.base_mut();
        b.prev_x = s.f64("px", x);
        b.prev_y = s.f64("py", y);
        b.prev_z = s.f64("pz", z);
    }
    if let Entity::Fireball(f) = e {
        // ProjectileEntity.tick: setOnFireFor(1) every tick
        f.base.on_fire_timer = 20;
    }
    let l = match e {
        Entity::PathMob(m) => Some(&mut m.living),
        Entity::Bat(m) => Some(&mut m.living),
        Entity::Player(p) => Some(&mut p.living),
        _ => None,
    };
    if let Some(l) = l {
        l.last_x = s.f64("px", x);
        l.last_y = s.f64("py", y);
        l.last_z = s.f64("pz", z);
        l.pitch = s.f("pitch", 0.0);
        l.last_pitch = s.f("lpitch", l.pitch);
        l.last_yaw = s.f("lyaw", yaw);
        l.body_yaw = s.f("body", yaw);
        l.last_body_yaw = s.f("lbody", l.body_yaw);
        l.head_yaw = s.f("head", yaw);
        l.last_head_yaw = s.f("lhead", l.head_yaw);
        l.walk_animation_progress = s.f("swing", 0.0);
        l.walk_animation_speed = s.f("amount", 0.0);
        l.last_walk_animation_speed = s.f("lamount", l.walk_animation_speed);
        l.damaged_timer = s.i("hurt", 0);
        l.death_ticks = s.i("death", 0);
        l.attack_animation_progress = s.f("attack", 0.0);
        l.last_attack_animation_progress = s.f("lattack", l.attack_animation_progress);
        if s.has("health") {
            l.health = s.f("health", 1.0);
        }
        if s.has("stuck") {
            l.stuck_arrows = s.i("stuck", 0);
        }
        if s.has("breath") {
            l.breath = s.i("breath", 300);
        }
        if let Some(n) = s.kv.get("cname") {
            l.custom_name = mc_jvm::JString::from(n.as_str());
        }
        if s.has("cnamevisible") {
            l.custom_name_visible = s.b("cnamevisible");
        }
        l.minion = s.b("minion");
    }
    // ST-5: an entity variant of a content pack (its texture and scale come from the registry)
    if let Some(key) = s.kv.get("variant") {
        crate::content_entities::apply(e, key);
    }
    if let Entity::Bat(b) = e {
        b.roosting = s.b("roosting");
    }
    // `ench=<level>` (EN): Protection <level> on every worn / held stack (the armour glint)
    fn enchanted(mut stack: ItemStack, level: i32) -> ItemStack {
        if level > 0 {
            mc_core::enchant::add_enchantment(&mut stack, 0, level);
        }
        stack
    }
    if let Entity::Player(p) = e {
        // RemoteClientPlayerEntity.setEquipment: slot 0 is the selected hotbar slot, 1..4 the armour (boots first)
        let stack = |key: &str| {
            let id = s.i(key, 0);
            (id > 0).then(|| enchanted(ItemStack::new(id, 1, s.i(&format!("{key}dmg"), 0)), s.i("ench", 0)))
        };
        p.selected_slot = 0;
        p.inventory.items[0] = stack("held");
        for (i, key) in ["boots", "legs", "chest", "helmet"].into_iter().enumerate() {
            p.inventory.armor[i] = stack(key);
        }
        p.base.sneaking = s.b("sneak");
        p.player_flags = s.i("pflags", 0) as i8;
        // (`Entity.isSprinting`: flag 3 of the synced byte, any entity's)
        p.base.sprinting = s.b("sprint");
    }
    if let Entity::PathMob(m) = e {
        m.base.sprinting = s.b("sprint");
        // MobEntity.setEquipment: the held item, boots, leggings, chestplate, helmet
        for (slot, key) in ["held", "boots", "legs", "chest", "helmet"].into_iter().enumerate() {
            let id = s.i(key, 0);
            m.living.equipment[slot] = (id > 0).then(|| enchanted(ItemStack::new(id, 1, s.i(&format!("{key}dmg"), 0)), s.i("ench", 0)));
        }
        match m.kind {
            MobKind::Pig => m.living.loot = Loot::Pig { saddled: s.b("saddled") },
            MobKind::Sheep => {
                m.living.loot = Loot::Sheep { sheared: s.b("sheared"), color: s.i("color", 0) };
                m.eat_grass_timer = s.i("eat", 0);
            }
            MobKind::Chicken => {
                m.flap_progress = s.f("flap", 0.0);
                m.last_flap_progress = s.f("lflap", m.flap_progress);
                m.flap_speed = s.f("flapspeed", 0.0);
                m.last_flap_speed = s.f("lflapspeed", m.flap_speed);
            }
            MobKind::Wolf => {
                let t = &mut m.tame;
                t.tamed = s.b("tamed");
                t.sitting = s.b("sitting");
                t.angry = s.b("angry");
                t.begging = s.b("begging");
                t.collar = s.i("collar", 14);
                t.health_data = s.f("hp", 20.0);
                t.wet = s.b("wet");
                t.shaking = s.b("shaking");
                t.shake_progress = s.f("shake", 0.0);
                t.last_shake_progress = s.f("lshake", t.shake_progress);
                t.head_roll = s.f("roll", 0.0);
                t.last_head_roll = s.f("lroll", t.head_roll);
            }
            MobKind::Ocelot => {
                m.tame.tamed = s.b("tamed");
                m.tame.sitting = s.b("sitting");
                m.tame.variant = s.i("cat", 0);
                m.base.sneaking = s.b("sneak");
                m.base.sprinting = s.b("sprint");
            }
            MobKind::Zombie | MobKind::ZombiePigman => {
                m.zombie_baby = s.b("baby");
                m.zombie_villager = m.kind == MobKind::Zombie && s.b("villager");
                m.zombie_conversion = s.i("converting", -1);
            }
            MobKind::Creeper => {
                m.creeper_powered = s.b("powered");
                let fuse = s.i("fuse", 0);
                m.living.creeper_fuse = (fuse > 0).then_some(fuse);
                m.living.creeper_last_fuse = s.i("lfuse", fuse);
            }
            MobKind::Enderman => {
                m.ender.carried_block = s.i("block", 0);
                m.ender.carried_meta = s.i("blockmeta", 0);
                m.living.ender_angry = s.b("angry");
            }
            // SpiderEntity.isClimbingWall (synced data 16, bit 0)
            MobKind::Spider | MobKind::CaveSpider => m.living.climbing_wall = s.b("climbing"),
            MobKind::Ghast => m.ghast.charging = s.b("charging") as i8,
            MobKind::Blaze => m.blaze.fire_active = s.b("fire"),
            MobKind::Villager => {
                m.vil.profession = s.i("profession", 0);
                // VOX: metadata index 17 (`vox_ext::view::unpack_meta`)
                let meta = s.i("vox", -1);
                if meta >= 0 {
                    use mc_core::vox_ext::{types::{flag, Prof}, view, VoxVillager};
                    let full = view::unpack_meta_ex(meta);
                    let (prof, level, sleeping, angry) = (full.prof, full.level, full.sleeping, full.angry);
                    let mut v = VoxVillager::fresh(m.vil.profession);
                    v.prof = Prof::from_id(prof).unwrap_or(Prof::Unemployed);
                    v.level = i32::from(level.max(1));
                    v.flags = if sleeping { flag::SLEEPING_NOW } else { 0 } | if angry { flag::ANGRY_NOW } else { 0 } | if full.fighting { flag::FIGHTING_NOW } else { 0 } | if full.casting { flag::CASTING_NOW } else { 0 };
                    // (alpha 2: the rank, the bandit bit and the activity byte, metadata 17 and 18)
                    crate::vox_show::apply_meta(&mut v, &full, s.i("voxact", 0).clamp(0, 255) as u8);
                    v.look = u8::try_from(s.i("voxlook", -1)).ok();
                    crate::vox_show::apply_intent(&mut v, s.i("voxint", 0).clamp(0, 255) as u8);
                    // (VOX fisher: metadata index 21, the bobber; its tick is the rebuild's, `net_client::entities`)
                    v.hook = s.i("voxhook", 0);
                    m.vil.vox = Some(mc_core::world::vox::share(v));
                }
            }
            MobKind::IronGolem => {
                m.vil.golem_attack_ticks = s.i("attackticks", 0);
                m.vil.golem_looking_ticks = s.i("rose", 0);
            }
            MobKind::Horse => {
                m.living.horse = Some(mc_core::entity::HorseState {
                    htype: s.i("htype", 0),
                    variant: s.i("variant", 0),
                    armor: s.i("armor", 0),
                    flags: s.i("flags", 0),
                    rear_counter: s.i("rear", 0),
                    ..Default::default()
                });
            }
            MobKind::Squid => {
                m.squid.tentacle_rotation = s.f("tentacle", 0.0);
                m.squid.body_pitch = s.f("bodypitch", 0.0);
                m.squid.body_roll = s.f("bodyroll", 0.0);
                m.squid.last_tentacle_rotation = s.f("ltentacle", m.squid.tentacle_rotation);
                m.squid.last_body_pitch = s.f("lbodypitch", m.squid.body_pitch);
                m.squid.last_body_roll = s.f("lbodyroll", m.squid.body_roll);
            }
            _ => {}
        }
    }
}
