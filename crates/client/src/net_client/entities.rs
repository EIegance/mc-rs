//! The entities the server tells the client about (`ClientWorld.forceEntity`): players, mobs, items, projectiles, vehicles. Each
//! is a `mc_core` entity built the way the screenshot-oracle scenes build theirs (`scene_entities::make` / `pin`: the fields the
//! renderers read), then moved by the packets only - no server logic runs on them. Between packets they interpolate as
//! `lerpPositionAndAngles` (3 steps) and animate their limbs and body as `LivingEntity` does on the client.

use crate::scene_entities::{make, pin, Spec};
use mc_core::entity::Entity;
use mc_core::item::ItemStack;
use mc_core::world::client_ticks::ClientParticle;
use mc_core::world::World;
use mc_net::packets::{SyncedEntry, SyncedValue};
use mc_net::NetItem;
use std::collections::{BTreeMap, HashMap};

/// An `ItemStack` from the wire.
pub fn stack_of(i: &Option<NetItem>) -> Option<ItemStack> {
    i.as_ref().map(|n| {
        let mut s = ItemStack::new(n.id, n.size, n.metadata);
        s.nbt = n.nbt.as_ref().map(|c| c.compound.clone());
        s
    })
}

/// The wire form of a stack (`Packet.writeItemStack`).
pub fn net_item(s: &ItemStack) -> NetItem {
    NetItem { id: s.id, size: s.size, metadata: s.metadata, nbt: s.nbt.clone().map(|c| mc_core::nbt::NamedCompound { name: c.name.clone(), compound: c }) }
}

/// The scene-line kind of a mob's type id (`Entities.create`), None for those the client cannot draw yet.
pub fn mob_kind(type_id: i32) -> Option<&'static str> {
    Some(match type_id {
        50 => "creeper",
        51 => "skeleton",
        52 => "spider",
        54 => "zombie",
        55 => "slime",
        56 => "ghast",
        57 => "pigman",
        58 => "enderman",
        59 => "cavespider",
        60 => "silverfish",
        61 => "blaze",
        62 => "magmacube",
        65 => "bat",
        66 => "witch",
        90 => "pig",
        91 => "sheep",
        92 => "cow",
        93 => "chicken",
        94 => "squid",
        95 => "wolf",
        96 => "mooshroom",
        97 => "snowgolem",
        98 => "ocelot",
        99 => "irongolem",
        100 => "horse",
        120 => "villager",
        _ => return None,
    })
}

/// The scene-line kind of a spawned object (`handleAddEntity`'s `packet.type`).
fn object_kind(type_id: i32) -> Option<&'static str> {
    Some(match type_id {
        2 => "item",
        50 => "tnt",
        60 => "arrow",
        61 => "snowball",
        62 => "egg",
        63 => "fireball",
        64 => "smallfireball",
        65 => "pearl",
        73 => "potion",
        75 => "xpbottle",
        _ => return None,
    })
}

pub struct RemoteEntity {
    pub id: i32,
    pub kind: String,
    pub name: String,
    pub data: BTreeMap<i32, SyncedValue>,
    pub entity: Entity,
    /// `lastKnownX / Y / Z` in 1/32 blocks (the moves are deltas on them).
    pub known: (i32, i32, i32),
    steps: i32,
    target: (f64, f64, f64, f32, f32),
    equipment: [Option<ItemStack>; 5],
    /// Not drawn until the data that decides what it is has arrived (a dropped item's stack).
    pub hidden: bool,
    /// The object's type (spawn packet), for the log and the debug screen.
    pub object_type: i32,
    swinging: bool,
    swing_ticks: i32,
    creeper_state: i32,
}

/// `Entity.lerpPositionAndAngles` of an entity that is not a living one sets the position at once (only a living entity eases over the
/// steps): an item, which the game also ticks, is put where the packet says.
fn snap_item(r: &mut RemoteEntity) {
    if let Entity::Item(it) = &mut r.entity {
        let t = r.target;
        it.base.set_position(t.0, t.1, t.2);
        r.steps = 0;
    }
}

fn byte(d: &BTreeMap<i32, SyncedValue>, i: i32) -> Option<i32> {
    match d.get(&i) {
        Some(SyncedValue::Byte(b)) => Some(*b as i32),
        _ => None,
    }
}

fn int(d: &BTreeMap<i32, SyncedValue>, i: i32) -> Option<i32> {
    match d.get(&i) {
        Some(SyncedValue::Int(b)) => Some(*b),
        Some(SyncedValue::Byte(b)) => Some(*b as i32),
        Some(SyncedValue::Short(b)) => Some(*b as i32),
        _ => None,
    }
}

fn float(d: &BTreeMap<i32, SyncedValue>, i: i32) -> Option<f32> {
    match d.get(&i) {
        Some(SyncedValue::Float(b)) => Some(*b),
        _ => None,
    }
}

/// The scene line's `key=value` pairs for the data the entity has (`DataWatcher` ids of 1.6.4).
fn kv_of(kind: &str, d: &BTreeMap<i32, SyncedValue>) -> BTreeMap<String, String> {
    let mut kv = BTreeMap::new();
    let mut put = |k: &str, v: String| {
        kv.insert(k.to_string(), v);
    };
    let flags = byte(d, 0).unwrap_or(0);
    if flags & 1 != 0 {
        put("onfire", "1".into());
    }
    if flags & 2 != 0 {
        put("sneak", "1".into());
    }
    if flags & 8 != 0 {
        put("sprint", "1".into());
    }
    if flags & 32 != 0 {
        put("invisible", "1".into());
    }
    if let Some(h) = float(d, 6) {
        put("health", h.to_string());
    }
    if let Some(a) = byte(d, 9) {
        put("stuck", a.to_string());
    }
    if let Some(SyncedValue::Str(n)) = d.get(&10) {
        let n = n.to_string();
        if !n.is_empty() {
            put("cname", n);
            put("cnamevisible", byte(d, 11).unwrap_or(0).to_string());
        }
    }
    let age = int(d, 12).unwrap_or(0);
    match kind {
        "pig" => {
            put("age", age.to_string());
            put("saddled", (byte(d, 16).unwrap_or(0) & 1).to_string());
        }
        "sheep" => {
            put("age", age.to_string());
            let v = byte(d, 16).unwrap_or(0);
            put("color", (v & 15).to_string());
            put("sheared", ((v & 16 != 0) as i32).to_string());
        }
        "cow" | "mooshroom" | "chicken" => put("age", age.to_string()),
        "wolf" => {
            put("age", age.to_string());
            let v = byte(d, 16).unwrap_or(0);
            put("sitting", (v & 1).to_string());
            put("angry", ((v & 2 != 0) as i32).to_string());
            put("tamed", ((v & 4 != 0) as i32).to_string());
            put("begging", byte(d, 19).unwrap_or(0).to_string());
            put("collar", (byte(d, 20).unwrap_or(14) & 15).to_string());
            put("hp", float(d, 18).unwrap_or(20.0).to_string());
        }
        "ocelot" => {
            put("age", age.to_string());
            let v = byte(d, 16).unwrap_or(0);
            put("sitting", ((v & 1 != 0) as i32).to_string());
            put("tamed", ((v & 4 != 0) as i32).to_string());
            put("cat", byte(d, 18).unwrap_or(0).to_string());
        }
        "creeper" => {
            put("powered", byte(d, 17).unwrap_or(0).to_string());
        }
        "skeleton" => {
            if byte(d, 13).unwrap_or(0) == 1 {
                put("wither", "1".into());
            }
        }
        "zombie" | "pigman" => {
            put("baby", ((byte(d, 12).unwrap_or(0) == 1) as i32).to_string());
            put("villager", ((byte(d, 13).unwrap_or(0) == 1) as i32).to_string());
            if byte(d, 14).unwrap_or(0) == 1 {
                put("converting", "300".into());
            }
        }
        "slime" | "magmacube" => put("size", byte(d, 16).unwrap_or(1).to_string()),
        "enderman" => {
            put("block", byte(d, 16).unwrap_or(0).to_string());
            put("angry", ((byte(d, 18).unwrap_or(0) != 0) as i32).to_string());
        }
        "ghast" => put("charging", byte(d, 16).unwrap_or(0).to_string()),
        "blaze" => put("fire", (byte(d, 16).unwrap_or(0) & 1).to_string()),
        "villager" => {
            put("age", age.to_string());
            put("profession", int(d, 16).unwrap_or(0).to_string());
        }
        "bat" => put("roosting", (byte(d, 16).unwrap_or(0) & 1).to_string()),
        "horse" => {
            put("age", age.to_string());
            put("flags", int(d, 16).unwrap_or(0).to_string());
            put("htype", byte(d, 19).unwrap_or(0).to_string());
            put("variant", int(d, 20).unwrap_or(0).to_string());
            put("armor", int(d, 22).unwrap_or(0).to_string());
        }
        "item" => {
            if let Some(SyncedValue::Item(Some(i))) = d.get(&10) {
                put("id", i.id.to_string());
                put("count", i.size.to_string());
                put("dmg", i.metadata.to_string());
            }
        }
        "potion" => {}
        _ => {}
    }
    kv
}

fn spec(index: i32, kind: &str, pos: (f64, f64, f64), kv: &BTreeMap<String, String>, extra: &[(&str, String)]) -> Spec {
    let mut m: HashMap<String, String> = kv.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    for (k, v) in extra {
        m.insert((*k).to_string(), v.clone());
    }
    Spec { index: index.max(0) as usize, kind: kind.to_string(), pos, kv: m }
}

fn living_of(e: &mut Entity) -> Option<&mut mc_core::entity::LivingBase> {
    match e {
        Entity::PathMob(m) => Some(&mut m.living),
        Entity::Bat(m) => Some(&mut m.living),
        Entity::Player(p) => Some(&mut p.living),
        _ => None,
    }
}

fn living_ref(e: &Entity) -> Option<&mc_core::entity::LivingBase> {
    match e {
        Entity::PathMob(m) => Some(&m.living),
        Entity::Bat(m) => Some(&m.living),
        Entity::Player(p) => Some(&p.living),
        _ => None,
    }
}

fn wrap_degrees(a: f32) -> f32 {
    let mut a = a % 360.0;
    if a >= 180.0 {
        a -= 360.0;
    }
    if a < -180.0 {
        a += 360.0;
    }
    a
}

/// The projectiles the client moves itself between the server's packets (`ThrownEntity`, `ArrowEntity`, the fireballs, `FireworksEntity`
/// tick on the client): their position packets set the place at once (`Entity.lerpPositionAndAngles`) instead of easing towards it.
fn simulated(e: &Entity) -> bool {
    matches!(e, Entity::Thrown(_) | Entity::Arrow(_) | Entity::Fireball(_) | Entity::Firework(_))
}

/// `Entity.setRotation(yaw, pitch)` of the entities that keep a pitch of their own.
fn set_rotation(e: &mut Entity, yaw: f32, pitch: f32) {
    e.base_mut().yaw = yaw % 360.0;
    let p = pitch % 360.0;
    match e {
        Entity::Thrown(t) => t.pitch = p,
        Entity::Arrow(a) => a.pitch = p,
        Entity::Fireball(f) => f.pitch = p,
        Entity::Firework(f) => f.pitch = p,
        _ => {}
    }
}

fn pitch_of(e: &Entity) -> f32 {
    match e {
        Entity::Thrown(t) => t.pitch,
        Entity::Arrow(a) => a.pitch,
        Entity::Fireball(f) => f.pitch,
        Entity::Firework(f) => f.pitch,
        Entity::PathMob(m) => m.living.pitch,
        Entity::Bat(m) => m.living.pitch,
        Entity::Player(p) => p.living.pitch,
        _ => 0.0,
    }
}

/// `Entity.lerpPositionAndAngles` of the base class (the arrow has its own that stops before the last part): the place and
/// rotation set at once, and an entity that then overlaps a block is lifted onto it.
fn place_at_once(world: &mut World, e: &mut Entity, x: f64, y: f64, z: f64, yaw: f32, pitch: f32) {
    let arrow = matches!(e, Entity::Arrow(_));
    e.base_mut().set_position(x, y, z);
    set_rotation(e, yaw, pitch);
    if arrow {
        return;
    }
    let s = e.base().shape;
    let boxes = world.get_block_collisions(&s.contract(0.03125, 0.0, 0.03125));
    if !boxes.is_empty() {
        let mut top = 0.0f64;
        for b in &boxes {
            if b.max_y > top {
                top = b.max_y;
            }
        }
        let y = y + (top - e.base().shape.min_y);
        e.base_mut().set_position(x, y, z);
    }
}

/// `lerpVelocity` of the projectile classes: the velocity, and - while no angle has been taken yet (`lastPitch` and `lastYaw` 0, as
/// the constructor leaves them) - the angles of its direction.
fn lerp_velocity(e: &mut Entity, v: (f64, f64, f64)) {
    {
        let b = e.base_mut();
        (b.velocity_x, b.velocity_y, b.velocity_z) = v;
    }
    let pi = (std::f64::consts::PI as f32) as f64;
    let angles = |v: (f64, f64, f64)| {
        let h = ((v.0 * v.0 + v.2 * v.2).sqrt()) as f32;
        let yaw = (mc_jvm::strict_trig::atan2(v.0, v.2) * 180.0 / pi) as f32;
        let pitch = (mc_jvm::strict_trig::atan2(v.1, h as f64) * 180.0 / pi) as f32;
        (yaw, pitch)
    };
    match e {
        Entity::Thrown(t) if t.last_pitch == 0.0 && t.last_yaw == 0.0 => {
            let (yaw, pitch) = angles(v);
            (t.base.yaw, t.last_yaw, t.pitch, t.last_pitch) = (yaw, yaw, pitch, pitch);
        }
        Entity::Arrow(a) if a.last_pitch == 0.0 && a.last_yaw == 0.0 => {
            let (yaw, pitch) = angles(v);
            (a.base.yaw, a.last_yaw, a.pitch, a.last_pitch) = (yaw, yaw, pitch, pitch);
            a.in_block_ticks = 0;
        }
        Entity::Firework(f) if f.last_pitch == 0.0 && f.last_yaw == 0.0 => {
            let (yaw, pitch) = angles(v);
            (f.base.yaw, f.last_yaw, f.pitch, f.last_pitch) = (yaw, yaw, pitch, pitch);
        }
        _ => {}
    }
}

/// The table.
pub struct Entities {
    pub map: BTreeMap<i32, RemoteEntity>,
    scratch: World,
    hover: mc_jvm::JavaRandom,
}

impl Default for Entities {
    fn default() -> Self {
        Self::new()
    }
}

impl Entities {
    pub fn new() -> Self {
        let mut w = World::new(true);
        for cx in 0..4 {
            for cz in 0..4 {
                w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
            }
        }
        Self { map: BTreeMap::new(), scratch: w, hover: mc_jvm::JavaRandom::new(crate::clock_seed()) }
    }

    /// Builds the entity of a scene line: made at a spot of the scratch world (the constructors look at the ground), pinned at its place.
    fn build(&mut self, s: &Spec) -> Option<Entity> {
        let at_origin = Spec { index: s.index, kind: s.kind.clone(), pos: (8.0, 64.0, 8.0), kv: s.kv.clone() };
        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut e = make(&mut self.scratch, &at_origin);
            pin(&mut e, s);
            e.base_mut().id = s.index as u64;
            e
        }));
        made.ok()
    }

    fn dynamic_kv(e: &Entity) -> Vec<(&'static str, String)> {
        let mut v = Vec::new();
        let b = e.base();
        v.push(("ticks", b.ticks.to_string()));
        v.push(("yaw", b.yaw.to_string()));
        if let Some(l) = living_ref(e) {
            v.push(("px", l.last_x.to_string()));
            v.push(("py", l.last_y.to_string()));
            v.push(("pz", l.last_z.to_string()));
            v.push(("pitch", l.pitch.to_string()));
            v.push(("lpitch", l.last_pitch.to_string()));
            v.push(("lyaw", l.last_yaw.to_string()));
            v.push(("body", l.body_yaw.to_string()));
            v.push(("lbody", l.last_body_yaw.to_string()));
            v.push(("head", l.head_yaw.to_string()));
            v.push(("lhead", l.last_head_yaw.to_string()));
            v.push(("swing", l.walk_animation_progress.to_string()));
            v.push(("amount", l.walk_animation_speed.to_string()));
            v.push(("lamount", l.last_walk_animation_speed.to_string()));
            v.push(("hurt", l.damaged_timer.to_string()));
            v.push(("death", l.death_ticks.to_string()));
            v.push(("attack", l.attack_animation_progress.to_string()));
            v.push(("lattack", l.last_attack_animation_progress.to_string()));
        }
        v
    }

    /// Makes (or remakes, with the animation state it had) the entity from its kind and data.
    fn rebuild(&mut self, id: i32) {
        let Some(r) = self.map.get(&id) else { return };
        let kv = kv_of(&r.kind, &r.data);
        let mut extra: Vec<(&str, String)> = Vec::new();
        let (b, old) = (r.entity.base(), &r.entity);
        let pos = (b.x, b.y, b.z);
        extra.extend(Self::dynamic_kv(old));
        if r.kind == "player" {
            extra.push(("name", r.name.clone()));
        }
        extra.push(("hover", (self.hover.next_float() * std::f32::consts::PI * 2.0).to_string()));
        let kind = r.kind.clone();
        let s = spec(id, &kind, pos, &kv, &extra);
        let eq = r.equipment.clone();
        if let Some(mut e) = self.build(&s) {
            Self::apply_equipment(&mut e, &eq);
            let r = self.map.get_mut(&id).expect("the entity");
            // (the rebuilt one keeps the net-id and the position the packets last set)
            let ng = r.entity.base().on_ground;
            e.base_mut().on_ground = ng;
            // (and the motion the spawn and velocity packets gave, which the game's own tick of an item goes on with)
            let (vx, vy, vz, ticks) = {
                let o = r.entity.base();
                (o.velocity_x, o.velocity_y, o.velocity_z, o.ticks)
            };
            let b = e.base_mut();
            b.velocity_x = vx;
            b.velocity_y = vy;
            b.velocity_z = vz;
            b.ticks = ticks;
            if let (Entity::Item(new), Entity::Item(old)) = (&mut e, &r.entity) {
                new.age = old.age;
                new.pickup_delay = old.pickup_delay;
            }
            // (an orb's value is in its spawn packet, not in its data: the rebuild keeps it)
            if let (Entity::XpOrb(new), Entity::XpOrb(old)) = (&mut e, &r.entity) {
                new.xp = old.xp;
                new.age = old.age;
                new.render_ticks = old.render_ticks;
            }
            r.entity = e;
            r.hidden = r.kind == "item" && !r.data.contains_key(&10);
        }
    }

    fn apply_equipment(e: &mut Entity, eq: &[Option<ItemStack>; 5]) {
        match e {
            Entity::Player(p) => {
                p.selected_slot = 0;
                p.inventory.items[0] = eq[0].clone();
                p.inventory.armor.clone_from_slice(&eq[1..5]);
            }
            Entity::PathMob(m) => {
                for (i, s) in eq.iter().enumerate() {
                    m.living.equipment[i] = s.clone();
                }
            }
            _ => {}
        }
    }

    fn insert(&mut self, id: i32, kind: &str, name: &str, entity: Entity, known: (i32, i32, i32), object_type: i32) {
        let b = entity.base();
        let target = (b.x, b.y, b.z, b.yaw, living_ref(&entity).map_or(0.0, |l| l.pitch));
        self.map.insert(
            id,
            RemoteEntity {
                id,
                kind: kind.to_string(),
                name: name.to_string(),
                data: BTreeMap::new(),
                entity,
                known,
                steps: 0,
                target,
                equipment: Default::default(),
                hidden: false,
                object_type,
                swinging: false,
                swing_ticks: 0,
                creeper_state: -1,
            },
        );
    }

    fn merge(&mut self, id: i32, entries: &Option<Vec<Option<SyncedEntry>>>) {
        let Some(r) = self.map.get_mut(&id) else { return };
        let Some(list) = entries else { return };
        for e in list.iter().flatten() {
            if let Some(v) = &e.value {
                r.data.insert(e.id, v.clone());
            }
        }
        if simulated(&r.entity) {
            // (a flying projectile keeps its state: only its synced flags change - an arrow's critical bit, data 16)
            let crit = byte(&r.data, 16).unwrap_or(0) & 1 != 0;
            if let Entity::Arrow(a) = &mut r.entity {
                a.critical = crit;
            }
            return;
        }
        self.rebuild(id);
        if let Some(r) = self.map.get_mut(&id) {
            if let Entity::PathMob(m) = &mut r.entity {
                // (the client's AI is off: the body turns as `LivingEntity.bodyMovement` does)
                m.living.ai_enabled = false;
            }
            // CreeperEntity: the state decides which way the fuse runs
            if r.kind == "creeper" {
                r.creeper_state = byte(&r.data, 16).unwrap_or(-1);
            }
        }
    }

    /// `handleAddMob`.
    #[allow(clippy::too_many_arguments)]
    pub fn add_mob(&mut self, id: i32, type_id: i32, pos: (i32, i32, i32), yaw: i8, pitch: i8, head: i8, data: &Option<Vec<Option<SyncedEntry>>>) -> bool {
        let Some(kind) = mob_kind(type_id) else { return false };
        let (x, y, z) = (pos.0 as f64 / 32.0, pos.1 as f64 / 32.0, pos.2 as f64 / 32.0);
        let extra = [
            ("yaw", (yaw as i32 * 360 / 256).to_string()),
            ("pitch", (pitch as i32 * 360 / 256).to_string()),
            ("head", (head as i32 * 360 / 256).to_string()),
            ("body", (yaw as i32 * 360 / 256).to_string()),
        ];
        let s = spec(id, kind, (x, y, z), &BTreeMap::new(), &extra);
        let Some(mut e) = self.build(&s) else { return false };
        if let Some(l) = living_of(&mut e) {
            l.ai_enabled = false;
        }
        self.insert(id, kind, "", e, pos, type_id);
        self.merge(id, data);
        true
    }

    /// `handleAddPlayer`.
    #[allow(clippy::too_many_arguments)]
    pub fn add_player(&mut self, id: i32, name: &str, pos: (i32, i32, i32), yaw: i8, pitch: i8, held: i32, data: &Option<Vec<Option<SyncedEntry>>>) {
        let (x, y, z) = (pos.0 as f64 / 32.0, pos.1 as f64 / 32.0, pos.2 as f64 / 32.0);
        let yawd = yaw as i32 * 360 / 256;
        let extra = [
            ("name", name.to_string()),
            ("yaw", yawd.to_string()),
            ("body", yawd.to_string()),
            ("head", yawd.to_string()),
            ("pitch", (pitch as i32 * 360 / 256).to_string()),
        ];
        let s = spec(id, "player", (x, y, z), &BTreeMap::new(), &extra);
        let Some(mut e) = self.build(&s) else { return };
        if let Entity::Player(p) = &mut e {
            // RemoteClientPlayerEntity: yOffset 0
            p.base.eye_height = 0.0;
            p.base.step_height = 0.0;
        }
        self.insert(id, "player", name, e, pos, 0);
        if let Some(r) = self.map.get_mut(&id) {
            r.equipment[0] = (held > 0).then(|| ItemStack::new(held, 1, 0));
            Self::apply_equipment(&mut r.entity, &r.equipment.clone());
        }
        self.merge(id, data);
    }

    /// `handleAddEntity`: false for the object types that are not drawn yet.
    #[allow(clippy::too_many_arguments)]
    pub fn add_object(&mut self, id: i32, type_id: i32, pos: (i32, i32, i32), yaw: i32, pitch: i32, vel: (i32, i32, i32), data: i32) -> bool {
        let (x, y, z) = (pos.0 as f64 / 32.0, pos.1 as f64 / 32.0, pos.2 as f64 / 32.0);
        // (`packet.yaw * 360 / 256.0F`)
        let yawd = (yaw * 360) as f32 / 256.0f32;
        let pitchd = (pitch * 360) as f32 / 256.0f32;
        let entity = match type_id {
            1 => Some(self.scratch.new_boat(x, y, z)),
            10 => Some(self.scratch.new_minecart(data, x, y, z)),
            76 => Some(Entity::Firework(mc_core::entity::FireworkEntity::new(x, y, z, None, self.scratch.entity_randoms))),
            other => {
                let Some(kind) = object_kind(other) else { return false };
                let extra = [("yaw", yawd.to_string()), ("pitch", pitchd.to_string()), ("hover", (self.hover.next_float() * std::f32::consts::PI * 2.0).to_string())];
                let mut kv = BTreeMap::new();
                if kind == "potion" {
                    kv.insert("potion".to_string(), data.to_string());
                }
                let s = spec(id, kind, (x, y, z), &kv, &extra);
                self.build(&s)
            }
        };
        let Some(mut e) = entity else { return false };
        {
            let b = e.base_mut();
            b.id = id.max(0) as u64;
            b.network_id = id;
            b.set_position(x, y, z);
            b.yaw = yawd;
        }
        // (the constructors leave the last angles 0; the packet's go into `pitch` / `yaw`)
        set_rotation(&mut e, yawd, pitchd);
        match &mut e {
            Entity::Thrown(t) => (t.last_yaw, t.last_pitch) = (0.0, 0.0),
            Entity::Arrow(a) => (a.last_yaw, a.last_pitch) = (0.0, 0.0),
            Entity::Fireball(f) => (f.last_yaw, f.last_pitch) = (0.0, 0.0),
            Entity::Firework(f) => (f.last_yaw, f.last_pitch) = (0.0, 0.0),
            _ => {}
        }
        // `handleAddEntity`: some types zero `packet.data` after the constructor used it; with data left above 0 the velocity packet's
        // values are taken (`lerpVelocity`)
        let v = (vel.0 as f64 / 8000.0, vel.1 as f64 / 8000.0, vel.2 as f64 / 8000.0);
        if let Entity::Fireball(f) = &mut e {
            // FireballEntity(world, x, y, z, ax, ay, az): the acceleration is the direction scaled to 0.1
            let len = (v.0 * v.0 + v.1 * v.1 + v.2 * v.2).sqrt() as f32 as f64;
            f.accel = (v.0 / len * 0.1, v.1 / len * 0.1, v.2 / len * 0.1);
        }
        let data = if matches!(type_id, 63 | 64 | 66 | 73 | 75 | 70 | 71 | 77 | 90) { 0 } else { data };
        if data > 0 {
            if let Entity::Arrow(a) = &mut e {
                // the shooter, when it is a living entity the client knows
                a.shooter = Some(data as u64);
                a.shooter_network_id = data;
            }
            if simulated(&e) {
                lerp_velocity(&mut e, v);
            } else {
                let b = e.base_mut();
                (b.velocity_x, b.velocity_y, b.velocity_z) = v;
            }
        }
        let kind = match type_id {
            1 => "boat".to_string(),
            10 => "minecart".to_string(),
            76 => "firework".to_string(),
            other => object_kind(other).unwrap_or("?").to_string(),
        };
        self.insert(id, &kind, "", e, pos, type_id);
        if let Some(r) = self.map.get_mut(&id) {
            r.hidden = kind == "item";
        }
        true
    }

    /// `handleAddExperienceOrb`.
    pub fn add_orb(&mut self, id: i32, pos: (i32, i32, i32), xp: i32) {
        let (x, y, z) = (pos.0 as f64 / 32.0, pos.1 as f64 / 32.0, pos.2 as f64 / 32.0);
        let kv: BTreeMap<String, String> = [("xp".to_string(), xp.to_string())].into_iter().collect();
        let s = spec(id, "xporb", (x, y, z), &kv, &[]);
        if let Some(e) = self.build(&s) {
            self.insert(id, "xporb", "", e, (pos.0, pos.1, pos.2), 0);
        }
    }

    /// `handleEntityData`.
    pub fn data(&mut self, id: i32, entries: &Option<Vec<Option<SyncedEntry>>>) {
        self.merge(id, entries);
    }

    pub fn remove(&mut self, id: i32) {
        self.map.remove(&id);
    }

    /// `handleEntityMove`: deltas on the last known position, 1/32 blocks.
    pub fn moved(&mut self, world: &mut World, id: i32, d: (i8, i8, i8), angles: Option<(i8, i8)>) {
        let Some(r) = self.map.get_mut(&id) else { return };
        r.known = (r.known.0 + d.0 as i32, r.known.1 + d.1 as i32, r.known.2 + d.2 as i32);
        let (x, y, z) = (r.known.0 as f64 / 32.0, r.known.1 as f64 / 32.0, r.known.2 as f64 / 32.0);
        let (yaw, pitch) = match angles {
            Some((yw, p)) => ((yw as i32 * 360) as f32 / 256.0f32, (p as i32 * 360) as f32 / 256.0f32),
            None => (r.entity.base().yaw, pitch_of(&r.entity)),
        };
        if simulated(&r.entity) {
            place_at_once(world, &mut r.entity, x, y, z, yaw, pitch);
            return;
        }
        r.target = (x, y, z, yaw, pitch);
        r.steps = 3;
        snap_item(r);
    }

    /// `handleEntityTeleport`.
    pub fn teleport(&mut self, world: &mut World, id: i32, pos: (i32, i32, i32), yaw: i8, pitch: i8) {
        let Some(r) = self.map.get_mut(&id) else { return };
        r.known = pos;
        if simulated(&r.entity) {
            place_at_once(
                world,
                &mut r.entity,
                pos.0 as f64 / 32.0,
                pos.1 as f64 / 32.0 + 0.015625,
                pos.2 as f64 / 32.0,
                (yaw as i32 * 360) as f32 / 256.0f32,
                (pitch as i32 * 360) as f32 / 256.0f32,
            );
            return;
        }
        r.target = (
            pos.0 as f64 / 32.0,
            pos.1 as f64 / 32.0 + 0.015625,
            pos.2 as f64 / 32.0,
            (yaw as i32 * 360) as f32 / 256.0f32,
            (pitch as i32 * 360) as f32 / 256.0f32,
        );
        r.steps = 3;
        snap_item(r);
    }

    /// `handleEntityHeadAngles`.
    pub fn head(&mut self, id: i32, head: i8) {
        if let Some(r) = self.map.get_mut(&id) {
            if let Some(l) = living_of(&mut r.entity) {
                l.head_yaw = (head as i32 * 360) as f32 / 256.0f32;
            }
        }
    }

    /// `handleEntityVelocity`.
    pub fn velocity(&mut self, id: i32, v: (i32, i32, i32)) {
        if let Some(r) = self.map.get_mut(&id) {
            let v = (v.0 as f64 / 8000.0, v.1 as f64 / 8000.0, v.2 as f64 / 8000.0);
            if simulated(&r.entity) {
                lerp_velocity(&mut r.entity, v);
            } else {
                let b = r.entity.base_mut();
                (b.velocity_x, b.velocity_y, b.velocity_z) = v;
            }
        }
    }

    /// `handleEntityEquipment` (`setEquipment`: 0 the hand, 1..4 the armour from the boots up).
    pub fn equipment(&mut self, id: i32, slot: i32, item: Option<ItemStack>) {
        let Some(r) = self.map.get_mut(&id) else { return };
        if !(0..5).contains(&slot) {
            return;
        }
        r.equipment[slot as usize] = item;
        let eq = r.equipment.clone();
        Self::apply_equipment(&mut r.entity, &eq);
    }

    /// `handleEntityAnimation`.
    pub fn animation(&mut self, id: i32, action: i32) {
        let Some(r) = self.map.get_mut(&id) else { return };
        match action {
            1 => {
                if !r.swinging || r.swing_ticks >= 4 || r.swing_ticks < 0 {
                    r.swing_ticks = -1;
                    r.swinging = true;
                }
            }
            2 => {
                if let Some(l) = living_of(&mut r.entity) {
                    l.damaged_timer = 10;
                }
            }
            _ => {}
        }
    }

    /// `handleEntityEvent` -> `doEvent`.
    pub fn event(&mut self, id: i32, event: i8) {
        let Some(r) = self.map.get_mut(&id) else { return };
        match event {
            2 => {
                if let Some(l) = living_of(&mut r.entity) {
                    l.walk_animation_speed = 1.5;
                    l.damaged_timer = 10;
                }
            }
            3 => {
                if let Some(l) = living_of(&mut r.entity) {
                    l.health = 0.0;
                }
            }
            10 => {
                if let Entity::PathMob(m) = &mut r.entity {
                    m.eat_grass_timer = 40;
                }
            }
            _ => {}
        }
    }

    /// One client tick of every entity: the interpolation of `LivingEntity.onLivingUpdate` and `Entity.onUpdate`, the limbs, the
    /// swing, the hurt and death timers.
    pub fn tick(&mut self, world: &mut World) -> Vec<ClientParticle> {
        // what an arrow can run into: the boxes of the entities that `hasCollision()`
        let boxes: Vec<(u64, mc_core::entity::Aabb)> = self
            .map
            .values()
            .filter(|r| matches!(r.entity, Entity::PathMob(_) | Entity::Bat(_) | Entity::Player(_) | Entity::Boat(_) | Entity::Minecart(_)))
            .map(|r| (r.entity.base().id, r.entity.base().shape))
            .collect();
        let mut particles = Vec::new();
        for r in self.map.values_mut() {
            // World.tickEntity: the position before the tick is what the renderers interpolate from
            {
                let b = r.entity.base_mut();
                (b.prev_x, b.prev_y, b.prev_z) = (b.x, b.y, b.z);
            }
            if simulated(&r.entity) {
                r.entity.base_mut().ticks += 1;
                particles.extend(world.client_tick_projectile(&mut r.entity, &boxes));
                continue;
            }
            let swinging = &mut r.swinging;
            let swing_ticks = &mut r.swing_ticks;
            let target = r.target;
            let steps = &mut r.steps;
            let e = &mut r.entity;
            e.base_mut().ticks += 1;
            // Entity.baseTick: the previous values
            let (x0, y0, z0, yaw0) = {
                let b = e.base();
                (b.x, b.y, b.z, b.yaw)
            };
            if let Some(l) = living_of(e) {
                l.last_x = x0;
                l.last_y = y0;
                l.last_z = z0;
                l.last_yaw = yaw0;
                l.last_pitch = l.pitch;
                l.last_body_yaw = l.body_yaw;
                l.last_head_yaw = l.head_yaw;
                l.last_attack_animation_progress = l.attack_animation_progress;
            }
            // the interpolation towards the last packet
            if *steps > 0 {
                let n = *steps as f64;
                let b = e.base_mut();
                let (nx, ny, nz) = (b.x + (target.0 - b.x) / n, b.y + (target.1 - b.y) / n, b.z + (target.2 - b.z) / n);
                let yaw = b.yaw + wrap_degrees(target.3 - b.yaw) / *steps as f32;
                b.set_position(nx, ny, nz);
                b.yaw = yaw;
                if let Some(l) = living_of(e) {
                    l.pitch += (target.4 - l.pitch) / *steps as f32;
                }
                *steps -= 1;
            }
            let (x, z, yaw, on_ground) = {
                let b = e.base();
                (b.x, b.z, b.yaw, b.on_ground)
            };
            if let Some(l) = living_of(e) {
                if l.damaged_timer > 0 {
                    l.damaged_timer -= 1;
                }
                if l.health <= 0.0 && l.death_ticks < 20 {
                    l.death_ticks += 1;
                }
                // LivingEntity.updateArmSwingProgress
                if *swinging {
                    *swing_ticks += 1;
                    if *swing_ticks >= 8 {
                        *swing_ticks = 0;
                        *swinging = false;
                    }
                } else {
                    *swing_ticks = 0;
                }
                l.attack_animation_progress = *swing_ticks as f32 / 8.0f32;
                // the limbs
                l.last_walk_animation_speed = l.walk_animation_speed;
                let dx = x - l.last_x;
                let dz = z - l.last_z;
                let mut s = (dx * dx + dz * dz).sqrt() as f32 * 4.0f32;
                if s > 1.0 {
                    s = 1.0;
                }
                l.walk_animation_speed += (s - l.walk_animation_speed) * 0.4f32;
                l.walk_animation_progress += l.walk_animation_speed;
                // the body: LivingEntity.bodyMovement
                let d = (dx * dx + dz * dz) as f32;
                let mut body = l.body_yaw;
                if d > 0.0025000002f32 {
                    body = (dz.atan2(dx) as f32) * 180.0f32 / std::f32::consts::PI - 90.0f32;
                }
                if l.attack_animation_progress > 0.0 {
                    body = yaw;
                }
                let _ = on_ground;
                l.body_yaw += wrap_degrees(body - l.body_yaw) * 0.3f32;
                let mut turn = wrap_degrees(yaw - l.body_yaw);
                let flip = !(-90.0f32..90.0f32).contains(&turn);
                let _ = flip;
                turn = turn.clamp(-75.0, 75.0);
                l.body_yaw = yaw - turn;
                if turn * turn > 2500.0f32 {
                    l.body_yaw += turn * 0.2f32;
                }
                while yaw - l.last_yaw < -180.0 {
                    l.last_yaw -= 360.0;
                }
                while yaw - l.last_yaw >= 180.0 {
                    l.last_yaw += 360.0;
                }
                while l.body_yaw - l.last_body_yaw < -180.0 {
                    l.last_body_yaw -= 360.0;
                }
                while l.body_yaw - l.last_body_yaw >= 180.0 {
                    l.last_body_yaw += 360.0;
                }
                while l.pitch - l.last_pitch < -180.0 {
                    l.last_pitch -= 360.0;
                }
                while l.pitch - l.last_pitch >= 180.0 {
                    l.last_pitch += 360.0;
                }
                while l.head_yaw - l.last_head_yaw < -180.0 {
                    l.last_head_yaw -= 360.0;
                }
                while l.head_yaw - l.last_head_yaw >= 180.0 {
                    l.last_head_yaw += 360.0;
                }
            }
            if let (Entity::PathMob(m), "creeper") = (&mut *e, r.kind.as_str()) {
                // CreeperEntity.onUpdate: the fuse runs with the state, 30 ticks at most
                let state = r.creeper_state;
                let mut fuse = m.living.creeper_fuse.unwrap_or(0) + state;
                fuse = fuse.clamp(0, 30);
                m.living.creeper_fuse = (fuse > 0).then_some(fuse);
            }
            // (an item's `age` counts in `ItemEntity.tick`, which the game runs: `World::client_item_tick`)
        }
        particles
    }

    /// What to draw this frame.
    pub fn iter(&self) -> impl Iterator<Item = &Entity> {
        self.map.values().filter(|r| !r.hidden).map(|r| &r.entity)
    }

    /// What to draw this frame, cloned.
    pub fn list(&self) -> Vec<Entity> {
        self.map.values().filter(|r| !r.hidden).map(|r| r.entity.clone()).collect()
    }
}
