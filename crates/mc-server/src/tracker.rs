//! `EntityMap` and `TrackedEntity`: which players are told about which entities, and the movement, velocity and data
//! packets that follow.

use crate::{js, Net};
use mc_core::entity::Entity;
use mc_core::math_helper::{ceil_d, floor_d, floor_f};
use mc_core::world::{EntityEvent, World};
use mc_jvm::JavaHashMap;
use mc_net::packets::*;
use mc_net::packets_gen::*;
use mc_net::{NetItem, Packet};

/// `Entity.Size.roundCoordinate`.
fn round_coordinate(size: u8, coordinate: f64) -> i32 {
    let d = coordinate - (floor_d(coordinate) as f64 + 0.5);
    let f = floor_d(coordinate * 32.0);
    let c = ceil_d(coordinate * 32.0);
    match size {
        1 => {
            if if d < 0.0 { d >= -0.3125 } else { d >= 0.3125 } {
                f
            } else {
                c
            }
        }
        2 => {
            if if d < 0.0 { d >= -0.3125 } else { d >= 0.3125 } {
                c
            } else {
                f
            }
        }
        3 => {
            if d > 0.0 {
                f
            } else {
                c
            }
        }
        4 => {
            if if d < 0.0 { d >= -0.1875 } else { d >= 0.1875 } {
                f
            } else {
                c
            }
        }
        5 => {
            if if d < 0.0 { d >= -0.1875 } else { d >= 0.1875 } {
                c
            } else {
                f
            }
        }
        _ => {
            if d > 0.0 {
                c
            } else {
                f
            }
        }
    }
}

/// `Entity.Size` from the width (`setSize`): 1..=6.
fn size_of(width: f32) -> u8 {
    let w = width % 2.0f32;
    if w < 0.375 {
        1
    } else if w < 0.75 {
        2
    } else if w < 1.0 {
        3
    } else if w < 1.375 {
        4
    } else if w < 1.75 {
        5
    } else {
        6
    }
}

fn pitch_of(e: &Entity) -> f32 {
    match e {
        Entity::Player(p) => p.living.pitch,
        Entity::PathMob(c) => c.living.pitch,
        Entity::Bat(b) => b.living.pitch,
        Entity::Arrow(a) => a.pitch,
        Entity::Fireball(f) => f.pitch,
        Entity::Thrown(t) => t.pitch,
        Entity::Bobber(t) => t.pitch,
        Entity::Firework(f) => f.pitch,
        Entity::EnderEye(e) => e.pitch,
        Entity::Minecart(m) => m.pitch,
        Entity::Boat(b) => b.pitch,
        _ => 0.0,
    }
}

fn head_yaw_of(e: &Entity) -> f32 {
    match e {
        Entity::Player(p) => p.living.head_yaw,
        Entity::PathMob(c) => c.living.head_yaw,
        Entity::Bat(b) => b.living.head_yaw,
        _ => 0.0,
    }
}

fn is_living(e: &Entity) -> bool {
    matches!(e, Entity::Player(_) | Entity::PathMob(_) | Entity::Bat(_))
}

/// `EntityMap.onEntityAdded`: (tracking range, update interval, sync velocity), or None for an entity that is not tracked.
fn track_params(e: &Entity) -> Option<(i32, i32, bool)> {
    Some(match e {
        Entity::Player(_) => (512, 2, false),
        Entity::Arrow(_) => (64, 20, false),
        // SmallFireballEntity and ProjectileEntity: 64, 10, no velocity sync
        Entity::Fireball(_) => (64, 10, false),
        Entity::Thrown(_) => (64, 10, true),
        // FishingBobberEntity: 64, 5, velocity
        Entity::Bobber(_) => (64, 5, true),
        Entity::Firework(_) => (64, 10, true),
        Entity::Item(_) => (64, 20, true),
        Entity::Bat(_) => (80, 3, false),
        Entity::PathMob(c) if c.kind == mc_core::entity::MobKind::Squid => (64, 3, true),
        // WitherEntity: 80, 3, no velocity sync (before SpawnableEntity)
        Entity::PathMob(c) if c.kind == mc_core::entity::MobKind::Wither => (80, 3, false),
        Entity::PathMob(_) => (80, 3, true),
        Entity::PrimedTnt(_) => (160, 10, true),
        Entity::Minecart(_) | Entity::Boat(_) => (80, 3, true),
        Entity::FallingBlock(_) => (160, 20, true),
        Entity::XpOrb(_) => (160, 20, true),
        // EnderEyeEntity: 64, 4, velocity; EnderCrystalEntity: 256 (clamped to the view distance), never again
        Entity::EnderEye(_) => (64, 4, true),
        Entity::Crystal(_) => (256, i32::MAX, false),
        // DecorationEntity: tracked once (the interval is Integer.MAX_VALUE)
        Entity::Hanging(_) => (160, i32::MAX, false),
    })
}

pub(crate) fn net_item(s: &mc_core::item::ItemStack) -> NetItem {
    NetItem { id: s.id, size: s.size, metadata: s.metadata, nbt: s.nbt.clone().map(|c| mc_core::nbt::NamedCompound { name: c.name.clone(), compound: c }) }
}

/// `Entities.getId` of a mob (the type in `AddMobPacket`).
fn mob_type_id(e: &Entity) -> i32 {
    use mc_core::entity::MobKind as K;
    match e {
        Entity::Bat(_) => 65,
        Entity::PathMob(c) => match c.kind {
            K::Chicken => 93,
            K::Pig => 90,
            K::Cow => 92,
            K::Sheep => 91,
            K::Zombie => 54,
            K::ZombiePigman => 57,
            K::Skeleton => 51,
            K::Creeper => 50,
            K::Spider => 52,
            K::CaveSpider => 59,
            K::Silverfish => 60,
            K::Witch => 66,
            K::Ocelot => 98,
            K::Squid => 94,
            K::Slime => 55,
            K::MagmaCube => 62,
            K::Ghast => 56,
            K::Blaze => 61,
            K::EnderDragon => 63,
            K::Enderman => 58,
            K::MushroomCow => 96,
            K::Wolf => 95,
            K::Horse => 100,
            K::Villager => 120,
            K::IronGolem => 99,
            K::SnowGolem => 97,
            K::Wither => 64,
        },
        _ => unreachable!("not a mob"),
    }
}

/// The synced data an entity registers (in `registerSyncedData` order), with the registration values.
fn registration(e: &Entity) -> Vec<(i32, SyncedValue)> {
    use mc_core::entity::MobKind as K;
    use SyncedValue::*;
    let mut v = vec![(0, Byte(0)), (1, Short(300))];
    let living = [(7, Int(0)), (8, Byte(0)), (9, Byte(0)), (6, Float(1.0))];
    let mob = [(11, Byte(0)), (10, Str(mc_net::JString::new()))];
    match e {
        Entity::Player(_) => {
            v.extend(living);
            v.extend([(16, Byte(0)), (17, Float(0.0)), (18, Int(0))]);
        }
        // WitherSkullEntity.registerSyncedData: 10 (isCharged)
        Entity::Fireball(f) if f.wither => v.push((10, Byte(0))),
        Entity::Item(_) | Entity::FallingBlock(_) | Entity::PrimedTnt(_) | Entity::Thrown(_) | Entity::Bobber(_) | Entity::Fireball(_) | Entity::XpOrb(_) | Entity::EnderEye(_) | Entity::Hanging(_) | Entity::Firework(_) => {}
        Entity::Crystal(_) => v.push((8, Int(0))),
        Entity::Arrow(_) => v.push((16, Byte(0))),
        Entity::Minecart(m) => {
            v.extend([(17, Int(0)), (18, Int(1)), (19, Float(0.0)), (20, Int(0)), (21, Int(6)), (22, Byte(0))]);
            // FurnaceMinecartEntity.registerSyncedData: the lit flag, after the minecart's
            if m.variant == 2 {
                v.push((16, Byte(0)));
            }
        }
        Entity::Boat(_) => v.extend([(17, Int(0)), (18, Int(1)), (19, Float(0.0))]),
        Entity::Bat(_) => {
            v.extend(living);
            v.extend(mob);
            v.push((16, Byte(0)));
        }
        Entity::PathMob(c) => {
            v.extend(living);
            v.extend(mob);
            match c.kind {
                K::Pig | K::Sheep => v.extend([(12, Int(0)), (16, Byte(0))]),
                K::Cow | K::Chicken | K::MushroomCow => v.push((12, Int(0))),
                // PassiveEntity 12; TameableEntity 16, 17; WolfEntity 18 (its health read before the living registration
                // is done: 1.0F), 19, 20 (the white collar's block metadata 14)
                K::Wolf => v.extend([(12, Int(0)), (16, Byte(0)), (17, Str(mc_net::JString::new())), (18, Float(1.0)), (19, Byte(0)), (20, Byte(14))]),
                K::Horse => v.extend([(12, Int(0)), (16, Int(0)), (19, Byte(0)), (20, Int(0)), (21, Str(mc_net::JString::new())), (22, Int(0))]),
                K::Villager => {
                    v.extend([(12, Int(0)), (16, Int(0))]);
                    if c.vil.vox.is_some() {
                        // VOX: the profession, level, sleeping and angry flags (`vox_ext::view::pack_meta`)
                        v.push((mc_core::vox_ext::view::META_INDEX as i32, Int(0)));
                        v.push((mc_core::vox_ext::view::META_ACTIVITY as i32, Byte(0)));
                        v.push((mc_core::vox_ext::view::META_LOOK as i32, Byte(0)));
                        v.push((mc_core::vox_ext::view::META_INTENT as i32, Byte(0)));
                        // (VOX fisher: the bobber, an int; an older client stores the unknown index and draws none)
                        v.push((mc_core::vox_ext::view::META_HOOK as i32, Int(0)));
                    }
                }
                K::IronGolem => v.push((16, Byte(0))),
                K::EnderDragon => {}
                K::SnowGolem => {}
                K::Squid => {}
                // WitherEntity: 17 to 19 (the heads' targets), 20 (the invulnerability timer)
                K::Wither => v.extend([(17, Int(0)), (18, Int(0)), (19, Int(0)), (20, Int(0))]),
                K::Zombie | K::ZombiePigman => v.extend([(12, Byte(0)), (13, Byte(0)), (14, Byte(0))]),
                K::Skeleton => v.push((13, Byte(0))),
                K::Creeper => v.extend([(16, Byte(-1)), (17, Byte(0))]),
                K::Spider | K::CaveSpider => v.push((16, Byte(0))),
                K::Silverfish => {}
                K::Witch => v.push((21, Byte(0))),
                // PassiveEntity 12; TameableEntity 16, 17; OcelotEntity 18
                K::Ocelot => v.extend([(12, Int(0)), (16, Byte(0)), (17, Str(mc_net::JString::new())), (18, Byte(0))]),
                K::Slime | K::MagmaCube => v.push((16, Byte(1))),
                K::Ghast | K::Blaze => v.push((16, Byte(0))),
                K::Enderman => v.extend([(16, Byte(0)), (17, Byte(0)), (18, Byte(0))]),
            }
        }
    }
    // (ST-5) a content pack's entity variant: its key in a data slot of its own, which only our client reads
    if let Some(key) = variant_key(e) {
        v.push((VARIANT_DATA, Str(mc_net::JString::from(key))));
    }
    // (VOX-CLERIC-SUMMON) a spectral minion: the clients draw it tinted; an older client stores the unknown slot and draws a plain mob
    if matches!(e, Entity::PathMob(m) if m.living.minion) {
        v.push((MINION_DATA, Byte(1)));
    }
    v
}

/// The synced data slot that carries an entity variant's key (`pack_id:name`) to our clients (vanilla's mobs use up to 22).
pub const VARIANT_DATA: i32 = 30;
/// The synced data slot (a byte) of a spectral minion of a master cleric (VOX-CLERIC-SUMMON); only a minion has it.
pub const MINION_DATA: i32 = 29;

/// The key of the active entity variant a mob is.
fn variant_key(e: &Entity) -> Option<&str> {
    let l = match e {
        Entity::PathMob(m) => &m.living,
        Entity::Bat(b) => &b.living,
        _ => return None,
    };
    l.variant.as_ref().filter(|t| t.active).map(|t| t.key.as_str())
}

/// The values the entity state implies now (what `update` calls would have stored).
fn current(e: &Entity) -> Vec<(i32, SyncedValue)> {
    let mut v = Vec::with_capacity(24);
    current_into(e, &mut v);
    v
}

/// `current` into a buffer the caller owns (cleared first): the tracker tick reuses one for every entity.
fn current_into(e: &Entity, v: &mut Vec<(i32, SyncedValue)>) {
    use mc_core::entity::{Loot, MobKind as K};
    use SyncedValue::*;
    let b = e.base();
    // synced data 1 of an entity that is not a LivingEntity: its `Air` (300 unless a file said another)
    let air = b.air as i16;
    // the flags byte: on fire (0), sneaking (1), sprinting (3), using an item (4)
    v.clear();
    v.push((0, Byte((b.fire_flag as i8) | (b.sneaking as i8) << 1 | (b.sprinting as i8) << 3 | (b.using_item as i8) << 4 | (b.invisible as i8) << 5)));
    let living = |l: &mc_core::entity::LivingBase| [(1, Short(l.breath as i16)), (7, Int(l.potion_color)), (8, Byte(l.potion_ambient as i8)), (9, Byte(l.stuck_arrows as i8)), (6, Float(l.health))];
    let mob = |l: &mc_core::entity::LivingBase| [(11, Byte(l.custom_name_visible as i8)), (10, Str(l.custom_name.clone()))];
    match e {
        Entity::Player(p) => {
            v.extend(living(&p.living));
            v.extend([(16, Byte(p.player_flags)), (17, Float(p.living.absorption)), (18, Int(p.score))]);
        }
        Entity::Arrow(a) => {
            v.push((1, Short(air)));
            v.push((16, Byte(a.critical as i8)));
        }
        Entity::Fireball(f) if f.wither => {
            v.push((1, Short(air)));
            v.push((10, Byte(f.charged as i8)));
        }
        Entity::Minecart(m) => {
            v.push((1, Short(air)));
            v.extend([(17, Int(m.damaged_timer)), (18, Int(m.swing_direction)), (19, Float(m.damage))]);
            v.extend([(20, Int(m.display_data)), (21, Int(m.display_offset)), (22, Byte(m.custom_display as i8))]);
            if m.variant == 2 {
                v.push((16, Byte(m.lit as i8)));
            }
        }
        Entity::Boat(m) => {
            v.push((1, Short(air)));
            v.extend([(17, Int(m.damaged_timer)), (18, Int(m.swing_direction)), (19, Float(m.damage))]);
        }
        Entity::Hanging(h) => {
            v.push((1, Short(air)));
            if let mc_core::entity::HangingKind::ItemFrame { rotation, .. } = &h.kind {
                v.push((3, Byte(*rotation as i8)));
            }
        }
        Entity::Bat(b) => {
            v.extend(living(&b.living));
            v.extend(mob(&b.living));
            v.push((16, Byte(b.roosting as i8)));
        }
        Entity::PathMob(c) => {
            v.extend(living(&c.living));
            v.extend(mob(&c.living));
            match c.kind {
                K::Pig => {
                    let saddled = matches!(c.living.loot, Loot::Pig { saddled: true });
                    v.extend([(12, Int(c.age)), (16, Byte(saddled as i8))]);
                }
                K::Sheep => {
                    let (sheared, color) = match c.living.loot {
                        Loot::Sheep { sheared, color } => (sheared, color),
                        _ => unreachable!(),
                    };
                    v.extend([(12, Int(c.age)), (16, Byte(((color & 15) | (sheared as i32) << 4) as i8))]);
                }
                K::Cow | K::Chicken | K::MushroomCow => v.push((12, Int(c.age))),
                K::Wolf => {
                    let t = &c.tame;
                    let flags = (c.tame.sitting as i8) | (c.tame.angry as i8) << 1 | (c.tame.tamed as i8) << 2;
                    v.extend([
                        (12, Int(c.age)),
                        (16, Byte(flags)),
                        (17, Str(mc_net::JString::from(t.owner.as_str()))),
                        (18, Float(t.health_data)),
                        (19, Byte(t.begging as i8)),
                        (20, Byte(t.collar as i8)),
                    ]);
                }
                K::Horse => {
                    let h = c.living.horse.as_ref().expect("a horse");
                    v.extend([
                        (12, Int(c.age)),
                        (16, Int(h.flags)),
                        (19, Byte(h.htype as i8)),
                        (20, Int(h.variant)),
                        (21, Str(mc_net::JString::from(h.owner.as_str()))),
                        (22, Int(h.armor)),
                    ]);
                }
                K::Villager => {
                    v.extend([(12, Int(c.age)), (16, Int(c.vil.profession))]);
                    if let Some(x) = c.vil.vox.as_deref() {
                        v.push((mc_core::vox_ext::view::META_INDEX as i32, Int(mc_core::vox_ext::view::villager_meta(x))));
                        v.push((mc_core::vox_ext::view::META_ACTIVITY as i32, Byte(mc_core::vox_ext::view::villager_activity(x))));
                        v.push((mc_core::vox_ext::view::META_LOOK as i32, Byte(mc_core::vox_ext::view::villager_look(b.uuid))));
                        v.push((mc_core::vox_ext::view::META_INTENT as i32, Byte(mc_core::vox_ext::view::villager_intent(x))));
                        v.push((mc_core::vox_ext::view::META_HOOK as i32, Int(mc_core::vox_ext::view::villager_hook(x))));
                    }
                }
                K::IronGolem => v.push((16, Byte(c.living.golem_player_created as i8))),
                K::SnowGolem => {}
                K::EnderDragon => {}
                K::Squid => {}
                K::Wither => {
                    let w = c.living.wither.as_ref().expect("a wither");
                    v.extend([(17, Int(w.tracked[0])), (18, Int(w.tracked[1])), (19, Int(w.tracked[2])), (20, Int(w.invulnerability))]);
                }
                K::Zombie | K::ZombiePigman => v.extend([(12, Byte(c.zombie_baby as i8)), (13, Byte(c.zombie_villager as i8)), (14, Byte((c.zombie_conversion >= 0) as i8))]),
                K::Skeleton => v.push((13, Byte(c.skeleton_type as i8))),
                K::Creeper => v.extend([(16, Byte(c.living.creeper_dir as i8)), (17, Byte(c.creeper_powered as i8))]),
                K::Spider | K::CaveSpider => v.push((16, Byte(c.living.climbing_wall as i8))),
                K::Silverfish => {}
                K::Witch => v.push((21, Byte(c.witch.aggressive as i8))),
                K::Ocelot => {
                    let t = &c.tame;
                    let flags = (c.tame.sitting as i8) | (c.tame.angry as i8) << 1 | (c.tame.tamed as i8) << 2;
                    v.extend([(12, Int(c.age)), (16, Byte(flags)), (17, Str(mc_net::JString::from(t.owner.as_str()))), (18, Byte(t.variant as i8))]);
                }
                K::Slime | K::MagmaCube => v.push((16, Byte(c.slime.size as i8))),
                K::Ghast => v.push((16, Byte(c.ghast.charging))),
                K::Blaze => v.push((16, Byte(c.blaze.fire_active as i8))),
                K::Enderman => v.extend([(16, Byte(c.ender.carried_block as i8)), (17, Byte(c.ender.carried_meta as i8)), (18, Byte(c.living.ender_angry as i8))]),
            }
        }
        Entity::Crystal(c) => {
            v.push((1, Short(air)));
            v.push((8, Int(c.data_countdown)));
        }
        _ => v.push((1, Short(air))),
    }
    if let Some(key) = variant_key(e) {
        v.push((VARIANT_DATA, Str(mc_net::JString::from(key))));
    }
    if matches!(e, Entity::PathMob(m) if m.living.minion) {
        v.push((MINION_DATA, Byte(1)));
    }
}

/// The modifiers a living entity's tracked attribute is sent with: the movement speed's (a baby zombie's boost, a player's
/// speed potion or sprint). A player's change also goes out when it happens (`speed_dirty`).
fn attr_modifiers(name: &str, l: &mc_core::entity::LivingBase, e: &Entity) -> Vec<AttrModifier> {
    let _ = e;
    if name == "generic.maxHealth" {
        return mc_core::entity::java_modifier_order(&l.health_mods).iter().map(|m| AttrModifier { value: m.amount, operation: m.operation, id: m.id }).collect();
    }
    if name != "generic.movementSpeed" {
        return Vec::new();
    }
    mc_core::entity::java_modifier_order(&l.speed_mods).iter().map(|m| AttrModifier { value: m.amount, operation: m.operation, id: m.id }).collect()
}

/// `java.util.HashMap` / `HashSet` bucket of an identity hash in a table of 16.
fn bucket16(h: i32) -> i32 {
    (h ^ ((h as u32) >> 16) as i32) & 15
}

/// `new EntityStatusEffectPacket(networkId, effect)`.
pub(crate) fn effect_packet_of(nid: i32) -> impl Fn(&mc_core::entity::EffectInstance) -> mc_net::packets_gen::EntityStatusEffect {
    move |e| mc_net::packets_gen::EntityStatusEffect {
        id: nid,
        effect: (e.id & 0xFF) as i8,
        amplifier: (e.amplifier & 0xFF) as i8,
        duration: if e.duration > 32767 { 32767 } else { e.duration as i16 },
    }
}

/// The living entity of the tracked entity, if it is one.
fn living_of(e: &Entity) -> Option<&mc_core::entity::LivingBase> {
    match e {
        Entity::Player(p) => Some(&p.living),
        Entity::PathMob(c) => Some(&c.living),
        Entity::Bat(b) => Some(&b.living),
        _ => None,
    }
}

impl Net {
    /// The two trackable attributes' identity hashes (maxHealth, movementSpeed) of an entity, from the probe.
    fn attr_hash(&self, nid: i32, name: &str) -> i32 {
        // (live play, `mc_serve`: identity hashes are arbitrary in the original too - any fixed value per entity will do)
        let live = |salt: i32| -> i32 {
            let mut x = (nid as u32).wrapping_mul(0x9E37_79B1) ^ (salt as u32).wrapping_mul(0x85EB_CA6B);
            x ^= x >> 15;
            x = x.wrapping_mul(0x2C1B_3C6D);
            x ^= x >> 12;
            x as i32
        };
        let (h, sp) = match self.attr_hashes.get(&nid) {
            Some(v) => *v,
            None if self.net_mode || self.arbitrary_attr_hashes => (live(1), live(2)),
            None => panic!("the identity hashes of entity {nid}'s attribute instances are needed"),
        };
        if name == "generic.maxHealth" {
            h
        } else if name == "horse.jumpStrength" {
            match self.jump_hashes.get(&nid) {
                Some(v) => *v,
                None if self.net_mode || self.arbitrary_attr_hashes => live(3),
                None => panic!("the identity hash of horse {nid}'s jump strength is needed"),
            }
        } else {
            sp
        }
    }

    /// An attribute set in `HashSet<EntityAttributeInstance>` iteration order: by the identity hash's bucket, ties in
    /// insertion order.
    fn identity_order(&self, nid: i32, items: Vec<(&'static str, f64)>) -> Vec<(&'static str, f64)> {
        if items.len() < 2 {
            return items;
        }
        let mut v: Vec<(i32, usize, (&'static str, f64))> = items.into_iter().enumerate().map(|(i, it)| (bucket16(self.attr_hash(nid, it.0)), i, it)).collect();
        v.sort_by_key(|&(b, i, _)| (b, i));
        v.into_iter().map(|(_, _, it)| it).collect()
    }

    /// The attribute instances `getTracked()` holds for a new living entity: those whose base was changed from the default
    /// while it was constructed, in the order of the `setBase` calls (an entity without the new AI sets the movement speed
    /// first: `LivingEntity.initAttributes`).
    fn initial_tracked(&self, nid: i32, l: &mc_core::entity::LivingBase) -> Vec<(&'static str, f64)> {
        if let Some(h) = &l.horse {
            return self.horse_changed(nid, l, h);
        }
        let mut v: Vec<(&'static str, f64)> = Vec::new();
        let speed = l.movement_speed;
        let health = l.max_health_base();
        if !l.ai_enabled {
            v.push(("generic.movementSpeed", 0.1f32 as f64));
        }
        if l.is_wolf {
            // WolfEntity.initAttributes: the speed's setBase comes before the health's
            v.push(("generic.movementSpeed", speed));
        }
        // (a base the kind set in its constructor is inserted there; a maximum health that only has a modifier - a leader zombie's,
        // added by `initialize` - is inserted after the constructor's work, so after the speed)
        let health_set_by_kind = health != 20.0 || l.is_wolf;
        if health_set_by_kind && !v.iter().any(|x| x.0 == "generic.maxHealth") {
            v.push(("generic.maxHealth", health));
        }
        if speed != 0.7f32 as f64 && l.ai_enabled || speed != 0.1f32 as f64 && !l.ai_enabled {
            if let Some(e) = v.iter_mut().find(|x| x.0 == "generic.movementSpeed") {
                e.1 = speed;
            } else {
                v.push(("generic.movementSpeed", speed));
            }
        }
        if !l.ai_enabled {
            // the speed's base is whatever the kind set last
            if let Some(e) = v.iter_mut().find(|x| x.0 == "generic.movementSpeed") {
                e.1 = if speed != 0.7f32 as f64 { speed } else { 0.1f32 as f64 };
            }
        }
        if !health_set_by_kind && !l.health_mods.is_empty() {
            v.push(("generic.maxHealth", health));
        }
        self.identity_order(nid, v)
    }

    /// A horse's changed attributes with their current values (`getTracked()`), in `HashSet` iteration order.
    fn horse_changed(&self, nid: i32, l: &mc_core::entity::LivingBase, h: &mc_core::entity::HorseState) -> Vec<(&'static str, f64)> {
        let v = h
            .changed
            .iter()
            .map(|&n| match n {
                "generic.maxHealth" => (n, h.max_health_base.unwrap_or(l.max_health as f64)),
                "generic.movementSpeed" => (n, l.movement_speed),
                _ => (n, h.jump_base),
            })
            .collect();
        self.identity_order(nid, v)
    }

    /// `getTrackable()`: every trackable attribute of the entity, in `HashSet` iteration order.
    fn trackable_all(&self, nid: i32, l: &mc_core::entity::LivingBase) -> Vec<(&'static str, f64)> {
        if let Some(h) = &l.horse {
            let v = vec![("generic.maxHealth", h.max_health_base.unwrap_or(l.max_health as f64)), ("generic.movementSpeed", l.movement_speed), ("horse.jumpStrength", h.jump_base)];
            return self.identity_order(nid, v);
        }
        // byName is a LinkedHashMap: the trackable attributes in the order they were registered
        let speed = if l.ai_enabled || l.movement_speed != 0.7f32 as f64 { l.movement_speed } else { 0.1f32 as f64 };
        let v = vec![("generic.maxHealth", l.max_health_base()), ("generic.movementSpeed", speed)];
        self.identity_order(nid, v)
    }
}

/// One `TrackedEntity`.
#[derive(Debug)]
pub struct Tracked {
    pub eid: u64,
    pub network_id: i32,
    range: i32,
    interval: i32,
    sync_velocity: bool,
    last_x: i32,
    last_y: i32,
    last_z: i32,
    last_yaw: i32,
    last_pitch: i32,
    last_head_yaw: i32,
    vx: f64,
    vy: f64,
    vz: f64,
    ticks: i32,
    x: f64,
    y: f64,
    z: f64,
    initialized: bool,
    ticks_without_vehicle: i32,
    /// `vehicle`: the network id of the vehicle last announced.
    vehicle: Option<i32>,
    riding: bool,
    pub moved: bool,
    /// The players tracking it (their network ids; a `HashSet<ServerPlayerEntity>`).
    pub(crate) players: JavaHashMap<(), i32>,
    synced: SyncedData,
    /// The item stack version the synced entry has seen.
    item_version: u32,
    /// A wolf's flags version the synced entry has seen.
    tame_version: u32,
    /// A wolf's begging version the synced entry has seen.
    beg_version: u32,
    /// An enderman's `angry` version the synced entry has seen.
    ender_version: u32,
    /// A bat's `roosting` version the synced entry has seen.
    bat_version: u32,
    /// A player's `absorption` version the synced entry has seen.
    absorb_version: u32,
    /// A living entity's `health` version the synced entry has seen.
    health_version: u32,
    /// The attributes changed since the last packet (name, base): `getTracked()`.
    tracked_attrs: Vec<(&'static str, f64)>,
    /// A fishing bobber: the network id of the entity it hooks that the trackers were last told (`MCRS|Hook`, `bp_rod_pull`); -1 none.
    hook_nid: i32,
    /// A fishing bobber: whether the trackers were last told that its fish bites (`MCRS|Bite`, `bp_fishing`).
    bite_sent: bool,
}

/// `EntityMap`.
pub struct EntityMap {
    pub(crate) entities: JavaHashMap<Option<Tracked>, i32>,
    view_distance: i32,
    /// The `current` values of the entity being ticked, reused by every tracker tick (taken out while in use).
    current_buf: Vec<(i32, SyncedValue)>,
}

impl EntityMap {
    pub fn new(view_distance: i32) -> Self {
        Self { entities: JavaHashMap::new(), view_distance, current_buf: Vec::new() }
    }
    /// A live view distance change (`Net::chunk_map_resize_view`): the tracking range follows (`view * 16 - 16`, as `new` is given).
    pub fn set_view_distance(&mut self, view_distance: i32) {
        self.view_distance = view_distance;
    }
    /// The `HashSet` of tracked entities has been as large as `cap` buckets (its table never shrinks).
    pub fn set_table_size(&mut self, cap: usize) {
        assert!(self.entities.is_empty());
        self.entities = JavaHashMap::with_table_size(cap);
    }
    /// The tracked entities' network ids in `HashSet` iteration order.
    pub fn order(&self) -> Vec<i32> {
        self.entities.key_list()
    }
    pub fn is_tracked(&self, network_id: i32) -> bool {
        self.entities.contains_key(&network_id)
    }
}

fn dv(v: f64) -> i32 {
    let c = v.clamp(-3.9, 3.9);
    // (int)(v * 8000.0), with the clamps as written (-3.9 / 3.9 applied one component at a time)
    (c * 8000.0) as i32
}

/// `MCRS|Bite`: the fish at the bobber `nid` bites (`bp_fishing`).
fn bite_packet(nid: i32, biting: bool) -> CustomPayload {
    let data = mc_net::hook_channel::encode_bite(nid, biting);
    CustomPayload { channel: js(mc_net::hook_channel::BITE_CHANNEL), size: data.len() as i32, data: Some(data) }
}

/// `MCRS|Dust` (`bp_dust_dots`): the redstone dust at the cell is a cross (or a dot again).
pub(crate) fn dust_packet(x: i32, y: i32, z: i32, cross: bool) -> CustomPayload {
    let data = mc_net::dust_channel::encode(x, y, z, cross);
    CustomPayload { channel: js(mc_net::dust_channel::CHANNEL), size: data.len() as i32, data: Some(data) }
}

/// `MCRS|Hook`: the bobber `nid` hooks the entity `hooked` (-1: none).
fn hook_packet(nid: i32, hooked: i32) -> CustomPayload {
    let data = mc_net::hook_channel::encode(nid, hooked);
    CustomPayload { channel: js(mc_net::hook_channel::CHANNEL), size: data.len() as i32, data: Some(data) }
}

impl Net {
    /// `bp_dust_dots`: the cross cells of the chunks just sent to the player, one `MCRS|Dust` message each (nothing at all with the switch off or
    /// in a chunk without a cross).
    pub(crate) fn dust_send_cells(&mut self, world: &World, idx: usize, cols: &[(i32, i32)]) {
        if !self.backports.is(mc_backports::Feature::DustDots) {
            return;
        }
        let tick = self.ticks;
        for &(cx, cz) in cols {
            let Some(c) = world.chunk(cx, cz) else { continue };
            for (lx, y, lz) in c.cross_positions() {
                if c.get_block(lx, y, lz) == 55 {
                    self.send(idx, tick, &dust_packet(cx * 16 + lx, y, cz * 16 + lz, true));
                }
            }
        }
    }

    /// The hook and bite state of the bobber `eid` (network id `nid`) to player `pidx` (it tracks it, or it just listed the channels): only what is set.
    pub(crate) fn bobber_state_to(&mut self, world: &World, pidx: usize, nid: i32, eid: u64) {
        let tick = self.ticks;
        let hooked = Self::hooked_nid(world, eid);
        if hooked >= 0 {
            self.send(pidx, tick, &hook_packet(nid, hooked));
        }
        if Self::bobber_biting(world, eid) {
            self.send(pidx, tick, &bite_packet(nid, true));
        }
    }

    /// Whether the fish at the modern bobber `eid` bites now (`bp_fishing`; false for a 1.6.4 bobber).
    fn bobber_biting(world: &World, eid: u64) -> bool {
        matches!(world.entity_map.get(&eid), Some(Entity::Bobber(b)) if b.modern.as_ref().is_some_and(|m| m.biting))
    }

    /// The network id of the entity the bobber `eid` hooks while `bp_rod_pull` is on (-1: none, or the switch is off: nothing is ever sent).
    fn hooked_nid(world: &World, eid: u64) -> i32 {
        if !world.backports.is(mc_backports::Feature::RodPull) && !world.backports.is(mc_backports::Feature::Fishing) {
            return -1;
        }
        match world.entity_map.get(&eid) {
            Some(Entity::Bobber(b)) => b.hooked_entity.and_then(|h| world.entity_map.get(&h)).map_or(-1, |e| e.base().network_id),
            _ => -1,
        }
    }

    fn tracked_mut(&mut self, nid: i32) -> &mut Tracked {
        self.entity_map.entities.get_mut(&nid).and_then(|t| t.as_mut()).expect("a tracked entity")
    }

    /// A probe that writes a data-watcher entry itself (`LivingEntity.setHealth` between ticks: the entry changed, so it is
    /// dirty even if the tick puts the old value back) is replayed by the tests: the entry is marked dirty.
    pub fn probe_mark_synced_dirty(&mut self, nid: i32, id: i32) {
        if let Some(Some(t)) = self.entity_map.entities.get_mut(&nid) {
            t.synced.mark_dirty(id);
        }
    }

    fn player_by_network_id(&self, nid: i32) -> usize {
        self.players.iter().position(|p| p.network_id == nid).expect("a connected player")
    }

    /// `TrackedEntity.sendPacket(packet)`: to the players tracking it.
    fn tracker_send(&mut self, nid: i32, packet: &dyn Packet) {
        let players: Vec<i32> = self.tracked_mut(nid).players.key_list();
        self.send_to_viewers(players, packet);
    }

    /// [`Net::tracker_send`] for an entry that is out of its slot (see [`Net::tracker_tick`]).
    fn tracker_send_t(&mut self, t: &Tracked, packet: &dyn Packet) {
        self.send_to_viewers(t.players.key_list(), packet);
    }

    /// The packet to each of the viewers `players` (network ids), encoded once.
    fn send_to_viewers(&mut self, players: Vec<i32>, packet: &dyn Packet) {
        if players.is_empty() {
            return;
        }
        let tick = self.ticks;
        let mut o = mc_net::Out { buf: std::mem::take(&mut self.send_scratch) };
        o.buf.clear();
        packet.write(&mut o).expect("a server packet encodes");
        let id = packet.id();
        let hash = if self.net_mode { 0 } else { crate::fnv(&o.buf) };
        // (a plugin message goes only to the viewers that registered its channel, as in `Net::send`)
        let channel = if id == 250 { Some(crate::chan_gate::channel_of(&o.buf).unwrap_or_default()) } else { None };
        for p in players {
            // (a viewer that left is still in the set until its body is removed: the packet goes to its closed handler, which
            // still logs it - the departed connection's list)
            if let Some(idx) = self.player_index_of(p) {
                if channel.as_deref().is_some_and(|c| !self.channel_allowed(idx, c)) {
                    continue;
                }
                self.send_encoded(idx, tick, id, &o.buf, hash);
            } else {
                self.send_departed(p, tick, id, &o.buf, hash);
            }
        }
        self.recycle_scratch(o.buf);
    }

    /// A packet to the handler of a player that left (it is still a viewer of the trackers it was in until its body is swept): logged
    /// in the departed connection's list as the original's closed handler does.
    fn send_departed(&mut self, nid: i32, tick: i32, id: u8, bytes: &[u8], hash: i64) {
        let tick = self.log_tick.unwrap_or(tick);
        let net_mode = self.net_mode;
        let keep_up_to = self.keep_bytes_up_to;
        let Some(p) = self.departed.iter_mut().rev().find(|d| d.network_id == nid) else { return };
        if net_mode {
            return;
        }
        let keep = bytes.len() <= keep_up_to;
        p.sent.push(crate::Sent { tick, id, len: bytes.len(), hash, bytes: keep.then(|| bytes.to_vec()) });
    }

    /// `ServerWorldEventListener.playSound`: `PlayerManager.sendPacket(x, y, z, range, ...)` to every player within the
    /// range (16, or 16 x the volume above 1).
    #[allow(clippy::too_many_arguments)]
    fn play_sound(&mut self, world: &World, name: &str, x: f64, y: f64, z: f64, volume: f32, pitch: f32, except: Option<i32>) {
        let range = if volume > 1.0f32 { (16.0f32 * volume) as f64 } else { 16.0 };
        let mut p8 = (pitch * 63.0f32) as i32;
        p8 = p8.clamp(0, 255);
        let pkt = mc_net::packets_gen::SoundEvent { name: js(name), x: (x * 8.0) as i32, y: (y * 8.0) as i32, z: (z * 8.0) as i32, volume, pitch: p8 };
        // a villager sound tagged `vox:<kind>|name` (COMPAT 46): a client below that finds no such sound and plays nothing, so it is sent the plain name
        let plain = mc_core::villager_sound::split(name).1;
        let old = (plain.len() != name.len()).then(|| mc_net::packets_gen::SoundEvent { name: js(plain), ..pkt.clone() });
        let tick = self.ticks;
        for i in 0..self.players.len() {
            if Some(self.players[i].network_id) == except || !self.in_world(world, i) {
                continue;
            }
            let (px, py, pz) = match world.entity_map.get(&self.players[i].eid) {
                Some(Entity::Player(p)) => (p.base.x, p.base.y, p.base.z),
                _ => panic!("a sound while a player is taken out of the world"),
            };
            let (dx, dy, dz) = (x - px, y - py, z - pz);
            if dx * dx + dy * dy + dz * dz < range * range {
                let p = match &old {
                    Some(o) if self.players[i].fb_level < mc_core::villager_sound::TAG_LEVEL => o,
                    _ => &pkt,
                };
                self.send(i, tick, p);
            }
        }
    }

    /// `bp_fishing`: a particle packet (63) to the players of the world within 32 blocks (modern `ServerLevel.sendParticles`).
    #[allow(clippy::too_many_arguments)]
    fn send_particles_near(&mut self, world: &World, name: &str, x: f64, y: f64, z: f64, ox: f32, oy: f32, oz: f32, speed: f32, count: i32) {
        let pkt = mc_net::packets_gen::Particle { r#type: js(name), x: x as f32, y: y as f32, z: z as f32, velocityX: ox, velocityY: oy, velocityZ: oz, velocityScale: speed, count };
        let tick = self.ticks;
        for i in 0..self.players.len() {
            if !self.in_world(world, i) {
                continue;
            }
            let (px, py, pz) = match world.entity_map.get(&self.players[i].eid) {
                Some(Entity::Player(p)) => (p.base.x, p.base.y, p.base.z),
                _ => continue,
            };
            let (dx, dy, dz) = (x - px, y - py, z - pz);
            if dx * dx + dy * dy + dz * dz < 32.0 * 32.0 {
                self.send(i, tick, &pkt);
            }
        }
    }

    /// `ServerPlayerEntity`'s menu listener: `PlayerMenu.updateListeners()` sends each slot whose stack changed.
    pub(crate) fn menu_update_listeners(&mut self, world: &World, idx: usize) {
        let p = match world.entity_map.get(&self.players[idx].eid) {
            Some(Entity::Player(p)) => p.clone(),
            _ => panic!("the menu of a player taken out of the world"),
        };
        self.menu_update_player(&p, idx, true);
    }

    /// [`Net::menu_update_listeners`] with the player's inventory given.
    /// `send` false: `ServerPlayerEntity.useItemCooldown` is set (the tracked stacks follow, nothing is sent).
    pub(crate) fn menu_update_player(&mut self, pl: &mc_core::entity::PlayerEntity, idx: usize, send: bool) {
        let open = pl.open_menu.as_ref();
        let menu = open.unwrap_or(&pl.menu);
        let cur: Vec<Option<&mc_core::item::ItemStack>> = (0..menu.slots()).map(|slot| mc_core::menu::slot_of(&pl.inventory, menu, slot)).collect();
        self.menu_update_slots(idx, &cur, menu.has_result(), open.is_some(), send);
        if send && matches!(menu.kind, mc_core::menu::MenuKind::Enchant(..)) {
            // EnchantingTableMenu.updateListeners: the three costs after the slots, every time
            self.enchant_data(idx, menu.window_costs());
        }
    }

    /// `InventoryMenu.updateListeners()`' slot loop over the given current slot contents.
    pub(crate) fn menu_update_slots(&mut self, idx: usize, cur: &[Option<&mc_core::item::ItemStack>], has_result: bool, open: bool, send: bool) {
        let id = self.players[idx].open_id;
        let tick = self.ticks;
        let open = open.then_some(());
        for (slot, &cur) in cur.iter().enumerate() {
            let tracked = if open.is_some() { &self.players[idx].open_tracked } else { &self.players[idx].menu_tracked };
            let same = match (&tracked[slot], cur) {
                (None, None) => true,
                (Some(a), Some(b)) => {
                    // ItemStack.matches -> equalsAll: size, id, metadata, tag
                    a.size == b.size && a.id == b.id && a.metadata == b.metadata && mc_core::world::World::item_nbt_matches(a.nbt.as_ref(), b.nbt.as_ref())
                }
                _ => false,
            };
            if !same {
                if open.is_some() {
                    self.players[idx].open_tracked[slot] = cur.map(|s| s.copy());
                } else {
                    self.players[idx].menu_tracked[slot] = cur.map(|s| s.copy());
                }
                // onSlotUpdate: not the crafting result
                if (slot != 0 || !has_result) && send {
                    let item = cur.map(net_item);
                    self.send(idx, tick, &mc_net::packets_gen::InventoryMenuSlotContent { menuId: id, slot: slot as i32, item });
                }
            }
        }
    }

    /// `EntityMap.sendPacket(entity, packet)`: to the players tracking it, if it is tracked.
    pub(crate) fn tracker_send_others(&mut self, nid: i32, packet: &dyn Packet) {
        if matches!(self.entity_map.entities.get(&nid), Some(Some(_))) {
            self.tracker_send(nid, packet);
        }
    }

    /// A sleep packet of a bed outside the core band to the trackers of `nid` that negotiated our protocol for this world, as `UseBedV2`.
    fn tracker_send_sleep_v2(&mut self, world: &World, nid: i32, p: &mc_net::packets_gen::PlayerSleep) {
        if !matches!(self.entity_map.entities.get(&nid), Some(Some(_))) {
            return;
        }
        let tick = self.ticks;
        let viewers: Vec<i32> = self.tracked_mut(nid).players.key_list();
        for v in viewers {
            if let Some(idx) = self.players.iter().position(|q| q.network_id == v) {
                if self.v2_to(world, idx) {
                    self.send(idx, tick, &mc_net::proto2::UseBedV2 { id: p.id, action: p.action, x: p.x, y: p.y, z: p.z });
                }
            }
        }
    }

    /// `TrackedEntity.sendPacketToAll(packet)`: and to the entity itself if it is a player (`is_player`); for an entry that is out of its slot
    /// (see [`Net::tracker_tick`]).
    fn tracker_send_all_t(&mut self, t: &Tracked, is_player: bool, nid: i32, packet: &dyn Packet) {
        self.tracker_send_t(t, packet);
        if is_player {
            let tick = self.ticks;
            if let Some(idx) = self.player_index_of(nid) {
                self.send(idx, tick, packet);
            }
        }
    }

    /// `EntityMap.onEntityAdded` / `onEntityRemoved`.
    pub(crate) fn entity_event_impl(&mut self, world: &mut World, ev: EntityEvent) {
        match ev {
            EntityEvent::Added(eid) => self.on_entity_added(world, eid),
            EntityEvent::Removed(eid) => self.on_entity_removed(world, eid),
            EntityEvent::Status { entity, status } => {
                // ServerWorld.doEntityEvent -> EntityMap.sendPacketToAll: the trackers, and a player itself
                let pkt = mc_net::packets_gen::EntityEvent { id: entity, event: status };
                if matches!(self.entity_map.entities.get(&entity), Some(Some(_))) {
                    self.tracker_send(entity, &pkt);
                }
                if let Some(i) = self.players.iter().position(|p| p.network_id == entity) {
                    let tick = self.ticks;
                    self.send(i, tick, &pkt);
                }
            }
            EntityEvent::GameEventTo { player, event } => {
                // (`shooter.networkHandler.sendPacket`: the handler of the player object, wherever that object is now)
                if let Some(conn) = self.conn_for_eid(player) {
                    let tick = self.ticks;
                    self.send_conn(conn, tick, &GameEvent { event, data: 0 });
                }
            }
            EntityEvent::SelfStatus { player, status } => {
                if let Some(i) = self.players.iter().position(|p| p.eid == player) {
                    let tick = self.ticks;
                    let nid = self.players[i].network_id;
                    self.send(i, tick, &mc_net::packets_gen::EntityEvent { id: nid, event: status });
                }
            }
            EntityEvent::PlayerMenuContents { player } => {
                // ServerPlayerEntity.setMenu(playerMenu): the contents of menu 0 as they were, then the cursor
                if let Some(i) = self.players.iter().position(|p| p.eid == player) {
                    let tick = self.ticks;
                    let (items, cursor) = world.menu_snapshots.pop_front().expect("a menu snapshot");
                    let items = items.iter().map(|s| s.as_ref().map(net_item)).collect::<Vec<_>>();
                    self.send(i, tick, &mc_net::packets::InventoryMenuContent { menuId: 0, items: Some(items) });
                    self.send(i, tick, &mc_net::packets_gen::InventoryMenuSlotContent { menuId: -1, slot: -1, item: cursor.as_ref().map(net_item) });
                }
            }
            EntityEvent::SelfEffect { player, effect, amplifier, duration } => {
                if let Some(i) = self.players.iter().position(|p| p.eid == player) {
                    let tick = self.ticks;
                    let nid = self.players[i].network_id;
                    self.send(i, tick, &mc_net::packets_gen::EntityStatusEffect { id: nid, effect, amplifier, duration });
                }
            }
            EntityEvent::SelfEffectRemoved { player, effect } => {
                if let Some(i) = self.players.iter().position(|p| p.eid == player) {
                    let tick = self.ticks;
                    let nid = self.players[i].network_id;
                    self.send(i, tick, &mc_net::packets_gen::EntityRemoveStatusEffect { id: nid, effect });
                }
            }
            EntityEvent::WorldEvent { event, x, y, z, data, except } => self.world_event(world, except, event, x, y, z, data),
            // World.doGlobalEvent: the global WorldEventPacket goes to every player of the server
            EntityEvent::GlobalEvent { event, x, y, z, data } => {
                for i in 0..self.players.len() {
                    self.send_world_event(world, i, mc_net::packets_gen::WorldEvent { event, data, x, y, z, global: true });
                }
            }
            EntityEvent::Particle { name, x, y, z, ox, oy, oz, speed, count } => self.send_particles_near(world, name, x, y, z, ox, oy, oz, speed, count),
            EntityEvent::Scoreboard => {
                let p = world.scoreboard_packets.pop_front().expect("the packet of the scoreboard event");
                let tick = self.ticks;
                for i in 0..self.players.len() {
                    self.send_sb_packet(i, tick, &p);
                }
            }
            EntityEvent::MiningProgress { id, x, y, z, progress } => self.mining_progress(world, id, x, y, z, progress),
            // (D125 work in progress: nothing emits these yet)
            EntityEvent::Message { player, key } => {
                // ServerPlayerEntity.addMessage: ChatMessagePacket(Text.translatable(key))
                if let Some(i) = self.players.iter().position(|p| p.eid == player) {
                    let tick = self.ticks;
                    self.send_chat(i, tick, &ChatMessage { message: js(&crate::chat::translatable(key, None, &[])), system: true });
                }
            }
            EntityEvent::OpenTrader { player, villager } => {
                let idx = self.player_index(player);
                self.open_trader(world, idx, villager);
            }
            EntityEvent::OpenCartMenu { player, cart, hopper } => {
                let idx = self.player_index(player);
                self.open_cart_menu(world, idx, cart, hopper);
            }
            EntityEvent::OpenHorseMenu { player, horse } => {
                let idx = self.player_index(player);
                self.open_horse_menu(world, idx, horse);
            }
            EntityEvent::GhostTeleport { ghost, x, y, z, yaw, pitch } => {
                // `!networkHandler.disconnected`: the connection of the player object that threw it
                let conn = self.conn_for_eid(ghost).expect("the connection of a thrower that was never in the world");
                if let Some(idx) = self.players.iter().position(|p| p.conn == conn) {
                    // `thrower.world == this.world` is false for a thrower that went through a portal after throwing: the same object
                    // (the handler's player), now in another world, so nothing is teleported and no damage is taken. A thrower that is a
                    // dead body of this world has this world still: `ServerPlayerEntity.teleport` -> `networkHandler.teleport` moves
                    // the player the handler serves now (the respawned one, in whatever dimension) to these coordinates with the old
                    // object's angles; the body takes the fall damage, dead.
                    if !world.ghost_went_through_portal(ghost) {
                        let eid = self.players[idx].eid;
                        let dim = self.players[idx].dim;
                        self.with_dimension(world, dim, |w| {
                            match w.entity_map.get_mut(&eid) {
                                Some(Entity::Player(p)) => mc_core::world::World::update_position_and_angles(&mut p.base, &mut p.living, x, y, z, yaw, pitch),
                                _ => panic!("an ender pearl landing for a thrower whose handler's player is not in the world is not ported"),
                            }
                            w.sync_player_pos(eid, (x, y, z));
                        });
                        self.teleport_net(idx, x, y, z, yaw, pitch);
                    }
                }
            }
            EntityEvent::Teleport { player, x, y, z, yaw, pitch } => {
                let idx = self.player_index(player);
                self.teleport_net(idx, x, y, z, yaw, pitch);
            }
            EntityEvent::Sleep { player, x, y, z, px, py, pz, yaw, pitch } => {
                let idx = self.player_index(player);
                let nid = self.players[idx].network_id;
                let pkt = mc_net::packets_gen::PlayerSleep { id: nid, x, y, z, action: 0 };
                // entityMap.sendPacket(player, packet): the trackers; the teleport; the packet to the player itself
                // (WG-D5: a bed outside the core band does not fit the vanilla packet: the player and the trackers on our protocol get `UseBedV2`, the others nothing)
                if (0..256).contains(&y) || world.bounds().is_vanilla() {
                    self.tracker_send_others(nid, &pkt);
                } else {
                    self.tracker_send_sleep_v2(world, nid, &pkt);
                }
                self.teleport_net(idx, px, py, pz, yaw, pitch);
                self.send_sleep(world, idx, pkt);
            }
            EntityEvent::SleepAnnounce { player, sleeping, total } => {
                // announceSleep (ours): the sleeper's name, then the count of the sleepers and the rule of the skip, to everyone
                let name = self.players[self.player_index(player)].name.clone();
                self.broadcast_message(&crate::commands::Tx::lit(format!("{name} is sleeping in a bed.")));
                self.broadcast_message(&crate::commands::Tx::lit(format!(
                    "{sleeping}/{total} players are sleeping. To skip to dawn, all players need to sleep in beds at the same time."
                )));
            }
            EntityEvent::CritAnimation { player, target, action } => {
                // EntityMap.sendPacketToAll(player, ...): the player's trackers and the player
                let pkt = EntityAnimation { id: target, action };
                let idx = self.player_index(player);
                let nid = self.players[idx].network_id;
                if matches!(self.entity_map.entities.get(&nid), Some(Some(_))) {
                    self.tracker_send(nid, &pkt);
                }
                let tick = self.ticks;
                self.send(idx, tick, &pkt);
            }
            EntityEvent::Attach { player, vehicle } => {
                let idx = self.player_index(player);
                let nid = self.players[idx].network_id;
                let tick = self.ticks;
                self.send(idx, tick, &AttachEntity { r#type: 0, id: nid, attachedId: vehicle.unwrap_or(-1) });
            }
            EntityEvent::Leash { entity, holder } => {
                // MobEntity.attachLeash / detachLeash: EntityMap.sendPacket(mob, AttachEntityPacket(1, mob, holder))
                if matches!(self.entity_map.entities.get(&entity), Some(Some(_))) {
                    self.tracker_send(entity, &AttachEntity { r#type: 1, id: entity, attachedId: holder.unwrap_or(-1) });
                }
            }
            EntityEvent::Swing { entity } => {
                // LivingEntity.swingArm: EntityMap.sendPacket(entity, EntityAnimationPacket(entity, 1)): the trackers only
                self.tracker_send_others(entity, &EntityAnimation { id: entity, action: 1 });
            }
            EntityEvent::Animation { entity, action } => {
                let pkt = EntityAnimation { id: entity, action };
                if matches!(self.entity_map.entities.get(&entity), Some(Some(_))) {
                    self.tracker_send(entity, &pkt);
                }
                if let Some(i) = self.players.iter().position(|p| p.network_id == entity) {
                    let tick = self.ticks;
                    self.send(i, tick, &pkt);
                }
            }
            EntityEvent::Stat { player, stat, amount } => {
                // (`player.incrementStat`: the handler of the player object, wherever that object is now; `stats-survival-only` drops a count made
                // outside survival: nothing is sent, the server keeps no count of its own)
                let paused = crate::stats_survival::paused(self.stats_survival_only, world, player, stat, amount);
                if let Some(conn) = self.conn_for_eid(player).filter(|_| !paused) {
                    let tick = self.ticks;
                    self.send_conn(conn, tick, &Stat { statId: stat, value: amount });
                    // (`announce-achievements`: a departed player's achievement is not announced)
                    if let Some(i) = self.players.iter().position(|p| p.conn == conn) {
                        self.announce_achievement(world, i, stat);
                    }
                }
            }
            EntityEvent::DeathMessage { key, player, attacker, item } => {
                let name = self.players.iter().find(|p| p.eid == player).map(|p| world.player_display_name(&p.name)).unwrap_or_default();
                let json = match (attacker, item) {
                    (Some(a), Some(i)) => crate::chat::translatable(key, None, &[&name, a, i]),
                    (Some(a), None) => crate::chat::translatable(key, None, &[&name, a]),
                    (None, _) => crate::chat::translatable(key, None, &[&name]),
                };
                let tick = self.ticks;
                self.broadcast_chat(tick, &ChatMessage { message: js(&json), system: true });
            }
            EntityEvent::PetDeath { owner, key, name, attacker } => {
                // `bp_pet_death`: the pet's death message to its owner, if the owner is online (`TamableAnimal.die`), a player's name in any case
                if let Some(i) = self.players.iter().position(|p| p.name.eq_ignore_ascii_case(owner)) {
                    let json = match attacker {
                        Some(a) => crate::chat::translatable(key, None, &[name, a]),
                        None => crate::chat::translatable(key, None, &[name]),
                    };
                    let tick = self.ticks;
                    self.send_chat(i, tick, &ChatMessage { message: js(&json), system: true });
                }
            }
            EntityEvent::BlockEvent { x, y, z, block, kind, data } => {
                // PlayerManager.sendPacket(x, y, z, 64, ...): to every player within 64
                let tick = self.ticks;
                let pkt = BlockEvent { x, y, z, r#type: kind, data, block };
                for i in 0..self.players.len() {
                    if !self.in_world(world, i) {
                        continue;
                    }
                    if let Some(Entity::Player(p)) = world.entity_map.get(&self.players[i].eid) {
                        let (dx, dy, dz) = (x as f64 - p.base.x, y as f64 - p.base.y, z as f64 - p.base.z);
                        if dx * dx + dy * dy + dz * dz < 64.0 * 64.0 {
                            self.send(i, tick, &pkt);
                        }
                    }
                }
            }
            EntityEvent::DustCross { x, y, z, cross } => {
                // `bp_dust_dots`: to the players that have the cell's chunk
                let tick = self.ticks;
                let pkt = dust_packet(x, y, z, cross);
                for i in 0..self.players.len() {
                    if self.in_world(world, i) && self.chunk_within_view(i, x >> 4, z >> 4) {
                        self.send(i, tick, &pkt);
                    }
                }
            }
            EntityEvent::GlobalEntity { network_id, x, y, z } => {
                // PlayerManager.sendPacket(x, y, z, 512, dimension, AddGlobalEntityPacket(bolt)): the players of the
                // dimension within 512 blocks
                let tick = self.ticks;
                let pkt = mc_net::packets_gen::AddGlobalEntity {
                    id: network_id,
                    x: mc_core::math_helper::floor_d(x * 32.0),
                    y: mc_core::math_helper::floor_d(y * 32.0),
                    z: mc_core::math_helper::floor_d(z * 32.0),
                    r#type: 1,
                };
                for i in 0..self.players.len() {
                    if !self.in_world(world, i) {
                        continue;
                    }
                    if let Some(Entity::Player(p)) = world.entity_map.get(&self.players[i].eid) {
                        let (dx, dy, dz) = (x - p.base.x, y - p.base.y, z - p.base.z);
                        if dx * dx + dy * dy + dz * dz < 512.0 * 512.0 {
                            self.send(i, tick, &pkt);
                        }
                    }
                }
            }
            EntityEvent::RainChanged { begin } => {
                // PlayerManager.sendPacket: every player, in the list's order
                let tick = self.ticks;
                for i in 0..self.players.len() {
                    self.send(i, tick, &GameEvent { event: if begin { 1 } else { 2 }, data: 0 });
                }
            }
            EntityEvent::Equipment { entity, slot, id, size, meta, tag } => {
                let nbt = if tag { world.equipment_tags.pop_front().map(|c| mc_core::nbt::NamedCompound { name: c.name.clone(), compound: c }) } else { None };
                let item = (id >= 0).then_some(NetItem { id, size, metadata: meta, nbt });
                self.tracker_send_others(entity, &EntityEquipment { id: entity, slot, item });
            }
            EntityEvent::Sound { name, x, y, z, volume, pitch, except } => self.play_sound(world, name, x, y, z, volume, pitch, except),
            EntityEvent::Explosion => {
                let mc_core::world::ExplosionRecord { x, y, z, power, blocks, velocities } = world.explosions.pop_front().expect("the explosion of the event");
                // ServerWorld.explode: every player within 64 (squared distance < 4096) gets the packet with its own velocity
                let tick = self.ticks;
                for i in 0..self.players.len() {
                    if !self.in_world(world, i) {
                        continue;
                    }
                    let eid = self.players[i].eid;
                    let Some(Entity::Player(p)) = world.entity_map.get(&eid) else { panic!("an explosion while a player is taken out of the world") };
                    let (dx, dy, dz) = (p.base.x - x, p.base.y - y, p.base.z - z);
                    if dx * dx + dy * dy + dz * dz < 4096.0 {
                        let v = velocities.iter().find(|(id, _)| *id == eid).map(|(_, v)| *v).unwrap_or((0.0, 0.0, 0.0));
                        let pkt = Explosion {
                            x,
                            y,
                            z,
                            power,
                            damagedBlocks: Some(blocks.iter().map(|&(bx, by, bz)| BlockPos { x: bx, y: by, z: bz }).collect()),
                            playerVelocityX: v.0 as f32,
                            playerVelocityY: v.1 as f32,
                            playerVelocityZ: v.2 as f32,
                        };
                        self.send(i, tick, &pkt);
                    }
                }
            }
            EntityEvent::Pickup { item, player, count: _ } => {
                // LivingEntity.sendPickup: the item's trackers see who took it; ServerPlayerEntity: then menu.updateListeners
                if let Some(Entity::PathMob(m)) = world.entity_map.get(&player) {
                    // a mob picking up loot: only the packet
                    let nid = m.base.network_id;
                    self.tracker_send_others(item, &mc_net::packets_gen::EntityPickup { id: item, collectorId: nid });
                    return;
                }
                let nid = match world.entity_map.get(&player) {
                    Some(Entity::Player(p)) => p.base.network_id,
                    _ => self.players.iter().find(|p| p.eid == player).map(|p| p.network_id).expect("the player"),
                };
                self.tracker_send_others(item, &mc_net::packets_gen::EntityPickup { id: item, collectorId: nid });
                let idx = self.player_index(player);
                // the player as it was then (a later pickup of the same tick is not in its inventory yet)
                match world.pickup_snapshots.iter().position(|p| p.base.id == player) {
                    Some(i) => {
                        let snap = world.pickup_snapshots.remove(i);
                        self.menu_update_player(&snap, idx, true);
                        // (the menu's data listeners too: a furnace's or stand's properties as they are now)
                        self.furnace_properties(world, idx, &snap, false);
                        self.brewing_properties(world, idx, &snap, 0);
                    }
                    None => {
                        self.menu_update_listeners(world, idx);
                        if let Some(Entity::Player(p)) = world.entity_map.get(&player) {
                            let p = (**p).clone();
                            self.furnace_properties(world, idx, &p, false);
                            self.brewing_properties(world, idx, &p, 0);
                        }
                    }
                }
            }
        }
    }

    fn on_entity_added(&mut self, world: &mut World, eid: u64) {
        let e = &world.entity_map[&eid];
        let Some((range, interval, sync_velocity)) = track_params(e) else { return };
        let is_player = matches!(e, Entity::Player(_));
        let range = range.min(self.entity_map.view_distance);
        let b = e.base();
        let nid = b.network_id;
        assert!(!self.entity_map.entities.contains_key(&nid), "Entity is already tracked!");
        // the synced data: registered with the defaults, then the state the entity is in
        let mut synced = SyncedData::new();
        for (id, v) in registration(e) {
            synced.register(id, v).unwrap();
        }
        let mut item_version = 0;
        // ItemFrameEntity.registerSyncedData: add(2, 5) (the item, no value yet), register(3, (byte) 0) (the rotation)
        if let Entity::Hanging(h) = e {
            if let mc_core::entity::HangingKind::ItemFrame { item, item_version: v, .. } = &h.kind {
                synced.add(2, 5);
                synced.register(3, SyncedValue::Byte(0)).unwrap();
                if let Some(it) = item {
                    synced.update(2, SyncedValue::Item(Some(net_item(it))), true);
                    synced.mark_dirty(2);
                }
                item_version = *v;
            }
        }
        let tame_version = match e {
            Entity::PathMob(m) => m.living.horse.as_ref().map_or(m.tame.flags_version, |h| h.flags_version),
            _ => 0,
        };
        let beg_version = match e {
            Entity::PathMob(m) => m.tame.begging_version,
            _ => 0,
        };
        let ender_version = match e {
            Entity::PathMob(m) => m.living.ender_angry_version,
            _ => 0,
        };
        let bat_version = match e {
            Entity::Bat(b) => b.roost_version,
            _ => 0,
        };
        let absorb_version = match e {
            Entity::Player(p) => p.living.absorption_version,
            _ => 0,
        };
        let health_version = living_of(e).map_or(0, |l| l.health_version);
        // FireworksEntity.registerSyncedData: add(8, 5) (the item); the constructor updates it when the stack has a tag
        if let Entity::Firework(f) = e {
            synced.add(8, 5);
            if let Some(it) = &f.item {
                synced.update(8, SyncedValue::Item(Some(net_item(it))), true);
                synced.mark_dirty(8);
            }
            item_version = f.item_version;
        }
        if let Entity::Item(it) = e {
            synced.add(10, 5);
            synced.update(10, SyncedValue::Item(Some(net_item(&it.stack))), true);
            synced.mark_dirty(10);
            item_version = it.synced_version;
        }
        if living_of(e).is_some() {
            // LivingEntity(): setHealth(getMaxHealth()) at the default maximum 20, before the kind's constructor sets its own
            // (a size 1 slime's health 1 is the registered value again, but the entry went dirty on the way)
            synced.update(6, SyncedValue::Float(20.0), false);
        }
        for (id, v) in current(e) {
            synced.update(id, v, false);
        }
        let mut tracked_attrs = Vec::new();
        if let Some(l) = living_of(e) {
            tracked_attrs = if is_player { vec![("generic.movementSpeed", 0.1f32 as f64)] } else { self.initial_tracked(nid, l) };
        }
        // a player arriving from another dimension is the same entity: its synced data and attribute changes are
        // whatever its last tracker pass left (a new TrackedEntity does not reset them)
        // (only the player takes it: an entity added in the destination before the player - one its chunk load queued - registers
        // its own, and the carried data waits for the player)
        if is_player {
            if let Some((s, a)) = self.carried_tracking.take() {
                synced = s;
                tracked_attrs = a;
            }
        }
        let t = Tracked {
            eid,
            network_id: nid,
            range,
            interval,
            sync_velocity,
            last_x: floor_d(b.x * 32.0),
            last_y: floor_d(b.y * 32.0),
            last_z: floor_d(b.z * 32.0),
            last_yaw: floor_f(b.yaw * 256.0f32 / 360.0f32),
            last_pitch: floor_f(pitch_of(e) * 256.0f32 / 360.0f32),
            last_head_yaw: floor_f(head_yaw_of(e) * 256.0f32 / 360.0f32),
            vx: 0.0,
            vy: 0.0,
            vz: 0.0,
            ticks: 0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            initialized: false,
            ticks_without_vehicle: 0,
            hook_nid: -1,
            bite_sent: false,
            vehicle: None,
            riding: false,
            moved: false,
            players: JavaHashMap::new(),
            synced,
            item_version,
            tame_version,
            beg_version,
            ender_version,
            bat_version,
            absorb_version,
            health_version,
            tracked_attrs,
        };
        self.entity_map.entities.insert(nid, Some(t));
        // startTracking: updatePlayers(world.players)
        let players: Vec<i32> = self.players.iter().filter(|p| world.player_ids.contains(&p.eid)).map(|p| p.network_id).filter(|&p| p != 0).collect();
        if is_player {
            // onEntityAdded(player): every other tracked entity is offered to the new player
            // (done below, after this entity itself is tracked)
        }
        for p in &players {
            self.tracker_update_player(world, nid, *p);
        }
        if is_player {
            let me = nid;
            let others: Vec<i32> = self.entity_map.entities.key_list().into_iter().filter(|&k| k != me).collect();
            for k in others {
                self.tracker_update_player(world, k, me);
            }
        }
    }

    pub(crate) fn on_entity_removed(&mut self, world: &mut World, eid: u64) {
        let Some(e) = world.removed_entities.get(&eid).or_else(|| world.entity_map.get(&eid)) else { return };
        let nid = e.base().network_id;
        let is_player = matches!(e, Entity::Player(_));
        // (RAGDOLL V2: the viewers are told the entity is gone; the owner is told the body ended)
        if !self.ragdolls.is_empty() {
            self.ragdoll_forget(nid);
            world.ragdoll_hold.remove(&eid);
        }
        if is_player {
            for k in self.entity_map.entities.key_list() {
                self.tracker_remove_player(k, nid);
            }
        }
        if let Some(Some(t)) = self.entity_map.entities.remove(&nid) {
            if self.carry_tracking {
                self.carry_tracking = false;
                self.carried_tracking = Some((t.synced.clone(), t.tracked_attrs.clone()));
            }
            // onRemoved: every player tracking it is told
            for p in t.players.key_list() {
                // (a viewer that left in the same tick has no connection any more: vanilla's packet goes to its closed handler)
                if let Some(idx) = self.players.iter().position(|q| q.network_id == p) {
                    self.players[idx].removed_entities.push(nid);
                }
            }
        }
    }

    /// `TrackedEntity.removePlayer(player)`.
    fn tracker_remove_player(&mut self, nid: i32, player: i32) {
        let t = self.tracked_mut(nid);
        if t.players.contains_key(&player) {
            t.players.remove(&player);
            // (a player that left: its list is never sent)
            if let Some(idx) = self.players.iter().position(|p| p.network_id == player) {
                self.players[idx].removed_entities.push(nid);
            }
        }
    }

    /// `TrackedEntity.isInViewOfPlayer`.
    fn in_view_of_player(&self, world: &World, nid: i32, player: i32) -> bool {
        let t = self.entity_map.entities.get(&nid).and_then(|t| t.as_ref()).unwrap();
        let b = world.entity_map[&t.eid].base();
        let idx = self.player_by_network_id(player);
        self.chunk_within_view(idx, b.chunk_x, b.chunk_z)
    }

    /// `TrackedEntity.updatePlayer(player)`.
    pub(crate) fn tracker_update_player(&mut self, world: &mut World, nid: i32, player: i32) {
        if nid == player {
            return;
        }
        // (a viewer that left - a dead player's body still in the world and moving, found by the PT1 soak - has a closed handler: the
        // original's `updatePlayer` on it changes nothing anybody sees)
        let Some(pidx) = self.player_index_of(player) else { return };
        let (range, lx, lz, eid) = {
            let t = self.tracked_mut(nid);
            (t.range, t.last_x, t.last_z, t.eid)
        };
        // SPECTATOR (extension `spectator-mode`): a spectator is never sent to a player who is not one (no spawn packet, no movement, no
        // name tag); a viewer who was told about it before it switched is made to forget it
        if self.spectator_mode && Self::hidden_from(world, eid, self.players[pidx].eid) {
            if self.tracked_mut(nid).players.contains_key(&player) {
                self.tracked_mut(nid).players.remove(&player);
                self.players[pidx].removed_entities.push(nid);
            }
            return;
        }
        let (px, pz) = match &world.entity_map[&self.players[pidx].eid] {
            Entity::Player(p) => (p.base.x, p.base.z),
            _ => unreachable!(),
        };
        let dx = px - (lx / 32) as f64;
        let dz = pz - (lz / 32) as f64;
        let r = range as f64;
        let tick = self.ticks;
        if dx >= -r && dx <= r && dz >= -r && dz <= r {
            let has = self.tracked_mut(nid).players.contains_key(&player);
            let teleporting = world.entity_map[&eid].base().teleporting;
            if !has && (self.in_view_of_player(world, nid, player) || teleporting) {
                self.tracked_mut(nid).players.insert(player, ());
                // the entity's watcher is live: what its ticks since the last tracker pass changed (the air of a squid out
                // of the water) is in the packets (and still dirty for the next pass)
                for (id, v) in current(&world.entity_map[&eid]) {
                    self.tracked_mut(nid).synced.update(id, v, false);
                }
                // (an item's or a rocket's entry is the entity's own stack object: it shows the stack as it is now, grown by a
                // merge or not, whatever the last pass saw)
                match &world.entity_map[&eid] {
                    Entity::Item(it) => self.tracked_mut(nid).synced.set_silent(10, SyncedValue::Item(Some(net_item(&it.stack)))),
                    Entity::Firework(f) => {
                        if let Some(it) = &f.item {
                            self.tracked_mut(nid).synced.set_silent(8, SyncedValue::Item(Some(net_item(it))));
                        }
                    }
                    _ => {}
                }
                let e = &world.entity_map[&eid];
                let pkt = self.create_add_packet(world, nid, e);
                self.send(pidx, tick, pkt.as_ref());
                let e = &world.entity_map[&eid];
                if !self.tracked_mut(nid).synced.is_empty() {
                    let all = self.tracked_mut(nid).synced.get_all();
                    self.send(pidx, tick, &EntityData { id: nid, dataEntries: all });
                }
                if let Some(l) = living_of(e) {
                    let attrs = self.trackable_all(nid, l);
                    if !attrs.is_empty() {
                        let entries = attrs
                            .iter()
                            .map(|(n, base)| AttrEntry { id: js(n), baseValue: *base, modifiers: attr_modifiers(n, l, e) })
                            .collect();
                        self.send(pidx, tick, &EntityAttributes { id: nid, entries });
                    }
                }
                let (vx, vy, vz) = {
                    let b = e.base();
                    (b.velocity_x, b.velocity_y, b.velocity_z)
                };
                let sync_velocity = {
                    let t = self.tracked_mut(nid);
                    t.vx = vx;
                    t.vy = vy;
                    t.vz = vz;
                    t.sync_velocity
                };
                if sync_velocity && !is_living(e) {
                    self.send(pidx, tick, &velocity_packet(nid, vx, vy, vz));
                }
                // a rider is attached to its vehicle for the new viewer
                if let Some(v) = world.entity_map[&eid].base().vehicle {
                    let vn = Self::vehicle_network_id(world, v);
                    self.send(pidx, tick, &AttachEntity { r#type: 0, id: nid, attachedId: vn });
                }
                // a leashed mob is tied to its holder for the new viewer
                if let Some(l) = living_of(&world.entity_map[&eid]) {
                    if l.leash_holder.is_some() {
                        self.send(pidx, tick, &AttachEntity { r#type: 1, id: nid, attachedId: l.leash_holder_nid });
                    }
                }
                // (`bp_leads`: so is a led boat)
                if let Entity::Boat(bt) = &world.entity_map[&eid] {
                    if bt.leash_holder.is_some() {
                        self.send(pidx, tick, &AttachEntity { r#type: 1, id: nid, attachedId: bt.leash_holder_nid });
                    }
                }
                // the equipment of a living entity (players: the held item and the armour; mobs: what they hold and wear)
                let eq: Vec<(usize, NetItem)> = match &world.entity_map[&eid] {
                    Entity::Player(pl) => (0..5).filter_map(|i| pl.equipment(i).map(|s| (i, net_item(s)))).collect(),
                    other => living_of(other).map_or(Vec::new(), |l| (0..5).filter_map(|i| l.equipment[i].as_ref().map(|s| (i, net_item(s)))).collect()),
                };
                for (i, item) in eq {
                    self.send(pidx, tick, &EntityEquipment { id: nid, slot: i as i32, item: Some(item) });
                }
                // a bobber that hooks something (bp_rod_pull): the new tracker is told what it hooks
                if let Entity::Bobber(_) = e {
                    let hooked = Self::hooked_nid(world, eid);
                    if hooked >= 0 {
                        self.send(pidx, tick, &hook_packet(nid, hooked));
                    }
                    if Self::bobber_biting(world, eid) {
                        self.send(pidx, tick, &bite_packet(nid, true));
                    }
                }
                // RAGDOLL V2: a viewer that starts tracking a ragdoll sees it (only a client that listed `MCRS|Ragdoll` is sent it)
                if !self.ragdolls.is_empty() {
                    self.ragdoll_state_to(pidx, nid);
                }
                if let Entity::Player(pl) = &world.entity_map[&eid] {
                    if pl.living.sleeping {
                        let (fx, fy, fz) = (mc_core::math_helper::floor_d(pl.base.x), mc_core::math_helper::floor_d(pl.base.y), mc_core::math_helper::floor_d(pl.base.z));
                        self.send_sleep(world, pidx, mc_net::packets_gen::PlayerSleep { id: nid, x: fx, y: fy, z: fz, action: 0 });
                    }
                }
                // the living entity's status effects (packet 41 each, in the map's order)
                if let Some(l) = living_of(&world.entity_map[&eid]) {
                    let fx: Vec<_> = l.effects.values().map(effect_packet_of(nid)).collect();
                    for pkt in fx {
                        self.send(pidx, tick, &pkt);
                    }
                }
            }
        } else if self.tracked_mut(nid).players.contains_key(&player) {
            self.tracked_mut(nid).players.remove(&player);
            self.players[pidx].removed_entities.push(nid);
        }
    }

    /// The extension `fix-traveller-position` (`Net::fix_traveller_position`; not vanilla): a player the `PortalForcer` has just placed in the
    /// dimension it changed to. Vanilla sends the watchers its spawn packet at the position it had before the forcer moved it, and the
    /// tracker's first tick (`ticks == 0`) sends no position packet, so they see it misplaced until its forced teleport, about 400
    /// evaluations later. Here every watcher that has the spawn packet gets an absolute EntityTeleport at the placed position, and the
    /// tracker's last position becomes that one, so the relative moves that follow start from it. Off: nothing.
    pub(crate) fn tracker_sync_placed_player(&mut self, world: &World, nid: i32) {
        if !self.fix_traveller_position {
            return;
        }
        let Some(eid) = self.entity_map.entities.get(&nid).and_then(|t| t.as_ref()).map(|t| t.eid) else { return };
        let e = &world.entity_map[&eid];
        let b = e.base();
        let size = size_of(b.width);
        let (x, y, z) = (round_coordinate(size, b.x), floor_d(b.y * 32.0), round_coordinate(size, b.z));
        let yaw = floor_f(b.yaw * 256.0f32 / 360.0f32);
        let pitch = floor_f(pitch_of(e) * 256.0f32 / 360.0f32);
        let t = self.tracked_mut(nid);
        t.last_x = x;
        t.last_y = y;
        t.last_z = z;
        t.last_yaw = yaw;
        t.last_pitch = pitch;
        t.ticks_without_vehicle = 0;
        self.tracker_send(nid, &EntityTeleport { id: nid, x, y, z, yaw: yaw as i8, pitch: pitch as i8 });
    }

    /// SPECTATOR: whether the entity `tracked` is a spectator and `viewer` is not (the viewer is not told about it).
    fn hidden_from(world: &World, tracked: u64, viewer: u64) -> bool {
        matches!(world.entity_map.get(&tracked), Some(Entity::Player(t)) if t.is_spectator())
            && !matches!(world.entity_map.get(&viewer), Some(Entity::Player(v)) if v.is_spectator())
    }

    /// SPECTATOR: a player's game mode changed, so who sees whom may have: every tracked player is offered to every player of the world
    /// again (`tracker_update_player` adds the ones now visible and removes the ones now hidden).
    pub(crate) fn tracker_refresh_spectators(&mut self, world: &mut World) {
        let tracked: Vec<i32> = self
            .entity_map
            .entities
            .key_list()
            .into_iter()
            .filter(|&k| {
                let eid = self.tracked_mut(k).eid;
                matches!(world.entity_map.get(&eid), Some(Entity::Player(_)))
            })
            .collect();
        let viewers: Vec<i32> = self.players.iter().filter(|p| world.player_ids.contains(&p.eid)).map(|p| p.network_id).collect();
        for nid in tracked {
            for &v in &viewers {
                self.tracker_update_player(world, nid, v);
            }
        }
    }

    /// `TrackedEntity.updatePlayers(players)`.
    fn tracker_update_players(&mut self, world: &mut World, nid: i32) {
        let players: Vec<i32> = self.players.iter().filter(|p| world.player_ids.contains(&p.eid)).map(|p| p.network_id).collect();
        for p in players {
            self.tracker_update_player(world, nid, p);
        }
    }

    /// `TrackedEntity.createAddEntityPacket()`.
    pub(crate) fn create_add_packet(&mut self, _world: &World, nid: i32, e: &Entity) -> Box<dyn Packet> {
        let b = e.base();
        let add = |type_: i32, data: i32| -> AddEntity {
            let mut p = AddEntity {
                id: b.network_id,
                x: floor_d(b.x * 32.0),
                y: floor_d(b.y * 32.0),
                z: floor_d(b.z * 32.0),
                pitch: floor_f(pitch_of(e) * 256.0f32 / 360.0f32),
                yaw: floor_f(b.yaw * 256.0f32 / 360.0f32),
                type_,
                data,
                velocityX: 0,
                velocityY: 0,
                velocityZ: 0,
            };
            if data > 0 {
                p.velocityX = dv(b.velocity_x);
                p.velocityY = dv(b.velocity_y);
                p.velocityZ = dv(b.velocity_z);
            }
            p
        };
        match e {
            Entity::Item(_) => Box::new(add(2, 1)),
            Entity::Player(p) => {
                Box::new(AddPlayer {
                    id: b.network_id,
                    name: js(&p.name),
                    x: floor_d(b.x * 32.0),
                    y: floor_d(b.y * 32.0),
                    z: floor_d(b.z * 32.0),
                    yaw: (b.yaw * 256.0f32 / 360.0f32) as i32 as i8,
                    pitch: (p.living.pitch * 256.0f32 / 360.0f32) as i32 as i8,
                    itemInHand: p.equipment(0).map_or(0, |s| s.id),
                    syncedData: Some(self.tracked_mut(nid).synced.clone()),
                    dataEntries: None,
                })
            }
            Entity::FallingBlock(f) => Box::new(add(70, f.block | f.metadata << 16)),
            Entity::Minecart(m) => Box::new(add(10, m.variant)),
            Entity::Boat(_) => Box::new(add(1, 0)),
            Entity::Hanging(h) => match &h.kind {
                mc_core::entity::HangingKind::Painting { motive } => Box::new(AddPainting {
                    id: b.network_id,
                    x: h.block_x,
                    y: h.block_y,
                    z: h.block_z,
                    facing: h.dir,
                    motive: js(mc_core::entity::MOTIVES[motive.expect("a motive")].0),
                }),
                mc_core::entity::HangingKind::CustomPainting { art } => {
                    // CUSTOM-ART: the art channel's own spawn message (the picture is named by its hash; the client downloads it on demand)
                    let msg = mc_net::art_channel::ToClient::AddCustomPainting(mc_net::art_channel::AddPainting {
                        id: b.network_id,
                        x: h.block_x,
                        y: h.block_y,
                        z: h.block_z,
                        facing: h.dir.clamp(0, 3) as u8,
                        w: art.w as u8,
                        h: art.h as u8,
                        clear: art.clear,
                        hash: mc_net::art_channel::unhex(&art.hash).unwrap_or([0; 32]),
                    });
                    let data = msg.encode().expect("a custom painting message encodes");
                    Box::new(CustomPayload { channel: js(mc_net::art_channel::CHANNEL), size: data.len() as i32, data: Some(data) })
                }
                mc_core::entity::HangingKind::LeashKnot => {
                    let mut p = add(77, 0);
                    p.x = h.block_x.wrapping_mul(32);
                    p.y = h.block_y.wrapping_mul(32);
                    p.z = h.block_z.wrapping_mul(32);
                    Box::new(p)
                }
                mc_core::entity::HangingKind::ItemFrame { .. } => {
                    let mut p = add(71, h.dir);
                    p.x = h.block_x.wrapping_mul(32);
                    p.y = h.block_y.wrapping_mul(32);
                    p.z = h.block_z.wrapping_mul(32);
                    Box::new(p)
                }
            },
            Entity::PrimedTnt(_) => Box::new(add(50, 0)),
            Entity::Firework(_) => Box::new(add(76, 0)),
            Entity::Arrow(a) => {
                // the arrow names its shooter (itself when dispensed)
                Box::new(add(60, if a.shooter.is_some() { a.shooter_network_id } else { b.network_id }))
            }
            Entity::PathMob(_) | Entity::Bat(_) => {
                let size = size_of(b.width);
                let (lx, ly, lz) = (round_coordinate(size, b.x), floor_d(b.y * 32.0), round_coordinate(size, b.z));
                let l = match e {
                    Entity::PathMob(c) => &c.living,
                    Entity::Bat(bat) => &bat.living,
                    _ => unreachable!(),
                };
                // createAddEntityPacket remembers the head yaw it sends
                self.tracked_mut(nid).last_head_yaw = floor_f(l.head_yaw * 256.0f32 / 360.0f32);
                Box::new(AddMob {
                    id: b.network_id,
                    type_: mob_type_id(e),
                    x: lx,
                    y: ly,
                    z: lz,
                    velocityX: dv(b.velocity_x),
                    velocityY: dv(b.velocity_y),
                    velocityZ: dv(b.velocity_z),
                    yaw: (b.yaw * 256.0f32 / 360.0f32) as i32 as i8,
                    pitch: (l.pitch * 256.0f32 / 360.0f32) as i32 as i8,
                    headYaw: (l.head_yaw * 256.0f32 / 360.0f32) as i32 as i8,
                    syncedData: Some(self.tracked_mut(nid).synced.clone()),
                    dataEntries: None,
                })
            }
            // TrackedEntity.createAddEntityPacket: a ProjectileEntity names its shooter (0 without), carries its acceleration * 8000
            Entity::Fireball(f) => {
                let mut p = add(if f.small { 64 } else if f.wither { 66 } else { 63 }, if f.shooter.is_some() { f.shooter_network_id } else { 0 });
                p.velocityX = (f.accel.0 * 8000.0) as i32;
                p.velocityY = (f.accel.1 * 8000.0) as i32;
                p.velocityZ = (f.accel.2 * 8000.0) as i32;
                Box::new(p)
            }
            Entity::EnderEye(_) => Box::new(add(72, 0)),
            // the bobber names its thrower (a player: a positive id, so the velocity goes along)
            Entity::Bobber(t) => Box::new(add(90, t.thrower_network_id)),
            Entity::Crystal(_) => Box::new(add(51, 0)),
            Entity::XpOrb(o) => Box::new(AddExperienceOrb { id: b.network_id, x: floor_d(b.x * 32.0), y: floor_d(b.y * 32.0), z: floor_d(b.z * 32.0), xp: o.xp }),
            // EntityMap / TrackedEntity: an AddEntityPacket of the throwable's type with no data (no velocity)
            Entity::Thrown(t) => {
                use mc_core::entity::ThrownKind;
                let type_ = match t.kind {
                    ThrownKind::Snowball => 61,
                    ThrownKind::Egg => 62,
                    ThrownKind::EnderPearl => 65,
                    ThrownKind::Potion => 73,
                    ThrownKind::XpBottle => 75,
                };
                // a PotionEntity names its potion as the packet's data (non-zero: the velocity goes along)
                Box::new(add(type_, if t.kind == ThrownKind::Potion { t.potion } else { 0 }))
            }
        }
    }

    /// `EntityMap.addPlayer(player, chunk)`: the tracked entities standing in the chunk are offered to the player.
    pub(crate) fn entity_map_add_player(&mut self, world: &mut World, player_nid: i32, cx: i32, cz: i32) {
        for k in self.entity_map.entities.key_list() {
            if k == player_nid {
                continue;
            }
            let eid = self.tracked_mut(k).eid;
            let b = world.entity_map[&eid].base();
            if b.chunk_x == cx && b.chunk_z == cz {
                self.tracker_update_player(world, k, player_nid);
            }
        }
    }

    /// `EntityMap.tick()`.
    pub(crate) fn entity_map_tick(&mut self, world: &mut World) {
        let keys = self.entity_map.entities.key_list();
        let mut moved_players = Vec::new();
        for nid in keys {
            if self.tracker_tick(world, nid) {
                moved_players.push(nid);
            }
        }
        for p in moved_players {
            self.tracker_update_moved_player(world, p);
        }
        // (`entity-net-smooth`: this tick's exact positions follow its position packets)
        self.prec_flush();
        self.ench_quote_flush();
    }

    /// The pass of a player that moved (`EntityMap.tick()`): `tracker_update_player(k, p)` for every tracked entity `k` but `p`, in table order.
    ///
    /// One walk of the table with the player's index and position read once: an entity whose range test and viewer entry agree (in range and
    /// tracked, or out of range and not tracked: nearly all of them) changes nothing in `tracker_update_player` and is passed over here without
    /// a table lookup; the others (add or remove the viewer) go through `tracker_update_player` itself, in the same order. The entities do
    /// not look at each other in that call (it changes the viewer entry, the packets and the entity's own entry only), so the decisions
    /// read before the first of those calls are the ones it would have made.
    pub(crate) fn tracker_update_moved_player(&mut self, world: &mut World, p: i32) {
        // (spectator mode: the hidden test reads the world per entity; the walk below does not cover it)
        let pos = match self.player_index_of(p) {
            Some(pidx) if !self.spectator_mode => match world.entity_map.get(&self.players[pidx].eid) {
                Some(Entity::Player(q)) => Some((q.base.x, q.base.z)),
                _ => None,
            },
            Some(_) => None,
            // (a viewer that left: `tracker_update_player` changes nothing)
            None => return,
        };
        let Some((px, pz)) = pos else {
            for k in self.entity_map.entities.key_list() {
                if k != p {
                    self.tracker_update_player(world, k, p);
                }
            }
            return;
        };
        let mut todo: Vec<i32> = Vec::new();
        for (&k, slot) in self.entity_map.entities.iter() {
            if k == p {
                continue;
            }
            let t = slot.as_ref().expect("a tracked entity");
            let dx = px - (t.last_x / 32) as f64;
            let dz = pz - (t.last_z / 32) as f64;
            let r = t.range as f64;
            let in_range = dx >= -r && dx <= r && dz >= -r && dz <= r;
            if in_range != t.players.contains_key(&p) {
                todo.push(k);
            }
        }
        for k in todo {
            self.tracker_update_player(world, k, p);
        }
    }

    /// The entry of `nid` out of its slot (the slot stays, empty, so the table's structure and order do not change); see
    /// [`Net::put_tracked`].
    ///
    /// While `tracker_tick` runs, `entity_map.entities[nid]` is `None`: `tracked_mut(nid)` and any `.get(&nid).and_then(as_ref)` find nothing (or panic) for
    /// the entity being ticked. Code reached from the tick (the `MCRS|Prec` noting is the first) gets what it needs from the taken entry as a parameter.
    fn take_tracked(&mut self, nid: i32) -> Tracked {
        self.entity_map.entities.get_mut(&nid).and_then(|s| s.take()).expect("a tracked entity")
    }

    fn put_tracked(&mut self, nid: i32, t: Tracked) {
        *self.entity_map.entities.get_mut(&nid).expect("the slot of a taken entry") = Some(t);
    }

    /// `TrackedEntity.tick(players)`: whether the entity is a player that moved (its tracker pass over the others follows).
    ///
    /// The entry is taken out of its slot for the tick (one table lookup in, one out; it was about twenty) and the entity is read
    /// once into locals; it goes back before the two calls that look it up by id (`tracker_update_players`).
    fn tracker_tick(&mut self, world: &mut World, nid: i32) -> bool {
        let mut t = self.take_tracked(nid);
        let eid = t.eid;
        // the buffer of `current` is the map's, taken out while this tick uses it (no early return below)
        let mut cur = std::mem::take(&mut self.entity_map.current_buf);
        // the entity's synced data follows its state (see `current`); a flag that changed and changed back since the last
        // look was an `update` each time: the entry is dirty
        let (flag_history, sneak_changed, touched) = {
            let e = world.entity_map.get_mut(&eid).expect("the tracked entity");
            let b = e.base_mut();
            let flag_history = std::mem::take(&mut b.fire_flag_history);
            let sneak_changed = !std::mem::take(&mut b.sneak_history).is_empty();
            // a boat's or minecart's swing / damage entries (17 to 19) that were updated since the last look
            let touched = match e {
                Entity::Boat(m) => std::mem::take(&mut m.synced_touched),
                Entity::Minecart(m) => std::mem::take(&mut m.synced_touched),
                _ => 0,
            };
            (flag_history, sneak_changed, touched)
        };
        // the fields of the entity this tick reads (nothing below writes them but `velocity_dirty` and `damaged`, at the end)
        let v = {
            let e = &world.entity_map[&eid];
            if !flag_history.is_empty() {
                let b = e.base();
                let rest = (b.sneaking as i8) << 1 | (b.sprinting as i8) << 3 | (b.using_item as i8) << 4;
                for burning in flag_history {
                    t.synced.update(0, SyncedValue::Byte(burning as i8 | rest), false);
                }
            }
            current_into(e, &mut cur);
            for (id, v) in cur.drain(..) {
                if id == mc_core::vox_ext::view::META_INDEX as i32 && !t.synced.has(id) {
                    // VOX: a villager that got its overhaul state after it was registered (a freshly converted one)
                    t.synced.add(id, 2);
                }
                if id == mc_core::vox_ext::view::META_ACTIVITY as i32 && !t.synced.has(id) {
                    t.synced.add(id, 0);
                }
                if id == mc_core::vox_ext::view::META_LOOK as i32 && !t.synced.has(id) {
                    t.synced.add(id, 0);
                }
                if id == mc_core::vox_ext::view::META_INTENT as i32 && !t.synced.has(id) {
                    t.synced.add(id, 0);
                }
                if id == mc_core::vox_ext::view::META_HOOK as i32 && !t.synced.has(id) {
                    // (an int: type 2, as metadata index 17)
                    t.synced.add(id, 2);
                }
                t.synced.update(id, v, false);
            }
            if sneak_changed {
                // sneaking was set and cleared since the last look: every change was an update, the entry is dirty
                t.synced.mark_dirty(0);
            }
            for (bit, id) in [(1u8, 17), (2, 18), (4, 19)] {
                if touched & bit != 0 {
                    t.synced.mark_dirty(id);
                }
            }
            if let Entity::PathMob(m) = e {
                // the flags byte went through changes since: it is dirty even when it is back at the value it had
                // (a horse's flags, entry 16 as well: `HorseState::flags_version`)
                let flags_version = m.living.horse.as_ref().map_or(m.tame.flags_version, |h| h.flags_version);
                if flags_version != t.tame_version {
                    t.tame_version = flags_version;
                    t.synced.mark_dirty(16);
                }
                // WolfEntity.setBegging: begging stopped and started again since the last look (the goal's timer ran out and it restarted)
                if m.tame.begging_version != t.beg_version {
                    t.beg_version = m.tame.begging_version;
                    t.synced.mark_dirty(19);
                }
                // EndermanEntity.setAngry: angry and calm again since the last look (a drowning hit, then the water)
                if m.living.ender_angry_version != t.ender_version {
                    t.ender_version = m.living.ender_angry_version;
                    t.synced.mark_dirty(18);
                }
            }
            if let Some(l) = living_of(e) {
                // setHealth: changed and changed back since the last look (a burn and a regeneration in one tick): the entry is dirty
                if l.health_version != t.health_version {
                    t.health_version = l.health_version;
                    t.synced.mark_dirty(6);
                }
            }
            if let Entity::Player(p) = e {
                // setAbsorptionAmount: changed and changed back since the last look (an effect added again): the entry is dirty
                if p.living.absorption_version != t.absorb_version {
                    t.absorb_version = p.living.absorption_version;
                    t.synced.mark_dirty(17);
                }
            }
            if let Entity::Bat(b) = e {
                // BatEntity.setRoosting: roosting and woken again since the last look (a fire touched while moving)
                if b.roost_version != t.bat_version {
                    t.bat_version = b.roost_version;
                    t.synced.mark_dirty(16);
                }
            }
            if let Entity::Hanging(h) = e {
                // ItemFrameEntity.setDisplayItem: update(2, copy) and markDirty(2), each time
                if let mc_core::entity::HangingKind::ItemFrame { item: Some(it), item_version, .. } = &h.kind {
                    if *item_version != t.item_version {
                        t.item_version = *item_version;
                        t.synced.update(2, SyncedValue::Item(Some(net_item(it))), true);
                        t.synced.mark_dirty(2);
                    }
                }
            }
            if let Entity::Firework(f) = e {
                // the entry is the rocket's stack, shared with whoever made it: it shows the stack as it is now
                if let Some(it) = &f.item {
                    t.synced.set_silent(8, SyncedValue::Item(Some(net_item(it))));
                }
            }
            if let Entity::Item(it) = e {
                // the entry is the item's own stack: it shows the stack as it is now
                t.synced.set_silent(10, SyncedValue::Item(Some(net_item(&it.stack))));
                if it.synced_version != t.item_version {
                    t.item_version = it.synced_version;
                    t.synced.mark_dirty(10);
                }
            }
            let b = e.base();
            TickView {
                x: b.x,
                y: b.y,
                z: b.z,
                yaw: b.yaw,
                width: b.width,
                vehicle: b.vehicle,
                vx: b.velocity_x,
                vy: b.velocity_y,
                vz: b.velocity_z,
                velocity_dirty: b.velocity_dirty,
                damaged: b.damaged,
                pitch: pitch_of(e),
                head: head_yaw_of(e),
                is_arrow: matches!(e, Entity::Arrow(_)),
                is_frame: matches!(e, Entity::Hanging(h) if matches!(h.kind, mc_core::entity::HangingKind::ItemFrame { .. })),
                is_bobber: matches!(e, Entity::Bobber(_)),
                is_player: matches!(e, Entity::Player(_)),
                is_living: is_living(e),
            }
        };
        self.entity_map.current_buf = cur;
        let size = size_of(v.width);
        t.moved = false;
        let far = {
            let (dx, dy, dz) = (v.x - t.x, v.y - t.y, v.z - t.z);
            !t.initialized || dx * dx + dy * dy + dz * dz > 16.0
        };
        if far {
            t.x = v.x;
            t.y = v.y;
            t.z = v.z;
            t.initialized = true;
            t.moved = true;
            // (it looks the entry up by id)
            self.put_tracked(nid, t);
            self.tracker_update_players(world, nid);
            t = self.take_tracked(nid);
        }
        let (ticks, interval) = (t.ticks, t.interval);
        let vehicle_nid = v.vehicle.map(|veh| Self::vehicle_network_id(world, veh));
        if t.vehicle != vehicle_nid || vehicle_nid.is_some() && ticks % 60 == 0 {
            t.vehicle = vehicle_nid;
            self.tracker_send_t(&t, &AttachEntity { r#type: 0, id: nid, attachedId: vehicle_nid.unwrap_or(-1) });
        }
        // (a debug trace; the variable is read once per process: reading it per entity per tick was ~2 % of a busy tick)
        static TRACK: std::sync::OnceLock<Option<i32>> = std::sync::OnceLock::new();
        if *TRACK.get_or_init(|| std::env::var("MCS_TRACK").ok().and_then(|v| v.parse::<i32>().ok())) == Some(nid) {
            let st = self.ticks;
            crate::slog!(
                "tracker tick {}: nid {nid} ticks {} v=({}, {}, {}) tracked v=({}, {}, {}) y={} players={:?}",
                st, ticks, v.vx, v.vy, v.vz, t.vx, t.vy, t.vz, v.y, t.players.key_list()
            );
        }
        let dirty = t.synced.is_dirty();
        // an item frame every 10th tick: only the map update (maps are not ported) and the data
        let frame_tick = ticks % 10 == 0 && v.is_frame;
        if frame_tick {
            // ItemFrameEntity holding a map: every player of the world is a holder and gets the map's update packet
            // (`TrackedEntity.tick`: `this.world.players`, the frame's own world; players of other dimensions are no holders)
            let eids: Vec<u64> = world.player_ids.iter().copied().filter(|e| matches!(world.entity_map.get(e), Some(Entity::Player(_)))).collect();
            for (pid, id, data) in world.map_frame_tick(eid, &eids) {
                let i = self.player_index(pid);
                let tick = self.ticks;
                self.send(i, tick, &MapData { type_: mc_core::world::maps::FILLED_MAP as i16, id, data: Some(data) });
            }
            self.send_data_and_attributes_t(world, &mut t, eid, nid, v.is_player, v.is_living);
        } else if (ticks % interval == 0 || v.velocity_dirty || dirty) && v.vehicle.is_some() {
            // a rider: only its angles, its position is its vehicle's
            let yaw = floor_f(v.yaw * 256.0f32 / 360.0f32);
            let pitch = floor_f(v.pitch * 256.0f32 / 360.0f32);
            let (lyaw, lpitch) = (t.last_yaw, t.last_pitch);
            if (yaw - lyaw).abs() >= 4 || (pitch - lpitch).abs() >= 4 {
                self.tracker_send_t(&t, &EntityMoveAngles { id: nid, dx: 0, dy: 0, dz: 0, yaw: yaw as i8, pitch: pitch as i8, hasAngles: true });
                t.last_yaw = yaw;
                t.last_pitch = pitch;
            }
            t.last_x = round_coordinate(size, v.x);
            t.last_y = floor_d(v.y * 32.0);
            t.last_z = round_coordinate(size, v.z);
            self.send_data_and_attributes_t(world, &mut t, eid, nid, v.is_player, v.is_living);
            t.riding = true;
            let h = floor_f(v.head * 256.0f32 / 360.0f32);
            if (h - t.last_head_yaw).abs() >= 4 {
                t.last_head_yaw = h;
                self.tracker_send_t(&t, &EntityHeadAngles { id: nid, headYaw: h as i8 });
            }
            world.entity_map.get_mut(&eid).unwrap().base_mut().velocity_dirty = false;
        } else if ticks % interval == 0 || v.velocity_dirty || dirty {
            t.ticks_without_vehicle += 1;
            let nx = round_coordinate(size, v.x);
            let ny = floor_d(v.y * 32.0);
            let nz = round_coordinate(size, v.z);
            let yaw = floor_f(v.yaw * 256.0f32 / 360.0f32);
            let pitch = floor_f(v.pitch * 256.0f32 / 360.0f32);
            let (lx, ly, lz, lyaw, lpitch, twv, riding) = (t.last_x, t.last_y, t.last_z, t.last_yaw, t.last_pitch, t.ticks_without_vehicle, t.riding);
            let (ddx, ddy, ddz) = (nx.wrapping_sub(lx), ny.wrapping_sub(ly), nz.wrapping_sub(lz));
            let mut pkt: Option<MovePacket> = None;
            let moved = ddx.abs() >= 4 || ddy.abs() >= 4 || ddz.abs() >= 4 || ticks % 60 == 0;
            let turned = (yaw - lyaw).abs() >= 4 || (pitch - lpitch).abs() >= 4;
            if ticks > 0 || v.is_arrow {
                if !(-128..128).contains(&ddx) || !(-128..128).contains(&ddy) || !(-128..128).contains(&ddz) || twv > 400 || riding {
                    t.ticks_without_vehicle = 0;
                    pkt = Some(MovePacket::Teleport(EntityTeleport { id: nid, x: nx, y: ny, z: nz, yaw: yaw as i8, pitch: pitch as i8 }));
                } else if moved && turned {
                    pkt = Some(MovePacket::PosAngles(EntityMovePositionAndAngles { id: nid, dx: ddx as i8, dy: ddy as i8, dz: ddz as i8, yaw: yaw as i8, pitch: pitch as i8, hasAngles: true }));
                } else if moved {
                    pkt = Some(MovePacket::Pos(EntityMovePosition { id: nid, dx: ddx as i8, dy: ddy as i8, dz: ddz as i8, yaw: 0, pitch: 0, hasAngles: false }));
                } else if turned {
                    pkt = Some(MovePacket::Angles(EntityMoveAngles { id: nid, dx: 0, dy: 0, dz: 0, yaw: yaw as i8, pitch: pitch as i8, hasAngles: true }));
                }
            }
            if t.sync_velocity {
                let (dvx, dvy, dvz) = (v.vx - t.vx, v.vy - t.vy, v.vz - t.vz);
                let d2 = dvx * dvx + dvy * dvy + dvz * dvz;
                if d2 > 0.02 * 0.02 || d2 > 0.0 && v.vx == 0.0 && v.vy == 0.0 && v.vz == 0.0 {
                    t.vx = v.vx;
                    t.vy = v.vy;
                    t.vz = v.vz;
                    let p = velocity_packet(nid, v.vx, v.vy, v.vz);
                    self.tracker_send_t(&t, &p);
                }
            }
            if let Some(p) = pkt {
                match &p {
                    MovePacket::Teleport(p) => self.tracker_send_t(&t, p),
                    MovePacket::PosAngles(p) => self.tracker_send_t(&t, p),
                    MovePacket::Pos(p) => self.tracker_send_t(&t, p),
                    MovePacket::Angles(p) => self.tracker_send_t(&t, p),
                }
                // (`entity-net-smooth`: the exact position the packet rounded off, for the trackers that registered `MCRS|Prec`)
                if self.entity_net_smooth && matches!(p, MovePacket::Teleport(_) | MovePacket::PosAngles(_) | MovePacket::Pos(_)) {
                    let viewers = t.players.key_list();
                    self.prec_note(&viewers, nid, (v.x, v.y, v.z), (nx, ny, nz));
                }
            }
            self.send_data_and_attributes_t(world, &mut t, eid, nid, v.is_player, v.is_living);
            if moved {
                t.last_x = nx;
                t.last_y = ny;
                t.last_z = nz;
            }
            if turned {
                t.last_yaw = yaw;
                t.last_pitch = pitch;
            }
            t.riding = false;
            let h = floor_f(v.head * 256.0f32 / 360.0f32);
            if (h - t.last_head_yaw).abs() >= 4 {
                t.last_head_yaw = h;
                self.tracker_send_t(&t, &EntityHeadAngles { id: nid, headYaw: h as i8 });
            }
            world.entity_map.get_mut(&eid).unwrap().base_mut().velocity_dirty = false;
        }
        t.ticks += 1;
        // a bobber's hook changed (bp_rod_pull): `MCRS|Hook` to its trackers
        if v.is_bobber {
            let hooked = Self::hooked_nid(world, eid);
            if hooked != t.hook_nid {
                t.hook_nid = hooked;
                self.tracker_send_t(&t, &hook_packet(nid, hooked));
            }
            // a modern bobber's fish starts or stops biting (bp_fishing): `MCRS|Bite`
            let biting = Self::bobber_biting(world, eid);
            if biting != t.bite_sent {
                t.bite_sent = biting;
                self.tracker_send_t(&t, &bite_packet(nid, biting));
            }
        }
        if v.damaged {
            let p = velocity_packet(nid, v.vx, v.vy, v.vz);
            self.tracker_send_all_t(&t, v.is_player, nid, &p);
            world.entity_map.get_mut(&eid).unwrap().base_mut().damaged = false;
        }
        let moved_player = t.moved && v.is_player;
        self.put_tracked(nid, t);
        moved_player
    }

    /// The network id of the vehicle with world id `v` (it may have been removed since: the removed entities are kept for
    /// the tick).
    fn vehicle_network_id(world: &World, v: u64) -> i32 {
        match world.entity_map.get(&v).or_else(|| world.removed_entities.get(&v)) {
            Some(e) => e.base().network_id,
            // (removed in this tick's entity pass after the rider boarded it again: the rider still holds the reference)
            None => *world.removed_network_ids.get(&v).expect("the vehicle of a tracked rider"),
        }
    }

    /// `TrackedEntity.sendDataAndAttributes()` for the entry `t` that [`Net::tracker_tick`] holds out of its slot (`is_player` /
    /// `living`: what the entity is).
    fn send_data_and_attributes_t(&mut self, world: &mut World, t: &mut Tracked, eid: u64, nid: i32, is_player: bool, living: bool) {
        if t.synced.is_dirty() {
            let list = t.synced.collect_dirty();
            let p = EntityData { id: nid, dataEntries: list };
            self.tracker_send_all_t(t, is_player, nid, &p);
        }
        if living {
            let taken = std::mem::take(&mut t.tracked_attrs);
            let e = world.entity_map.get_mut(&eid).expect("the tracked entity");
            // read in place, no clone of the entity: nothing mutates it before these entries are built (the flags below come after)
            let mut entries: Vec<AttrEntry> = {
                let e = &*e;
                let living = living_of(e).expect("a living entity");
                let taken = match (&living.horse, taken.is_empty()) {
                    // the horse's changes since it was tracked (its initialize) are in the set, with the values it has now
                    (Some(h), false) => self.horse_changed(nid, living, h),
                    _ => taken,
                };
                taken.iter().map(|(n, base)| AttrEntry { id: js(n), baseValue: *base, modifiers: attr_modifiers(n, living, e) }).collect()
            };
            // the movement speed changed since (a sprinting boost added or removed): with its modifiers
            let changed = match &mut *e {
                Entity::Player(p) if p.living.speed_dirty => {
                    p.living.speed_dirty = false;
                    Some((p.living.movement_speed, p.living.speed_mods.clone()))
                }
                Entity::PathMob(m) if m.living.speed_dirty => {
                    m.living.speed_dirty = false;
                    Some((m.living.movement_speed, m.living.speed_mods.clone()))
                }
                _ => None,
            };
            if let Some((base, mods)) = changed {
                let modifiers = mc_core::entity::java_modifier_order(&mods).iter().map(|m| AttrModifier { value: m.amount, operation: m.operation, id: m.id }).collect();
                let e = AttrEntry { id: js("generic.movementSpeed"), baseValue: base, modifiers };
                match entries.iter().position(|x| x.id == js("generic.movementSpeed")) {
                    Some(i) => entries[i] = e,
                    None => entries.push(e),
                }
            }
            // the maximum health changed (a wolf tamed)
            let hp_changed = match &mut *e {
                Entity::PathMob(m) if m.living.max_health_dirty => {
                    m.living.max_health_dirty = false;
                    Some((m.living.max_health_base(), mc_core::entity::java_modifier_order(&m.living.health_mods)))
                }
                // a player's Health Boost
                Entity::Player(p) if p.living.max_health_dirty => {
                    p.living.max_health_dirty = false;
                    Some((p.living.max_health_base(), mc_core::entity::java_modifier_order(&p.living.health_mods)))
                }
                _ => None,
            };
            if let Some((base, mods)) = hp_changed {
                let modifiers = mods.iter().map(|m| AttrModifier { value: m.amount, operation: m.operation, id: m.id }).collect();
                let e = AttrEntry { id: js("generic.maxHealth"), baseValue: base, modifiers };
                match entries.iter().position(|x| x.id == js("generic.maxHealth")) {
                    Some(i) => entries[i] = e,
                    None => entries.push(e),
                }
            }
            if entries.len() > 1 {
                // getTracked() is a HashSet: an attribute changed since the entity was tracked (a leader zombie's health
                // bonus, set after its spawn) still goes by its identity hash's bucket, ties in insertion order
                let name = |e: &AttrEntry| {
                    if e.id == js("generic.maxHealth") {
                        "generic.maxHealth"
                    } else if e.id == js("horse.jumpStrength") {
                        "horse.jumpStrength"
                    } else {
                        "generic.movementSpeed"
                    }
                };
                let mut keyed: Vec<(i32, usize, AttrEntry)> = entries.into_iter().enumerate().map(|(i, e)| (bucket16(self.attr_hash(nid, name(&e))), i, e)).collect();
                keyed.sort_by_key(|&(b, i, _)| (b, i));
                entries = keyed.into_iter().map(|(_, _, e)| e).collect();
            }
            if !entries.is_empty() {
                let p = EntityAttributes { id: nid, entries };
                self.tracker_send_all_t(t, is_player, nid, &p);
            }
        }
    }
}

/// The entity fields one tracker tick reads, copied once (`EntityBase` is 400 bytes).
struct TickView {
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    width: f32,
    vehicle: Option<u64>,
    vx: f64,
    vy: f64,
    vz: f64,
    velocity_dirty: bool,
    damaged: bool,
    pitch: f32,
    head: f32,
    is_arrow: bool,
    is_frame: bool,
    is_bobber: bool,
    is_player: bool,
    is_living: bool,
}

/// The movement packet of a tracker tick (on the stack: one `Box` per moved entity per send interval before).
enum MovePacket {
    Teleport(EntityTeleport),
    PosAngles(EntityMovePositionAndAngles),
    Pos(EntityMovePosition),
    Angles(EntityMoveAngles),
}

/// `new EntityVelocityPacket(id, vx, vy, vz)`.
fn velocity_packet(id: i32, x: f64, y: f64, z: f64) -> EntityVelocity {
    EntityVelocity { id, velocityX: dv(x), velocityY: dv(y), velocityZ: dv(z) }
}

#[cfg(test)]
mod carried_tracking_tests {
    use super::*;
    use crate::Server;
    use mc_core::biome_layer::WorldGeneratorType;
    use mc_core::entity::MobKind;

    /// A player changing dimension keeps its synced data (`carry_tracking`), but only the player takes it over: a mob whose
    /// `onEntityAdded` runs in the destination before the player's (an entity the Nether's chunk load queued) registers its own.
    /// The mob used to inherit the player's entries, and its first `update(11, ..)` panicked ("a registered entry").
    #[test]
    fn a_mob_added_before_the_travelling_player_does_not_take_the_players_synced_data() {
        let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
        let mut world = started.world;
        world.spawn_animals = false;
        world.do_mob_spawning = false;
        let mut server = Server::new(world, 3, 20, 16);
        server.enable_nether(3, 77, 0x5DEECE6, 300);
        let idx = server.login("alice");
        for _ in 0..3 {
            server.tick();
        }
        let old = server.net().players[idx].eid;
        server.with_net_in(0, |net, world| {
            // the player leaves the overworld (what `change_dimension` does first)
            net.arbitrary_attr_hashes = true;
            net.carry_tracking = true;
            net.on_entity_removed(world, old);
            net.carry_tracking = false;
            assert!(net.carried_tracking.is_some());
            // a pigman is added before the player is (in the destination: here a world whose chunks are loaded)
            let (sx, sy, sz) = world.spawn_point;
            let m = world.new_animal(MobKind::ZombiePigman, sx as f64 + 0.5, sy as f64, sz as f64 + 0.5);
            let eid = world.add_entity_id(Entity::PathMob(Box::new(m))).expect("the pigman is added");
            let nid = world.entity_map[&eid].base().network_id;
            net.drain_entity_events(world);
            let t = net.tracked_mut(nid);
            assert!(t.synced.has(11) && t.synced.has(12), "the pigman registered its own entries, not the player's");
            // the player's data waits for the player
            assert!(net.carried_tracking.is_some(), "the carried data is still there for the player");
        });
    }
}

#[cfg(test)]
mod send_once_tests {
    //! SP3-SEND: a tracker packet is encoded once for all its viewers and the viewers are found by index; what each viewer's log gets is
    //! what `Net::send` gives it, and the index lookup follows any change of `Net::players`.
    use super::*;
    use crate::Server;
    use mc_core::biome_layer::WorldGeneratorType;

    fn server_with(names: &[&str]) -> (Server, Vec<usize>) {
        let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
        let mut world = started.world;
        world.spawn_animals = false;
        world.do_mob_spawning = false;
        let mut server = Server::new(world, 3, 20, 16);
        let idx = names.iter().map(|n| server.login(n)).collect();
        (server, idx)
    }

    #[test]
    fn the_viewers_get_what_send_gives_each_of_them() {
        let (mut server, idx) = server_with(&["alice", "bob", "carol"]);
        let net = server.net();
        let pkt = EntityHeadAngles { id: 77, headYaw: 5 };
        let nids: Vec<i32> = idx.iter().map(|&i| net.players[i].network_id).collect();
        // (carol is listed twice and an unknown id is among them: the unknown one has no departed connection and is skipped)
        let viewers = vec![nids[2], 123_456_789, nids[0], nids[2], nids[1]];
        let before: Vec<usize> = idx.iter().map(|&i| net.players[i].sent.len()).collect();
        net.send_to_viewers(viewers.clone(), &pkt);
        let tick = net.ticks;
        for &nid in &viewers {
            if let Some(i) = net.players.iter().position(|p| p.network_id == nid) {
                net.send(i, tick, &pkt);
            }
        }
        for (k, &i) in idx.iter().enumerate() {
            let sent = &net.players[i].sent[before[k]..];
            let times = viewers.iter().filter(|&&v| v == nids[k]).count();
            assert_eq!(sent.len(), 2 * times, "player {k}");
            // the first half is the tracker's, the second `send`'s: equal field by field
            let (a, b) = sent.split_at(times);
            for (x, y) in a.iter().zip(b) {
                assert_eq!((x.tick, x.id, x.len, x.hash, &x.bytes), (y.tick, y.id, y.len, y.hash, &y.bytes));
            }
        }
    }

    /// The encode-once path honours the channel registration like `send`: Hook and Bite reach only the viewers that listed them.
    #[test]
    fn a_plugin_message_to_the_viewers_goes_only_to_those_that_registered_its_channel() {
        let (mut server, idx) = server_with(&["alice", "bob"]);
        let net = server.net();
        let nids: Vec<i32> = idx.iter().map(|&i| net.players[i].network_id).collect();
        assert_eq!(net.channels_register(idx[0], Some(b"MCRS|Hook")), crate::chan_gate::CH_HOOK);
        let before: Vec<usize> = idx.iter().map(|&i| net.players[i].sent.len()).collect();
        let msg = |ch: &str, data: Vec<u8>| mc_net::packets::CustomPayload { channel: mc_net::JString::from(ch), size: data.len() as i32, data: Some(data) };
        net.send_to_viewers(nids.clone(), &msg(mc_net::hook_channel::CHANNEL, mc_net::hook_channel::encode(5, 6)));
        net.send_to_viewers(nids.clone(), &msg(mc_net::hook_channel::BITE_CHANNEL, mc_net::hook_channel::encode_bite(5, true)));
        net.send_to_viewers(nids.clone(), &msg("MC|Brand", b"vanilla".to_vec()));
        let count = |net: &Net, k: usize| net.players[idx[k]].sent[before[k]..].iter().filter(|s| s.id == 250).count();
        assert_eq!(count(net, 0), 2, "alice listed Hook only: Hook and the ungated message");
        assert_eq!(count(net, 1), 1, "bob listed nothing: only the ungated message");
    }

    #[test]
    fn the_index_lookup_follows_logins_leaves_and_reorders() {
        let (mut server, idx) = server_with(&["alice", "bob", "carol"]);
        let net = server.net();
        let nids: Vec<i32> = idx.iter().map(|&i| net.players[i].network_id).collect();
        for (k, &nid) in nids.iter().enumerate() {
            assert_eq!(net.player_index_of(nid), Some(idx[k]));
        }
        assert_eq!(net.player_index_of(-5), None);
        // the order of the list changes: the guesses are checked, not trusted
        net.players.swap(0, 2);
        for &nid in &nids {
            let want = net.players.iter().position(|p| p.network_id == nid);
            assert_eq!(net.player_index_of(nid), want);
        }
        // a player leaves the list: its id is unknown, the others shift down
        let gone = net.players.remove(0);
        assert_eq!(net.player_index_of(gone.network_id), None);
        for p in 0..net.players.len() {
            let nid = net.players[p].network_id;
            assert_eq!(net.player_index_of(nid), Some(p));
        }
        // an empty list
        net.players.clear();
        assert_eq!(net.player_index_of(nids[0]), None);
    }
    /// A tagged villager sound (`vox:bell|random.levelup`, COMPAT 46) reaches a client below that as the plain name (it finds no sound called by the tag and plays
    /// nothing), a client at or above it with the tag; a sound without a tag is the same packet for both.
    #[test]
    fn a_tagged_villager_sound_is_sent_plain_to_a_client_below_the_tag() {
        let (mut server, idx) = server_with(&["old", "new"]);
        let (old, new) = (idx[0], idx[1]);
        let tag_level = mc_core::villager_sound::TAG_LEVEL;
        assert!(tag_level <= mc_update::COMPAT);
        let tagged = mc_core::villager_sound::tagged(mc_core::villager_sound::Kind::Bell, "random.levelup");
        {
            let net = server.net();
            net.keep_bytes_up_to = 1 << 20;
            net.players[old].fb_level = tag_level - 1;
            net.players[new].fb_level = tag_level;
        }
        // (a string goes out as UTF-16BE)
        let utf16 = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(|u| u.to_be_bytes()).collect() };
        let has = |bytes: &[u8], needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
        let last_sound = |net: &crate::Net, i: usize| -> Vec<u8> {
            let s = net.players[i].sent.iter().rev().find(|s| s.id == 62).expect("a sound packet");
            s.bytes.clone().expect("the bytes are kept")
        };
        let play = |server: &mut Server, name: &'static str| {
            server.with_net(|net, world| {
                let Some(Entity::Player(p)) = world.entity_map.get(&net.players[old].eid) else { panic!("the player is in the world") };
                let (x, y, z) = (p.base.x, p.base.y, p.base.z);
                net.play_sound(world, name, x, y, z, 1.0, 1.0, None);
            });
        };
        play(&mut server, tagged);
        let net = server.net();
        let (o, n) = (last_sound(net, old), last_sound(net, new));
        assert!(has(&o, &utf16("random.levelup")) && !has(&o, &utf16("vox:")), "the old client gets the plain name");
        assert!(has(&n, &utf16(tagged)), "the new client gets the tag");
        // an untagged name is one packet for both
        play(&mut server, "random.click");
        let net = server.net();
        assert_eq!(last_sound(net, old), last_sound(net, new));
        assert!(has(&last_sound(net, old), &utf16("random.click")));
    }
}
