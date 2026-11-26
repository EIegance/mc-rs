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
        // (an id that is neither registered nor one of the placeholder ranges, e.g. the vanilla gap 422..2255: the stack operations of a click,
        // a drag or a shift-click look its item up and would panic on it; it is the placeholder "unknown item" here, size and damage kept)
        let id = if mc_core::item::by_id(n.id).is_some() { n.id } else { UNKNOWN_STACK_ID };
        let mut s = ItemStack::new(id, n.size, n.metadata);
        // (the tag keeps the name it was written under, "tag": `NbtCompound.equals` compares names, so a stack read from the wire matches the
        // server's own copy of the item, e.g. the anvil's result against what the client works out)
        s.nbt = n.nbt.as_ref().map(|c| {
            let mut tag = c.compound.clone();
            tag.name = c.name.clone();
            tag
        });
        s
    })
}

/// The id a stack from the wire gets when its own is unknown to this build and outside the placeholder ranges (crash audit 1115 #10).
const UNKNOWN_STACK_ID: i32 = 2300;

/// The wire form of a stack (`Packet.writeItemStack`).
pub fn net_item(s: &ItemStack) -> NetItem {
    NetItem { id: s.id, size: s.size, metadata: s.metadata, nbt: s.nbt.clone().map(|c| mc_core::nbt::NamedCompound { name: c.name.clone(), compound: c }) }
}

/// `packet.yaw * 360 / 256.0F`: an angle byte of a spawn packet as degrees (the product is an `int`, the division is in `float`).
pub fn angle_of(byte: i8) -> f32 {
    (byte as i32 * 360) as f32 / 256.0f32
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
        63 => "dragon",
        64 => "wither",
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
/// The `RemoteEntity::kind` of a marker ([`Entities::add_unknown`]): it is never rebuilt from synced data and never ticked on its own.
pub const UNKNOWN_KIND: &str = "unknown";

fn object_kind(type_id: i32) -> Option<&'static str> {
    Some(match type_id {
        2 => "item",
        50 => "tnt",
        51 => "crystal",
        60 => "arrow",
        61 => "snowball",
        62 => "egg",
        63 => "fireball",
        64 => "smallfireball",
        65 => "pearl",
        66 => "witherskull",
        70 => "fallingblock",
        72 => "eye",
        73 => "potion",
        75 => "xpbottle",
        90 => "bobber",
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
    /// 0.015625 after a teleport (the original puts the entity 1/64 higher then), else 0: what `MCRS|Prec` adds to the y of the position.
    y_bias: f64,
    equipment: [Option<ItemStack>; 5],
    /// Not drawn until the data that decides what it is has arrived (a dropped item's stack).
    pub hidden: bool,
    /// The object's type (spawn packet), for the log and the debug screen.
    pub object_type: i32,
    swinging: bool,
    swing_ticks: i32,
    creeper_state: i32,
    /// `RemoteClientPlayerEntity.usingItem`: the item in use has been taken from the synced flag.
    using_item: bool,
    /// `PlayerEntity.itemUseTimer` of that item: counts down while it is in use, below 0 too (the body's `item_use_timer` stops at 0).
    use_count: i32,
    /// Where the entity stands in `World.entities` (`ClientWorld.forceEntity` appends it when its spawn packet comes): the order
    /// `WorldRenderer.renderEntities` draws in. A respawned id (the old one removed) goes to the end.
    pub seq: u64,
}

/// What `handleEntityMove` / `handleEntityTeleport` call: `entity.lerpPositionAndAngles(x, y, z, yaw, pitch, 3)`. A living entity
/// eases over the 3 steps (`LivingEntity`, `RemoteClientPlayerEntity`), a minecart over 3 + 2, a boat as `BoatEntity` says; the
/// projectiles and every other entity (`Entity` itself) are put there at once.
fn lerp_position_and_angles(world: &mut World, r: &mut RemoteEntity, x: f64, y: f64, z: f64, yaw: f32, pitch: f32) {
    match &mut r.entity {
        Entity::Boat(b) => World::boat_lerp_position_and_angles(b, x, y, z, yaw, pitch, 3),
        Entity::Minecart(_) => {
            r.target = (x, y, z, yaw, pitch);
            r.steps = 3 + 2;
        }
        Entity::PathMob(_) | Entity::Bat(_) | Entity::Player(_) => {
            r.target = (x, y, z, yaw, pitch);
            r.steps = 3;
        }
        // FishingBobberEntity.lerpPositionAndAngles: the target and 3 steps (its own tick eases towards it)
        Entity::Bobber(b) => b.lerp_position_and_angles(x, y, z, yaw, pitch, 3),
        e => {
            place_at_once(world, e, x, y, z, yaw, pitch);
            r.steps = 0;
        }
    }
}

pub(super) fn byte(d: &BTreeMap<i32, SyncedValue>, i: i32) -> Option<i32> {
    match d.get(&i) {
        Some(SyncedValue::Byte(b)) => Some(*b as i32),
        _ => None,
    }
}

pub(super) fn int(d: &BTreeMap<i32, SyncedValue>, i: i32) -> Option<i32> {
    match d.get(&i) {
        Some(SyncedValue::Int(b)) => Some(*b),
        Some(SyncedValue::Byte(b)) => Some(*b as i32),
        Some(SyncedValue::Short(b)) => Some(*b as i32),
        _ => None,
    }
}

pub(super) fn float(d: &BTreeMap<i32, SyncedValue>, i: i32) -> Option<f32> {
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
    // (the burning flag: `Entity.isOnFire` on a client is `getFlag(0)`, the timer stays 0 there - see scene_entities)
    if flags & 1 != 0 {
        put("burning", "1".into());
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
    // LivingEntity.getBreath: the air (data 1, a short), which the client counts down under water between the server's packets
    if let Some(a) = int(d, 1) {
        put("breath", a.to_string());
    }
    // MobEntity: the custom name (10) and `getCustomNameVisibility` (11, true only for 1)
    if let Some(SyncedValue::Str(n)) = d.get(&10) {
        let n = n.to_string();
        if !n.is_empty() {
            put("cname", n);
        }
    }
    if let Some(v) = byte(d, 11) {
        put("cnamevisible", (v == 1).to_string());
    }
    // ST-5: the key of the content pack's entity variant the mob is
    if let Some(SyncedValue::Str(k)) = d.get(&crate::content_entities::VARIANT_DATA) {
        put("variant", k.to_string());
    }
    // VOX-CLERIC-SUMMON: a spectral minion (byte 29, only from a server with the overhaul on)
    if byte(d, 29) == Some(1) {
        put("minion", "1".into());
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
            put("blockmeta", byte(d, 17).unwrap_or(0).to_string());
            put("angry", ((byte(d, 18).unwrap_or(0) != 0) as i32).to_string());
        }
        // SpiderEntity.isClimbingWall: data 16, bit 0 (`isClimbing()` of the client's physics)
        "spider" | "cavespider" => put("climbing", (byte(d, 16).unwrap_or(0) & 1).to_string()),
        "ghast" => put("charging", byte(d, 16).unwrap_or(0).to_string()),
        "blaze" => put("fire", (byte(d, 16).unwrap_or(0) & 1).to_string()),
        "villager" => {
            put("age", age.to_string());
            put("profession", int(d, 16).unwrap_or(0).to_string());
            // VOX: metadata index 17 (profession, level, sleeping, angry; `vox_ext::view::pack_meta`), only from a server with the overhaul on
            if let Some(v) = int(d, mc_core::vox_ext::view::META_INDEX as i32) {
                put("vox", v.to_string());
                // (alpha 2: metadata index 18, the activity byte)
                put("voxact", byte(d, mc_core::vox_ext::view::META_ACTIVITY as i32).unwrap_or(0).to_string());
                // (AI-4: metadata index 20, the intent byte; an older server sends none)
                // (the fixed look, metadata 19: the face; an older server sends none)
                if let Some(l) = byte(d, mc_core::vox_ext::view::META_LOOK as i32) {
                    put("voxlook", l.rem_euclid(256).to_string());
                }
                put("voxint", byte(d, mc_core::vox_ext::view::META_INTENT as i32).unwrap_or(0).rem_euclid(256).to_string());
                // (VOX fisher: metadata index 21, the bobber; an older server sends none)
                put("voxhook", int(d, mc_core::vox_ext::view::META_HOOK as i32).unwrap_or(0).to_string());
            }
        }
        "bat" => put("roosting", (byte(d, 16).unwrap_or(0) & 1).to_string()),
        // PlayerEntity: synced byte 16, bit 1 hides the cape (`hidesCape`)
        "player" => put("pflags", byte(d, 16).unwrap_or(0).to_string()),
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
/// DEEP-ENTITIES: whether the client has nothing to stand an entity on. In a world with a Deep (or a high band) the server sends the band sections
/// of a vertical window round the player only (`proto2_net::wanted`), while it tells the player about every entity of the chunk columns in view.
/// The blocks of a band section the client lacks read as air, so an item or an orb the client moves between the server's packets fell through
/// the missing floor (at rest the server sends it nothing but a nil move every 60 ticks, which put it back: it was seen at its place for a
/// tick in 60 and under the world the rest of the time). An entity whose row and the row under it are both band rows (outside 0..256, inside the
/// world) with no section of the band at either does not move until the server's sections arrive; the server's packets still place it. The core
/// band (rows 0..255), a world with vanilla bounds and an entity outside the world's rows are the unchanged vanilla paths.
pub(crate) fn band_rows_unsent(world: &World, b: &mc_core::entity::EntityBase) -> bool {
    let bounds = world.bounds();
    if bounds.is_vanilla() {
        return false;
    }
    let feet = b.shape.min_y.floor();
    if !feet.is_finite() || feet < f64::from(bounds.min_y) || feet >= f64::from(bounds.max_y) {
        return false;
    }
    let feet = feet as i32;
    if (0..256).contains(&feet) || (0..256).contains(&(feet - 1)) || !bounds.contains_y(feet - 1) {
        return false;
    }
    let Some(c) = world.chunk(b.x.floor() as i32 >> 4, b.z.floor() as i32 >> 4) else { return false };
    c.section_at(feet).is_none() && c.section_at(feet - 1).is_none()
}

fn simulated(e: &Entity) -> bool {
    matches!(e, Entity::Thrown(_) | Entity::Arrow(_) | Entity::Fireball(_) | Entity::Firework(_) | Entity::EnderEye(_) | Entity::FallingBlock(_) | Entity::Bobber(_))
}

/// `Entity.setRotation(yaw, pitch)` of the entities that keep a pitch of their own.
fn set_rotation(e: &mut Entity, yaw: f32, pitch: f32) {
    e.base_mut().yaw = yaw % 360.0;
    let p = pitch % 360.0;
    match e {
        Entity::Thrown(t) => t.pitch = p,
        Entity::Bobber(t) => t.pitch = p,
        Entity::Arrow(a) => a.pitch = p,
        Entity::Fireball(f) => f.pitch = p,
        Entity::Firework(f) => f.pitch = p,
        Entity::EnderEye(f) => f.pitch = p,
        Entity::Minecart(m) => m.pitch = p,
        Entity::Boat(b) => b.pitch = p,
        _ => {}
    }
}

fn pitch_of(e: &Entity) -> f32 {
    match e {
        Entity::Thrown(t) => t.pitch,
        Entity::Bobber(t) => t.pitch,
        Entity::Arrow(a) => a.pitch,
        Entity::Fireball(f) => f.pitch,
        Entity::Firework(f) => f.pitch,
        Entity::EnderEye(f) => f.pitch,
        Entity::Minecart(m) => m.pitch,
        Entity::Boat(b) => b.pitch,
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
        // (`double d3 = 0.0D` in the original: the top of the highest box over 0. Below y 0 - the Deep - every box tops out under 0, `top` stayed 0
        // and an item or orb placed by a server's move packet that overlapped the floor by the packet's rounding was lifted up to y 0, 50 to 125
        // blocks, into the rock of the core band: the items that were "invisible", flung "everywhere" in a farm. From the lowest value, the
        // answer for every box above 0 is the same.)
        let mut top = f64::NEG_INFINITY;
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
    if let Entity::Bobber(b) = e {
        // FishingBobberEntity.lerpVelocity: no angles are taken from it
        b.lerp_velocity(v.0, v.1, v.2);
        return;
    }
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
        Entity::EnderEye(f) if f.last_pitch == 0.0 && f.last_yaw == 0.0 => {
            let (yaw, pitch) = angles(v);
            (f.base.yaw, f.last_yaw, f.pitch, f.last_pitch) = (yaw, yaw, pitch, pitch);
        }
        _ => {}
    }
}

/// The thrower of a fishing bobber.
fn thrower_of(e: &Entity) -> Option<u64> {
    match e {
        Entity::Bobber(b) => Some(b.thrower),
        _ => None,
    }
}

/// `Item.getUseDuration` of what a player can be using: a bow and a sword 72000, the rest (food, a potion, milk) 32.
fn use_duration(id: i32) -> i32 {
    match id {
        261 | 267 | 268 | 272 | 276 | 283 => 72000,
        _ => 32,
    }
}

/// The table.
pub struct Entities {
    pub map: super::entity_table::EntityTable,
    scratch: World,
    /// MOB-WALL-SNAP (`entity_net_smooth`): set by the connection at login from the setting; the bodies are not carried into blocks. False is vanilla.
    pub smooth: bool,
    hover: mc_jvm::JavaRandom,
    /// The player's own entity id (it is not in the table).
    pub own_id: Option<i32>,
    /// The local rider's `(forwardSpeed, yaw)` while the player rides a boat: what `BoatEntity.tick` reads.
    pub local_ride: Option<(f32, f32)>,
    /// `bp_boats`: the local rider's sideways input (the left key positive), beside [`Entities::local_ride`]'s forward one.
    pub local_ride_side: f32,
    /// `bp_boats`: the move of the boat the local player drives, for the server (`MCRS|Vehicle`), taken by the connection after the tick.
    pub vehicle_out: Option<mc_net::vehicle_channel::VehicleMove>,
    /// `MCRS|Vehicle`: the counter of the moves sent, and the last counter a correction snapped the boat at (DS1: the corrections of moves sent
    /// before that snap are stale and ignored).
    pub vehicle_seq: u32,
    pub vehicle_resync: u32,
    /// `bp_boats`: how far the driven boat turned this tick and its heading; the driver's view follows it.
    pub ride_turn: Option<(f32, f32)>,
    /// The local player's `(yaw, pitch)` as the horse it rides reads them (`HorseBaseEntity.moveRelative`: `rider.yaw`, `rider.pitch`),
    /// set by the game before the table's tick.
    pub own_look: Option<(f32, f32)>,
    /// The local player's place and eye height (what a wither's side heads look at).
    pub own_pos: Option<(f64, f64, f64, f32)>,
    /// The sounds the entities' own ticks made this tick (the dragon's wings): the connection hands them on.
    pub sounds: Vec<mc_core::world::client_mobs::ClientSound>,
    /// The local player's `fishingBobber` (the bobber's entity id) and its box (what a bobber can run into).
    pub own_hook: Option<u64>,
    pub own_box: Option<mc_core::entity::Aabb>,
    /// What the local player's own click made (`world.addParticle` in `interact`): shown by the next tick.
    pub(super) pending_particles: Vec<ClientParticle>,
    /// C5: the two lists `tick` builds every tick (the collision boxes, the ids in order), kept between ticks so the tick allocates neither.
    tick_boxes: Vec<(u64, mc_core::entity::Aabb)>,
    tick_ids: Vec<i32>,
    /// The place of the next entity added to `World.entities` ([`RemoteEntity::seq`]).
    next_seq: u64,
    /// The local player's place in `World.entities`: `Minecraft.setWorld` adds it to the new world before any entity comes (0),
    /// `respawnPlayer` appends the new player to the entities there are ([`Entities::own_joined`]).
    pub own_seq: u64,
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
        Self { map: super::entity_table::EntityTable::new(), scratch: w, smooth: false, hover: mc_jvm::JavaRandom::new(crate::clock_seed()), own_id: None, local_ride: None, local_ride_side: 0.0, vehicle_out: None, vehicle_seq: 0, vehicle_resync: 0, ride_turn: None, own_look: None, own_pos: None, sounds: Vec::new(), own_hook: None, own_box: None, pending_particles: Vec::new(), tick_boxes: Vec::new(), tick_ids: Vec::new(), next_seq: 1, own_seq: 0 }
    }

    /// `Minecraft.respawnPlayer` (a death, or another dimension: `setWorld` then gives the new world its player before its
    /// entities): `world.addEntity(player)` appends the new local player to `World.entities`.
    pub fn own_joined(&mut self) {
        self.own_seq = self.next_seq;
        self.next_seq += 1;
    }

    /// What to draw this frame, in `World.entities` order (`WorldRenderer.renderEntities`: the order of the spawn packets; the
    /// order matters, a renderer's GL state reaches the entities drawn after it: `LivingEntityRenderer.renderStuckArrows` sets the
    /// lights again in the player's model space, P7-12).
    pub fn draw_order(&self) -> Vec<&RemoteEntity> {
        self.map.in_seq_order_where(|r| !r.hidden)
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
    pub(super) fn rebuild(&mut self, id: i32) {
        let Some(r) = self.map.get(&id) else { return };
        if r.kind == UNKNOWN_KIND {
            return;
        }
        let kv = kv_of(&r.kind, &r.data);
        let mut extra: Vec<(&str, String)> = Vec::new();
        let (b, old) = (r.entity.base(), &r.entity);
        let pos = (b.x, b.y, b.z);
        extra.extend(Self::dynamic_kv(old));
        if r.kind == "player" {
            extra.push(("name", r.name.clone()));
        }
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
            // (the ride, and what only the client's tick knows of a vehicle or a player: a data packet - a sneak flag, a boat's damage - must
            // not take a rider off its cart)
            {
                let o = r.entity.base();
                let nb = e.base_mut();
                nb.vehicle = o.vehicle;
                nb.rider = o.rider;
                (nb.prev_x, nb.prev_y, nb.prev_z) = (o.prev_x, o.prev_y, o.prev_z);
            }
            match (&mut e, &r.entity) {
                (Entity::Boat(n), Entity::Boat(o)) => {
                    let (x, y, z, yaw) = (o.base.x, o.base.y, o.base.z, o.base.yaw);
                    n.base.set_position(x, y, z);
                    n.base.yaw = yaw;
                    n.pitch = o.pitch;
                    (n.last_x, n.last_y, n.last_z, n.last_yaw, n.last_pitch) = (o.last_x, o.last_y, o.last_z, o.last_yaw, o.last_pitch);
                    (n.empty, n.lerp_steps, n.lerp, n.lerp_velocity) = (o.empty, o.lerp_steps, o.lerp, o.lerp_velocity);
                    n.speed_boost = o.speed_boost;
                    n.in_water = o.in_water;
                    n.base.first_tick = o.base.first_tick;
                    // (a lead on the boat: a packet of its own sets it)
                    (n.leashed, n.leash_holder, n.leash_holder_nid) = (o.leashed, o.leash_holder, o.leash_holder_nid);
                }
                (Entity::Minecart(n), Entity::Minecart(o)) => {
                    let (x, y, z, yaw) = (o.base.x, o.base.y, o.base.z, o.base.yaw);
                    n.base.set_position(x, y, z);
                    n.base.yaw = yaw;
                    n.pitch = o.pitch;
                    (n.last_x, n.last_y, n.last_z, n.last_yaw, n.last_pitch) = (o.last_x, o.last_y, o.last_z, o.last_yaw, o.last_pitch);
                    (n.fuse_ticks, n.custom_display, n.display_data, n.display_offset) = (o.fuse_ticks, o.custom_display, o.display_data, o.display_offset);
                }
                (Entity::Player(n), Entity::Player(o)) => {
                    n.item_use_timer = o.item_use_timer;
                    // `fishingBobber`: the line of an angler, which the bobber's spawn packet set
                    n.fish_hook = o.fish_hook;
                    // `trySleep`'s state only animation 3 changes: the bed, the 0.2 box and the eyes 0.2 up
                    n.sleeping_time = o.sleeping_time;
                    if o.living.sleeping {
                        n.living.sleeping = true;
                        n.sleeping_pos = o.sleeping_pos;
                        n.base.set_size(o.base.width, o.base.height);
                        n.base.eye_height = o.base.eye_height;
                        let (x, y, z) = (o.base.x, o.base.y, o.base.z);
                        n.base.set_position(x, y, z);
                    }
                }
                _ => {}
            }
            // (the animation state of a mob that only the client's tick knows, and its leash, which a packet of its own sets)
            if let (Entity::PathMob(new), Entity::PathMob(old)) = (&mut e, &r.entity) {
                (new.flap_progress, new.last_flap_progress, new.flap_speed, new.last_flap_speed, new.flapping) =
                    (old.flap_progress, old.last_flap_progress, old.flap_speed, old.last_flap_speed, old.flapping);
                new.squid = old.squid.clone();
                // (a creeper's fuse and its last value: the data packet does not make the fuse again, it is the entity's own state)
                (new.living.creeper_fuse, new.living.creeper_last_fuse) = (old.living.creeper_fuse, old.living.creeper_last_fuse);
                (new.slime.stretch, new.slime.last_stretch, new.slime.target_stretch) = (old.slime.stretch, old.slime.last_stretch, old.slime.target_stretch);
                (new.living.leashed, new.living.leash_holder, new.living.leash_holder_nid) = (old.living.leashed, old.living.leash_holder, old.living.leash_holder_nid);
                new.living.random = old.living.random.clone();
                // (the body control's counters, the wolf's wet fur and shaking, its begging head)
                (new.mob.body_last_head_yaw, new.mob.body_active_ticks) = (old.mob.body_last_head_yaw, old.mob.body_active_ticks);
                let (t, o) = (&mut new.tame, &old.tame);
                (t.wet, t.shaking, t.shake_progress, t.last_shake_progress, t.head_roll, t.last_head_roll) =
                    (o.wet, o.shaking, o.shake_progress, o.last_shake_progress, o.head_roll, o.last_head_roll);
                new.eat_grass_timer = old.eat_grass_timer;
                // (`inLoveTimer` and `persistent` are not synced data: the client's own click set them)
                new.in_love = old.in_love;
                new.living.persistent = old.living.persistent;
                // (the ambient sound's timer, and a horse's rearing counter and animation progresses: only its own tick knows them)
                new.mob.ambient_sound_delay = old.mob.ambient_sound_delay;
                if let (Some(n), Some(o)) = (new.living.horse.as_mut(), old.living.horse.as_ref()) {
                    (n.rear_counter, n.cooldown, n.angry_anim, n.last_angry_anim) = (o.rear_counter, o.cooldown, o.angry_anim, o.last_angry_anim);
                    (n.grass_anim, n.last_grass_anim, n.eating_anim, n.last_eating_anim, n.anim_driven) =
                        (o.grass_anim, o.last_grass_anim, o.eating_anim, o.last_eating_anim, o.anim_driven);
                }
                (new.vil.golem_attack_ticks, new.vil.golem_looking_ticks) = (old.vil.golem_attack_ticks, old.vil.golem_looking_ticks);
                // (VOX fisher: the tick the bobber last changed, which times the flight of the cast and the reel and the bite's dip: kept while the
                // hook's state is the same; a fisherman pushed off his place re-sends only the offset, which must not restart the dip)
                if let (Some(nv), Some(ov)) = (new.vil.vox.as_mut(), old.vil.vox.as_deref()) {
                    let same = |a: i32, b: i32| {
                        let (a, b) = (mc_core::vox_ext::fishing::unpack(a), mc_core::vox_ext::fishing::unpack(b));
                        (a.state, a.fishing) == (b.state, b.fishing)
                    };
                    let tick = if nv.hook == ov.hook || same(nv.hook, ov.hook) { ov.hook_tick } else { old.base.ticks };
                    if nv.hook_tick != tick {
                        std::sync::Arc::make_mut(nv).hook_tick = tick;
                    }
                }
            }
            if let (Entity::Item(new), Entity::Item(old)) = (&mut e, &r.entity) {
                new.age = old.age;
                new.pickup_delay = old.pickup_delay;
                // (the bob offset is drawn once, when the item is made: the rebuild keeps it)
                new.hover_start = old.hover_start;
            }
            // (an orb's value is in its spawn packet, not in its data: the rebuild keeps it)
            // (and everything its own tick runs on: velocity, Random, the player it is drawn to)
            if let (Entity::XpOrb(new), Entity::XpOrb(old)) = (&mut e, &r.entity) {
                *new = old.clone();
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
        let seq = self.next_seq;
        self.next_seq += 1;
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
                y_bias: 0.0,
                equipment: Default::default(),
                hidden: false,
                object_type,
                swinging: false,
                swing_ticks: 0,
                creeper_state: -1,
                using_item: false,
                use_count: 0,
                seq,
            },
        );
    }

    pub(super) fn merge(&mut self, id: i32, entries: &Option<Vec<Option<SyncedEntry>>>) {
        let Some(r) = self.map.get_mut(&id) else { return };
        let Some(list) = entries else { return };
        if r.kind == UNKNOWN_KIND {
            return;
        }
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
            // `Entity.isOnFire` reads data 0 bit 0 on a client (a flame arrow's flame, a burning thrown potion's): the timer is 0 there
            r.entity.base_mut().fire_flag = byte(&r.data, 0).unwrap_or(0) & 1 != 0;
            // WitherSkullEntity.isCharged: synced data 10
            let charged = byte(&r.data, 10).unwrap_or(0) != 0;
            if let Entity::Fireball(f) = &mut r.entity {
                if f.wither {
                    f.charged = charged;
                }
            }
            return;
        }
        if Self::apply_in_place(r) {
            return;
        }
        self.rebuild(id);
        if let Some(r) = self.map.get_mut(&id) {
            // CreeperEntity: the state decides which way the fuse runs
            if r.kind == "creeper" {
                r.creeper_state = byte(&r.data, 16).unwrap_or(-1);
            }
        }
    }

    /// What a data packet changes in the entities that are not rebuilt from it: the dragon's and the wither's state would be lost, a
    /// frame's item is not a scene line. True when handled.
    fn apply_in_place(r: &mut RemoteEntity) -> bool {
        match (&mut r.entity, r.kind.as_str()) {
            (Entity::PathMob(m), "dragon" | "wither") => {
                if let Some(h) = float(&r.data, 6) {
                    m.living.health = h;
                }
                // (`Entity.isOnFire` on a client: the synced flag 0 bit 0; the timer is 0 there)
                m.base.fire_flag = byte(&r.data, 0).unwrap_or(0) & 1 != 0;
                m.base.on_fire_timer = 0;
                // MobEntity: the custom name (10) and its visibility (11)
                if let Some(SyncedValue::Str(n)) = r.data.get(&10) {
                    m.living.custom_name = n.clone();
                }
                if let Some(v) = byte(&r.data, 11) {
                    m.living.custom_name_visible = v == 1;
                }
                if let Some(w) = m.living.wither.as_mut() {
                    // WitherEntity: the heads' targets (network ids) and the summoning timer
                    w.tracked = [int(&r.data, 17).unwrap_or(0), int(&r.data, 18).unwrap_or(0), int(&r.data, 19).unwrap_or(0)];
                    w.invulnerability = int(&r.data, 20).unwrap_or(0);
                }
                true
            }
            (Entity::Hanging(h), "itemframe") => {
                // ItemFrameEntity: the displayed item (2) and its rotation (3)
                if let Some(SyncedValue::Item(item)) = r.data.get(&2) {
                    if let mc_core::entity::HangingKind::ItemFrame { item: slot, .. } = &mut h.kind {
                        *slot = stack_of(item).map(|mut s| {
                            s.size = 1;
                            s
                        });
                    }
                }
                if let Some(rot) = byte(&r.data, 3) {
                    if let mc_core::entity::HangingKind::ItemFrame { rotation, .. } = &mut h.kind {
                        *rotation = rot;
                    }
                }
                true
            }
            (Entity::Hanging(_), _) => true,
            // PrimedTntEntity: only the burning flag is synced; a rebuild from a scene line would reset its fuse
            (Entity::PrimedTnt(t), _) => {
                t.base.fire_flag = byte(&r.data, 0).unwrap_or(0) & 1 != 0;
                true
            }
            // MinecartEntity / BoatEntity: the shake of a hit vehicle is synced data 17 (the timer), 18 (the direction) and 19 (the damage);
            // a rebuild from a scene line would lose the rest (the rider, the place the packets eased to)
            (Entity::Minecart(m), _) => {
                (m.damaged_timer, m.swing_direction, m.damage) = (int(&r.data, 17).unwrap_or(m.damaged_timer), int(&r.data, 18).unwrap_or(m.swing_direction), float(&r.data, 19).unwrap_or(m.damage));
                // the custom display block: 22 the flag, 20 `block & 65535 | metadata << 16`, 21 the offset (`MinecartRenderer` reads them)
                m.custom_display = byte(&r.data, 22).map_or(m.custom_display, |f| f == 1);
                (m.display_data, m.display_offset) = (int(&r.data, 20).unwrap_or(m.display_data), int(&r.data, 21).unwrap_or(m.display_offset));
                // `Entity.isOnFire` on a client reads flag 0 (a cart in lava burns)
                m.base.fire_flag = byte(&r.data, 0).unwrap_or(0) & 1 != 0;
                true
            }
            (Entity::Boat(b), _) => {
                (b.damaged_timer, b.swing_direction, b.damage) = (int(&r.data, 17).unwrap_or(b.damaged_timer), int(&r.data, 18).unwrap_or(b.swing_direction), float(&r.data, 19).unwrap_or(b.damage));
                b.base.fire_flag = byte(&r.data, 0).unwrap_or(0) & 1 != 0;
                true
            }
            _ => false,
        }
    }

    /// `handleAddPainting`: `new PaintingEntity(world, x, y, z, facing, motive)` (the block, the facing and the motive's name).
    pub fn add_painting(&mut self, id: i32, pos: (i32, i32, i32), facing: i32, motive: &str) -> bool {
        let Some(m) = mc_core::entity::MOTIVES.iter().position(|m| m.0 == motive) else { return false };
        let mut h = mc_core::entity::HangingEntity::bare(true, 0);
        h.kind = mc_core::entity::HangingKind::Painting { motive: Some(m) };
        (h.block_x, h.block_y, h.block_z) = pos;
        h.set_direction(facing);
        h.base.id = id.max(0) as u64;
        h.base.network_id = id;
        self.insert(id, "painting", "", Entity::Hanging(h), (pos.0 * 32, pos.1 * 32, pos.2 * 32), 0);
        true
    }

    /// CUSTOM-ART: `AddCustomPainting` - a Custom Painting of `w` x `h` blocks of the picture `hash` on the block, facing 0..=3. False for a size or facing that is not allowed.
    pub fn add_custom_painting(&mut self, p: &mc_net::art_channel::AddPainting) -> bool {
        let art = mc_core::custom_art::tag::PaintingTag { hash: mc_net::art_channel::hex(&p.hash), w: p.w as i32, h: p.h as i32, title: String::new(), author: String::new(), clear: p.clear };
        if !mc_core::custom_art::size_allowed(art.w, art.h) || p.facing > 3 {
            return false;
        }
        let mut h = mc_core::entity::HangingEntity::bare(true, 0);
        h.kind = mc_core::entity::HangingKind::CustomPainting { art };
        (h.block_x, h.block_y, h.block_z) = (p.x, p.y, p.z);
        h.set_direction(p.facing as i32);
        h.base.id = p.id.max(0) as u64;
        h.base.network_id = p.id;
        self.insert(p.id, "painting", "", Entity::Hanging(h), (p.x * 32, p.y * 32, p.z * 32), 0);
        true
    }

    /// `handleAttachEntity` (type 1): `mob.attachLeash(holder, false)`, or `detachLeash(false, false)` when the holder is -1 or unknown.
    pub fn leash(&mut self, mob: i32, holder: i32) {
        let known = holder >= 0 && (self.map.contains_key(&holder) || Some(holder) == self.own_id);
        let Some(r) = self.map.get_mut(&mob) else { return };
        if let Entity::PathMob(m) = &mut r.entity {
            m.living.leashed = known;
            m.living.leash_holder = known.then_some(holder as u64);
            m.living.leash_holder_nid = if known { holder } else { -1 };
        } else if let Entity::Boat(b) = &mut r.entity {
            // (`bp_leads`: a led boat)
            b.leashed = known;
            b.leash_holder = known.then_some(holder as u64);
            b.leash_holder_nid = if known { holder } else { -1 };
        }
    }

    /// FALLBACKS F4: a mob or an object of a kind this build does not know is drawn as a marker, the unknown icon ([`crate::fallback_look::MARKER_ITEM`]) as a
    /// dropped item at its place; the packets of its id move it (it is not ticked on its own, see `tick_items`) and the removal packet takes it away.
    pub fn add_unknown(&mut self, id: i32, pos: (i32, i32, i32), type_id: i32) -> bool {
        let (x, y, z) = (pos.0 as f64 / 32.0, pos.1 as f64 / 32.0, pos.2 as f64 / 32.0);
        let kv: BTreeMap<String, String> = [("id".to_string(), crate::fallback_look::MARKER_ITEM.to_string()), ("count".to_string(), "1".to_string())].into_iter().collect();
        let extra = [("hover", (self.hover.next_float() * std::f32::consts::PI * 2.0).to_string())];
        let s = spec(id, "item", (x, y, z), &kv, &extra);
        let Some(mut e) = self.build(&s) else { return false };
        {
            let b = e.base_mut();
            b.id = id.max(0) as u64;
            b.network_id = id;
            b.set_position(x, y, z);
        }
        self.insert(id, UNKNOWN_KIND, "", e, pos, type_id);
        true
    }

    /// `handleAddMob`.
    #[allow(clippy::too_many_arguments)]
    pub fn add_mob(&mut self, id: i32, type_id: i32, pos: (i32, i32, i32), yaw: i8, pitch: i8, head: i8, data: &Option<Vec<Option<SyncedEntry>>>) -> bool {
        let Some(kind) = mob_kind(type_id) else { return self.add_unknown(id, pos, type_id) };
        let (x, y, z) = (pos.0 as f64 / 32.0, pos.1 as f64 / 32.0, pos.2 as f64 / 32.0);
        let extra = [
            ("yaw", angle_of(yaw).to_string()),
            ("pitch", angle_of(pitch).to_string()),
            ("head", angle_of(head).to_string()),
            ("body", angle_of(yaw).to_string()),
        ];
        let s = spec(id, kind, (x, y, z), &BTreeMap::new(), &extra);
        let Some(e) = self.build(&s) else { return false };
        self.insert(id, kind, "", e, pos, type_id);
        self.merge(id, data);
        true
    }

    /// `handleAddMob`: `velocityX = packet.velocityX / 8000.0F` (a float division, then widened; `lerpVelocity` of the other packets divides
    /// in double), set before the synced data comes in (a rebuild keeps it).
    pub fn spawn_velocity(&mut self, id: i32, v: (i32, i32, i32)) {
        if let Some(r) = self.map.get_mut(&id) {
            let b = r.entity.base_mut();
            b.velocity_x = (v.0 as f32 / 8000.0f32) as f64;
            b.velocity_y = (v.1 as f32 / 8000.0f32) as f64;
            b.velocity_z = (v.2 as f32 / 8000.0f32) as f64;
        }
    }

    /// `handleAddPlayer`.
    #[allow(clippy::too_many_arguments)]
    pub fn add_player(&mut self, id: i32, name: &str, pos: (i32, i32, i32), yaw: i8, pitch: i8, held: i32, data: &Option<Vec<Option<SyncedEntry>>>) {
        let (x, y, z) = (pos.0 as f64 / 32.0, pos.1 as f64 / 32.0, pos.2 as f64 / 32.0);
        let yawd = angle_of(yaw);
        let extra = [
            ("name", name.to_string()),
            ("yaw", yawd.to_string()),
            ("body", yawd.to_string()),
            ("head", yawd.to_string()),
            ("pitch", angle_of(pitch).to_string()),
        ];
        let s = spec(id, "player", (x, y, z), &BTreeMap::new(), &extra);
        let Some(mut e) = self.build(&s) else { return };
        if let Entity::Player(p) = &mut e {
            // RemoteClientPlayerEntity: yOffset 0
            p.base.eye_height = 0.0;
            p.base.step_height = 0.0;
            p.base.set_position(x, y, z);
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
            // `Entity var9 = this.getEntity(packet.data); if (var9 instanceof PlayerEntity) new FishingBobberEntity(world, x, y, z, player)`:
            // the local player or a player of the table; the bobber becomes that player's `fishingBobber`
            90 => {
                let known = Some(data) == self.own_id || matches!(self.map.get(&data).map(|r| &r.entity), Some(Entity::Player(_)));
                if !known {
                    return true;
                }
                let mut b = mc_core::entity::BobberEntity::new(data.max(0) as u64, data, self.hover.next_long());
                b.base.set_position(x, y, z);
                Some(Entity::Bobber(b))
            }
            // ItemFrameEntity(world, (int) x, (int) y, (int) z, direction) and LeadKnotEntity(world, (int) x, (int) y, (int) z): hung on
            // the block, not at the packet's place
            71 | 77 => {
                let (bx, by, bz) = (x as i32, y as i32, z as i32);
                let mut h = if type_id == 77 { mc_core::entity::HangingEntity::leash_knot(bx, by, bz, 0) } else { mc_core::entity::HangingEntity::bare(false, 0) };
                if type_id == 71 {
                    (h.block_x, h.block_y, h.block_z) = (bx, by, bz);
                    h.set_direction(data);
                }
                h.base.id = id.max(0) as u64;
                h.base.network_id = id;
                let kind = if type_id == 77 { "knot" } else { "itemframe" };
                self.insert(id, kind, "", Entity::Hanging(h), pos, type_id);
                return true;
            }
            other => {
                let Some(kind) = object_kind(other) else { return self.add_unknown(id, pos, type_id) };
                let mut extra = vec![("yaw", yawd.to_string()), ("pitch", pitchd.to_string()), ("hover", (self.hover.next_float() * std::f32::consts::PI * 2.0).to_string())];
                let mut kv = BTreeMap::new();
                if kind == "potion" {
                    kv.insert("potion".to_string(), data.to_string());
                }
                if kind == "crystal" {
                    // the entity's own Random gives the render counter its start
                    extra.push(("rt", self.hover.next_int_bounded(100000).to_string()));
                }
                if kind == "fallingblock" {
                    // FallingBlockEntity(world, x, y, z, data & 65535, data >> 16)
                    kv.insert("block".to_string(), (data & 65535).to_string());
                    kv.insert("dmg".to_string(), (data >> 16).to_string());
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
            // (a boat and a minecart stay where their constructor put them: `setPosition(x, y + yOffset, z)`)
            if !matches!(type_id, 1 | 10) {
                b.set_position(x, y, z);
            }
            b.yaw = yawd;
        }
        // (the constructors leave the last angles 0; the packet's go into `pitch` / `yaw`)
        set_rotation(&mut e, yawd, pitchd);
        match &mut e {
            Entity::Thrown(t) => (t.last_yaw, t.last_pitch) = (0.0, 0.0),
            Entity::Bobber(t) => (t.last_yaw, t.last_pitch) = (0.0, 0.0),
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
        if let Entity::PrimedTnt(t) = &mut e {
            // new PrimedTntEntity(world, x, y, z, null): its own Random, the fuse 80 and the sideways push from `Math.random` (the client's
            // own draw; the server's velocity packet sets it right)
            t.random = mc_jvm::JavaRandom::new(self.scratch.entity_randoms);
            self.scratch.entity_randoms += 1;
            t.fuse = 80;
            let a = (self.scratch.math_random.next_double() * std::f32::consts::PI as f64 * 2.0) as f32;
            t.base.velocity_x = (-(mc_jvm::java_math::sin(a as f64) as f32) * 0.02f32) as f64;
            t.base.velocity_z = (-(mc_jvm::java_math::cos(a as f64) as f32) * 0.02f32) as f64;
        }
        let data = if matches!(type_id, 63 | 64 | 66 | 73 | 75 | 70 | 71 | 77 | 90) { 0 } else { data };
        if let Entity::Fireball(f) = &mut e {
            if type_id == 66 {
                f.wither = true;
                f.base.set_size(0.3125f32, 0.3125f32);
                f.base.set_position(x, y, z);
            }
        }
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
        if type_id == 90 {
            // `thrower.fishingBobber = this`
            self.set_hook(thrower_of(&self.map[&id].entity), Some(id as u64));
        }
        true
    }

    /// `handleAddExperienceOrb`.
    pub fn add_orb(&mut self, id: i32, pos: (i32, i32, i32), xp: i32) {
        let (x, y, z) = (pos.0 as f64 / 32.0, pos.1 as f64 / 32.0, pos.2 as f64 / 32.0);
        let kv: BTreeMap<String, String> = [("xp".to_string(), xp.to_string())].into_iter().collect();
        let s = spec(id, "xporb", (x, y, z), &kv, &[]);
        if let Some(mut e) = self.build(&s) {
            if let Entity::XpOrb(o) = &mut e {
                // new ExperienceOrbEntity(world, x, y, z, xp): its own Random, and the yaw and the velocity from Math.random (the client's
                // own draws; the server's packets 28 / 31 / 34 set the orb right); `networkId = packet.id`
                o.random = mc_jvm::JavaRandom::new(self.scratch.entity_randoms);
                self.scratch.entity_randoms += 1;
                let m = &mut self.scratch.math_random;
                o.base.yaw = (m.next_double() * 360.0) as f32;
                o.base.velocity_x = ((m.next_double() * 0.2f32 as f64 - 0.1f32 as f64) as f32 * 2.0f32) as f64;
                o.base.velocity_y = ((m.next_double() * 0.2) as f32 * 2.0f32) as f64;
                o.base.velocity_z = ((m.next_double() * 0.2f32 as f64 - 0.1f32 as f64) as f32 * 2.0f32) as f64;
                o.base.network_id = id;
            }
            self.insert(id, "xporb", "", e, (pos.0, pos.1, pos.2), 0);
        }
    }

    /// `handleEntityData`.
    pub fn data(&mut self, id: i32, entries: &Option<Vec<Option<SyncedEntry>>>) {
        self.merge(id, entries);
    }

    /// `thrower.fishingBobber = bobber`: the local player's or a table player's field.
    fn set_hook(&mut self, thrower: Option<u64>, hook: Option<u64>) {
        let Some(t) = thrower else { return };
        if Some(t as i32) == self.own_id {
            self.own_hook = hook;
        } else if let Some(Entity::Player(p)) = self.map.get_mut(&(t as i32)).map(|r| &mut r.entity) {
            p.fish_hook = hook;
        }
    }

    pub fn remove(&mut self, id: i32) {
        // `FishingBobberEntity.remove()`: the thrower's field is cleared, whichever bobber it held
        if let Some(t) = self.map.get(&id).and_then(|r| thrower_of(&r.entity)) {
            self.set_hook(Some(t), None);
        }
        self.map.remove(&id);
        // MobEntity.updateLeashStatus: a holder that is gone lets the mob go
        for r in self.map.values_mut() {
            if let Entity::PathMob(m) = &mut r.entity {
                if m.living.leash_holder == Some(id as u64) {
                    (m.living.leashed, m.living.leash_holder, m.living.leash_holder_nid) = (false, None, -1);
                }
            } else if let Entity::Boat(b) = &mut r.entity {
                if b.leash_holder == Some(id as u64) {
                    (b.leashed, b.leash_holder, b.leash_holder_nid) = (false, None, -1);
                }
            }
        }
    }

    /// `handleEntityMove`: deltas on the last known position, 1/32 blocks.
    pub fn moved(&mut self, world: &mut World, id: i32, d: (i8, i8, i8), angles: Option<(i8, i8)>) {
        let Some(r) = self.map.get_mut(&id) else { return };
        r.known = (r.known.0 + d.0 as i32, r.known.1 + d.1 as i32, r.known.2 + d.2 as i32);
        r.y_bias = 0.0;
        let (x, y, z) = (r.known.0 as f64 / 32.0, r.known.1 as f64 / 32.0, r.known.2 as f64 / 32.0);
        let (yaw, pitch) = match angles {
            Some((yw, p)) => ((yw as i32 * 360) as f32 / 256.0f32, (p as i32 * 360) as f32 / 256.0f32),
            None => (r.entity.base().yaw, pitch_of(&r.entity)),
        };
        lerp_position_and_angles(world, r, x, y, z, yaw, pitch);
    }

    /// `MCRS|Prec` (`entity_net_smooth`): the exact position behind the position packet just handled. Only a body that is easing towards that packet
    /// (`steps` left) takes it: its target becomes `(known + residual) / 32`.
    pub fn precise(&mut self, id: i32, r: (i32, i32, i32)) {
        let Some(e) = self.map.get_mut(&id) else { return };
        if e.steps <= 0 || !matches!(e.entity, Entity::PathMob(_) | Entity::Bat(_) | Entity::Player(_)) {
            return;
        }
        let known = e.known;
        e.target.0 = mc_net::prec_channel::apply(known.0, r.0);
        e.target.1 = mc_net::prec_channel::apply(known.1, r.1) + e.y_bias;
        e.target.2 = mc_net::prec_channel::apply(known.2, r.2);
    }

    /// `handleEntityTeleport`.
    pub fn teleport(&mut self, world: &mut World, id: i32, pos: (i32, i32, i32), yaw: i8, pitch: i8) {
        let Some(r) = self.map.get_mut(&id) else { return };
        r.known = pos;
        r.y_bias = 0.015625;
        lerp_position_and_angles(
            world,
            r,
            pos.0 as f64 / 32.0,
            pos.1 as f64 / 32.0 + 0.015625,
            pos.2 as f64 / 32.0,
            (yaw as i32 * 360) as f32 / 256.0f32,
            (pitch as i32 * 360) as f32 / 256.0f32,
        );
    }

    /// `handleEntityHeadAngles`.
    pub fn head(&mut self, id: i32, head: i8) {
        if let Some(r) = self.map.get_mut(&id) {
            if let Some(l) = living_of(&mut r.entity) {
                l.head_yaw = (head as i32 * 360) as f32 / 256.0f32;
            }
        }
    }

    /// `MCRS|Vehicle` from the server: it refused a move of the boat the local player drives and says where its boat is. The client takes it at
    /// any distance (the position packets are ignored within `CLIENT_KEEPS`), so the two boats are one again. False when it is not that boat.
    pub fn vehicle_correction(&mut self, m: &mc_net::vehicle_channel::VehicleMove) -> bool {
        let Some(RemoteEntity { entity: Entity::Boat(b), .. }) = self.map.get_mut(&m.id) else { return false };
        if !(b.bp_local && b.bp_modern) || !(m.x.is_finite() && m.y.is_finite() && m.z.is_finite() && m.yaw.is_finite()) {
            return false;
        }
        // an answer to a move sent before the last snap: the boat has been put right (and sailed on) since, this would snap it back again
        if m.seq <= self.vehicle_resync {
            return false;
        }
        self.vehicle_resync = self.vehicle_seq;
        b.base.set_position(m.x, m.y, m.z);
        b.last_x = m.x;
        b.last_y = m.y;
        b.last_z = m.z;
        b.base.yaw = m.yaw;
        (b.base.velocity_x, b.base.velocity_y, b.base.velocity_z) = m.velocity;
        b.base.on_ground = m.flags & mc_net::vehicle_channel::FLAG_ON_GROUND != 0;
        b.lerp_steps = 0;
        true
    }

    /// `handleEntityVelocity`.
    pub fn velocity(&mut self, id: i32, v: (i32, i32, i32)) {
        if let Some(r) = self.map.get_mut(&id) {
            let v = (v.0 as f64 / 8000.0, v.1 as f64 / 8000.0, v.2 as f64 / 8000.0);
            // (VOX: a villager asleep in its bed is not pushed)
            if matches!(&r.entity, Entity::PathMob(m) if m.vox_asleep()) {
                return;
            }
            if simulated(&r.entity) {
                lerp_velocity(&mut r.entity, v);
            } else if let Entity::Boat(b) = &mut r.entity {
                // (`bp_boats`: the boat the local player drives has its own velocity; the server's lags behind it)
                if !(b.bp_local && b.bp_modern) {
                    World::boat_lerp_velocity(b, v);
                }
            } else {
                let b = r.entity.base_mut();
                (b.velocity_x, b.velocity_y, b.velocity_z) = v;
            }
        }
    }

    /// `handleAttachEntity` (type 0): `rider.startRiding(vehicle)`, the vehicle -1 for none. `own` is the player's own id: it is not an
    /// entity of this table, the game keeps its mount, but the boat it sits in is no longer empty (`BoatEntity.setEmpty`).
    pub fn attach(&mut self, rider: i32, vehicle: i32, own: i32) {
        let vehicle_known = vehicle >= 0 && self.map.contains_key(&vehicle);
        if rider == own {
            // `startRiding`: the vehicle it leaves has no rider; the one it takes has the player
            for r in self.map.values_mut() {
                if r.entity.base().rider == Some(own as u64) {
                    r.entity.base_mut().rider = None;
                    if let Entity::Boat(b) = &mut r.entity {
                        b.bp_local = false;
                    }
                }
            }
            if let Some(RemoteEntity { entity: Entity::Boat(b), .. }) = self.map.get_mut(&vehicle) {
                b.empty = false;
                b.bp_local = true;
            }
            if vehicle_known {
                if let Some(r) = self.map.get_mut(&vehicle) {
                    r.entity.base_mut().rider = Some(own as u64);
                }
            }
            return;
        }
        if let Some(RemoteEntity { entity: Entity::Boat(b), .. }) = self.map.get_mut(&vehicle) {
            b.empty = true;
        }
        let Some(old) = self.map.get(&rider).map(|r| r.entity.base().vehicle) else { return };
        if vehicle_known {
            // Entity.startRiding(entity): the old vehicle forgets it, the new one has it
            if let Some(o) = old.and_then(|o| self.map.get_mut(&(o as i32))) {
                o.entity.base_mut().rider = None;
            }
            if let Some(v) = self.map.get_mut(&vehicle) {
                v.entity.base_mut().rider = Some(rider as u64);
            }
            if let Some(r) = self.map.get_mut(&rider) {
                r.entity.base_mut().vehicle = Some(vehicle as u64);
            }
        } else if let Some(o) = old {
            // startRiding(null): put on top of the vehicle it leaves (`Entity.setPositionAndAngles`)
            let top = self.map.get(&(o as i32)).map(|v| (v.entity.base().x, v.entity.base().shape.min_y + v.entity.base().height as f64, v.entity.base().z));
            if let Some(v) = self.map.get_mut(&(o as i32)) {
                v.entity.base_mut().rider = None;
            }
            if let Some(r) = self.map.get_mut(&rider) {
                if let Some((x, y, z)) = top {
                    let pitch = pitch_of(&r.entity);
                    let b = r.entity.base_mut();
                    let y = y + b.eye_height as f64;
                    (b.prev_x, b.prev_y, b.prev_z) = (x, y, z);
                    b.set_position(x, y, z);
                    if let Some(l) = living_of(&mut r.entity) {
                        (l.last_x, l.last_y, l.last_z) = (x, y, z);
                        l.pitch = pitch;
                    }
                }
                r.entity.base_mut().vehicle = None;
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
        crate::flight::event("anim", format_args!("entity {id} ({}) animation {action}{}", r.kind, if action == 2 { ": hurt flash (damagedTimer 10)" } else { "" }));
        match action {
            1 => {
                // `LivingEntity.swingArm`: half of `getArmSwingDuration()` (6; haste and mining fatigue change it)
                let half = living_of(&mut r.entity).map_or(6, |l| l.arm_swing_duration()) / 2;
                if !r.swinging || r.swing_ticks >= half || r.swing_ticks < 0 {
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
        crate::flight::event("status", format_args!("entity {id} ({}) status {event}{}", r.kind, match event { 2 => ": hurt shake triggered (damagedTime 10, invulnerableTimer 20)", 3 => ": death, health 0", _ => "" }));
        match event {
            // LivingEntity.doEvent(2 | 3): the hurt flash and the sound (the server plays its own as well), the death sound
            2 | 3 => {
                if let Some(l) = living_of(&mut r.entity) {
                    if event == 2 {
                        l.walk_animation_speed = 1.5;
                        l.invulnerable_timer = 20;
                        l.damaged_timer = 10;
                        l.damaged_time = 10;
                        l.damaged_swing_dir = 0.0;
                    } else {
                        l.health = 0.0;
                    }
                    World::client_status_sound(l, event == 3);
                }
            }
            // WolfEntity.doEvent(8): the shaking starts
            8 => {
                if let Entity::PathMob(m) = &mut r.entity {
                    if m.kind == mc_core::entity::MobKind::Wolf {
                        (m.tame.shaking, m.tame.shake_progress, m.tame.last_shake_progress) = (true, 0.0, 0.0);
                    }
                }
            }
            10 => {
                if let Entity::PathMob(m) = &mut r.entity {
                    m.eat_grass_timer = 40;
                }
                // TntMinecartEntity.doEvent(10): `prime()` (the server's side is not repeated on a client)
                if let Entity::Minecart(m) = &mut r.entity {
                    if m.variant == 3 {
                        m.fuse_ticks = 80;
                    }
                }
            }
            // IronGolemEntity.doEvent(4 | 11): the swing of the arms (with the throw sound), the rose offered to a villager
            4 | 11 => {
                if let Entity::PathMob(m) = &mut r.entity {
                    if m.kind == mc_core::entity::MobKind::IronGolem {
                        if event == 4 {
                            m.vil.golem_attack_ticks = 10;
                            // (`playSound("mob.irongolem.throw")` is silent on a client)
                        } else {
                            m.vil.golem_looking_ticks = 400;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// `World.updateEntities` of a client: every entity that does not ride ticks (`tickEntity`), and an entity that carries a rider ticks
    /// it right after itself (`rideTick`: its own tick, then the vehicle puts it where it sits).
    /// (tests) The ids the last tick walked, and the ids of the collision boxes it gathered.
    #[cfg(test)]
    pub(super) fn tick_ids_for_test(&self) -> Vec<i32> {
        self.tick_ids.clone()
    }

    #[cfg(test)]
    pub(super) fn tick_box_ids_for_test(&self) -> Vec<i32> {
        self.tick_boxes.iter().map(|b| b.0 as i32).collect()
    }

    pub fn tick(&mut self, world: &mut World) -> Vec<ClientParticle> {
        // what an arrow can run into: the boxes of the entities that `hasCollision()`
        let mut boxes = std::mem::take(&mut self.tick_boxes);
        boxes.clear();
        boxes.extend(
            self.map
                .values()
                .filter(|r| matches!(r.entity, Entity::PathMob(_) | Entity::Bat(_) | Entity::Player(_) | Entity::Boat(_) | Entity::Minecart(_)))
                .map(|r| (r.entity.base().id, r.entity.base().shape))
                .chain(self.own_id.zip(self.own_box).map(|(id, b)| (id as u64, b))),
        );
        let mut particles = std::mem::take(&mut self.pending_particles);
        let mut ids = std::mem::take(&mut self.tick_ids);
        ids.clear();
        ids.extend(self.map.keys().copied());
        for &id in &ids {
            // (a rider is ticked by its vehicle; a ride that is over - the vehicle gone or not carrying it - is cleared)
            let Some(vehicle) = self.map.get(&id).map(|r| r.entity.base().vehicle) else { continue };
            if let Some(v) = vehicle {
                let carried = self.map.get(&(v as i32)).is_some_and(|ve| !ve.entity.base().removed && ve.entity.base().rider == Some(id as u64));
                if carried {
                    continue;
                }
                if let Some(ve) = self.map.get_mut(&(v as i32)) {
                    if ve.entity.base().rider == Some(id as u64) {
                        ve.entity.base_mut().rider = None;
                    }
                }
                if let Some(r) = self.map.get_mut(&id) {
                    r.entity.base_mut().vehicle = None;
                }
            }
            self.tick_entity(world, id, &boxes, &mut particles);
            // a bobber that removed itself (1200 ticks in the ground, the void) is gone from the world
            // (an orb that is 6000 ticks old removes itself too, and a body that has lain dead for 20 ticks: `tickPostDeath`)
            let gone = |e: &Entity| match e {
                Entity::Bobber(b) => b.base.removed,
                Entity::XpOrb(o) => o.base.removed,
                Entity::PrimedTnt(t) => t.base.removed,
                Entity::PathMob(m) => m.base.removed,
                Entity::Bat(b) => b.base.removed,
                Entity::Player(p) => p.base.removed,
                _ => false,
            };
            if self.map.get(&id).is_some_and(|r| gone(&r.entity)) {
                self.remove(id);
            }
        }
        self.tick_boxes = boxes;
        self.tick_ids = ids;
        particles
    }

    /// `World.updateEntities` on the client for the items the server told about: they fall, slide and bounce on their own between its
    /// packets. `World.tickEntity` stores the position before the tick (`lastTickPos`) just before `onUpdate`, so the draw's
    /// interpolation runs from where the item was a tick ago; [`Entities::tick`] (the network phase, after this one) leaves the items' alone.
    pub fn tick_items(&mut self, world: &mut World) {
        for r in self.map.values_mut() {
            if r.kind == UNKNOWN_KIND {
                continue;
            }
            if let Entity::Item(it) = &mut r.entity {
                // World.tickEntity: lastTickPos = pos, then onUpdate
                (it.base.prev_x, it.base.prev_y, it.base.prev_z) = (it.base.x, it.base.y, it.base.z);
                // (DEEP-ENTITIES: no rows under it yet - see `band_rows_unsent`)
                if band_rows_unsent(world, &it.base) {
                    continue;
                }
                if let Err(p) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| world.client_item_tick(it))) {
                    eprintln!("[client] item tick: {}", crate::player::panic_text(p));
                }
            }
        }
    }

    /// `World.tickEntity` of one entity, then of its rider.
    fn tick_entity(&mut self, world: &mut World, id: i32, boxes: &[(u64, mc_core::entity::Aabb)], particles: &mut Vec<ClientParticle>) {
        let Some(mut r) = self.map.take(&id) else { return };
        world.remote_net_smooth = self.smooth;
        // World.tickEntity: the position and angles before the tick are what the renderers interpolate from
        // (an item is ticked before the network phase, in `tick_items`, which stored its own: this one would erase the tick's motion)
        if !matches!(r.entity, Entity::Item(_)) {
            let b = r.entity.base_mut();
            (b.prev_x, b.prev_y, b.prev_z) = (b.x, b.y, b.z);
        }
        match &mut r.entity {
            // (the vehicles keep the interpolation's start in their own fields: `lastTickPos` and `prevRotationYaw` of the original)
            Entity::Minecart(m) => {
                (m.last_x, m.last_y, m.last_z) = (m.base.x, m.base.y, m.base.z);
                m.last_yaw = m.base.yaw;
                m.last_pitch = m.pitch;
            }
            Entity::Boat(b) => {
                (b.last_x, b.last_y, b.last_z) = (b.base.x, b.base.y, b.base.z);
                b.last_yaw = b.base.yaw;
                b.last_pitch = b.pitch;
            }
            _ => {}
        }
        r.entity.base_mut().ticks += 1;
        let rider = r.entity.base().rider;
        let vehicle = r.entity.base().vehicle;
        if simulated(&r.entity) {
            particles.extend(world.client_tick_projectile(&mut r.entity, boxes));
        } else {
            if vehicle.is_some() {
                // Entity.rideTick: no velocity of its own
                let b = r.entity.base_mut();
                (b.velocity_x, b.velocity_y, b.velocity_z) = (0.0, 0.0, 0.0);
            }
            // PlayerEntity.rideTick of a rider on a pig: the angles and the body are the ones it had
            let kept = (r.entity.base().yaw, pitch_of(&r.entity));
            self.tick_body(world, &mut r, rider, particles);
            // `bp_boats`: the boat the local player drives goes to the server, and the driver's view turns with it
            if let Entity::Boat(b) = &r.entity {
                if b.bp_local && b.bp_modern && !b.empty {
                    let flags = if b.base.on_ground { mc_net::vehicle_channel::FLAG_ON_GROUND } else { 0 };
                    self.vehicle_seq = self.vehicle_seq.wrapping_add(1);
                    let seq = self.vehicle_seq;
                    self.vehicle_out = Some(mc_net::vehicle_channel::VehicleMove { id, x: b.base.x, y: b.base.y, z: b.base.z, yaw: b.base.yaw, velocity: (b.base.velocity_x, b.base.velocity_y, b.base.velocity_z), flags, seq });
                    self.ride_turn = Some((b.bp_turned, b.base.yaw));
                }
            }
            // `LivingEntity.tickStatusEffects` of another entity: it has no effect list on this side, the swirl comes from the colour
            // (data 7) and the ambient flag (data 8) the server synced
            if let Some(color) = int(&r.data, 7).filter(|c| *c > 0) {
                let ambient = byte(&r.data, 8).unwrap_or(0) > 0;
                let base = r.entity.base().clone();
                if let Some(l) = living_of(&mut r.entity) {
                    l.potion_color = color;
                    l.potion_ambient = ambient;
                    l.potion_swirl(&base, Some(particles));
                }
            }
            if let Some(v) = vehicle {
                // `vehicle.updateRiderPositon()`
                if let Some(ve) = self.map.get(&(v as i32)) {
                    let (player, skeleton) = match &r.entity {
                        Entity::Player(_) => (true, false),
                        Entity::PathMob(m) => (false, m.kind == mc_core::entity::MobKind::Skeleton),
                        _ => (false, false),
                    };
                    let (x, y, z) = world.vehicle_rider_position(&ve.entity, r.entity.base(), player, skeleton);
                    r.entity.base_mut().set_position(x, y, z);
                    if let (Entity::Player(p), Entity::PathMob(pig)) = (&mut r.entity, &ve.entity) {
                        if pig.kind == mc_core::entity::MobKind::Pig {
                            p.base.yaw = kept.0;
                            p.living.pitch = kept.1;
                            p.living.body_yaw = pig.living.body_yaw;
                        }
                    }
                }
            }
        }
        self.map.put(id, r);
        if let Some(rid) = rider {
            if let Some(ri) = self.map.get(&(rid as i32)) {
                if ri.entity.base().vehicle == Some(id as u64) && !ri.entity.base().removed {
                    self.tick_entity(world, rid as i32, boxes, particles);
                }
            }
        }
    }

    /// `World.players` of the client: the local player first, then the others (their eye heights: `ClientPlayerEntity` 0.12,
    /// `RemoteClientPlayerEntity` 1.82).
    fn orb_players(&self) -> Vec<mc_core::world::OrbPlayer> {
        let own = self.own_id.zip(self.own_pos).map(|(id, p)| mc_core::world::OrbPlayer { id: id as u64, pos: (p.0, p.1, p.2), eye: p.3 });
        let others = self.map.values().filter_map(|r| match &r.entity {
            Entity::Player(p) => Some(mc_core::world::OrbPlayer { id: r.id as u64, pos: (p.base.x, p.base.y, p.base.z), eye: 1.82f32 }),
            _ => None,
        });
        own.into_iter().chain(others).collect()
    }

    /// `Entity.tick` of what the table holds: the interpolation of `LivingEntity.mobTick` and the limbs, the swing, the hurt and death
    /// timers; a minecart eases to the packet's place; a boat has its own tick.
    fn tick_body(&mut self, world: &mut World, r: &mut RemoteEntity, rider: Option<u64>, particles: &mut Vec<ClientParticle>) {
        if let Entity::Crystal(c) = &mut r.entity {
            // EnderCrystalEntity.tick
            world.crystal_client_tick(c);
            return;
        }
        if let Entity::PrimedTnt(t) = &mut r.entity {
            if band_rows_unsent(world, &t.base) {
                return;
            }
            // PrimedTntEntity.tick: gravity, the move, the friction and the fuse's smoke
            world.client_tnt_tick(t, particles);
            return;
        }
        if let Entity::XpOrb(o) = &mut r.entity {
            // (DEEP-ENTITIES: an orb over rows the server has not sent yet stays where the server put it)
            if band_rows_unsent(world, &o.base) {
                return;
            }
            // ExperienceOrbEntity.tick: gravity, the pull to the nearest player within 8, the move and the friction (the pickup is the server's)
            let players = self.orb_players();
            // (its lava fizz is silent on a client: `Entity.playSound` only calls the empty listener)
            world.client_orb_tick(o, &players);
            return;
        }
        if let Entity::Boat(b) = &mut r.entity {
            // BoatEntity.tick: the rider's input (the local player's, or a remote one that has none)
            let input = rider.and_then(|rid| {
                if Some(rid as i32) == self.own_id {
                    self.local_ride
                } else {
                    self.map.get(&(rid as i32)).and_then(|ri| living_ref(&ri.entity).map(|l| (l.forward_speed, ri.entity.base().yaw)))
                }
            });
            b.bp_local = rider.is_some_and(|rid| Some(rid as i32) == self.own_id);
            b.bp_keys = (self.local_ride_side, input.map_or(0.0, |i| i.0));
            let out = world.boat_client_tick(b, input);
            particles.extend(out);
            return;
        }
        if let Entity::Minecart(m) = &mut r.entity {
            // MinecartEntity.tick (`isMultiplayer`): the shake runs down, then the ease towards the packet, `lerpSteps` left
            if m.damaged_timer > 0 {
                m.damaged_timer -= 1;
            }
            if m.damage > 0.0 {
                m.damage -= 1.0;
            }
            if r.steps > 0 {
                let n = r.steps as f64;
                let t = r.target;
                let e = &mut r.entity;
                let b = e.base_mut();
                let (nx, ny, nz) = (b.x + (t.0 - b.x) / n, b.y + (t.1 - b.y) / n, b.z + (t.2 - b.z) / n);
                let yaw = (b.yaw as f64 + mc_core::math_helper::wrap_degrees_d(t.3 as f64 - b.yaw as f64) / n) as f32;
                let pitch = (pitch_of(e) as f64 + (t.4 as f64 - pitch_of(e) as f64) / n) as f32;
                r.steps -= 1;
                e.base_mut().set_position(nx, ny, nz);
                set_rotation(e, yaw, pitch);
            } else {
                let b = r.entity.base_mut();
                let (x, y, z) = (b.x, b.y, b.z);
                b.set_position(x, y, z);
            }
            // FurnaceMinecartEntity.tick (after MinecartEntity.tick), on a client too: the fuel is the client's own copy (the coal this
            // player put in, `client_interact`; it is never synced), `setLit(fuel > 0)` writes the synced flag, and `isLit()` reads it
            // back, so a lit cart draws `nextInt(4)` and puffs `largesmoke` at (x, y + 0.8, z) when that is 0
            if let Entity::Minecart(m) = &mut r.entity {
                if m.variant == 2 {
                    if m.fuel > 0 {
                        m.fuel -= 1;
                    }
                    if m.fuel <= 0 {
                        m.push_x = 0.0;
                        m.push_z = 0.0;
                    }
                    m.lit = m.fuel > 0;
                    if m.lit && m.random.next_int_bounded(4) == 0 {
                        particles.push(ClientParticle { name: "largesmoke".into(), pos: (m.base.x, m.base.y + 0.8, m.base.z), vel: (0.0, 0.0, 0.0) });
                    }
                }
            }
            // SpawnerMinecartEntity.tick (after MinecartEntity.tick): `spawner.tick()` runs on a client too - the smoke and flame of a player
            // within its range, at the cart's floored place, and the display mob's spin. The cart's spawner is its defaults (no packet
            // carries its state to a client).
            if let Entity::Minecart(m) = &mut r.entity {
                if m.variant == 4 {
                    let (x, y, z) = (m.base.x.floor() as i32, m.base.y.floor() as i32, m.base.z.floor() as i32);
                    if let Some(s) = m.spawner.as_mut() {
                        particles.extend(world.client_spawner_step(s, x, y, z));
                    }
                }
            }
            // TntMinecartEntity.tick (after MinecartEntity.tick): the fuse burns down with a puff of smoke; at 0 `explode` is the
            // server's (`!isMultiplayer`)
            if let Entity::Minecart(m) = &mut r.entity {
                if m.variant == 3 && m.fuse_ticks > 0 {
                    m.fuse_ticks -= 1;
                    particles.push(ClientParticle { name: "smoke".into(), pos: (m.base.x, m.base.y + 0.5, m.base.z), vel: (0.0, 0.0, 0.0) });
                }
            }
            return;
        }
        // VOX: an angry villager (a bad day, a player near) shows angry particles above its head, now and then
        if let Entity::PathMob(m) = &r.entity {
            if m.kind == mc_core::entity::MobKind::Villager && m.base.ticks % 20 == 0 && m.vil.vox.as_deref().is_some_and(|v| v.flags & mc_core::vox_ext::types::flag::ANGRY_NOW != 0) {
                particles.push(ClientParticle { name: "angryVillager".into(), pos: (m.base.x, m.base.y + 1.8, m.base.z), vel: (0.0, 0.0, 0.0) });
            }
        }
        let mut sounds: Vec<mc_core::world::client_mobs::ClientSound> = Vec::new();
        // VOX alpha 2: the work particles and the sounds of a villager at work or celebrating (`vox_show::work_effect`)
        if let Entity::PathMob(m) = &r.entity {
            if m.kind == mc_core::entity::MobKind::Villager {
                // (only for a villager within 32 blocks of the player: farther ones are neither seen nor heard)
                let near = self.own_pos.is_some_and(|p| (p.0 - m.base.x).powi(2) + (p.1 - m.base.y).powi(2) + (p.2 - m.base.z).powi(2) < 32.0 * 32.0);
                // (VOX fisher: a fisherman at its spot shows its bobber and splashes, not the work bursts)
                if let Some(v) = m.vil.vox.as_deref().filter(|v| near && v.activity != 0 && !mc_core::vox_ext::fishing::unpack(v.hook).fishing) {
                    let fx = crate::vox_show::work_effect(v.prof, v.activity, m.base.ticks, m.base.id as i32);
                    if let Some((name, dy, vx)) = fx.particle {
                        particles.push(ClientParticle { name: name.into(), pos: (m.base.x, m.base.y + dy, m.base.z), vel: (vx, 0.0, 0.0) });
                    }
                    if let Some((name, volume, pitch)) = fx.sound {
                        sounds.push(mc_core::world::client_mobs::ClientSound { name, pos: (m.base.x, m.base.y, m.base.z), volume, pitch });
                    }
                }
            }
        }
        let swinging = &mut r.swinging;
        let swing_ticks = &mut r.swing_ticks;
        let target = r.target;
        let steps = &mut r.steps;
        let e = &mut r.entity;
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
            // Entity.baseTick of another player: the sprint particle and the water (a mob's are in the core's client tick)
            if let Entity::Player(p) = &mut *e {
                let out = world.client_player_base_tick(p);
                sounds.extend(out.sounds);
                particles.extend(out.particles);
            }
            // a mob: the core's client tick - the interpolation towards the packet (a dragon runs it inside), the damping, the travel with
            // the collisions, and the class' own animations (a chicken's wings, a squid, a slime's stretch, the dragon's flight history)
            let mut mob_ticked = false;
            if let Entity::PathMob(m) = &mut *e {
                use mc_core::world::client_mobs::{crystals_of, ClientLerp, ClientMobCtx, ClientRider};
                let mut lerp = ClientLerp { steps: *steps, x: target.0, y: target.1, z: target.2, yaw: target.3, pitch: target.4 };
                let dragon = m.kind == mc_core::entity::MobKind::EnderDragon;
                let lerped = !dragon && world.client_lerp_smooth(&mut m.base, &mut m.living, &mut lerp);
                let crystals = if dragon { crystals_of(self.map.values().map(|r| &r.entity)) } else { Vec::new() };
                let (own_id, own_pos, map) = (self.own_id, self.own_pos, &self.map);
                let lookup = |nid: i32| -> Option<(f64, f64, f64, f32)> {
                    if Some(nid) == own_id {
                        return own_pos;
                    }
                    map.get(&nid).map(|r| {
                        let b = r.entity.base();
                        (b.x, b.y, b.z, living_ref(&r.entity).map_or(0.0, |l| l.eye_height(b)))
                    })
                };
                // what a saddled horse reads of its rider (`rider.yaw`, `rider.pitch`, `rider.forwardSpeed`)
                let rider = m.base.rider.and_then(|rid| {
                    if Some(rid as i32) == own_id {
                        let (yaw, pitch) = self.own_look?;
                        return Some(ClientRider { yaw, pitch, forward: self.local_ride.map_or(0.0, |l| l.0) });
                    }
                    match &map.get(&(rid as i32))?.entity {
                        Entity::Player(p) => Some(ClientRider { yaw: p.base.yaw, pitch: p.living.pitch, forward: p.living.forward_speed }),
                        Entity::PathMob(p) => Some(ClientRider { yaw: p.base.yaw, pitch: p.living.pitch, forward: p.living.forward_speed }),
                        _ => None,
                    }
                });
                let ctx = ClientMobCtx { rider, crystals: &crystals, entity: &lookup };
                // (DEEP-AUDIT: a mob over rows the server has not sent yet keeps the y its packets give it, as an item does: the client's gravity
                // over the missing floor let it fall between two packets and the next one pulled it back)
                let unsent = band_rows_unsent(world, &m.base);
                let y_kept = m.base.y;
                let out = world.client_mob_tick(m, lerped, &mut lerp, &ctx);
                if unsent && !dragon {
                    m.base.set_position(m.base.x, y_kept, m.base.z);
                    m.base.velocity_y = 0.0;
                }
                sounds.extend(out.sounds);
                particles.extend(out.particles);
                *steps = lerp.steps;
                mob_ticked = true;
                // an enderman's `setAngry` on this side is the client's own `DataWatcher` entry (a rebuild from the data keeps it)
                if m.kind == mc_core::entity::MobKind::Enderman {
                    r.data.insert(18, SyncedValue::Byte(m.living.ender_angry as i8));
                }
            }
            // a bat: the physics of any mob, then its roost
            if let Entity::Bat(b) = &mut *e {
                use mc_core::world::client_mobs::ClientLerp;
                let mut lerp = ClientLerp { steps: *steps, x: target.0, y: target.1, z: target.2, yaw: target.3, pitch: target.4 };
                let lerped = world.client_lerp_smooth(&mut b.base, &mut b.living, &mut lerp);
                let out = world.client_bat_tick(b, lerped);
                sounds.extend(out.sounds);
                particles.extend(out.particles);
                *steps = lerp.steps;
                mob_ticked = true;
            }
            // the interpolation towards the last packet
            if !mob_ticked && *steps > 0 {
                let n = *steps as f64;
                let is_player = matches!(e, Entity::Player(_));
                let b = e.base_mut();
                let (nx, ny, nz) = (b.x + (target.0 - b.x) / n, b.y + (target.1 - b.y) / n, b.z + (target.2 - b.z) / n);
                let yaw = b.yaw + wrap_degrees(target.3 - b.yaw) / *steps as f32;
                // (`entity_net_smooth`: another player is held by the blocks too; the flag is the world's, off is `set_position`)
                if is_player {
                    world.smooth_place(b, nx, ny, nz, *steps == 1);
                } else {
                    b.set_position(nx, ny, nz);
                }
                b.yaw = yaw;
                if let Some(l) = living_of(e) {
                    l.pitch += (target.4 - l.pitch) / *steps as f32;
                }
                *steps -= 1;
            }
            let (x, y, z, width, height, eid) = {
                let b = e.base();
                (b.x, b.y, b.z, b.width, b.height, b.id)
            };
            // (RAGDOLL V2, not vanilla: a body the server streams stays at its 19th death tick until the stream ends; the set is empty otherwise)
            let held = !world.ragdoll_hold.is_empty() && world.ragdoll_hold.contains(&eid);
            let mut gone = false;
            if let Some(l) = living_of(e) {
                if l.damaged_timer > 0 {
                    l.damaged_timer -= 1;
                }
                if l.health <= 0.0 && l.death_ticks < 20 && !(held && l.death_ticks >= 19) {
                    l.death_ticks += 1;
                    // LivingEntity.tickPostDeath (a dragon's is its own): on the 20th tick the body is removed and 20 `explode` puffs go up
                    // (a client's `isMultiplayer` skips the experience)
                    if l.death_ticks == 20 && l.dragon.is_none() {
                        gone = true;
                        particles.extend(mc_core::world::client_ticks::death_puffs((x, y, z), width, height, &l.random));
                    }
                }
                // LivingEntity.updateArmSwingProgress
                let duration = l.arm_swing_duration();
                if *swinging {
                    *swing_ticks += 1;
                    if *swing_ticks >= duration {
                        *swing_ticks = 0;
                        *swinging = false;
                    }
                } else {
                    *swing_ticks = 0;
                }
                l.attack_animation_progress = *swing_ticks as f32 / duration as f32;
                // the limbs
                let dx = x - l.last_x;
                let dz = z - l.last_z;
                // (a mob's limbs are swung by its `moveRelative`, in the core's client tick)
                if !mob_ticked {
                    l.last_walk_animation_speed = l.walk_animation_speed;
                    let mut s = (dx * dx + dz * dz).sqrt() as f32 * 4.0f32;
                    if s > 1.0 {
                        s = 1.0;
                    }
                    l.walk_animation_speed += (s - l.walk_animation_speed) * 0.4f32;
                    l.walk_animation_progress += l.walk_animation_speed;
                }
            }
            if gone {
                e.base_mut().removed = true;
            }
            // LivingEntity.tick after mobTick: the walk, `bodyMovement` (the body control of a mob with the new AI - `MobEntity.bodyMovement` -
            // which most of the mobs of 1.6.4 have, the body turned by the velocity for the rest) and the ranges of the angles
            world.client_living_rest(e);
            if let (Entity::PathMob(m), "creeper") = (&mut *e, r.kind.as_str()) {
                // CreeperEntity.onUpdate: the fuse runs with the state, 30 ticks at most; `lastFuse = fuse` first
                let state = r.creeper_state;
                let mut fuse = m.living.creeper_fuse.unwrap_or(0);
                m.living.creeper_last_fuse = fuse;
                // (the hiss when the fuse starts, `playSound("random.fuse", 1.0F, 0.5F)`, is silent on a client; the server's is heard)
                fuse = (fuse + state).clamp(0, 30);
                m.living.creeper_fuse = (fuse > 0).then_some(fuse);
            }
            if let Entity::Player(p) = &mut *e {
                // PlayerEntity.tick: the item in use - food shows its bits in the last 25 ticks, every fourth - and the use timer counts down
                if r.using_item {
                    if r.use_count <= 25 && r.use_count % 4 == 0 {
                        if let Some(held) = r.equipment[0].as_ref() {
                            world.client_remote_player_consume(p, held.id, particles);
                        }
                    }
                    r.use_count -= 1;
                    p.item_use_timer = r.use_count.max(0);
                }
                // RemoteClientPlayerEntity.tick: the synced flag 4 (`isUsingItem`) starts and ends the use of the item in hand
                let flag = r.data.get(&0).is_some_and(|v| matches!(v, SyncedValue::Byte(b) if *b as i32 & 16 != 0));
                if !r.using_item && flag && r.equipment[0].is_some() {
                    r.use_count = use_duration(r.equipment[0].as_ref().map_or(0, |h| h.id));
                    p.item_use_timer = r.use_count;
                    r.using_item = true;
                } else if r.using_item && !flag {
                    p.item_use_timer = 0;
                    r.use_count = 0;
                    r.using_item = false;
                }
            }
        self.sounds.extend(sounds);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Crash audit 1115 #10: a wire stack of an id nothing registers (422..2255, 2268..2299, above 32000, negative) is the unknown item, so the
    /// menu's stack operations (max size, stackable) work on it.
    #[test]
    fn a_wire_stack_of_an_unregistered_id_becomes_the_unknown_item() {
        for id in [422, 1000, 2255, 2268, 2299, 32001, 32767, -5] {
            let s = stack_of(&Some(NetItem { id, size: 3, metadata: 7, nbt: None })).expect("a stack");
            assert_eq!((s.size, s.metadata), (3, 7));
            assert!(mc_core::item::by_id(s.id).is_some(), "id {id} -> {}", s.id);
            assert_eq!(s.max_size(), 64);
            assert_eq!(s.max_damage(), 0);
        }
        // registered and placeholder ids are untouched
        for id in [1, 278, 2256, 255, 2300, 32000] {
            assert_eq!(stack_of(&Some(NetItem { id, size: 1, metadata: 0, nbt: None })).unwrap().id, id);
        }
    }

    /// A stack read from the wire keeps its tag's name ("tag"), so it matches the server's own copy (`NbtCompound.equals` compares names)
    /// and goes back out under the same name.
    #[test]
    fn a_stack_from_the_wire_keeps_the_name_of_its_tag() {
        let mut tag = mc_core::nbt::NbtCompound::new();
        tag.put("RepairCost", mc_core::nbt::Nbt::Int(3));
        let wire = NetItem { id: 278, size: 1, metadata: 5, nbt: Some(mc_core::nbt::NamedCompound { name: mc_net::JString::from("tag"), compound: tag.clone() }) };
        let s = stack_of(&Some(wire)).expect("a stack");
        assert_eq!(s.nbt.as_ref().map(|t| t.name.to_string()), Some("tag".to_string()));
        let mut named = tag;
        named.name = mc_net::JString::from("tag");
        assert!(mc_core::world::World::item_nbt_matches(s.nbt.as_ref(), Some(&named)));
        assert_eq!(net_item(&s).nbt.map(|n| n.name.to_string()), Some("tag".to_string()));
    }

    /// DEEP-ENTITIES: `setPositionAndRotation2` lifts an entity that a server packet put into a block onto the block's top (`d3` starts at 0, the top
    /// of the highest box over it). Under y 0 that put every item at the Deep's floor into the rock at y 0 (the move packets quantize y down to
    /// 1/32, so a resting item is a hair into its floor): the item is lifted by the hair, as at the surface.
    #[test]
    fn a_move_packet_lifts_an_item_in_the_floor_onto_it_below_zero_as_above() {
        let mut ys = Vec::new();
        for (floor, deep) in [(63, false), (-52, true)] {
            let mut w = World::new(true);
            if deep {
                w.set_bounds(mc_core::worldgen_ext::WorldBounds::TALL);
            }
            for cx in 0..2 {
                for cz in 0..2 {
                    w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
                }
            }
            for x in 4..14 {
                for z in 4..14 {
                    assert!(w.set_block_with_metadata(x, floor, z, 1, 0, 2));
                }
            }
            let mut e = Entities::new();
            let top = floor + 1;
            // the spawn, then the server's nil move of an item at rest, and a teleport; y in 1/32, the item's y is its middle (0.125 over its box's bottom)
            assert!(e.add_object(12, 2, (8 * 32, top * 32 + 3, 8 * 32), 0, 0, (0, 0, 0), 0));
            e.moved(&mut w, 12, (0, 0, 0), None);
            let after_move = e.map[&12].entity.base().y;
            e.teleport(&mut w, 12, (8 * 32, top * 32 + 2, 8 * 32), 0, 0);
            let after_teleport = e.map[&12].entity.base().y;
            for y in [after_move, after_teleport] {
                assert!(y - f64::from(top) > -0.2 && y - f64::from(top) < 0.5, "floor {floor}: the item is on the floor, not {} blocks from it", y - f64::from(top));
            }
            ys.push((after_move - f64::from(top), after_teleport - f64::from(top)));
        }
        assert!((ys[0].0 - ys[1].0).abs() < 1e-9 && (ys[0].1 - ys[1].1).abs() < 1e-9, "the same lift at the surface and in the Deep: {ys:?}");
    }

    /// DEEP-AUDIT: a cow over Deep rows the server has not sent yet stays at the y of its packets; at the surface, over no floor, it falls (the control).
    #[test]
    fn a_mob_over_unsent_deep_rows_does_not_fall_on_the_client() {
        let mut fell = Vec::new();
        for (y, deep) in [(64, false), (-40, true)] {
            let mut w = World::new(true);
            if deep {
                w.set_bounds(mc_core::worldgen_ext::WorldBounds::TALL);
            }
            for cx in 0..2 {
                for cz in 0..2 {
                    w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
                }
            }
            let mut e = Entities::new();
            assert!(e.add_mob(5, 92, (8 * 32, y * 32, 8 * 32), 0, 0, 0, &None));
            for _ in 0..20 {
                e.tick(&mut w);
            }
            fell.push(f64::from(y) - e.map[&5].entity.base().y);
        }
        assert!(fell[0] > 1.0, "the control falls over a missing floor: {}", fell[0]);
        assert!(fell[1].abs() < 1e-6, "no fall over unsent rows: {}", fell[1]);
    }

    fn world() -> World {
        let mut w = World::new(true);
        for cx in 0..4 {
            for cz in 0..4 {
                w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
            }
        }
        w
    }

    /// `BoatEntity.lerpPositionAndAngles`: an empty boat eases over 3 + 5 steps, and what the renderer interpolates from (`last_x`,
    /// `last_yaw`) is the position of the tick before - not the place of the spawn (the boat that rubber-banded to its placement point).
    #[test]
    fn an_empty_boat_eases_over_eight_ticks_and_keeps_its_last_position() {
        let mut w = world();
        let mut e = Entities::new();
        assert!(e.add_object(7, 1, (8 * 32, 64 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
        let start = match &e.map[&7].entity {
            Entity::Boat(b) => b.base.x,
            _ => unreachable!(),
        };
        e.moved(&mut w, 7, (32, 0, 0), Some((64, 0)));
        let mut last = start;
        for k in 1..=8 {
            e.tick(&mut w);
            let Entity::Boat(b) = &e.map[&7].entity else { unreachable!() };
            assert!(b.base.x > last, "tick {k}: the boat moves on");
            assert!((b.last_x - last).abs() < 1e-9, "tick {k}: last_x is the position before the tick");
            last = b.base.x;
        }
        let Entity::Boat(b) = &e.map[&7].entity else { unreachable!() };
        assert!((b.base.x - (start + 1.0)).abs() < 1e-6, "arrived at the packet's place after 8 ticks: {} from {}", b.base.x, start);
        assert!((b.base.yaw - 90.0).abs() < 1e-3);
    }

    /// `MinecartEntity.lerpPositionAndAngles`: 3 + 2 steps, and the previous position is kept for the renderer.
    #[test]
    fn a_minecart_eases_over_five_ticks() {
        let mut w = world();
        let mut e = Entities::new();
        assert!(e.add_object(8, 10, (8 * 32, 64 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
        let x0 = e.map[&8].entity.base().x;
        e.moved(&mut w, 8, (32, 0, 0), None);
        for k in 1..=5 {
            e.tick(&mut w);
            let Entity::Minecart(m) = &e.map[&8].entity else { unreachable!() };
            assert!(m.base.x > m.last_x, "tick {k}");
        }
        let Entity::Minecart(m) = &e.map[&8].entity else { unreachable!() };
        assert!((m.base.x - (x0 + 1.0)).abs() < 1e-6);
        e.tick(&mut w);
        let Entity::Minecart(m) = &e.map[&8].entity else { unreachable!() };
        assert_eq!(m.base.x, m.last_x, "at rest after the ease");
    }

    /// `handleAttachEntity` for a player that is not the camera's: it rides the cart, the cart's tick carries it
    /// (`updateRiderPositon`: -0.3 mounted, -0.5 the player's ride height with a remote player's eye height of 0).
    #[test]
    fn a_remote_rider_is_carried_by_the_cart() {
        let mut w = world();
        let mut e = Entities::new();
        assert!(e.add_object(8, 10, (8 * 32, 64 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
        e.add_player(9, "Rider", (3 * 32, 64 * 32, 3 * 32), 0, 0, 0, &None);
        e.own_id = Some(1);
        e.attach(9, 8, 1);
        assert_eq!(e.map[&9].entity.base().vehicle, Some(8));
        assert_eq!(e.map[&8].entity.base().rider, Some(9));
        // a data packet (the sneak flag) rebuilds the entity: the ride stays
        e.data(9, &Some(vec![Some(mc_net::packets::SyncedEntry { type_: 0, id: 0, value: Some(SyncedValue::Byte(2)), dirty: true })]));
        assert_eq!(e.map[&9].entity.base().vehicle, Some(8));
        e.moved(&mut w, 8, (32, 0, 0), None);
        for _ in 0..6 {
            e.tick(&mut w);
            let (c, p) = (e.map[&8].entity.base().clone(), e.map[&9].entity.base().clone());
            assert!((p.x - c.x).abs() < 1e-9 && (p.z - c.z).abs() < 1e-9, "the rider is at the cart's x and z");
            assert!((p.y - (c.y - 0.3f32 as f64 - 0.5)).abs() < 1e-6, "the rider sits at -0.8 from the cart's centre: {} {}", p.y, c.y);
        }
        // startRiding(null): put on top of the cart
        e.attach(9, -1, 1);
        assert_eq!(e.map[&9].entity.base().vehicle, None);
        assert_eq!(e.map[&8].entity.base().rider, None);
    }

    /// `RemoteClientPlayerEntity.tick`: the synced flag 4 starts the use of the item in hand, and a rebuild from a data packet keeps the
    /// timer and the ride.
    #[test]
    fn a_remote_player_draws_a_bow_while_the_flag_is_set() {
        use mc_net::packets::SyncedEntry;
        let mut w = world();
        let mut e = Entities::new();
        e.add_player(9, "Archer", (3 * 32, 64 * 32, 3 * 32), 0, 0, 261, &None);
        let flag = |v: i8| Some(vec![Some(SyncedEntry { type_: 0, id: 0, value: Some(SyncedValue::Byte(v)), dirty: true })]);
        let timer = |e: &Entities| match &e.map[&9].entity {
            Entity::Player(p) => p.item_use_timer,
            _ => unreachable!(),
        };
        e.tick(&mut w);
        assert_eq!(timer(&e), 0);
        e.data(9, &flag(16));
        e.tick(&mut w);
        assert_eq!(timer(&e), 72000, "the use begins with the bow's duration");
        e.tick(&mut w);
        assert_eq!(timer(&e), 71999, "and counts down");
        // a data packet that only changes the sneak flag keeps the use
        e.data(9, &flag(16 | 2));
        assert_eq!(timer(&e), 71999);
        e.data(9, &flag(0));
        e.tick(&mut w);
        assert_eq!(timer(&e), 0, "the flag ending ends the use");
    }

    /// A flame bow's arrow burns on a client by the synced flag alone (`Entity.isOnFire`: `onFireTimer > 0 || getFlag(0)`; the client's
    /// `Entity.baseTick` zeroes the timer and does not touch the flag), so the flame is drawn for the whole flight and until the flag drops.
    #[test]
    fn a_flame_arrow_burns_by_the_synced_flag_all_through_its_flight() {
        use mc_net::packets::SyncedEntry;
        let mut w = world();
        let mut e = Entities::new();
        assert!(e.add_object(11, 60, (8 * 32, 20 * 32, 8 * 32), 0, 0, (4000, 800, 0), 1));
        assert!(!crate::entity_render::is_on_fire(&e.map[&11].entity), "no flag yet");
        let flag = |v: i8| Some(vec![Some(SyncedEntry { type_: 0, id: 0, value: Some(SyncedValue::Byte(v)), dirty: true })]);
        e.data(11, &flag(1));
        for _ in 0..6 {
            e.tick(&mut w);
            let b = e.map[&11].entity.base();
            assert!(b.fire_flag && b.on_fire_timer == 0, "the tick keeps the flag and the timer is 0");
            assert!(crate::entity_render::is_on_fire(&e.map[&11].entity));
        }
        // (the arrow flew on)
        assert!(e.map[&11].entity.base().x > 8.0);
        e.data(11, &flag(0));
        assert!(!crate::entity_render::is_on_fire(&e.map[&11].entity), "the server put it out");
    }

    /// S2b: an item's bob offset (`EntityItem.hoverStart`) is drawn once when the client makes the item, and a data packet that rebuilds
    /// it keeps that value (the rebuild used to draw a new one, so a dropped item bobbed from a different height after each packet).
    #[test]
    fn a_dropped_items_hover_offset_survives_a_data_rebuild() {
        use mc_net::packets::{SyncedEntry, SyncedValue};
        let mut e = Entities::new();
        assert!(e.add_object(12, 2, (8 * 32, 64 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
        let hover = |e: &Entities| match &e.map[&12].entity {
            Entity::Item(it) => it.hover_start,
            _ => unreachable!(),
        };
        let at_spawn = hover(&e);
        assert!(at_spawn > 0.0 && at_spawn < std::f32::consts::TAU, "drawn from (0, 2PI): {at_spawn}");
        for _ in 0..3 {
            e.data(12, &Some(vec![Some(SyncedEntry { type_: 2, id: 3, value: Some(SyncedValue::Int(5)), dirty: true })]));
            assert_eq!(hover(&e).to_bits(), at_spawn.to_bits(), "a rebuild keeps the offset");
        }
    }

    /// The report of 2026-10-25 ("dropped items render at a much lower frame rate"): an item moves in the client's entity phase and
    /// the network phase after it stored `lastTickPos` over the new position, so the draw had nothing to interpolate between (the item
    /// stepped at the tick rate). The position between two ticks is strictly between the two, as `RenderItem` reads
    /// `lastTickPos + (pos - lastTickPos) * partialTicks`.
    #[test]
    fn a_dropped_item_is_drawn_between_its_last_and_current_position() {
        let mut w = world();
        let mut e = Entities::new();
        assert!(e.add_object(12, 2, (8 * 32, 64 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
        e.tick(&mut w);
        for tick in 0..5 {
            // (a client tick: the entities' update, then the network phase)
            let before = e.map[&12].entity.base().y;
            e.tick_items(&mut w);
            e.tick(&mut w);
            let after = e.map[&12].entity.base().y;
            assert!(after < before, "tick {tick}: the item falls ({before} -> {after})");
            for partial in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
                let drawn = crate::entity_render::position(&e.map[&12].entity, partial).1;
                let want = before + (after - before) * partial as f64;
                assert!((drawn - want).abs() < 1e-12, "tick {tick}, partial {partial}: drawn at {drawn}, interpolated {want}");
            }
        }
    }

    /// The same for the other entities that move on their own between the server's packets: orbs, arrows, thrown things, TNT, falling
    /// blocks and carts are drawn at `lastTickPos + (pos - lastTickPos) * partialTicks`, whatever the phase of the client tick that moved them.
    #[test]
    fn the_other_moving_entities_are_drawn_between_their_last_and_current_position() {
        let mut w = world();
        let mut e = Entities::new();
        let at = (8 * 32, 64 * 32, 8 * 32);
        assert!(e.add_object(20, 60, at, 0, 0, (4000, 800, 0), 1), "arrow");
        assert!(e.add_object(21, 61, at, 0, 0, (2000, 400, 0), 0), "snowball");
        assert!(e.add_object(22, 50, at, 0, 0, (0, 0, 0), 0), "tnt");
        assert!(e.add_object(23, 70, at, 0, 0, (0, 0, 0), 12), "falling sand");
        assert!(e.add_object(24, 10, at, 0, 0, (0, 0, 0), 0), "minecart");
        e.add_orb(25, at, 3);
        let ids = [20, 21, 22, 23, 24, 25];
        for id in ids {
            assert!(e.map.contains_key(&id), "entity {id} exists");
        }
        e.tick(&mut w);
        let mut moved = [0usize; 6];
        for tick in 0..6 {
            let before: Vec<(f64, f64, f64)> = ids.iter().map(|id| e.map.get(id).map_or((0.0, 0.0, 0.0), |r| { let b = r.entity.base(); (b.x, b.y, b.z) })).collect();
            let drawn_before: Vec<(f64, f64, f64)> = ids.iter().map(|id| e.map.get(id).map_or((0.0, 0.0, 0.0), |r| crate::entity_render::position(&r.entity, 1.0))).collect();
            e.tick_items(&mut w);
            e.tick(&mut w);
            for (i, id) in ids.iter().enumerate() {
                let Some(r) = e.map.get(id) else { continue };
                let b = r.entity.base();
                let now = (b.x, b.y, b.z);
                if now == before[i] {
                    continue;
                }
                moved[i] += 1;
                for partial in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
                    let drawn = crate::entity_render::position(&r.entity, partial);
                    let want = (
                        drawn_before[i].0 + (now.0 - drawn_before[i].0) * partial as f64,
                        drawn_before[i].1 + (now.1 - drawn_before[i].1) * partial as f64,
                        drawn_before[i].2 + (now.2 - drawn_before[i].2) * partial as f64,
                    );
                    assert!(
                        (drawn.0 - want.0).abs() < 1e-9 && (drawn.1 - want.1).abs() < 1e-9 && (drawn.2 - want.2).abs() < 1e-9,
                        "entity {id}, tick {tick}, partial {partial}: drawn at {drawn:?}, interpolated {want:?}"
                    );
                }
            }
        }
        eprintln!("ticks that moved: {moved:?}");
        assert!(moved[0] >= 3 && moved[1] >= 3, "the arrow and the snowball fly: {moved:?}");
    }

    /// `handleAttachEntity` sets a boat empty or not: the rider of the camera makes it ridden (it then runs its own physics).
    #[test]
    fn a_boat_knows_whether_it_is_ridden() {
        let mut e = Entities::new();
        assert!(e.add_object(7, 1, (8 * 32, 64 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
        e.add_player(9, "Rider", (3 * 32, 64 * 32, 3 * 32), 0, 0, 0, &None);
        e.own_id = Some(1);
        e.attach(1, 7, 1);
        let Entity::Boat(b) = &e.map[&7].entity else { unreachable!() };
        assert!(!b.empty);
        e.attach(9, 7, 1);
        let Entity::Boat(b) = &e.map[&7].entity else { unreachable!() };
        assert!(b.empty, "a remote rider does not make it the client's to drive");
    }

    // ---- D232: the entities of a server game that were not drawn, and the client's own tick of the mobs

    fn floor(w: &mut World) {
        for x in 0..40 {
            for z in 0..40 {
                w.set_block_with_metadata(x, 3, z, 1, 0, 0);
            }
        }
    }

    fn horse_flags(v: i32) -> Option<Vec<Option<SyncedEntry>>> {
        Some(vec![Some(SyncedEntry { type_: 2, id: 16, value: Some(SyncedValue::Int(v)), dirty: true })])
    }

    /// `HorseBaseEntity.moveRelative` on a client: a saddled horse with a rider takes the rider's angles at once (yaw as it is, pitch
    /// halved, the head and the body with the yaw) and moves by the packets alone - not by the velocity the server told it, which an
    /// unsaddled or unridden horse (an ordinary mob) goes on by between the packets.
    #[test]
    fn a_ridden_saddled_horse_takes_its_riders_angles_and_is_moved_by_the_packets_alone() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        e.own_id = Some(1);
        // 5: tame (2) and saddled (4), ridden by the player; 6: the same horse without a rider; 7: ridden, but no saddle
        assert!(e.add_mob(5, 100, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &horse_flags(2 | 4)));
        assert!(e.add_mob(6, 100, (12 * 32, 4 * 32, 8 * 32), 0, 0, 0, &horse_flags(2 | 4)));
        assert!(e.add_mob(7, 100, (16 * 32, 4 * 32, 8 * 32), 0, 0, 0, &horse_flags(2)));
        e.attach(1, 5, 1);
        e.own_look = Some((120.0, 40.0));
        e.local_ride = Some((0.98, 120.0));
        for id in [5, 6, 7] {
            e.velocity(id, (2000, 0, 0));
        }
        {
            let Entity::PathMob(m) = &mut e.map.get_mut(&5).unwrap().entity else { unreachable!() };
            m.living.horse.as_mut().unwrap().sound_ticks = 7;
        }
        for _ in 0..6 {
            e.tick(&mut w);
        }
        let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
        assert_eq!(m.living.horse.as_ref().unwrap().sound_ticks, 7, "the rider pushes forward (forwardSpeed 0.98): the counter runs on");
        assert_eq!((m.base.yaw, m.living.last_yaw), (120.0, 120.0), "the rider's yaw, at once");
        assert_eq!(m.living.pitch, 20.0, "half of the rider's pitch");
        assert_eq!((m.living.head_yaw, m.living.body_yaw), (120.0, 120.0));
        assert!((m.base.x - 8.0).abs() < 1e-9 && (m.base.z - 8.0).abs() < 1e-9, "it did not move on its own: {} {}", m.base.x, m.base.z);
        assert_eq!(m.base.step_height, 1.0);
        let Entity::PathMob(unridden) = &e.map[&6].entity else { unreachable!() };
        assert!(unridden.base.x > 12.5, "without a rider the velocity carries it: {}", unridden.base.x);
        assert_eq!(unridden.base.step_height, 0.5);
        assert_eq!(unridden.base.yaw, 0.0, "and nothing turns it");
        let Entity::PathMob(unsaddled) = &e.map[&7].entity else { unreachable!() };
        assert!(unsaddled.base.x > 16.5, "a rider without a saddle does not steer it: {}", unsaddled.base.x);
        // the walk is read off the distance the packets moved it
        e.moved(&mut w, 5, (16, 0, 0), None);
        e.tick(&mut w);
        let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
        // (a third of the 0.5 block to the packet: 0.1667 * 4 = 0.667, the amount goes 0.4 of the way to it)
        assert!((m.base.x - (8.0 + 0.5 / 3.0)).abs() < 1e-9, "{}", m.base.x);
        assert!((m.living.walk_animation_speed - 0.4 * 0.5 / 3.0 * 4.0).abs() < 1e-4, "{}", m.living.walk_animation_speed);
        assert_eq!(m.living.walk_animation_progress, m.living.walk_animation_speed);
        for _ in 0..3 {
            e.tick(&mut w);
        }
        let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
        assert!((m.base.x - 8.5).abs() < 1e-9, "moved by the lerp to the packet alone: {}", m.base.x);
        // the rider lets go of the key: `forwardSpeed <= 0` resets the counter
        e.local_ride = Some((0.0, 120.0));
        e.tick(&mut w);
        let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
        assert_eq!(m.living.horse.as_ref().unwrap().sound_ticks, 0);
    }

    /// The same horse under a remote player: the player's angles (and `forwardSpeed` 0: the sound counter is reset).
    #[test]
    fn a_horse_under_a_remote_player_takes_that_players_angles() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        e.own_id = Some(1);
        assert!(e.add_mob(5, 100, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &horse_flags(2 | 4)));
        e.add_player(9, "Rider", (8 * 32, 5 * 32, 8 * 32), 64, 32, 0, &None);
        e.attach(9, 5, 1);
        {
            let Entity::PathMob(m) = &mut e.map.get_mut(&5).unwrap().entity else { unreachable!() };
            m.living.horse.as_mut().unwrap().sound_ticks = 7;
        }
        e.tick(&mut w);
        let (ryaw, rpitch) = match &e.map[&9].entity {
            Entity::Player(p) => (p.base.yaw, p.living.pitch),
            _ => unreachable!(),
        };
        assert!(ryaw != 0.0, "the rider looks somewhere ({ryaw})");
        let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
        assert_eq!(m.base.yaw, ryaw);
        assert_eq!(m.living.pitch, rpitch * 0.5);
        assert_eq!(m.living.horse.as_ref().unwrap().sound_ticks, 0);
    }

    /// `LivingEntity.updateArmSwing`: a swing lasts `getArmSwingDuration()` = 6 ticks (not 8), and a new one starts only when the
    /// running one is past half of it.
    #[test]
    fn a_remote_players_swing_lasts_six_ticks() {
        let mut w = world();
        let mut e = Entities::new();
        e.own_id = Some(1);
        e.add_player(9, "Swinger", (3 * 32, 64 * 32, 3 * 32), 0, 0, 0, &None);
        e.animation(9, 1);
        let progress = |e: &Entities| match &e.map[&9].entity {
            Entity::Player(p) => p.living.attack_animation_progress,
            _ => unreachable!(),
        };
        let mut seen = Vec::new();
        for _ in 0..8 {
            e.tick(&mut w);
            seen.push(progress(&e));
            if seen.len() == 3 {
                // (a second swing packet in the first half - 2 ticks into the 6 - restarts nothing)
                e.animation(9, 1);
            }
        }
        assert_eq!(seen, vec![0.0, 1.0 / 6.0, 2.0 / 6.0, 3.0 / 6.0, 4.0 / 6.0, 5.0 / 6.0, 0.0, 0.0]);
        assert!(!e.map[&9].swinging);
        // past half of it (3 ticks in), the packet starts a new swing
        e.animation(9, 1);
        for _ in 0..4 {
            e.tick(&mut w);
        }
        e.animation(9, 1);
        e.tick(&mut w);
        assert_eq!(progress(&e), 0.0, "restarted: the tick after the packet is the first of a swing");
    }

    /// `ChickenEntity.mobTick` on a client: a chicken falling off a ledge glides (its fall is slowed) and flaps its wings the whole
    /// way, and folds them on the ground - the client's own physics decides `onGround`, as the packets do not carry it.
    #[test]
    fn a_chicken_falling_on_a_client_flaps_and_folds_its_wings_on_the_ground() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        assert!(e.add_mob(5, 93, (8 * 32, 30 * 32, 8 * 32), 0, 0, 0, &None));
        let mut falling_ticks = 0;
        let mut slowest = 0.0f64;
        for _ in 0..600 {
            e.tick(&mut w);
            let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
            if !m.base.on_ground {
                falling_ticks += 1;
                slowest = slowest.min(m.base.velocity_y);
                if falling_ticks > 3 {
                    assert_eq!(m.flap_speed, 1.0, "the wings are out while it falls");
                }
            }
        }
        let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
        assert!(falling_ticks > 100, "it fell for {falling_ticks} ticks");
        assert!(slowest > -0.2, "the wings slow the fall: {slowest}");
        assert!(m.base.on_ground && m.flap_speed == 0.0, "landed, wings in (y {})", m.base.y);
        assert!((m.base.y - 4.0).abs() < 1e-6);
        assert!(m.flap_progress > 100.0, "the flapping ran: {}", m.flap_progress);
    }

    /// PT22-B1: a chicken walking on a floor (the server sends a relative move every few ticks, the packets carry no `onGround`) is on the
    /// ground on the client's own physics on every tick, so its wings stay folded (`flap_speed` 0): `EntityChicken.onLivingUpdate` flaps
    /// them only while `!onGround`.
    #[test]
    fn a_chicken_walking_on_a_floor_stays_on_the_ground_and_keeps_its_wings_folded() {
        let mut report = Vec::new();
        for smooth in [false, true] {
            // the server's y (exact on a floor, see `chicken_ground_tests` of mc-core) lands on the floor or a step above it (a step BELOW it, `dy` -1, is a box inside the floor: vanilla's physics lets it sink and flap, and the server never sends it)
            for dy in [0i8, 1] {
                let mut w = world();
                w.remote_net_smooth = smooth;
                floor(&mut w);
                let mut e = Entities::new();
                assert!(e.add_mob(5, 93, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
                let mut air = 0;
                let mut first = String::new();
                for t in 0..200 {
                    if t % 3 == 0 {
                        // (one step off the floor, then back: the y stays within a step of it)
                        let step = if t % 6 == 0 { dy } else { -dy };
                        e.moved(&mut w, 5, (2, step, 1), None);
                    }
                    e.tick(&mut w);
                    let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
                    if t > 0 && !m.base.on_ground {
                        air += 1;
                        if first.is_empty() {
                            first = format!("t{t} y={:.6} vy={:.4}", m.base.y, m.base.velocity_y);
                        }
                    }
                }
                if air > 0 {
                    report.push(format!("smooth {smooth} dy {dy}: airborne {air} of 199 ticks, first {first}"));
                }
            }
        }
        assert!(report.is_empty(), "{report:#?}");
    }

    /// PT22-B1 (single player): a chicken standing still is refreshed by the position packet the tracker sends every 60 ticks (a move of 0), with or without
    /// the exact position of `MCRS|Prec`: it stays on the ground.
    #[test]
    fn a_resting_chicken_stays_on_the_ground_when_the_60_tick_position_packet_arrives() {
        let mut report = Vec::new();
        for (smooth, prec) in [(false, false), (true, false), (true, true)] {
            let mut w = world();
            w.remote_net_smooth = smooth;
            floor(&mut w);
            let mut e = Entities::new();
            assert!(e.add_mob(5, 93, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
            let mut air = Vec::new();
            for t in 0..300 {
                if t % 60 == 59 {
                    e.moved(&mut w, 5, (0, 0, 0), None);
                    if prec {
                        e.precise(5, (0, 0, 0));
                    }
                }
                e.tick(&mut w);
                let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
                if t > 5 && !m.base.on_ground {
                    air.push(format!("t{t} y={:?} vy={:?}", m.base.y, m.base.velocity_y));
                }
            }
            if !air.is_empty() {
                report.push(format!("smooth {smooth} prec {prec}: airborne {} ticks, first {:?}", air.len(), &air[..air.len().min(3)]));
            }
        }
        assert!(report.is_empty(), "{report:#?}");
    }

    /// `SquidEntity.mobTick` on a client: in water the tentacles move, the body turns with the velocity the server told it.
    #[test]
    fn a_squid_swims_on_the_client() {
        let mut w = world();
        floor(&mut w);
        for x in 5..12 {
            for y in 4..9 {
                for z in 5..12 {
                    w.set_block_with_metadata(x, y, z, 9, 0, 0);
                }
            }
        }
        let mut e = Entities::new();
        assert!(e.add_mob(6, 94, (8 * 32, 6 * 32, 8 * 32), 0, 0, 0, &None));
        e.velocity(6, (400, 0, 300));
        let (mut tentacles, mut rolls) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
        for _ in 0..60 {
            e.tick(&mut w);
            let Entity::PathMob(m) = &e.map[&6].entity else { unreachable!() };
            tentacles.insert(m.squid.tentacle_movement.to_bits());
            rolls.insert(m.squid.body_roll.to_bits());
        }
        let Entity::PathMob(m) = &e.map[&6].entity else { unreachable!() };
        assert!(tentacles.len() > 40, "the tentacles move");
        assert!(rolls.len() > 5, "the body rolls");
        assert!(m.squid.body_pitch != 0.0, "and pitches with its velocity");
    }

    /// `SlimeEntity.tick`: landing squashes (target stretch -0.5, then 0.6 of it each tick) and a jump stretches (1.0).
    #[test]
    fn a_slime_squashes_when_it_lands_on_the_client() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        assert!(e.add_mob(7, 55, (8 * 32, 8 * 32, 8 * 32), 0, 0, 0, &None));
        let mut squashed = false;
        let mut stretched = false;
        for _ in 0..60 {
            e.tick(&mut w);
            let Entity::PathMob(m) = &e.map[&7].entity else { unreachable!() };
            squashed |= m.slime.stretch < -0.05;
            stretched |= m.slime.target_stretch > 0.3;
        }
        assert!(stretched, "it left the ground (the stretch of the fall)");
        assert!(squashed, "it landed");
        let Entity::PathMob(m) = &e.map[&7].entity else { unreachable!() };
        assert!(m.slime.stretch.abs() < 0.01, "and settled: {}", m.slime.stretch);
    }

    /// The packets 23 and 24 of the End's and the Nether's entities build entities the client draws.
    #[test]
    fn crystals_dragons_withers_skulls_eyes_anvils_and_knots_are_built_from_their_packets() {
        let mut e = Entities::new();
        assert!(e.add_object(1, 51, (8 * 32, 8 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
        assert!(matches!(e.map[&1].entity, Entity::Crystal(_)));
        assert!(e.add_object(2, 72, (8 * 32, 8 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
        assert!(matches!(e.map[&2].entity, Entity::EnderEye(_)));
        // a falling anvil: the id in the low 16 bits of `data`, the metadata in the high ones
        assert!(e.add_object(3, 70, (8 * 32, 8 * 32, 8 * 32), 0, 0, (0, 0, 0), 145 | 2 << 16));
        match &e.map[&3].entity {
            Entity::FallingBlock(f) => assert_eq!((f.block, f.metadata), (145, 2)),
            other => panic!("{other:?}"),
        }
        assert!(e.add_object(4, 66, (8 * 32, 8 * 32, 8 * 32), 0, 0, (800, 0, 0), 0));
        match &e.map[&4].entity {
            Entity::Fireball(f) => assert!(f.wither && !f.small && f.base.width == 0.3125),
            other => panic!("{other:?}"),
        }
        assert!(e.add_object(5, 77, (9 * 32, 4 * 32, 9 * 32), 0, 0, (0, 0, 0), 0));
        match &e.map[&5].entity {
            Entity::Hanging(h) => assert!(matches!(h.kind, mc_core::entity::HangingKind::LeashKnot) && (h.block_x, h.block_y, h.block_z) == (9, 4, 9)),
            other => panic!("{other:?}"),
        }
        assert!(e.add_mob(6, 63, (8 * 32, 80 * 32, 8 * 32), 0, 0, 0, &None));
        assert!(matches!(&e.map[&6].entity, Entity::PathMob(m) if m.kind == mc_core::entity::MobKind::EnderDragon && m.living.dragon.is_some()));
        assert!(e.add_mob(7, 64, (8 * 32, 80 * 32, 8 * 32), 0, 0, 0, &None));
        assert!(matches!(&e.map[&7].entity, Entity::PathMob(m) if m.kind == mc_core::entity::MobKind::Wither && m.living.wither.is_some()));
    }

    /// A dispenser's fire charge has no shooter, so its spawn packet carries no velocity (`AddEntityPacket` writes it only when `data > 0`):
    /// the client builds `SmallFireballEntity(world, x, y, z, 0, 0, 0)` whose acceleration is 0 / 0 = NaN, and its place is NaN a tick later.
    /// The original client draws no dispensed fire charge either (the report of play-test 2): kept, not fixed.
    #[test]
    fn a_dispensed_fire_charge_goes_nan_as_in_the_original() {
        let mut w = world();
        let mut e = Entities::new();
        assert!(e.add_object(8, 64, (8 * 32, 6 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
        for _ in 0..2 {
            e.tick(&mut w);
        }
        assert!(e.map[&8].entity.base().x.is_nan());
        // a blaze's fire charge (the shooter's id in `data`) flies
        assert!(e.add_object(9, 64, (8 * 32, 6 * 32, 8 * 32), 0, 0, (800, 0, 0), 4));
        for _ in 0..4 {
            e.tick(&mut w);
        }
        assert!(e.map[&9].entity.base().x > 8.0);
    }

    /// Playtest 2026-10-21: a primed TNT that never de-renders. `TntBlock.onBroken` / `ignite` only spawn the entity on the server
    /// (`!world.isMultiplayer`); the client's own world (prediction of a placed block or a switched redstone block next to a TNT block)
    /// must not get a primed TNT of its own: nothing ticks or removes it there, and the second pass of `render_entities` draws it for good.
    #[test]
    fn a_client_world_never_primes_a_tnt_entity() {
        let spawned = |w: &World| w.entities().filter(|e| matches!(e, Entity::PrimedTnt(_))).count();
        // the TNT is placed next to a powering block
        let mut w = world();
        w.is_multiplayer = true;
        floor(&mut w);
        w.set_block_with_metadata(5, 4, 5, 152, 0, 3);
        w.set_block_with_metadata(6, 4, 5, 46, 0, 3);
        assert_eq!(spawned(&w), 0, "TNT placed next to a redstone block (onAdded)");
        // the powering block is placed next to the TNT
        let mut w = world();
        w.is_multiplayer = true;
        floor(&mut w);
        w.set_block_with_metadata(6, 4, 5, 46, 0, 3);
        w.set_block_with_metadata(5, 4, 5, 152, 0, 3);
        assert_eq!(spawned(&w), 0, "a redstone block placed next to TNT (neighborChanged)");
    }

    /// `PrimedTntEntity.tick` on a client: it falls on its gravity between the server's packets (0.04, drag 0.98) instead of waiting
    /// for them (the stutter of a falling primed TNT), puffs one `smoke` a tick 0.5 above itself while the fuse (80) burns, keeps
    /// the fuse and the velocity a data packet found, and is gone at the end of the fuse (the explosion is the server's).
    #[test]
    fn a_primed_tnt_falls_and_smokes_on_the_client_tick() {
        use mc_net::packets::SyncedEntry;
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        assert!(e.add_object(21, 50, (8 * 32, 20 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
        assert_eq!(e.map[&21].entity.base().x, 8.0);
        match &e.map[&21].entity {
            Entity::PrimedTnt(t) => assert_eq!(t.fuse, 80, "the client's own TNT starts at 80"),
            _ => panic!("a primed TNT"),
        }
        // (the server's velocity packet at the spawn)
        e.velocity(21, (0, 0, 0));
        let g = 0.04f32 as f64;
        let d = 0.98f32 as f64;
        let mut vy = 0.0f64;
        let mut y = 20.0f64;
        for n in 1..=6 {
            let puffs = e.tick(&mut w);
            vy -= g;
            y += vy;
            vy *= d;
            let b = e.map[&21].entity.base();
            assert!((b.y - y).abs() < 1.0e-9, "tick {n}: y {} vs {y}", b.y);
            let smoke: Vec<_> = puffs.iter().filter(|p| p.name == "smoke").collect();
            assert_eq!(smoke.len(), 1, "one puff a tick");
            assert!((smoke[0].pos.1 - (b.y + 0.5)).abs() < 1.0e-9 && smoke[0].vel == (0.0, 0.0, 0.0));
        }
        // a flag packet does not reset the fuse (or put the TNT back)
        let y_now = e.map[&21].entity.base().y;
        e.data(21, &Some(vec![Some(SyncedEntry { type_: 0, id: 0, value: Some(SyncedValue::Byte(1)), dirty: true })]));
        match &e.map[&21].entity {
            Entity::PrimedTnt(t) => assert!(t.fuse == 74 && t.base.fire_flag && t.base.y == y_now, "fuse {}", t.fuse),
            _ => panic!("a primed TNT"),
        }
        // it lands on the floor, bounces (-0.5) and loses its sideways speed (0.7), and the fuse ends it
        for _ in 0..60 {
            e.tick(&mut w);
        }
        assert!(e.map[&21].entity.base().y > 3.9 && e.map[&21].entity.base().y < 6.0, "it rests on the floor: {}", e.map[&21].entity.base().y);
        let mut last = 0;
        for _ in 0..30 {
            e.tick(&mut w);
            last += 1;
            if !e.map.contains_key(&21) {
                break;
            }
        }
        assert!(!e.map.contains_key(&21), "the fuse ran out (81 ticks in all)");
        assert_eq!(66 + last, 81, "removed on the 81st tick");
    }

    /// A falling block of a server falls on the client's gravity and stays where it stops (the landing is the server's).
    #[test]
    fn a_falling_block_falls_on_the_client() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        assert!(e.add_object(3, 70, (8 * 32, 20 * 32, 8 * 32), 0, 0, (0, 0, 0), 145));
        let y0 = e.map[&3].entity.base().y;
        for _ in 0..20 {
            e.tick(&mut w);
        }
        assert!(e.map[&3].entity.base().y < y0 - 3.0);
        for _ in 0..60 {
            e.tick(&mut w);
        }
        let b = e.map[&3].entity.base();
        assert!(b.on_ground && (b.y - 4.49).abs() < 0.02, "it rests on the floor: {}", b.y);
    }

    /// `handleAttachEntity` type 1: the mob is held by the entity (a knot); the holder leaving lets it go.
    #[test]
    fn a_lead_ties_a_mob_to_its_holder_until_the_holder_is_gone() {
        let mut e = Entities::new();
        assert!(e.add_object(5, 77, (9 * 32, 4 * 32, 9 * 32), 0, 0, (0, 0, 0), 0));
        assert!(e.add_mob(6, 90, (10 * 32, 4 * 32, 9 * 32), 0, 0, 0, &None));
        e.leash(6, 5);
        let Entity::PathMob(m) = &e.map[&6].entity else { unreachable!() };
        assert!(m.living.leashed && m.living.leash_holder == Some(5));
        e.remove(5);
        let Entity::PathMob(m) = &e.map[&6].entity else { unreachable!() };
        assert!(!m.living.leashed && m.living.leash_holder.is_none());
        // (and a pig that is held keeps its lead across a data packet that rebuilds it)
        assert!(e.add_object(5, 77, (9 * 32, 4 * 32, 9 * 32), 0, 0, (0, 0, 0), 0));
        e.leash(6, 5);
        e.data(6, &Some(vec![Some(SyncedEntry { type_: 0, id: 16, value: Some(SyncedValue::Byte(1)), dirty: true })]));
        let Entity::PathMob(m) = &e.map[&6].entity else { unreachable!() };
        assert!(m.living.leashed && m.living.leash_holder == Some(5));
    }

    /// `bp_leads`: a boat can be the led end of a lead; the holder leaving, or a data packet for the boat, behaves as for a mob.
    #[test]
    fn a_lead_ties_a_boat_to_its_holder_until_the_holder_is_gone() {
        let mut e = Entities::new();
        assert!(e.add_object(5, 77, (9 * 32, 4 * 32, 9 * 32), 0, 0, (0, 0, 0), 0));
        assert!(e.add_object(7, 1, (12 * 32, 4 * 32, 9 * 32), 0, 0, (0, 0, 0), 0));
        e.leash(7, 5);
        let Entity::Boat(b) = &e.map[&7].entity else { unreachable!() };
        assert!(b.leashed && b.leash_holder == Some(5) && b.leash_holder_nid == 5);
        e.data(7, &Some(vec![Some(SyncedEntry { type_: 0, id: 17, value: Some(SyncedValue::Int(3)), dirty: true })]));
        let Entity::Boat(b) = &e.map[&7].entity else { unreachable!() };
        assert!(b.leashed && b.leash_holder == Some(5), "a data packet keeps the lead");
        e.leash(7, -1);
        let Entity::Boat(b) = &e.map[&7].entity else { unreachable!() };
        assert!(!b.leashed && b.leash_holder.is_none() && b.leash_holder_nid == -1);
        e.leash(7, 5);
        e.remove(5);
        let Entity::Boat(b) = &e.map[&7].entity else { unreachable!() };
        assert!(!b.leashed && b.leash_holder.is_none());
    }

    /// The dragon's flight history, its wings and the crystal that heals it are the client's own tick; a data packet does not reset them.
    #[test]
    fn the_dragon_beats_its_wings_and_keeps_its_history_across_a_data_packet() {
        let mut w = world();
        let mut e = Entities::new();
        assert!(e.add_object(1, 51, (8 * 32, 40 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
        assert!(e.add_mob(6, 63, (8 * 32, 40 * 32, 24 * 32), 0, 0, 0, &None));
        for _ in 0..30 {
            e.tick(&mut w);
        }
        let seg = |e: &Entities| match &e.map[&6].entity {
            Entity::PathMob(m) => m.living.dragon.as_ref().map(|d| (d.latest_segment, d.wing_position, d.connected_crystal)).unwrap(),
            _ => unreachable!(),
        };
        let (ls, wing, _) = seg(&e);
        assert!(ls >= 0 && wing > 0.0, "the history runs and the wings beat");
        e.data(6, &Some(vec![Some(SyncedEntry { type_: 2, id: 6, value: Some(SyncedValue::Float(150.0)), dirty: true })]));
        let (ls2, wing2, _) = seg(&e);
        assert_eq!((ls, wing), (ls2, wing2), "the data packet kept the dragon's state");
        let Entity::PathMob(m) = &e.map[&6].entity else { unreachable!() };
        assert_eq!(m.living.health, 150.0);
    }

    /// `handleAddPainting` and the item frame's spawn packet (type 71, the facing in `data`) hang an entity on the block; the frame's item
    /// and rotation come with its data packets.
    #[test]
    fn paintings_and_item_frames_of_a_server_are_hung_on_their_blocks() {
        let mut e = Entities::new();
        assert!(e.add_painting(1, (5, 4, 5), 2, "Kebab"));
        match &e.map[&1].entity {
            Entity::Hanging(h) => assert!(matches!(h.kind, mc_core::entity::HangingKind::Painting { motive: Some(_) }) && h.dir == 2),
            other => panic!("{other:?}"),
        }
        assert!(!e.add_painting(2, (5, 4, 5), 2, "NoSuchMotive"));
        assert!(e.add_object(3, 71, (9 * 32, 4 * 32, 9 * 32), 0, 0, (0, 0, 0), 3));
        let item = SyncedEntry { type_: 5, id: 2, value: Some(SyncedValue::Item(Some(NetItem { id: 264, size: 1, metadata: 0, nbt: None }))), dirty: true };
        let rotation = SyncedEntry { type_: 0, id: 3, value: Some(SyncedValue::Byte(2)), dirty: true };
        e.data(3, &Some(vec![Some(item), Some(rotation)]));
        match &e.map[&3].entity {
            Entity::Hanging(h) => match &h.kind {
                mc_core::entity::HangingKind::ItemFrame { item: Some(s), rotation, .. } => assert_eq!((s.id, *rotation, h.dir), (264, 2, 3)),
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        }
    }

    fn squid_state(e: &Entities, id: i32) -> (f32, f32, f32) {
        let Entity::PathMob(m) = &e.map[&id].entity else { unreachable!() };
        (m.squid.tentacle_rotation, m.squid.body_pitch, m.squid.body_roll)
    }

    /// `SquidEntity.mobTick` on a client (play-test 2: "squids walk in the water"): the tentacles, the body's pitch and roll are
    /// the client's own animation, run every tick whatever the server sends. In water the roll turns and the pitch follows the
    /// velocity the server gave; out of water the pitch sinks towards -90 and the tentacles beat.
    #[test]
    fn a_squid_swims_on_the_clients_tick() {
        let mut w = world();
        for x in 0..32 {
            for z in 0..32 {
                for y in 60..70 {
                    w.set_block_with_metadata(x, y, z, 9, 0, 2);
                }
            }
        }
        let mut e = Entities::new();
        assert!(e.add_mob(5, 94, (16 * 32, 64 * 32, 16 * 32), 0, 0, 0, &None));
        // the server's velocity packet: swimming up and east
        e.velocity(5, (800, 400, 0));
        let (mut tentacle_max, mut roll_moved) = (0.0f32, false);
        for _ in 0..60 {
            e.tick(&mut w);
            let (t, _, r) = squid_state(&e, 5);
            tentacle_max = tentacle_max.max(t);
            roll_moved |= r != 0.0;
        }
        let (_, pitch, _) = squid_state(&e, 5);
        assert!(tentacle_max > 0.1, "the tentacles beat in water ({tentacle_max})");
        assert!(roll_moved, "the body rolls while it is pulsing");
        assert!(pitch != 0.0, "the pitch follows the velocity ({pitch})");
    }

    /// `EnderDragonEntity.mobTick` on a client: the wings move by `0.2F / (horizontal speed * 10 + 1) * (float) Math.pow(2.0, motionY)`
    /// each tick (D240 mutant: the base of the power, `client_mobs.rs`).
    #[test]
    fn a_dragons_wings_follow_its_climb_on_the_client() {
        let mut w = world();
        let mut e = Entities::new();
        assert!(e.add_mob(5, 63, (16 * 32, 64 * 32, 16 * 32), 0, 0, 0, &None));
        // the server's velocity packet: climbing at 0.4 blocks a tick, no horizontal speed
        e.velocity(5, (0, 3200, 0));
        let vy = {
            let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
            m.base.velocity_y
        };
        assert!(vy > 0.39 && vy < 0.41, "the climb ({vy})");
        e.tick(&mut w);
        let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
        let d = m.living.dragon.as_ref().expect("the dragon's state");
        let want = 0.2f32 * (2.0f64.powf(vy) as f32);
        let got = d.wing_position - d.last_wing_position;
        assert!((got - want).abs() < 1e-6, "the wings moved {got}, 0.2 * 2^{vy} = {want}");
    }

    #[test]
    fn a_squid_out_of_water_sinks_into_its_pose() {
        let mut w = world();
        let mut e = Entities::new();
        assert!(e.add_mob(5, 94, (16 * 32, 64 * 32, 16 * 32), 0, 0, 0, &None));
        for _ in 0..100 {
            e.tick(&mut w);
        }
        let (tentacle, pitch, _) = squid_state(&e, 5);
        assert!(pitch < -50.0, "the body pitches down out of the water ({pitch})");
        assert!(tentacle >= 0.0);
    }

    /// The squid's animation values the renderer interpolates between: `SquidRenderer.getBob` / `applyRotation` read
    /// `lastTentacleRotation`, `lastBodyPitch`, `lastBodyRoll` (the previous tick's) and the current ones.
    fn squid_now(e: &Entities, id: i32) -> [f32; 3] {
        let (t, p, r) = squid_state(e, id);
        [t, p, r]
    }

    fn squid_drawn(e: &Entities, id: i32, partial: f32) -> [f32; 3] {
        let Entity::PathMob(m) = &e.map[&id].entity else { unreachable!() };
        crate::entity_render::squid_view(m, partial)
    }

    /// Q13 (play-test 3: "squids jitter on land and spin wildly"): out of the water a squid's air runs down, so the server sends its
    /// data every few ticks, and the client rebuilds the entity from each packet. The rebuild forgot the previous tick's pitch, roll and
    /// tentacle (they were pinned to a scene line's zeros), so for the frames of that tick the squid was drawn between zero and its
    /// pose - upright to tilted, a roll sweeping from 0 to hundreds of degrees - and snapped back at the next tick. A data packet must change
    /// nothing in what is drawn: at partial 0 the previous tick's values, at 1 the current, in between the mix.
    #[test]
    fn a_data_packet_leaves_a_squids_drawn_pose_alone() {
        for water in [true, false] {
            let mut w = world();
            if water {
                for x in 0..32 {
                    for z in 0..32 {
                        for y in 60..70 {
                            w.set_block_with_metadata(x, y, z, 9, 0, 2);
                        }
                    }
                }
            }
            let mut e = Entities::new();
            assert!(e.add_mob(5, 94, (16 * 32, 64 * 32, 16 * 32), 0, 0, 0, &None));
            e.velocity(5, (800, 400, 0));
            let mut prev: Option<[f32; 3]> = None;
            let mut checked = 0;
            for t in 0..90 {
                if t % 3 == 0 {
                    // (the air, data 1: it is what changes every tick out of the water)
                    e.data(5, &entry(1, SyncedValue::Short(300 - t as i16)));
                }
                e.tick(&mut w);
                let now = squid_now(&e, 5);
                if let Some(last) = prev {
                    for partial in [0.0f32, 0.25, 0.5, 1.0] {
                        let want = [0, 1, 2].map(|i| last[i] + (now[i] - last[i]) * partial);
                        let got = squid_drawn(&e, 5, partial);
                        assert_eq!(got, want, "water {water}, tick {t}, partial {partial}: drawn {got:?}, between {last:?} and {now:?}");
                    }
                    if last != now {
                        checked += 1;
                    }
                }
                prev = Some(now);
            }
            assert!(checked > 40, "the pose moved on {checked} ticks");
        }
    }

    /// Q13b: the creeper's fuse is the entity's own state, as the squid's pose is (`CreeperEntity.lastFuse` and `fuse`). A data packet
    /// (its state, data 16) rebuilds the creeper from a scene line, which forgot the fuse and its last value: the flash and the swell
    /// interpolated from 0 for the frames of that tick. A data packet must change nothing drawn; the fuse keeps climbing.
    #[test]
    fn a_data_packet_leaves_a_creepers_fuse_alone() {
        let mut w = world();
        let mut e = Entities::new();
        assert!(e.add_mob(5, 50, (16 * 32, 64 * 32, 16 * 32), 0, 0, 0, &None));
        let drawn = |e: &Entities| -> [f32; 3] {
            let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
            [0.0f32, 0.5, 1.0].map(|p| crate::entity_render::creeper_view(m, p))
        };
        let fuses = |e: &Entities| -> (i32, i32) {
            let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
            (m.living.creeper_last_fuse, m.living.creeper_fuse.unwrap_or(0))
        };
        let mut climbed = 0;
        for t in 0..60 {
            if t % 3 == 0 {
                let before = drawn(&e);
                e.data(5, &entry(16, SyncedValue::Byte(1)));
                assert_eq!(drawn(&e), before, "tick {t}: a data packet changed the drawn fuse");
            }
            e.tick(&mut w);
            let (last, now) = fuses(&e);
            if now > last {
                climbed += 1;
            }
            let [p0, _, p1] = drawn(&e);
            assert_eq!(p0, last as f32 / 28.0, "tick {t}: the fuse drawn at 0 is the previous tick's");
            assert_eq!(p1, now as f32 / 28.0, "tick {t}: the fuse drawn at 1 is the current one");
        }
        assert_eq!(fuses(&e), (30, 30), "the fuse is at its 30 ticks");
        assert!(climbed >= 29, "the fuse climbed on {climbed} ticks");
    }

    fn entry(id: i32, value: SyncedValue) -> Option<Vec<Option<SyncedEntry>>> {
        Some(vec![Some(SyncedEntry { type_: 0, id, value: Some(value), dirty: true })])
    }

    fn sound_names(e: &mut Entities) -> Vec<&'static str> {
        e.sounds.drain(..).map(|s| s.name).collect()
    }

    /// The report: a mineshaft cart in a server game logged "scene entity kind minecart is not ported" at every data packet - the
    /// rebuild from a scene line cannot make a cart. Its data (the shake: 17 the timer, 18 the direction, 19 the damage) is applied
    /// in place, the cart is the same entity afterwards, and the shake runs down with `MinecartEntity.tick`.
    #[test]
    fn a_data_packet_of_a_cart_shakes_it_in_place() {
        let mut w = world();
        let mut e = Entities::new();
        assert!(e.add_object(8, 10, (8 * 32, 8 * 32, 8 * 32), 0, 0, (0, 0, 0), 1));
        let before = e.map[&8].entity.base().x;
        e.data(
            8,
            &Some(vec![
                Some(SyncedEntry { type_: 2, id: 17, value: Some(SyncedValue::Int(10)), dirty: true }),
                Some(SyncedEntry { type_: 2, id: 18, value: Some(SyncedValue::Int(-1)), dirty: true }),
                Some(SyncedEntry { type_: 3, id: 19, value: Some(SyncedValue::Float(30.0)), dirty: true }),
            ]),
        );
        let Entity::Minecart(m) = &e.map[&8].entity else { panic!("still a cart") };
        assert_eq!((m.damaged_timer, m.swing_direction, m.damage), (10, -1, 30.0));
        assert_eq!(m.variant, 1, "a chest cart still");
        assert_eq!(m.base.x, before);
        e.tick(&mut w);
        e.tick(&mut w);
        let Entity::Minecart(m) = &e.map[&8].entity else { unreachable!() };
        assert_eq!((m.damaged_timer, m.damage), (8, 28.0));
    }

    /// The block a cart shows (U2): the variant of the spawn packet's data survives the server's full data packet (17 - 22 and the
    /// furnace's 16), the default display blocks and offsets are the classes' (the furnace cart always shows the LIT furnace, 2), a
    /// custom block of data 20 - 22 wins, and a TNT cart's fuse is primed by entity event 10 and burns down a tick at a time.
    #[test]
    fn a_cart_keeps_its_display_block() {
        let mut w = world();
        let mut e = Entities::new();
        let full = |lit: bool| {
            let mut v = vec![
                Some(SyncedEntry { type_: 2, id: 17, value: Some(SyncedValue::Int(0)), dirty: true }),
                Some(SyncedEntry { type_: 2, id: 18, value: Some(SyncedValue::Int(1)), dirty: true }),
                Some(SyncedEntry { type_: 3, id: 19, value: Some(SyncedValue::Float(0.0)), dirty: true }),
                Some(SyncedEntry { type_: 2, id: 20, value: Some(SyncedValue::Int(0)), dirty: true }),
                Some(SyncedEntry { type_: 2, id: 21, value: Some(SyncedValue::Int(6)), dirty: true }),
                Some(SyncedEntry { type_: 0, id: 22, value: Some(SyncedValue::Byte(0)), dirty: true }),
            ];
            if lit {
                v.push(Some(SyncedEntry { type_: 0, id: 16, value: Some(SyncedValue::Byte(0)), dirty: true }));
            }
            Some(v)
        };
        // (variant, default block, metadata, offset)
        let expect = [(0, None, 0, 6), (1, Some(54), 0, 8), (2, Some(62), 2, 6), (3, Some(46), 0, 6), (4, Some(52), 0, 6), (5, Some(154), 0, 1)];
        for (n, (variant, block, meta, offset)) in expect.into_iter().enumerate() {
            let id = 20 + n as i32;
            assert!(e.add_object(id, 10, (8 * 32, 8 * 32, 8 * 32), 0, 0, (0, 0, 0), variant));
            e.data(id, &full(variant == 2));
            let Entity::Minecart(m) = &e.map[&id].entity else { panic!("a cart") };
            assert_eq!((m.variant, m.display_block(), m.display_block_meta(), m.display_block_offset()), (variant, block, meta, offset), "variant {variant}");
        }
        // a custom display block: data 22 = 1, data 20 = id | metadata << 16, data 21 the offset
        e.data(
            21,
            &Some(vec![
                Some(SyncedEntry { type_: 2, id: 20, value: Some(SyncedValue::Int(41 | 3 << 16)), dirty: true }),
                Some(SyncedEntry { type_: 2, id: 21, value: Some(SyncedValue::Int(12)), dirty: true }),
                Some(SyncedEntry { type_: 0, id: 22, value: Some(SyncedValue::Byte(1)), dirty: true }),
            ]),
        );
        let Entity::Minecart(m) = &e.map[&21].entity else { unreachable!() };
        assert_eq!((m.display_block(), m.display_block_meta(), m.display_block_offset()), (Some(41), 3, 12));
        // an id that is no block draws nothing
        e.data(21, &Some(vec![Some(SyncedEntry { type_: 2, id: 20, value: Some(SyncedValue::Int(300)), dirty: true })]));
        let Entity::Minecart(m) = &e.map[&21].entity else { unreachable!() };
        assert_eq!(m.display_block(), None);
        // the TNT cart: event 10 primes it (80), each tick burns one down with a puff of smoke
        let Entity::Minecart(m) = &e.map[&23].entity else { unreachable!() };
        assert_eq!(m.fuse_ticks, -1);
        e.event(23, 10);
        let Entity::Minecart(m) = &e.map[&23].entity else { unreachable!() };
        assert_eq!(m.fuse_ticks, 80);
        let puffs = e.tick(&mut w).iter().filter(|p| p.name == "smoke").count();
        assert_eq!(puffs, 1);
        let Entity::Minecart(m) = &e.map[&23].entity else { unreachable!() };
        assert_eq!(m.fuse_ticks, 79);
        // (another cart type ignores the event)
        e.event(21, 10);
        let Entity::Minecart(m) = &e.map[&21].entity else { unreachable!() };
        assert_eq!(m.fuse_ticks, -1);
    }

    /// A boat's data packet is applied in place as well.
    #[test]
    fn a_data_packet_of_a_boat_shakes_it_in_place() {
        let mut e = Entities::new();
        assert!(e.add_object(8, 1, (8 * 32, 8 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
        e.data(8, &entry(17, SyncedValue::Int(7)));
        let Entity::Boat(b) = &e.map[&8].entity else { panic!("still a boat") };
        assert_eq!(b.damaged_timer, 7);
    }

    /// `Entity.move` on a client: a mob that walks makes its step sounds (`playStepSound`), and landing from a fall of more than three
    /// blocks plays the fall sound (`takeFallDamage`; `takeDamage` itself is false on a client).
    #[test]
    fn a_remote_mob_makes_its_step_and_fall_sounds() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        assert!(e.add_mob(5, 54, (8 * 32, 9 * 32, 8 * 32), 0, 0, 0, &None));
        for _ in 0..20 {
            e.tick(&mut w);
        }
        let names = sound_names(&mut e);
        assert!(names.is_empty(), "`Entity.playSound` is silent on a client (the server's packet is heard): {names:?}");
        let hp = match &e.map[&5].entity {
            Entity::PathMob(m) => m.living.health,
            _ => unreachable!(),
        };
        assert_eq!(hp, 20.0, "the fall does no damage on a client");
        // walking: the server's velocity packets push it along the ground
        for k in 0..60 {
            if k % 4 == 0 {
                e.velocity(5, (1000, 0, 0));
            }
            e.tick(&mut w);
        }
        let names = sound_names(&mut e);
        assert!(names.is_empty(), "the step sounds are silent too: {names:?}");
        assert!(e.map[&5].entity.base().x > 8.5, "(it walked)");
    }

    /// `Entity.checkWaterCollisions` on a client: entering water splashes - the sound and the bubbles and the spray.
    #[test]
    fn a_remote_mob_entering_water_splashes() {
        let mut w = world();
        floor(&mut w);
        for x in 5..12 {
            for z in 5..12 {
                for y in 4..8 {
                    w.set_block_with_metadata(x, y, z, 9, 0, 0);
                }
            }
        }
        let mut e = Entities::new();
        assert!(e.add_mob(5, 90, (8 * 32, 12 * 32, 8 * 32), 0, 0, 0, &None));
        let mut particles = Vec::new();
        for _ in 0..30 {
            particles.extend(e.tick(&mut w));
        }
        let names = sound_names(&mut e);
        assert!(names.is_empty(), "the splash sound is `playSound(entity ...)`: silent: {names:?}");
        assert!(particles.iter().any(|p| p.name == "bubble"), "bubbles");
        assert!(particles.iter().any(|p| p.name == "splash"), "spray");
    }

    /// `FishingBobberEntity.tick` on a client: its `Entity.baseTick` (`checkWaterCollisions`) makes the entry burst when the bobber
    /// first touches the water - `addParticle` bubbles, then the splash - and the client's world shows them (only a server draws
    /// nothing). The bites (1 in 500 a tick) are too rare to make these over 60 ticks.
    #[test]
    fn a_client_bobber_entering_water_shows_its_bubbles_and_spray() {
        let mut w = world();
        floor(&mut w);
        for x in 5..12 {
            for z in 5..12 {
                for y in 4..8 {
                    w.set_block_with_metadata(x, y, z, 9, 0, 0);
                }
            }
        }
        let mut e = Entities::new();
        e.add_player(7, "owner", (8 * 32, 12 * 32, 8 * 32), 0, 0, 0, &None);
        assert!(e.add_object(90, 90, (8 * 32, 12 * 32, 8 * 32), 0, 0, (0, 0, 0), 7), "the bobber is made on the client");
        let mut particles = Vec::new();
        for _ in 0..60 {
            particles.extend(e.tick(&mut w));
        }
        let bubbles: Vec<_> = particles.iter().filter(|p| p.name == "bubble").collect();
        let spray: Vec<_> = particles.iter().filter(|p| p.name == "splash").collect();
        assert!(!bubbles.is_empty(), "the entry bubbles of a bobber in water");
        assert!(!spray.is_empty(), "the entry spray of a bobber in water");
        // `addParticle("bubble", x + var4, floor(minY) + 1.0F, z + var5, vx, vy - nextFloat * 0.2F, vz)`: the bobber's box
        // (grown by -0.4 in y) first touches the water block at y 7 (its top at 8) with its feet below 7.6, so floor(minY) is 7
        // and the row is 8.0; each bubble a little below the bobber's velocity
        let surface: Vec<f64> = bubbles.iter().map(|p| p.pos.1).collect();
        assert!(surface.iter().all(|y| *y == 8.0), "the bubbles of the entry sit one block above the floor of minY: {surface:?}");
        assert!(bubbles.iter().any(|b| b.vel.1 < spray[0].vel.1), "the bubbles' velocity is the bobber's less a jitter");
    }

    /// `LivingEntity.baseTick` on a client for a remote mob: under water the air (synced data 1) counts down by one a tick from the
    /// server's value; at -20 it is 0 again and 8 `bubble`s rise from the body (the drowning hurts nothing on a client). A data packet sets
    /// the count, and the rebuilt entity reads it back.
    #[test]
    fn a_remote_mob_drowns_on_its_own_count_and_blows_eight_bubbles_at_minus_twenty() {
        let mut w = world();
        floor(&mut w);
        for x in 0..40 {
            for z in 0..40 {
                for y in 4..12 {
                    w.set_block_with_metadata(x, y, z, 9, 0, 0);
                }
            }
        }
        let mut e = Entities::new();
        assert!(e.add_mob(5, 54, (8 * 32, 6 * 32, 8 * 32), 0, 0, 0, &None));
        e.data(5, &entry(1, SyncedValue::Short(-18)));
        let breath = |e: &Entities| match &e.map[&5].entity {
            Entity::PathMob(m) => m.living.breath,
            _ => unreachable!(),
        };
        assert_eq!(breath(&e), -18, "the server's count is the client's");
        e.tick(&mut w);
        assert_eq!(breath(&e), -19);
        let bubbles = |ps: &[ClientParticle]| ps.iter().filter(|p| p.name == "bubble").count();
        let ps = e.tick(&mut w);
        assert_eq!((breath(&e), bubbles(&ps)), (0, 8), "the -20 tick: the air resets and eight bubbles");
        let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
        for p in ps.iter().filter(|p| p.name == "bubble") {
            assert!((p.pos.0 - m.base.x).abs() <= 1.0 && (p.pos.1 - m.base.y).abs() <= 1.0 && (p.pos.2 - m.base.z).abs() <= 1.0, "{:?}", p.pos);
        }
        let ps = e.tick(&mut w);
        assert_eq!((breath(&e), bubbles(&ps)), (-1, 0), "the count starts again");
        // the server's next count replaces the client's
        e.data(5, &entry(1, SyncedValue::Short(250)));
        assert_eq!(breath(&e), 250);
    }

    /// `Entity.isOnFire` of a remote mob on a client is `!immuneToFire && (onFireTimer > 0 || getFlag(0))`, and the client's timer is never
    /// positive after a tick (`Entity.baseTick` zeroes it, `move` sets it to -1): so the flames are the synced flag alone. A burning zombie
    /// that walks into water keeps them (`checkWaterCollisions` only zeroes the timer, which the flag does not read) until the server's data
    /// packet clears the flag - also when another packet with the flag still set arrives in the water.
    #[test]
    fn a_burning_remote_mob_keeps_its_flames_in_the_water_until_the_flag_drops() {
        let mut w = world();
        floor(&mut w);
        for x in 10..40 {
            for z in 0..40 {
                for y in 4..12 {
                    w.set_block_with_metadata(x, y, z, 9, 0, 0);
                }
            }
        }
        let mut e = Entities::new();
        assert!(e.add_mob(5, 54, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &entry(0, SyncedValue::Byte(1))));
        let burning = |e: &Entities| crate::entity_render::is_on_fire(&e.map[&5].entity);
        let timer_ok = |e: &Entities| e.map[&5].entity.base().on_fire_timer <= 0;
        assert!(burning(&e), "spawned burning by the flag");
        for _ in 0..3 {
            e.tick(&mut w);
            assert!(burning(&e) && timer_ok(&e), "on the land");
        }
        // (a server move into the water: the teleport packet's position)
        e.teleport(&mut w, 5, (12 * 32, 4 * 32, 8 * 32), 0, 0);
        // (the position eases over the teleport's steps: the first tick is still on the land)
        let mut wet_ticks = 0;
        for _ in 0..4 {
            e.tick(&mut w);
            let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
            wet_ticks += usize::from(m.living.in_water);
            assert!(burning(&e) && timer_ok(&e), "the flames stay until the flag drops, wet or not");
        }
        assert!(wet_ticks >= 3, "the mob walked into the water: {wet_ticks} wet ticks");
        // a packet that still has the flag set, received in the water: the flames stay (the rebuilt mob reads the flag too)
        e.data(5, &entry(0, SyncedValue::Byte(1)));
        assert!(burning(&e), "after a packet with the flag set");
        for _ in 0..3 {
            e.tick(&mut w);
            assert!(burning(&e) && timer_ok(&e), "still burning in the water");
        }
        // the server's packet with the flag clear puts it out
        e.data(5, &entry(0, SyncedValue::Byte(0)));
        assert!(!burning(&e), "the flag dropped: out");
        e.tick(&mut w);
        assert!(!burning(&e) && timer_ok(&e), "and it stays out");
    }

    /// A mob out of the water has its air back at 300, whatever the packet said, and draws no bubbles.
    #[test]
    fn a_remote_mob_out_of_the_water_has_its_air_back_at_300() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        assert!(e.add_mob(5, 54, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
        e.data(5, &entry(1, SyncedValue::Short(-19)));
        let ps = e.tick(&mut w);
        assert!(ps.iter().all(|p| p.name != "bubble"), "no bubbles on land");
        let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
        assert_eq!(m.living.breath, 300);
    }

    /// A remote player's air is its own too (eyes at 1.82, `RemoteClientPlayerEntity`): counted down under water, eight bubbles at -20.
    #[test]
    fn a_remote_player_drowns_on_its_own_count_and_blows_eight_bubbles_at_minus_twenty() {
        let mut w = world();
        floor(&mut w);
        for x in 0..40 {
            for z in 0..40 {
                for y in 4..12 {
                    w.set_block_with_metadata(x, y, z, 9, 0, 0);
                }
            }
        }
        let mut e = Entities::new();
        e.add_player(9, "Diver", (8 * 32, 6 * 32, 8 * 32), 0, 0, 0, &entry(1, SyncedValue::Short(-19)));
        let breath = |e: &Entities| match &e.map[&9].entity {
            Entity::Player(p) => p.living.breath,
            _ => unreachable!(),
        };
        assert_eq!(breath(&e), -19);
        let ps = e.tick(&mut w);
        assert_eq!((breath(&e), ps.iter().filter(|p| p.name == "bubble").count()), (0, 8));
    }

    /// `EnderEyeEntity.tick` on a client (the server's velocity carries it): one portal particle a tick (the not-in-water branch
    /// of the original: one `addParticle("portal")`, not four), behind it - at its place less a quarter of its velocity and 0.5
    /// down, with the Random's 0.6 jitter in x and z - and with its velocity.
    #[test]
    fn an_eye_of_ender_trails_a_portal_particle_behind_it() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        assert!(e.add_object(2, 72, (8 * 32, 12 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
        e.velocity(2, (800, 0, 800));
        let mut portals = Vec::new();
        for k in 1..=3 {
            let ps: Vec<_> = e.tick(&mut w).into_iter().filter(|p| p.name == "portal").collect();
            assert_eq!(ps.len(), 1, "tick {k}: one portal particle");
            portals.push((ps[0].clone(), 8.0 + 0.1 * k as f64));
        }
        for (p, x) in &portals {
            assert!((p.pos.0 - (x - 0.025)).abs() <= 0.3 + 1e-9, "x {} within 0.3 of {}", p.pos.0, x - 0.025);
            assert!((p.pos.2 - (x - 0.025)).abs() <= 0.3 + 1e-9, "z {} within 0.3 of {}", p.pos.2, x - 0.025);
            assert_eq!(p.pos.1, 11.5, "0.5 under the eye (12.0; no vertical velocity)");
            assert!((p.vel.0 - 0.1).abs() < 1e-12 && p.vel.1 == 0.0 && (p.vel.2 - 0.1).abs() < 1e-12, "the eye's velocity: {:?}", p.vel);
        }
        let eye = e.map.get(&2).expect("the eye");
        assert!((eye.entity.base().x - 8.3).abs() < 1e-9, "the eye moved by its velocity each tick: {}", eye.entity.base().x);
    }

    /// `BlazeEntity.mobTick` on a client: two puffs of smoke a tick, the fall slowed to 0.6 a tick, the crackle now and then.
    #[test]
    fn a_remote_blaze_smokes_and_glides() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        assert!(e.add_mob(5, 61, (8 * 32, 40 * 32, 8 * 32), 0, 0, 0, &None));
        let mut smoke = 0;
        for _ in 0..40 {
            smoke += e.tick(&mut w).iter().filter(|p| p.name == "largesmoke").count();
        }
        assert_eq!(smoke, 80, "two a tick");
        let y = e.map[&5].entity.base().y;
        assert!(y > 20.0, "gliding, not falling freely ({y})");
        for _ in 0..400 {
            e.tick(&mut w);
        }
        assert!(sound_names(&mut e).is_empty(), "the crackle is the 6-argument `World.playSound`: silent on a client");
    }

    /// `FurnaceMinecartEntity.tick` on a client: an unfuelled cart draws nothing and puffs nothing; the coal the player clicks in
    /// (`interact`, `client_interact`) fuels the client's copy for 3600 ticks, and a lit cart draws `nextInt(4)` each tick and puffs
    /// `largesmoke` at (x, y + 0.8, z) on the draws that are 0 (the draws mirrored here with a Random of the same seed).
    #[test]
    fn a_fuelled_furnace_cart_puffs_largesmoke_at_the_rate_of_its_random() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        assert!(e.add_object(8, 10, (8 * 32, 8 * 32, 8 * 32), 0, 0, (0, 0, 0), 2));
        if let Entity::Minecart(m) = &mut e.map.get_mut(&8).expect("the cart").entity {
            m.random = mc_jvm::JavaRandom::new(7);
        }
        let y = e.map[&8].entity.base().y;
        // unfuelled: nothing, and the Random is not drawn (`isLit()` is false, so `&&` never reaches `nextInt`)
        let mut smoke = 0;
        for _ in 0..10 {
            smoke += e.tick(&mut w).iter().filter(|p| p.name == "largesmoke").count();
        }
        assert_eq!(smoke, 0, "no fuel, no smoke");
        // a stick is not fuel (the coal test below is the one that would take any item)
        crate::net_client::predict::click(&mut e, &mut w, Some(ItemStack::new(280, 1, 0).clone()), 8);
        let Entity::Minecart(m) = &e.map[&8].entity else { unreachable!() };
        assert_eq!(m.fuel, 0, "only coal fuels a cart");
        // coal in hand: 3600 ticks of fuel, and each lit tick draws once
        crate::net_client::predict::click(&mut e, &mut w, Some(ItemStack::new(263, 1, 0).clone()), 8);
        let Entity::Minecart(m) = &e.map[&8].entity else { unreachable!() };
        assert_eq!(m.fuel, 3600);
        // the whole burn: after tick k the fuel is 3600 - k, lit (one draw) until it is 0 at tick 3600
        let mirror = mc_jvm::JavaRandom::new(7);
        let mut expected = Vec::new();
        for k in 1..=3600 {
            if 3600 - k > 0 && mirror.next_int_bounded(4) == 0 {
                expected.push(k);
            }
        }
        let mut seen = Vec::new();
        for k in 1..=3600 {
            let ps: Vec<_> = e.tick(&mut w).into_iter().filter(|p| p.name == "largesmoke").collect();
            assert!(ps.len() <= 1, "tick {k}: at most one puff");
            for p in ps {
                assert!((p.pos.1 - (y + 0.8)).abs() < 1e-9 && p.vel == (0.0, 0.0, 0.0), "tick {k}: {:?}", p.pos);
                seen.push(k);
            }
        }
        assert!(expected.len() > 500, "about a quarter of the lit ticks puff ({})", expected.len());
        assert_eq!(seen, expected, "the puffs fall on the draws that are 0, for the whole burn");
        // the fuel is gone: unlit, no more draws, no more puffs
        let Entity::Minecart(m) = &e.map[&8].entity else { unreachable!() };
        assert_eq!(m.fuel, 0);
        let tail: usize = (0..20).map(|_| e.tick(&mut w).iter().filter(|p| p.name == "largesmoke").count()).sum();
        assert_eq!(tail, 0, "the fuel is gone: no smoke");
    }

    /// `SpawnerMinecartEntity.tick` on a client: `MobSpawner.tick` with `isMultiplayer` runs for the cart after its own tick - with a
    /// player within 16 of the cart's floored place it makes a `smoke` and a `flame` at one random place of the block (three draws of the
    /// world's Random, per tick), counts the delay (20 by default) down to 0 and turns the display mob. Nobody near: nothing.
    #[test]
    fn a_spawner_minecart_smokes_and_flames_near_a_player_on_a_client() {
        let mut w = world();
        floor(&mut w);
        w.random = std::rc::Rc::new(mc_jvm::JavaRandom::new(99));
        let mut e = Entities::new();
        assert!(e.add_object(8, 10, (16 * 32, 4 * 32, 16 * 32), 0, 0, (0, 0, 0), 4));
        let spawner = |e: &Entities| match &e.map[&8].entity {
            Entity::Minecart(m) => m.spawner.clone().expect("a spawner cart has its spawner"),
            _ => unreachable!(),
        };
        assert_eq!(spawner(&e).delay, 20, "the defaults: nothing read from a packet");
        // nobody near: no draw, no particle, no change
        w.client_players = vec![(16.5, 4.5 + 30.0, 16.5)];
        let made: Vec<_> = e.tick(&mut w).into_iter().filter(|p| p.name == "smoke" || p.name == "flame").collect();
        assert!(made.is_empty());
        assert_eq!((spawner(&e).delay, spawner(&e).rotation), (20, 0.0));
        let untouched = mc_jvm::JavaRandom::new(99);
        assert_eq!(w.random.next_float().to_bits(), untouched.next_float().to_bits(), "no draw while nobody is near");
        // a player at 15 blocks: smoke and flame each tick, three draws each, the delay 20 -> 0 over 20 ticks
        w.random = std::rc::Rc::new(mc_jvm::JavaRandom::new(99));
        let reference = mc_jvm::JavaRandom::new(99);
        w.client_players = vec![(16.5, 4.5 + 15.0, 16.5)];
        let (mut delay, mut rotation) = (20i32, 0.0f64);
        for tick in 1..=25 {
            let made: Vec<_> = e.tick(&mut w).into_iter().filter(|p| p.name == "smoke" || p.name == "flame").collect();
            if delay > 0 {
                delay -= 1;
            }
            rotation = (rotation + (1000.0f32 / (delay as f32 + 200.0f32)) as f64) % 360.0;
            let (fx, fy, fz) = ((16.0f32 + reference.next_float()) as f64, (4.0f32 + reference.next_float()) as f64, (16.0f32 + reference.next_float()) as f64);
            assert_eq!(made.len(), 2, "tick {tick}");
            assert_eq!((made[0].name.as_ref(), made[1].name.as_ref()), ("smoke", "flame"));
            for p in &made {
                assert_eq!((p.pos.0.to_bits(), p.pos.1.to_bits(), p.pos.2.to_bits()), (fx.to_bits(), fy.to_bits(), fz.to_bits()), "tick {tick}");
                assert_eq!(p.vel, (0.0, 0.0, 0.0));
            }
            let s = spawner(&e);
            assert_eq!((s.delay, s.rotation.to_bits()), (delay, rotation.to_bits()), "tick {tick}");
        }
        assert_eq!(spawner(&e).delay, 0, "the delay stops at 0");
        assert_eq!(w.random.next_float().to_bits(), reference.next_float().to_bits(), "three draws per tick, no more");
    }

    /// `WolfEntity.doEvent(8)` and `tick`: the shake starts at the status, plays its sound, sprays after 0.4, ends at 2.0; a begging wolf
    /// rolls its head (`headRollAngle`).
    #[test]
    fn a_remote_wolf_shakes_and_begs() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        assert!(e.add_mob(5, 95, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
        e.event(5, 8);
        let (mut spray, mut max_progress) = (0, 0.0f32);
        for _ in 0..50 {
            spray += e.tick(&mut w).iter().filter(|p| p.name == "splash").count();
            let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
            max_progress = max_progress.max(m.tame.shake_progress);
        }
        assert!(sound_names(&mut e).is_empty(), "`playSound(entity ...)`: silent");
        assert!(spray > 0, "the spray");
        assert!(max_progress > 1.0, "{max_progress}");
        // begging: synced data 19
        e.data(5, &entry(19, SyncedValue::Byte(1)));
        for _ in 0..10 {
            e.tick(&mut w);
        }
        let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
        assert!(m.tame.head_roll > 0.9, "the head rolls: {}", m.tame.head_roll);
        // a data packet (here: the owner's health copy) keeps what the tick built up
        e.data(5, &Some(vec![Some(SyncedEntry { type_: 3, id: 18, value: Some(SyncedValue::Float(15.0)), dirty: true })]));
        let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
        assert!(m.tame.head_roll > 0.9, "kept over a rebuild");
    }

    /// The status 2 / 3 of `LivingEntity.doEvent` play the hurt / death sound on the client as well; an iron golem's status 4 swings its arms.
    #[test]
    fn statuses_play_the_hurt_death_and_throw_sounds() {
        let mut e = Entities::new();
        assert!(e.add_mob(5, 54, (8 * 32, 8 * 32, 8 * 32), 0, 0, 0, &None));
        e.event(5, 2);
        assert!(sound_names(&mut e).is_empty(), "silent on a client: the server's packet is heard");
        e.event(5, 3);
        assert!(sound_names(&mut e).is_empty());
        assert!(e.add_mob(6, 99, (8 * 32, 8 * 32, 8 * 32), 0, 0, 0, &None));
        e.event(6, 4);
        assert!(sound_names(&mut e).is_empty());
        let Entity::PathMob(m) = &e.map[&6].entity else { unreachable!() };
        assert_eq!(m.vil.golem_attack_ticks, 10);
        e.event(6, 11);
        let Entity::PathMob(m) = &e.map[&6].entity else { unreachable!() };
        assert_eq!(m.vil.golem_looking_ticks, 400);
    }

    /// `SheepEntity.mobTick` on a client: the grazing counter runs down after the status 10.
    #[test]
    fn a_remote_sheep_grazes_for_forty_ticks() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        assert!(e.add_mob(5, 91, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
        e.event(5, 10);
        for _ in 0..15 {
            e.tick(&mut w);
        }
        let Entity::PathMob(m) = &e.map[&5].entity else { unreachable!() };
        assert_eq!(m.eat_grass_timer, 25);
    }

    /// `BatEntity.tick` on a client: a roosting bat hangs under its block with no motion, a flying one slows its fall.
    #[test]
    fn a_remote_bat_roosts_and_flies() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        let roosting = Some(vec![Some(SyncedEntry { type_: 0, id: 16, value: Some(SyncedValue::Byte(1)), dirty: true })]);
        assert!(e.add_mob(5, 65, (8 * 32, 20 * 32, 8 * 32), 0, 0, 0, &roosting));
        e.velocity(5, (0, -2000, 0));
        for _ in 0..5 {
            e.tick(&mut w);
        }
        let Entity::Bat(b) = &e.map[&5].entity else { unreachable!() };
        assert!(b.roosting);
        assert_eq!((b.base.velocity_x, b.base.velocity_y, b.base.velocity_z), (0.0, 0.0, 0.0));
        assert_eq!(b.base.y, (b.base.y).floor() + 1.0 - b.base.height as f64, "hangs from the ceiling of its cell: {}", b.base.y);
        e.data(5, &entry(16, SyncedValue::Byte(0)));
        e.velocity(5, (0, -2000, 0));
        let y0 = e.map[&5].entity.base().y;
        for _ in 0..5 {
            e.tick(&mut w);
        }
        let Entity::Bat(b) = &e.map[&5].entity else { unreachable!() };
        assert!(!b.roosting);
        assert!(b.base.y < y0 && b.base.velocity_y > -0.25, "falling slowly: {} {}", b.base.y, b.base.velocity_y);
    }

    /// `MobEntity.bodyMovement`: a sheep (new AI) turns its body by the body control - to the head within 75 degrees - not by its
    /// velocity as `LivingEntity.bodyMovement` does; a spider (old AI) still does.
    #[test]
    fn a_remote_mob_with_the_new_ai_turns_its_body_by_the_body_control() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        assert!(e.add_mob(5, 91, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
        assert!(e.add_mob(6, 52, (12 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
        // both look 60 degrees to the side (the head-rotation packet), standing still
        e.head(5, 43);
        e.head(6, 43);
        for _ in 0..40 {
            e.tick(&mut w);
        }
        let body = |e: &Entities, id: i32| match &e.map[&id].entity {
            Entity::PathMob(m) => (m.living.body_yaw, m.living.head_yaw, m.living.ai_enabled),
            _ => unreachable!(),
        };
        let (b5, h5, ai5) = body(&e, 5);
        let (b6, _, ai6) = body(&e, 6);
        assert!(ai5 && !ai6);
        assert!((h5 - 60.46875).abs() < 1e-3, "the head stays where the packet put it");
        assert!((b5 - h5).abs() < 1e-3, "the body followed the head: {b5} {h5}");
        assert!(b6.abs() < 1e-3, "the old-AI body does not: {b6}");
    }

    /// `handleAddEntity` type 90: a bobber of a player the client knows becomes that player's `fishingBobber` (the local player's, or a
    /// table player's); a thrower it does not know makes no entity; the remove packet (`FishingBobberEntity.remove()`) clears the field.
    #[test]
    fn a_bobber_is_the_fishing_bobber_of_its_player() {
        let mut e = Entities::new();
        e.own_id = Some(1);
        e.add_player(2, "Angler", (3 * 32, 4 * 32, 3 * 32), 0, 0, 346, &None);
        assert!(e.add_object(9, 90, (5 * 32, 4 * 32, 5 * 32), 0, 0, (0, 0, 0), 1));
        assert!(e.add_object(10, 90, (6 * 32, 4 * 32, 6 * 32), 0, 0, (0, 0, 0), 2));
        assert!(e.add_object(11, 90, (7 * 32, 4 * 32, 7 * 32), 0, 0, (0, 0, 0), 77), "a stranger's bobber is skipped, not an error");
        assert_eq!(e.own_hook, Some(9));
        assert!(matches!(&e.map[&2].entity, Entity::Player(p) if p.fish_hook == Some(10)));
        assert!(matches!(&e.map[&9].entity, Entity::Bobber(b) if b.thrower == 1 && (b.base.x, b.base.y, b.base.z) == (5.0, 4.0, 5.0)));
        assert!(!e.map.contains_key(&11));
        e.remove(9);
        assert_eq!(e.own_hook, None);
        e.remove(10);
        assert!(matches!(&e.map[&2].entity, Entity::Player(p) if p.fish_hook.is_none()));
    }

    /// The seed of the client's Random that seeds a bobber (`Entities::hover`; the game seeds it from the clock). A bite - 1 in 500 ticks in
    /// water, vanilla - dips the bobber for 10 to 40 ticks, so the test's outcome would depend on the clock.
    const BOBBER_SEED: i64 = 0;

    /// `FishingBobberEntity.tick` on a client: in a pond the bobber sinks, floats up and settles at the surface (the buoyancy of its five
    /// slices), the velocity packet is its velocity (`lerpVelocity`) and the position packet an ease over three ticks.
    #[test]
    fn a_bobber_floats_in_a_pond_and_eases_towards_the_packets() {
        let mut w = world();
        for x in 0..40 {
            for z in 0..40 {
                w.set_block_with_metadata(x, 3, z, 1, 0, 0);
                for y in 4..7 {
                    w.set_block_with_metadata(x, y, z, 9, 0, 0);
                }
            }
        }
        let mut e = Entities::new();
        e.own_id = Some(1);
        // (the bobber's Random is seeded from the client's clock; a fixed seed makes the run the same every time)
        e.hover = mc_jvm::JavaRandom::new(BOBBER_SEED);
        assert!(e.add_object(9, 90, (10 * 32, 8 * 32, 10 * 32), 0, 0, (0, 0, 0), 1));
        e.velocity(9, (0, -2000, 0));
        let mut calm = f64::MAX;
        for t in 0..150 {
            e.tick(&mut w);
            if t >= 100 {
                let Entity::Bobber(b) = &e.map[&9].entity else { unreachable!() };
                assert!(b.base.y > 6.0 && b.base.y < 7.2, "floating at the surface at tick {t}: {}", b.base.y);
                calm = calm.min(b.base.velocity_y.abs());
            }
        }
        assert!(calm < 0.02, "settled: {calm}");
        let Entity::Bobber(b) = &e.map[&9].entity else { unreachable!() };
        // a position packet: three steps of an ease
        let start = b.base.x;
        e.moved(&mut w, 9, (96, 0, 0), None);
        for k in 1..=3 {
            e.tick(&mut w);
            let Entity::Bobber(b) = &e.map[&9].entity else { unreachable!() };
            assert!(b.base.x > start && b.base.x < start + 3.0 + 1e-6, "step {k}: {}", b.base.x);
        }
        let Entity::Bobber(b) = &e.map[&9].entity else { unreachable!() };
        assert!((b.base.x - (start + 3.0)).abs() < 0.2, "arrived: {} from {start}", b.base.x);
    }

    /// A bobber that touched a block hangs in the air where it was (the vanilla quirk: `blockX / Y / Z` stay -1), is removed after 1200
    /// ticks - the table drops it and the player's field is cleared.
    #[test]
    fn a_bobber_in_the_ground_removes_itself_after_1200_ticks() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        e.own_id = Some(1);
        assert!(e.add_object(9, 90, (10 * 32, 5 * 32, 10 * 32), 0, 0, (0, 0, 0), 1));
        e.velocity(9, (0, -4000, 0));
        for k in 0..1210 {
            e.tick(&mut w);
            if !e.map.contains_key(&9) {
                assert!(k > 1190, "removed at {k}");
                assert_eq!(e.own_hook, None);
                return;
            }
        }
        panic!("the bobber was never removed");
    }

    fn orb_of(e: &Entities, id: i32) -> &mc_core::entity::XpOrbEntity {
        let Entity::XpOrb(o) = &e.map[&id].entity else { unreachable!() };
        o
    }

    /// The velocity of an orb in the air after one `ExperienceOrbEntity.tick` with the player at `player` (eye height `eye`) already its
    /// target: gravity, the pull, the 0.98 drag - written out from the original, in its order.
    fn orb_air_tick(orb: (f64, f64, f64), player: Option<((f64, f64, f64), f32)>, v: (f64, f64, f64)) -> (f64, f64, f64) {
        let mut v = v;
        v.1 -= 0.03f32 as f64;
        if let Some((p, eye)) = player {
            let r = 8.0f64;
            let (dx, dy, dz) = ((p.0 - orb.0) / r, (p.1 + eye as f64 - orb.1) / r, (p.2 - orb.2) / r);
            let d = (dx * dx + dy * dy + dz * dz).sqrt();
            let mut pull = 1.0 - d;
            if pull > 0.0 {
                pull *= pull;
                v.0 += dx / d * pull * 0.1;
                v.1 += dy / d * pull * 0.1;
                v.2 += dz / d * pull * 0.1;
            }
        }
        let f = 0.98f32 as f64;
        (v.0 * f, v.1 * f, v.2 * f)
    }

    /// The report (playtest): the orbs of a thrown bottle sat still between the server's packets. A remote orb falls on gravity 0.03 with
    /// the 0.98 drag on the client's own tick; a velocity packet (28) sets its velocity, a move packet (31) sets its place at once and
    /// leaves the velocity be.
    #[test]
    fn a_remote_orb_falls_on_gravity_and_drag_between_the_servers_packets() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        e.add_orb(7, (8 * 32, 20 * 32, 8 * 32), 3);
        e.velocity(7, (0, 0, 0));
        let (mut y, mut vy) = (orb_of(&e, 7).base.y, 0.0f64);
        for k in 1..=5 {
            e.tick(&mut w);
            vy -= 0.03f32 as f64;
            y += vy;
            vy *= 0.98f32 as f64;
            let o = orb_of(&e, 7);
            assert_eq!(o.base.velocity_y, vy, "tick {k}");
            assert!((o.base.y - y).abs() < 1e-9, "tick {k}: y {} expected {y}", o.base.y);
            assert_eq!((o.base.velocity_x, o.base.velocity_z), (0.0, 0.0), "tick {k}");
            assert_eq!((o.age, o.render_ticks), (k, k), "tick {k}");
        }
        // 31: the place at once (not eased), the velocity kept
        e.moved(&mut w, 7, (32, 0, 0), None);
        let o = orb_of(&e, 7);
        assert_eq!((o.base.x, o.base.y), (9.0, 20.0));
        assert_eq!(o.base.velocity_y, vy);
        e.tick(&mut w);
        let o = orb_of(&e, 7);
        let expected = orb_air_tick((9.0, 20.0, 8.0), None, (0.0, vy, 0.0));
        assert!((o.base.y - (20.0 + vy - 0.03f32 as f64)).abs() < 1e-9, "the next tick goes on from the packet's place: {}", o.base.y);
        assert_eq!(o.base.velocity_y, expected.1);
        // 28 again: the velocity is set, not added
        e.velocity(7, (800, 0, -800));
        assert_eq!((orb_of(&e, 7).base.velocity_x, orb_of(&e, 7).base.velocity_z), (0.1, -0.1));
    }

    /// The spawn packet (26) builds `new ExperienceOrbEntity(world, x, y, z, xp)`: 0.5 wide, the value, `networkId = packet.id`, a random
    /// yaw and a velocity of up to 0.2 sideways and 0.4 up from `Math.random`.
    #[test]
    fn a_spawned_orb_has_the_constructors_size_and_velocity() {
        let mut e = Entities::new();
        e.add_orb(12, (8 * 32, 20 * 32, 8 * 32), 37);
        let o = orb_of(&e, 12);
        assert_eq!((o.xp, o.base.network_id, o.base.width, o.base.height), (37, 12, 0.5, 0.5));
        assert!(o.base.velocity_x.abs() <= 0.2 && o.base.velocity_z.abs() <= 0.2 && (0.0..=0.4).contains(&o.base.velocity_y));
        assert!((0.0..360.0).contains(&o.base.yaw));
        // the draws, in the constructor's order, from the client's Math.random (here the scratch world's, seeded 0)
        let m = mc_jvm::JavaRandom::new(0);
        let yaw = (m.next_double() * 360.0) as f32;
        let vx = ((m.next_double() * 0.2f32 as f64 - 0.1f32 as f64) as f32 * 2.0f32) as f64;
        let vy = ((m.next_double() * 0.2) as f32 * 2.0f32) as f64;
        let vz = ((m.next_double() * 0.2f32 as f64 - 0.1f32 as f64) as f32 * 2.0f32) as f64;
        assert_eq!((o.base.yaw, o.base.velocity_x, o.base.velocity_y, o.base.velocity_z), (yaw, vx, vy, vz));
    }

    /// A data packet rebuilds the entity from its scene line; the orb keeps everything its own tick runs on.
    #[test]
    fn a_data_packet_keeps_the_orbs_state() {
        let mut e = Entities::new();
        e.add_orb(7, (8 * 32, 20 * 32, 8 * 32), 3);
        e.velocity(7, (800, 0, 0));
        if let Some(RemoteEntity { entity: Entity::XpOrb(o), .. }) = e.map.get_mut(&7) {
            o.age = 9;
            o.igniter = Some(4);
        }
        e.data(7, &Some(vec![Some(SyncedEntry { type_: 0, id: 0, value: Some(SyncedValue::Byte(0)), dirty: true })]));
        let o = orb_of(&e, 7);
        assert_eq!((o.xp, o.age, o.igniter, o.base.velocity_x, o.base.network_id), (3, 9, Some(4), 0.1, 7));
    }

    /// `Entity.changeDimension` is the server's: a client's orb in a nether portal or an end portal stays where it is (the
    /// server's packets move or remove it).
    #[test]
    fn a_remote_orb_in_a_portal_stays_on_the_client() {
        for portal in [90, 119] {
            let mut w = world();
            floor(&mut w);
            for x in 6..10 {
                for y in 4..7 {
                    for z in 6..10 {
                        w.set_block_with_metadata(x, y, z, portal, 0, 0);
                    }
                }
            }
            let mut e = Entities::new();
            e.add_orb(7, (8 * 32, 5 * 32, 8 * 32), 3);
            e.velocity(7, (0, 0, 0));
            for k in 0..6 {
                e.tick(&mut w);
                assert!(e.map.contains_key(&7) && !orb_of(&e, 7).base.removed, "block {portal}, tick {k}");
            }
        }
    }

    /// The pull: within 8 blocks of a player the orb accelerates to the player's eye (`getEyeHeight`: 0.12 for the local player, 1.82 for
    /// a remote one) by `(1 - d)^2 * 0.1`; the first search is made at once for a network id of 99 (`lastTargetUpdateTick < renderTicks - 20 +
    /// networkId % 100`).
    #[test]
    fn a_remote_orb_is_pulled_to_the_local_and_to_a_remote_player() {
        let mut w = world();
        floor(&mut w);
        // the local player
        let mut e = Entities::new();
        e.own_id = Some(1);
        e.own_pos = Some((8.0, 20.0, 11.0, 0.12));
        e.add_orb(99, (8 * 32, 20 * 32, 8 * 32), 3);
        e.velocity(99, (0, 0, 0));
        e.tick(&mut w);
        let o = orb_of(&e, 99);
        let expected = orb_air_tick((8.0, 20.0, 8.0), Some(((8.0, 20.0, 11.0), 0.12)), (0.0, 0.0, 0.0));
        assert!(expected.2 > 0.0);
        assert_eq!((o.base.velocity_x, o.base.velocity_y, o.base.velocity_z), expected);
        assert_eq!(o.igniter, Some(1));
        // a remote player (it ticks after the orb: the orb's id is lower)
        let mut e = Entities::new();
        e.add_orb(99, (8 * 32, 20 * 32, 8 * 32), 3);
        e.velocity(99, (0, 0, 0));
        e.add_player(100, "Other", (8 * 32, 20 * 32, 11 * 32), 0, 0, 0, &None);
        let pos = {
            let b = e.map[&100].entity.base();
            (b.x, b.y, b.z)
        };
        e.tick(&mut w);
        let o = orb_of(&e, 99);
        let expected = orb_air_tick((8.0, 20.0, 8.0), Some((pos, 1.82f32)), (0.0, 0.0, 0.0));
        assert!(expected.2 > 0.0 && expected.1 > orb_air_tick((8.0, 20.0, 8.0), Some((pos, 0.12f32)), (0.0, 0.0, 0.0)).1);
        assert_eq!((o.base.velocity_x, o.base.velocity_y, o.base.velocity_z), expected);
        assert_eq!(o.igniter, Some(100));
    }

    /// A player at 8 blocks or more is no target (`squaredDistance < range * range`); one a little nearer is; the nearer of two wins.
    #[test]
    fn a_remote_orb_ignores_a_player_beyond_eight_blocks() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        e.own_id = Some(1);
        e.own_pos = Some((8.0, 20.0, 16.0, 0.12));
        e.add_orb(99, (8 * 32, 20 * 32, 8 * 32), 3);
        e.velocity(99, (0, 0, 0));
        // (the first tick: the orb has not fallen away from the exact distance yet)
        e.tick(&mut w);
        let o = orb_of(&e, 99);
        assert_eq!(o.igniter, None);
        assert_eq!((o.base.velocity_x, o.base.velocity_z), (0.0, 0.0), "exactly 8 blocks away: no pull");
        // 7.96875 blocks: pulled
        let mut e = Entities::new();
        e.own_id = Some(1);
        e.own_pos = Some((8.0, 20.0, 8.0 + 7.96875, 0.12));
        e.add_orb(99, (8 * 32, 20 * 32, 8 * 32), 3);
        e.velocity(99, (0, 0, 0));
        e.tick(&mut w);
        let o = orb_of(&e, 99);
        assert_eq!(o.igniter, Some(1));
        assert!(o.base.velocity_z > 0.0);
        // two players: the nearer one (the local player is 5 away, the remote one 3)
        let mut e = Entities::new();
        e.own_id = Some(1);
        e.own_pos = Some((8.0, 20.0, 13.0, 0.12));
        e.add_orb(99, (8 * 32, 20 * 32, 8 * 32), 3);
        e.add_player(100, "Other", (8 * 32, 20 * 32, 5 * 32), 0, 0, 0, &None);
        e.tick(&mut w);
        assert_eq!(orb_of(&e, 99).igniter, Some(100));
        // at equal distances the first player of the list stays (`var14 < var9`): the local player
        let mut e = Entities::new();
        e.own_id = Some(1);
        e.own_pos = Some((8.0, 20.0, 13.0, 0.12));
        e.add_orb(99, (8 * 32, 20 * 32, 8 * 32), 3);
        e.add_player(100, "Other", (8 * 32, 20 * 32, 3 * 32), 0, 0, 0, &None);
        e.tick(&mut w);
        assert_eq!(orb_of(&e, 99).igniter, Some(1));
    }

    /// The target is looked up again only every `20 - networkId % 100` ticks: with a network id of 7 the first search is in the 15th tick
    /// (`0 < renderTicks - 13`), and before it the orb falls straight.
    #[test]
    fn a_remote_orb_searches_for_its_player_on_the_originals_schedule() {
        let mut w = world();
        let mut e = Entities::new();
        e.own_id = Some(1);
        e.own_pos = Some((8.0, 37.0, 11.0, 0.12));
        e.add_orb(7, (8 * 32, 40 * 32, 8 * 32), 3);
        e.velocity(7, (0, 0, 0));
        let mut first = None;
        for k in 1..=20 {
            e.tick(&mut w);
            if first.is_none() && orb_of(&e, 7).base.velocity_z != 0.0 {
                first = Some(k);
            }
        }
        assert_eq!(first, Some(15));
    }

    /// On the ground: the box stops (the vertical velocity is lost), the friction of the block below (stone 0.6 * 0.98) slows it, and
    /// the ground bounce turns the (zero) vertical velocity.
    #[test]
    fn a_remote_orb_on_the_ground_slides_with_the_blocks_friction() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        // (y 4.25: the 0.5 box rests on the floor, whose top is at 4)
        e.add_orb(7, (8 * 32, 136, 8 * 32), 3);
        e.velocity(7, (800, 0, 0));
        e.tick(&mut w);
        let o = orb_of(&e, 7);
        assert!(o.base.on_ground);
        let f = (0.6f32 * 0.98f32) as f64;
        assert_eq!(o.base.velocity_x, 0.1 * f);
        assert_eq!(o.base.velocity_y, 0.0);
        assert!((o.base.x - 8.1).abs() < 1e-9);
        e.tick(&mut w);
        assert_eq!(orb_of(&e, 7).base.velocity_x, 0.1 * f * f);
    }

    /// In lava (`getMaterial == LAVA`): up with 0.2, the sideways velocity from two draws of the orb's own Random each, then the pitch of
    /// the fizz (`2.0 + nextFloat() * 0.4`), which the client plays itself; the draws come in the original's order.
    #[test]
    fn a_remote_orb_in_lava_bounces_silently_with_its_own_random() {
        let mut w = world();
        floor(&mut w);
        for x in 5..12 {
            for y in 4..7 {
                for z in 5..12 {
                    w.set_block_with_metadata(x, y, z, 11, 0, 0);
                }
            }
        }
        let mut e = Entities::new();
        e.add_orb(7, (8 * 32, 5 * 32, 8 * 32), 3);
        e.velocity(7, (0, 0, 0));
        if let Some(RemoteEntity { entity: Entity::XpOrb(o), .. }) = e.map.get_mut(&7) {
            o.random = mc_jvm::JavaRandom::new(1234);
        }
        e.tick(&mut w);
        let r = mc_jvm::JavaRandom::new(1234);
        let vx = ((r.next_float() - r.next_float()) * 0.2f32) as f64;
        let vz = ((r.next_float() - r.next_float()) * 0.2f32) as f64;
        let _pitch = 2.0f32 + r.next_float() * 0.4f32;
        let o = orb_of(&e, 7);
        let f = 0.98f32 as f64;
        assert_eq!((o.base.velocity_x, o.base.velocity_z), (vx * f, vz * f));
        assert_eq!(o.base.velocity_y, 0.2f32 as f64 * f);
        // S2: the fizz is silent on a client (`Entity.playSound` -> the empty listener); its draws (the velocities above, then the pitch)
        // are still made, in the same order
        assert!(e.sounds.is_empty(), "the orb's fizz is silent on a client: {:?}", e.sounds);
        assert_eq!(o.random.next_float(), r.next_float(), "the five draws (two velocities, the pitch) are the whole of the tick's");
    }

    /// `age >= 6000` removes the orb on the client too (`ExperienceOrbEntity.tick` has no `isMultiplayer` branch); the table drops it.
    #[test]
    fn a_remote_orb_removes_itself_at_age_6000() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        e.add_orb(7, (8 * 32, 136, 8 * 32), 3);
        if let Some(RemoteEntity { entity: Entity::XpOrb(o), .. }) = e.map.get_mut(&7) {
            o.age = 5998;
        }
        e.tick(&mut w);
        assert!(e.map.contains_key(&7), "age 5999: still there");
        e.tick(&mut w);
        assert!(!e.map.contains_key(&7), "age 6000: gone");
    }

    // ---- P24: the particles a server game's client makes of its own

    fn poofs(e: &mut Entities, w: &mut World, name: &str) -> Vec<ClientParticle> {
        e.tick(w).into_iter().filter(|p| p.name == name).collect()
    }

    /// `SnowballEntity.onCollision` / `EggEntity.onCollision` run on the client too (only the removal and the hatching are
    /// `!isMultiplayer`): 8 `snowballpoof` at the place the entity had when its path met the ground, none before.
    #[test]
    fn a_thrown_snowball_and_egg_burst_into_eight_puffs_where_they_hit_the_ground() {
        for type_id in [61, 62] {
            let mut w = world();
            floor(&mut w);
            let mut e = Entities::new();
            assert!(e.add_object(2, type_id, (8 * 32, 7 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
            e.velocity(2, (0, -4000, 0));
            let mut first = None;
            for k in 0..30 {
                let before = {
                    let b = e.map[&2].entity.base();
                    (b.x, b.y, b.z)
                };
                let ps = poofs(&mut e, &mut w, "snowballpoof");
                if !ps.is_empty() {
                    first = Some((k, before, ps));
                    break;
                }
            }
            let (k, before, ps) = first.expect("hit the ground");
            assert!(k > 3, "type {type_id}: not at once ({k})");
            assert_eq!(ps.len(), 8, "type {type_id}");
            for p in &ps {
                assert_eq!(p.pos, before, "at the place before the move");
                assert_eq!(p.vel, (0.0, 0.0, 0.0));
            }
            assert!(before.1 > 3.9 && before.1 < 4.8, "just over the floor (y 4): {}", before.1);
            assert!(e.map.contains_key(&2), "the removal is the server's packet");
        }
    }

    /// `Entity.baseTick`'s sprint particle of another player and of a mob: the flag of the synced byte (flag 3, 8) with no water under it, a block in
    /// `floor(y - 0.2 - eyeHeight)`: `tilecrack_<id>_<meta>` at x and z within the width (the entity's two floats), y 0.1 over the box.
    #[test]
    fn a_sprinting_remote_player_and_mob_kick_up_the_block_under_them() {
        let flags = |v: i8| Some(vec![Some(SyncedEntry { type_: 0, id: 0, value: Some(SyncedValue::Byte(v)), dirty: true })]);
        for (name, sprint, water, want) in [("player", true, false, true), ("player", false, false, false), ("player", true, true, false), ("pig", true, false, true), ("pig", false, false, false), ("pig", true, true, false)] {
            let mut w = world();
            let mut e = Entities::new();
            if name == "player" {
                e.add_player(9, "Runner", (8 * 32, 30 * 32, 8 * 32), 0, 0, 0, &flags(if sprint { 8 } else { 0 }));
            } else {
                assert!(e.add_mob(9, 90, (8 * 32, 30 * 32, 8 * 32), 0, 0, 0, &flags(if sprint { 8 } else { 0 })));
            }
            {
                let b = e.map.get_mut(&9).unwrap().entity.base_mut();
                (b.velocity_x, b.velocity_z) = (0.25, -0.125);
            }
            let (b, random) = {
                let r = &e.map[&9];
                let rnd = match &r.entity {
                    Entity::Player(p) => p.living.random.clone(),
                    Entity::PathMob(m) => m.living.random.clone(),
                    _ => unreachable!(),
                };
                (r.entity.base().clone(), rnd)
            };
            if water {
                match &mut e.map.get_mut(&9).unwrap().entity {
                    Entity::Player(p) => p.living.in_water = true,
                    Entity::PathMob(m) => m.living.in_water = true,
                    _ => unreachable!(),
                }
            }
            let cell = (mc_core::math_helper::floor_d(b.x), mc_core::math_helper::floor_d(b.y - 0.2f32 as f64 - b.eye_height as f64), mc_core::math_helper::floor_d(b.z));
            w.set_block_with_metadata(cell.0, cell.1, cell.2, 5, 2, 0);
            let ps: Vec<_> = e.tick(&mut w).into_iter().filter(|p| p.name.starts_with("tilecrack_")).collect();
            if !want {
                assert!(ps.is_empty(), "{name} sprint {sprint} water {water}");
                continue;
            }
            assert_eq!(ps.len(), 1, "{name}: one a tick");
            let p = &ps[0];
            assert_eq!(p.name, "tilecrack_5_2");
            let x = b.x + (random.next_float() as f64 - 0.5) * b.width as f64;
            let z = b.z + (random.next_float() as f64 - 0.5) * b.width as f64;
            assert_eq!(p.pos, (x, b.shape.min_y + 0.1, z), "{name}");
            assert_eq!(p.vel, (-0.25 * 4.0, 1.5, 0.125 * 4.0), "{name}");
        }
        // over air (no block in the cell) it draws nothing and shows nothing
        let mut w = world();
        let mut e = Entities::new();
        e.add_player(9, "Runner", (8 * 32, 30 * 32, 8 * 32), 0, 0, 0, &flags(8));
        assert!(e.tick(&mut w).iter().all(|p| !p.name.starts_with("tilecrack_")));
    }

    /// `LivingEntity.tickPostDeath` on a client: the 20th tick after the death status removes the body and sends 20 `explode` puffs up from
    /// its box (not at the status: that only plays the death sound); the dead mob stays until then.
    #[test]
    fn a_dead_mob_goes_in_a_cloud_of_twenty_puffs_on_its_twentieth_tick() {
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        assert!(e.add_mob(5, 54, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
        e.event(5, 3);
        let (bx, by, bz, bw, bh) = {
            let b = e.map[&5].entity.base();
            (b.x, b.y, b.z, b.width, b.height)
        };
        for k in 1..20 {
            let ps = poofs(&mut e, &mut w, "explode");
            assert!(ps.is_empty(), "tick {k}");
            assert!(e.map.contains_key(&5), "tick {k}: still lying there");
        }
        let ps = poofs(&mut e, &mut w, "explode");
        assert_eq!(ps.len(), 20);
        assert!(!e.map.contains_key(&5), "removed with the 20th tick");
        for p in &ps {
            assert!((bx - bw as f64..=bx + bw as f64).contains(&p.pos.0), "x {}", p.pos.0);
            assert!((bz - bw as f64..=bz + bw as f64).contains(&p.pos.2), "z {}", p.pos.2);
            assert!((by..=by + bh as f64).contains(&p.pos.1), "y {}", p.pos.1);
            assert!(p.vel.0.abs() < 0.2 && p.vel.1.abs() < 0.2 && p.vel.2.abs() < 0.2);
        }
        assert!(ps.iter().any(|p| p.pos.1 > by + bw as f64), "up the whole height (1.8), not the width (0.6)");
        assert!(poofs(&mut e, &mut w, "explode").is_empty(), "once");
        // a mob that is not dead does not go
        let mut e = Entities::new();
        assert!(e.add_mob(5, 54, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
        for _ in 0..40 {
            assert!(poofs(&mut e, &mut w, "explode").is_empty());
        }
        assert!(e.map.contains_key(&5));
        // another player's body goes the same way
        let mut e = Entities::new();
        e.add_player(9, "Dead", (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &Some(vec![Some(SyncedEntry { type_: 2, id: 6, value: Some(SyncedValue::Float(0.0)), dirty: true })]));
        let mut n = 0;
        for _ in 0..20 {
            n += poofs(&mut e, &mut w, "explode").len();
        }
        assert_eq!((n, e.map.contains_key(&9)), (20, false));
    }

    /// A dragon's `tickPostDeath` is its own (the long death with the beams): the generic 20th tick neither removes it nor puffs.
    #[test]
    fn a_dragon_is_not_removed_on_the_twentieth_tick_of_its_death() {
        let mut w = world();
        let mut e = Entities::new();
        assert!(e.add_mob(6, 63, (8 * 32, 30 * 32, 8 * 32), 0, 0, 0, &None));
        e.event(6, 3);
        for _ in 0..30 {
            assert!(poofs(&mut e, &mut w, "explode").is_empty());
        }
        assert!(e.map.contains_key(&6));
    }

    /// A sprinting player in the water kicks up nothing once the water check has found it: the first tick still reads the `inWater` of the
    /// tick before (false), the later ones the one `checkWaterCollisions` set.
    #[test]
    fn a_sprinting_remote_player_in_the_water_stops_kicking_up_the_bottom() {
        let mut w = world();
        floor(&mut w);
        for x in 0..40 {
            for z in 0..40 {
                for y in 4..12 {
                    w.set_block_with_metadata(x, y, z, 9, 0, 0);
                }
            }
        }
        let mut e = Entities::new();
        let flags = Some(vec![Some(SyncedEntry { type_: 0, id: 0, value: Some(SyncedValue::Byte(8)), dirty: true })]);
        e.add_player(9, "Swimmer", (8 * 32, 6 * 32, 8 * 32), 0, 0, 0, &flags);
        let ticks: Vec<usize> = (0..4).map(|_| e.tick(&mut w).iter().filter(|p| p.name.starts_with("tilecrack_")).count()).collect();
        assert_eq!(ticks, vec![1, 0, 0, 0]);
        let Entity::Player(p) = &e.map[&9].entity else { unreachable!() };
        assert!(p.living.in_water);
    }

    /// The 20 puffs of `tickPostDeath`, in the original's order: three gaussians (velocity, 0.02 each), then the x, y, z floats of the place
    /// in the box (`x + nextFloat() * width * 2.0F - width`: the float product is added to the double, then the width taken off).
    #[test]
    fn the_death_puffs_draw_in_the_originals_order() {
        let a = mc_jvm::JavaRandom::new(77);
        let b = mc_jvm::JavaRandom::new(77);
        let ps = mc_core::world::client_ticks::death_puffs((10.5, 64.0, -3.5), 0.6f32, 1.8f32, &a);
        assert_eq!(ps.len(), 20);
        for p in &ps {
            let v = (b.next_gaussian() * 0.02, b.next_gaussian() * 0.02, b.next_gaussian() * 0.02);
            let x = (10.5 + (b.next_float() * 0.6f32 * 2.0f32) as f64) - 0.6f32 as f64;
            let y = 64.0 + (b.next_float() * 1.8f32) as f64;
            let z = (-3.5 + (b.next_float() * 0.6f32 * 2.0f32) as f64) - 0.6f32 as f64;
            assert_eq!((p.name.as_ref(), p.pos, p.vel), ("explode", (x, y, z), v));
        }
        assert_eq!(a.next_long(), b.next_long(), "nothing more drawn");
    }

    /// `MooshroomEntity.interactMob` on the client of the player who shears (`interactEntity` runs `player.interact(target)` after sending the
    /// packet): a `largeexplode` at half the height and the body gone; the cow is the server's. Not with other items, on a calf, or on a
    /// mob this player has on a lead.
    #[test]
    fn shearing_a_mooshroom_removes_it_with_a_puff_for_the_shearer_alone() {
        let shears = ItemStack::new(359, 1, 0);
        let mut w = world();
        floor(&mut w);
        let mut e = Entities::new();
        e.own_id = Some(1);
        assert!(e.add_mob(7, 96, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
        crate::net_client::predict::click(&mut e, &mut w, None, 7);
        crate::net_client::predict::click(&mut e, &mut w, Some(ItemStack::new(281, 1, 0).clone()), 7);
        crate::net_client::predict::click(&mut e, &mut w, Some(shears.clone()), 8);
        assert!(e.map.contains_key(&7), "no shears, a bowl, no such entity");
        // a cow with shears, a calf, and a mooshroom on this player's lead
        assert!(e.add_mob(8, 92, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
        assert!(e.add_mob(9, 96, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &entry(12, SyncedValue::Int(-24000))));
        assert!(e.add_mob(10, 96, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
        e.leash(10, 1);
        for id in [8, 9, 10] {
            crate::net_client::predict::click(&mut e, &mut w, Some(shears.clone()), id);
            assert!(e.map.contains_key(&id), "{id} stays");
        }
        assert!(e.tick(&mut w).iter().all(|p| p.name != "largeexplode"));
        // the grown mooshroom
        let (x, y, z, h) = {
            let b = e.map[&7].entity.base();
            (b.x, b.y, b.z, b.height)
        };
        crate::net_client::predict::click(&mut e, &mut w, Some(shears.clone()), 7);
        assert!(!e.map.contains_key(&7), "removed at once");
        let ps = poofs(&mut e, &mut w, "largeexplode");
        assert_eq!(ps.len(), 1);
        assert_eq!((ps[0].pos, ps[0].vel), ((x, y + (h / 2.0f32) as f64, z), (0.0, 0.0, 0.0)));
        assert!(poofs(&mut e, &mut w, "largeexplode").is_empty(), "once");
    }
    /// P7-12: `WorldRenderer.renderEntities` draws `World.entities` in its order: the spawn packets' order (not the ids'), a respawned
    /// id at the end, the local player where `setWorld` put it (before everything) or `respawnPlayer` appended it.
    #[test]
    fn the_draw_order_is_the_order_the_entities_joined_the_world() {
        let mut e = Entities::new();
        e.own_id = Some(1);
        assert!(e.add_mob(30, 90, (3 * 32, 64 * 32, 3 * 32), 0, 0, 0, &None));
        e.add_player(10, "Archer", (4 * 32, 64 * 32, 3 * 32), 0, 0, 0, &None);
        assert!(e.add_mob(20, 92, (5 * 32, 64 * 32, 3 * 32), 0, 0, 0, &None));
        let ids = |e: &Entities| e.draw_order().iter().map(|r| r.id).collect::<Vec<_>>();
        assert_eq!(ids(&e), vec![30, 10, 20], "the spawn order, not the ids'");
        // (the local player joined the world first: it is drawn before all of them)
        assert!(e.draw_order().iter().all(|r| r.seq > e.own_seq));
        // a spawn packet for an id the world has (`forceEntity`: the old one removed, the new one appended)
        e.add_player(10, "Archer", (4 * 32, 64 * 32, 3 * 32), 0, 0, 0, &None);
        assert_eq!(ids(&e), vec![30, 20, 10]);
        // `respawnPlayer`: the new local player comes after the entities there are, before the ones that come later
        e.own_joined();
        assert!(e.draw_order().iter().all(|r| r.seq < e.own_seq));
        assert!(e.add_mob(5, 90, (6 * 32, 64 * 32, 3 * 32), 0, 0, 0, &None));
        assert!(e.map[&5].seq > e.own_seq);
        assert_eq!(ids(&e), vec![30, 20, 10, 5]);
    }
}
