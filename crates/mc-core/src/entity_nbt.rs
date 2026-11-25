//! Entities as NBT (`Entity.writeNbt` / `Entities.create(nbt, world)`), bug-for-bug, for the kinds ported: what a chunk
//! saves with its entities and what reading it back gives. The state an entity does not keep (its Random, its goals,
//! its path, the animation fields) is lost in the round trip, as in the original.

use crate::chunk::{get_boolean, get_byte, get_compound, get_double, get_float, get_int, get_list, get_long, get_short, get_string, read_item_stack_pub};
use crate::entity::{
    ArrowEntity, AttrMod, ModList, Entity, EntityBase, FallingBlockEntity, ItemEntity, LivingBase, Loot, MobKind, PathMob, PrimedTntEntity, ThrownEntity,
    ThrownKind, XpOrbEntity,
};
use crate::nbt::{Nbt, NbtCompound, NbtList};
use crate::world::World;
use mc_jvm::JString;

fn js(s: &str) -> JString {
    JString::from(s)
}

fn doubles(v: &[f64]) -> Nbt {
    let mut l = NbtList::new();
    for &x in v {
        l.add(Nbt::Double(x));
    }
    Nbt::List(l)
}

fn floats(v: &[f32]) -> Nbt {
    let mut l = NbtList::new();
    for &x in v {
        l.add(Nbt::Float(x));
    }
    Nbt::List(l)
}

fn put_bool(n: &mut NbtCompound, k: &str, v: bool) {
    n.put(k, Nbt::Byte(v as i8));
}

/// `Entities` registry key of a kind (`getSaveId`).
fn save_id(e: &Entity) -> &'static str {
    match e {
        Entity::Item(_) => "Item",
        Entity::FallingBlock(_) => "FallingSand",
        Entity::PrimedTnt(_) => "PrimedTnt",
        Entity::Firework(_) => "FireworksRocketEntity",
        Entity::Arrow(_) => "Arrow",
        Entity::Fireball(f) => if f.small { "SmallFireball" } else if f.wither { "WitherSkull" } else { "Fireball" },
        Entity::XpOrb(_) => "XPOrb",
        Entity::Thrown(t) => match t.kind {
            ThrownKind::Snowball => "Snowball",
            ThrownKind::EnderPearl => "ThrownEnderpearl",
            ThrownKind::Potion => "ThrownPotion",
            ThrownKind::XpBottle => "ThrownExpBottle",
            // (EggEntity is not registered in `Entities`: writeNbt is false, see write_entity)
            ThrownKind::Egg => unreachable!("an egg is not saved"),
        },
        Entity::Bat(_) => "Bat",
        Entity::EnderEye(_) => "EyeOfEnderSignal",
        Entity::Bobber(_) => unreachable!("a fishing bobber is not registered in Entities: it is not saved"),
        Entity::Crystal(_) => "EnderCrystal",
        Entity::PathMob(c) => match c.kind {
            MobKind::Chicken => "Chicken",
            MobKind::Pig => "Pig",
            MobKind::Cow => "Cow",
            MobKind::Sheep => "Sheep",
            MobKind::Zombie => "Zombie",
            MobKind::ZombiePigman => "PigZombie",
            MobKind::Skeleton => "Skeleton",
            MobKind::Creeper => "Creeper",
            MobKind::Spider => "Spider",
            MobKind::CaveSpider => "CaveSpider",
            MobKind::Silverfish => "Silverfish",
            MobKind::Witch => "Witch",
            MobKind::Ocelot => "Ozelot",
            MobKind::Squid => "Squid",
            MobKind::Slime => "Slime",
            MobKind::MagmaCube => "LavaSlime",
            MobKind::Ghast => "Ghast",
            MobKind::Blaze => "Blaze",
            MobKind::EnderDragon => "EnderDragon",
            MobKind::Enderman => "Enderman",
            MobKind::MushroomCow => "MushroomCow",
            MobKind::Wolf => "Wolf",
            MobKind::Horse => "EntityHorse",
            MobKind::Villager => "Villager",
            MobKind::IronGolem => "VillagerGolem",
            MobKind::SnowGolem => "SnowMan",
            MobKind::Wither => "WitherBoss",
        },
        Entity::Player(_) => panic!("a player is saved with its own data"),
        Entity::Minecart(m) => match m.variant {
            0 => "MinecartRideable",
            1 => "MinecartChest",
            2 => "MinecartFurnace",
            3 => "MinecartTNT",
            5 => "MinecartHopper",
            4 => "MinecartSpawner",
            // (the six carts of `MinecartEntity.create`; the port makes all of them)
            v => panic!("minecart variant {v} is not ported"),
        },
        Entity::Boat(_) => "Boat",
        Entity::Hanging(h) => match h.kind {
            crate::entity::HangingKind::Painting { .. } | crate::entity::HangingKind::CustomPainting { .. } => "Painting",
            crate::entity::HangingKind::ItemFrame { .. } => "ItemFrame",
            crate::entity::HangingKind::LeashKnot => "LeashKnot",
        },
    }
}

/// The save id of an entity of the world (`Entities.getSaveId`), None for the ones that have none: a player, a thrown egg, a fishing bobber.
/// (`/kill @e[type=...]`, COMMANDS.)
pub fn type_name(e: &Entity) -> Option<&'static str> {
    match e {
        Entity::Player(_) | Entity::Bobber(_) => None,
        Entity::Thrown(t) if matches!(t.kind, ThrownKind::Egg) => None,
        Entity::Minecart(m) if m.variant > 5 => None,
        _ => Some(save_id(e)),
    }
}

/// `SimpleInventory.setItem`: a stack above the inventory's 64 is cut to it.
fn capped(s: Option<crate::item::ItemStack>) -> Option<crate::item::ItemStack> {
    s.map(|mut s| {
        s.size = s.size.min(64);
        s
    })
}

/// `(short) d` for a double: `d2i` (saturating, NaN 0), then the int narrowed.
fn java_short(d: f64) -> i16 {
    (d as i32) as i16
}

fn pitch_of(e: &Entity) -> f32 {
    match e {
        Entity::PathMob(c) => c.living.pitch,
        Entity::Bat(b) => b.living.pitch,
        Entity::Arrow(a) => a.pitch,
        Entity::Fireball(f) => f.pitch,
        Entity::Thrown(t) => t.pitch,
        Entity::EnderEye(e) => e.pitch,
        Entity::Player(p) => p.living.pitch,
        Entity::Minecart(m) => m.pitch,
        Entity::Boat(b) => b.pitch,
        Entity::Firework(f) => f.pitch,
        Entity::Item(_) | Entity::FallingBlock(_) | Entity::PrimedTnt(_) | Entity::XpOrb(_) | Entity::Crystal(_) | Entity::Hanging(_) => e.base().pitch,
        _ => 0.0,
    }
}

/// `LivingEntity.writeCustomNbt` takes the modifiers of the equipment off the attributes (`removeModifiers(stack
/// .getAttributeModifiers())` for every stack it holds: a mob's `getEquipment()`, a player's armour), writes them, and puts
/// them back. The written lists lack them; the re-adding moves them to the end of their sets, which the port does not keep
/// (it shows only among equal buckets), so the removal is made on a copy of the living entity.
fn without_equipment(l: &LivingBase, kind: Option<MobKind>) -> LivingBase {
    let mut tmp = l.clone();
    let zombie = matches!(kind, Some(MobKind::Zombie | MobKind::ZombiePigman));
    let reg = crate::item_attrs::Registered::mob(l, zombie);
    for s in l.equipment.iter().flatten() {
        crate::item_attrs::swap_equipment(&mut tmp, None, reg, Some(s), None);
    }
    tmp
}

/// What `LivingEntity.writeCustomNbt` leaves in the live attributes: every stack the entity holds has its modifiers taken off
/// (`removeModifiers`), then, after `Attributes` is written, put on again (`addModifiers`: each removed once more, then added).
/// Each is a `markDirty`, so the maximum health and the movement speed (the tracked attributes) of an entity whose equipment
/// has modifiers on them go out with the next tick's attribute packet; the modifiers come back last in their sets, the stacks
/// in slot order (the order they were first put on in does not survive). [`write_living`] and [`write_player`] write from a
/// copy without the equipment's modifiers, so this is the part the live entity keeps.
fn save_cycle(l: &mut LivingBase, mut attack: Option<&mut ModList>, reg: crate::item_attrs::Registered, stacks: &[crate::item::ItemStack]) {
    for s in stacks {
        crate::item_attrs::swap_equipment(l, attack.as_deref_mut(), reg, Some(s), None);
    }
    for s in stacks {
        crate::item_attrs::swap_equipment(l, attack.as_deref_mut(), reg, None, Some(s));
    }
}

/// [`save_cycle`] of an entity that writes its NBT (a player's `getEquipment()` is its armour array).
fn save_cycle_entity(e: &mut Entity) {
    match e {
        Entity::PathMob(m) => {
            let stacks: Vec<_> = m.living.equipment.iter().flatten().cloned().collect();
            if !stacks.is_empty() {
                let reg = crate::item_attrs::Registered::mob(&m.living, matches!(m.kind, MobKind::Zombie | MobKind::ZombiePigman));
                save_cycle(&mut m.living, None, reg, &stacks);
            }
        }
        Entity::Bat(b) => {
            let stacks: Vec<_> = b.living.equipment.iter().flatten().cloned().collect();
            if !stacks.is_empty() {
                let reg = crate::item_attrs::Registered::mob(&b.living, false);
                save_cycle(&mut b.living, None, reg, &stacks);
            }
        }
        Entity::Player(p) => {
            let stacks: Vec<_> = p.inventory.armor.iter().flatten().cloned().collect();
            if !stacks.is_empty() {
                save_cycle(&mut p.living, Some(&mut p.attack_mods), crate::item_attrs::Registered::PLAYER, &stacks);
            }
        }
        _ => {}
    }
}

/// The side effect of writing an entity's NBT on the live entity, and on the vehicle chain its `Riding` compound writes
/// (`Entity.writeNbtWithoutId`: the vehicle's own `writeNbt`, its vehicle in turn). `if_not_mount`: a chunk's save
/// (`writeNbtIfNotMount`: an entity somebody rides writes nothing, and so changes nothing); else `Entity.writeNbt` (the probe's
/// per-tick record). A player is written by `writeNbtWithoutId` (the save of `players/NAME.dat`): itself, then its vehicle.
pub fn save_effects(world: &mut World, id: u64, if_not_mount: bool) {
    let Some(e) = world.entity_map.get_mut(&id) else { return };
    let player = matches!(e, Entity::Player(_));
    if e.base().removed || (!player && if_not_mount && e.base().rider.is_some()) {
        return;
    }
    save_cycle_entity(e);
    let mut next = e.base().vehicle;
    while let Some(v) = next {
        let Some(ve) = world.entity_map.get_mut(&v) else { break };
        if ve.base().removed {
            break;
        }
        save_cycle_entity(ve);
        next = ve.base().vehicle;
    }
}

/// An entity of the world written for a chunk (`write_entity_for_chunk`, `if_not_mount`) or whole (`write_entity_riding`), and
/// what the writing does to the live entity ([`save_effects`]).
pub fn save_entity(world: &mut World, id: u64, if_not_mount: bool) -> Option<NbtCompound> {
    let n = {
        let e = world.entity_map.get(&id)?;
        if if_not_mount {
            write_entity_for_chunk(world, e)
        } else {
            write_entity_riding(world, e)
        }
    };
    if n.is_some() {
        save_effects(world, id, if_not_mount);
    }
    n
}

/// The attribute instances of a living entity in `AbstractEntityAttributeContainer.getAll()` order (a `LinkedHashMap`: the
/// order they were registered in): name, base, modifiers.
fn attributes(l: &LivingBase, kind: Option<MobKind>) -> Vec<(&'static str, f64, ModList)> {
    let mut all: Vec<(&'static str, f64, ModList)> = vec![
        ("generic.maxHealth", l.horse.as_ref().and_then(|h| h.max_health_base).unwrap_or_else(|| l.max_health_base()), (*l.health_mods).clone()),
        ("generic.knockbackResistance", l.kb_base, (*l.kb_mods).clone()),
        ("generic.movementSpeed", l.movement_speed, (*l.speed_mods).clone()),
        ("generic.followRange", l.follow_base, (*l.follow_mods).clone()),
    ];
    if let Some(d) = l.attack_damage {
        all.push(("generic.attackDamage", d, (*l.attack_mods).clone()));
    }
    if matches!(kind, Some(MobKind::Zombie | MobKind::ZombiePigman)) {
        all.push(("zombie.spawnReinforcements", l.reinforcements, (*l.reinforce_mods).clone()));
    }
    if let Some(h) = &l.horse {
        all.push(("horse.jumpStrength", h.jump_base, h.jump_mods.clone()));
    }
    all
}

fn attribute_list(attrs: &[(&'static str, f64, ModList)]) -> Nbt {
    let mut list = NbtList::new();
    for (name, base, mods) in attrs {
        let mut c = NbtCompound::new();
        c.put("Name", Nbt::String(js(name)));
        c.put("Base", Nbt::Double(*base));
        if !mods.is_empty() {
            let mut ml = NbtList::new();
            // (a modifier set with only unsaved ones writes an empty list)
            for m in crate::entity::java_modifier_order(mods).iter().filter(|m| m.serialized()) {
                let mut mc = NbtCompound::new();
                mc.put("Name", Nbt::String(m.name.clone()));
                mc.put("Amount", Nbt::Double(m.amount));
                mc.put("Operation", Nbt::Int(m.operation));
                mc.put("UUIDMost", Nbt::Long(m.id.0));
                mc.put("UUIDLeast", Nbt::Long(m.id.1));
                ml.add(Nbt::Compound(mc));
            }
            c.put("Modifiers", Nbt::List(ml));
        }
        list.add(Nbt::Compound(c));
    }
    Nbt::List(list)
}

/// `LivingEntity.writeCustomNbt`'s `ActiveEffects` (`StatusEffectInstance.toNbt`), in the effect map's order.
fn put_active_effects(n: &mut NbtCompound, l: &LivingBase) {
    if l.effects.is_empty() {
        return;
    }
    let mut list = NbtList::new();
    for e in l.effects.values() {
        let mut c = NbtCompound::new();
        c.put("Id", Nbt::Byte(e.id as i8));
        c.put("Amplifier", Nbt::Byte(e.amplifier as i8));
        c.put("Duration", Nbt::Int(e.duration));
        put_bool(&mut c, "Ambient", e.ambient);
        list.add(Nbt::Compound(c));
    }
    n.put("ActiveEffects", Nbt::List(list));
}

/// `LivingEntity.writeCustomNbt` and `MobEntity.writeCustomNbt`.
fn write_living(n: &mut NbtCompound, l: &LivingBase, kind: Option<MobKind>) {
    n.put("HealF", Nbt::Float(l.health));
    n.put("Health", Nbt::Short(java_short((l.health as f64).ceil())));
    n.put("HurtTime", Nbt::Short(l.damaged_timer as i16));
    n.put("DeathTime", Nbt::Short(l.death_ticks as i16));
    n.put("AttackTime", Nbt::Short(l.attack_timer as i16));
    n.put("AbsorptionAmount", Nbt::Float(l.absorption));
    n.put("Attributes", attribute_list(&attributes(&without_equipment(l, kind), kind)));
    put_active_effects(n, l);
    put_bool(n, "CanPickUpLoot", l.pickup_loot);
    put_bool(n, "PersistenceRequired", l.persistent);
    let mut eq = NbtList::new();
    for slot in &l.equipment {
        let mut c = NbtCompound::new();
        if let Some(i) = slot {
            i.write_nbt(&mut c);
        }
        eq.add(Nbt::Compound(c));
    }
    n.put("Equipment", Nbt::List(eq));
    let mut dc = NbtList::new();
    for &d in &l.drop_chances {
        dc.add(Nbt::Float(d));
    }
    n.put("DropChances", Nbt::List(dc));
    n.put("CustomName", Nbt::String(l.custom_name.clone()));
    put_bool(n, "CustomNameVisible", l.custom_name_visible);
    // (ST-5) the content pack's entity variant of the mob; the tag of a variant whose pack is gone is kept, inert
    if let Some(t) = &l.variant {
        n.put(crate::world::variants::NBT_KEY, Nbt::String(js(&t.key)));
    }
    put_bool(n, "Leashed", l.leashed);
    if l.leash_holder.is_some() {
        let mut c = NbtCompound::new();
        match l.leash_tag {
            Some(crate::entity::LeashTag::Living(most, least)) => {
                c.put("UUIDMost", Nbt::Long(most));
                c.put("UUIDLeast", Nbt::Long(least));
            }
            Some(crate::entity::LeashTag::Knot(x, y, z)) => {
                c.put("X", Nbt::Int(x));
                c.put("Y", Nbt::Int(y));
                c.put("Z", Nbt::Int(z));
            }
            None => {}
        }
        n.put("Leash", Nbt::Compound(c));
    }
}

/// `Entity.writeNbt(nbt)`: the id and the state; None for an entity that is removed.
pub fn write_entity(e: &Entity) -> Option<NbtCompound> {
    // writeNbtIfNotMount (the chunk's save): an entity somebody rides is not written
    if e.base().rider.is_some() {
        return None;
    }
    write_entity_with_rider(e)
}

/// `Entity.writeNbtIfNotMount(nbt)` of an entity of a chunk (`AnvilChunkStorage.saveChunk`): not an entity somebody rides, and the
/// `Riding` compound of the vehicle it sits on, vehicle's vehicle and all.
pub fn write_entity_for_chunk(world: &World, e: &Entity) -> Option<NbtCompound> {
    if e.base().rider.is_some() {
        return None;
    }
    write_entity_riding(world, e)
}

/// `Entity.writeNbt(nbt)` of an entity of the world, whole: the state and, last, the `Riding` compound of the vehicle it
/// sits on (`writeNbtWithoutId`: the vehicle's own `writeNbt`, so its vehicle in turn; never a rider). None for an entity
/// that is removed or has no saved form. The differential tests' per-tick entity record (`enbt`) is made from it.
pub fn write_entity_riding(world: &World, e: &Entity) -> Option<NbtCompound> {
    // VOX-CLERIC-SUMMON: a spectral minion is never saved (it is gone with its chunk, its fight or its half minute)
    if matches!(e, Entity::PathMob(m) if m.living.minion) {
        return None;
    }
    let mut n = write_entity_with_rider(e)?;
    // RAGDOLL V2 (not vanilla; the set is empty otherwise): a corpse a ragdoll holds past its 20th death tick is saved at the 19th, so a reload
    // ends it the vanilla way (the next tick removes it; `recentlyHit` is not saved: no second experience)
    if !world.ragdoll_hold.is_empty() && world.ragdoll_hold.contains(&e.base().id) {
        n.put("DeathTime", Nbt::Short(19));
    }
    if let Some(v) = e.base().vehicle {
        if let Some(ve) = world.entity_map.get(&v) {
            if let Some(r) = write_entity_riding(world, ve) {
                n.put("Riding", Nbt::Compound(r));
            }
        }
    }
    Some(n)
}

/// The probe's `EnbtProbe.canon`: every `Modifiers` list of the attributes (also in the Riding chain) sorted by (Operation,
/// Name, Amount): the original's order is that of a `HashSet` hashed by random UUIDs, different in every run.
pub fn canonical_modifiers(n: &mut NbtCompound) {
    if let Some(Nbt::List(attrs)) = n.get_mut("Attributes") {
        for a in &mut attrs.elements {
            let Nbt::Compound(a) = a else { continue };
            let Some(Nbt::List(ml)) = a.get_mut("Modifiers") else { continue };
            let key = |m: &Nbt| match m {
                Nbt::Compound(c) => {
                    let get_i = |k: &str| if let Some(Nbt::Int(v)) = c.get(k) { *v } else { 0 };
                    let name = if let Some(Nbt::String(s)) = c.get("Name") { s.to_string() } else { String::new() };
                    let amount = if let Some(Nbt::Double(v)) = c.get("Amount") { *v } else { 0.0 };
                    (get_i("Operation"), name, amount)
                }
                _ => (0, String::new(), 0.0),
            };
            ml.elements.sort_by(|x, y| {
                let (a, b) = (key(x), key(y));
                a.0.cmp(&b.0).then_with(|| a.1.encode_utf16().cmp(b.1.encode_utf16())).then_with(|| a.2.total_cmp(&b.2))
            });
        }
    }
    if let Some(Nbt::Compound(r)) = n.get_mut("Riding") {
        canonical_modifiers(r);
    }
}

/// The probe's `EntityNbtProbe.zeroUuids`: every `UUIDMost` / `UUIDLeast` long in the tree (random in the original) is 0.
pub fn zero_uuids(n: &mut NbtCompound) {
    let keys: Vec<String> = n.iter().map(|(k, _)| k.to_string()).collect();
    for k in keys {
        match n.get_mut(&k) {
            Some(Nbt::Long(v)) if k == "UUIDMost" || k == "UUIDLeast" => *v = 0,
            Some(Nbt::Compound(c)) => zero_uuids(c),
            Some(Nbt::List(l)) => {
                for el in &mut l.elements {
                    if let Nbt::Compound(c) = el {
                        zero_uuids(c);
                    }
                }
            }
            _ => {}
        }
    }
}

/// `Entity.writeNbt(nbt)` itself (the `Riding` compound of a player's save is its vehicle's, rider and all).
pub fn write_entity_with_rider(e: &Entity) -> Option<NbtCompound> {
    let b = e.base();
    // VOX-CLERIC-SUMMON (audit 1124 M1): a spectral minion has no saved form, whoever asks (a chunk save, a dimension copy)
    if matches!(e, Entity::PathMob(m) if m.living.minion) {
        return None;
    }
    // LeadKnotEntity.writeNbtIfNotMount: false - a knot is never saved (a leashed mob keeps its block)
    if matches!(e, Entity::Hanging(h) if matches!(h.kind, crate::entity::HangingKind::LeashKnot)) {
        return None;
    }
    // Entity.writeNbt: an entity with no registry key (EggEntity, D141) is not written; neither is a player
    // (EntityPlayerMP has no getEntityString, so writeToNBTOptional is false: players are saved in players/<name>.dat)
    if b.removed || matches!(e, Entity::Player(_)) || matches!(e, Entity::Thrown(t) if t.kind == ThrownKind::Egg) || matches!(e, Entity::Bobber(_)) {
        return None;
    }
    let mut n = NbtCompound::new();
    n.put("id", Nbt::String(js(save_id(e))));
    n.put("Pos", doubles(&[b.x, b.y + b.eye_height_sneak_offset as f64, b.z]));
    n.put("Motion", doubles(&[b.velocity_x, b.velocity_y, b.velocity_z]));
    n.put("Rotation", floats(&[b.yaw, pitch_of(e)]));
    n.put("FallDistance", Nbt::Float(b.fall_distance));
    n.put("Fire", Nbt::Short(b.on_fire_timer as i16));
    let breath = match e {
        Entity::PathMob(c) => c.living.breath,
        Entity::Bat(bat) => bat.living.breath,
        _ => b.air,
    };
    n.put("Air", Nbt::Short(breath as i16));
    put_bool(&mut n, "OnGround", b.on_ground);
    n.put("Dimension", Nbt::Int(b.dimension));
    put_bool(&mut n, "Invulnerable", b.invulnerable);
    n.put("PortalCooldown", Nbt::Int(b.portal_cooldown));
    n.put("UUIDMost", Nbt::Long(b.uuid.0));
    n.put("UUIDLeast", Nbt::Long(b.uuid.1));
    match e {
        Entity::Item(it) => {
            n.put("Health", Nbt::Short(it.health as i8 as i16));
            n.put("Age", Nbt::Short(it.age as i16));
            let mut c = NbtCompound::new();
            it.stack.write_nbt(&mut c);
            n.put("Item", Nbt::Compound(c));
        }
        Entity::FallingBlock(f) => {
            n.put("Tile", Nbt::Byte(f.block as i8));
            n.put("TileID", Nbt::Int(f.block));
            n.put("Data", Nbt::Byte(f.metadata as i8));
            n.put("Time", Nbt::Byte(f.falling_ticks as i8));
            put_bool(&mut n, "DropItem", f.dropping);
            put_bool(&mut n, "HurtEntities", f.hurting_entities);
            n.put("FallHurtAmount", Nbt::Float(f.fall_hurt_amount));
            n.put("FallHurtMax", Nbt::Int(f.max_fall_hurt));
            if let Some(d) = &f.nbt {
                n.put("TileEntityData", Nbt::Compound(d.clone()));
            }
        }
        Entity::PrimedTnt(t) => n.put("Fuse", Nbt::Byte(t.fuse as i8)),
        Entity::Firework(f) => {
            n.put("Life", Nbt::Int(f.age));
            n.put("LifeTime", Nbt::Int(f.max_age));
            if let Some(it) = &f.item {
                let mut c = NbtCompound::new();
                it.write_nbt(&mut c);
                n.put("FireworksItem", Nbt::Compound(c));
            }
        }
        Entity::Arrow(a) => {
            n.put("xTile", Nbt::Short(a.block_x as i16));
            n.put("yTile", Nbt::Short(a.block_y as i16));
            n.put("zTile", Nbt::Short(a.block_z as i16));
            n.put("inTile", Nbt::Byte(a.block as i8));
            n.put("inData", Nbt::Byte(a.block_data as i8));
            n.put("shake", Nbt::Byte(a.shake as i8));
            n.put("inGround", Nbt::Byte(a.in_ground as i8));
            n.put("pickup", Nbt::Byte(a.pickup as i8));
            n.put("damage", Nbt::Double(a.damage));
        }
        Entity::Fireball(f) => {
            // ProjectileEntity.writeCustomNbt (the velocity as "direction"; the acceleration is not saved), FireballEntity's power
            n.put("xTile", Nbt::Short(f.block_x as i16));
            n.put("yTile", Nbt::Short(f.block_y as i16));
            n.put("zTile", Nbt::Short(f.block_z as i16));
            n.put("inTile", Nbt::Byte(f.block as i8));
            n.put("inGround", Nbt::Byte(f.in_ground as i8));
            n.put("direction", doubles(&[b.velocity_x, b.velocity_y, b.velocity_z]));
            if !f.small && !f.wither {
                n.put("ExplosionPower", Nbt::Int(f.explosion_power));
            }
        }
        // (EnderEyeEntity / EnderCrystalEntity: no custom tags)
        Entity::EnderEye(_) | Entity::Crystal(_) => {}
        Entity::Bobber(_) => unreachable!("a fishing bobber is not saved"),
        Entity::XpOrb(o) => {
            // putShort((byte) health): the low byte, sign-extended
            n.put("Health", Nbt::Short(o.health as i8 as i16));
            n.put("Age", Nbt::Short(o.age as i16));
            n.put("Value", Nbt::Short(o.xp as i16));
        }
        Entity::Thrown(t) => {
            n.put("xTile", Nbt::Short(t.block_x as i16));
            n.put("yTile", Nbt::Short(t.block_y as i16));
            n.put("zTile", Nbt::Short(t.block_z as i16));
            n.put("inTile", Nbt::Byte(t.in_block as i8));
            n.put("shake", Nbt::Byte(t.shake as i8));
            n.put("inGround", Nbt::Byte(t.in_ground as i8));
            // writeCustomNbt: the thrower's name (a player's throw), else empty
            n.put("ownerName", Nbt::String(js(&t.thrower_name)));
            if t.kind == ThrownKind::Potion {
                // PotionEntity.writeCustomNbt: the potion's stack
                let mut st = NbtCompound::new();
                let mut stack = crate::item::ItemStack::new(t.potion_item, t.potion_count, t.potion);
                stack.nbt = t.potion_nbt.clone();
                stack.write_nbt(&mut st);
                n.put("Potion", Nbt::Compound(st));
            }
        }
        Entity::Bat(bat) => {
            write_living(&mut n, &bat.living, None);
            n.put("BatFlags", Nbt::Byte(bat.roosting as i8 | bat.extra_flags));
        }
        Entity::PathMob(c) => {
            write_living(&mut n, &c.living, Some(c.kind));
            match c.kind {
                MobKind::Chicken | MobKind::Cow | MobKind::Pig | MobKind::Sheep | MobKind::MushroomCow | MobKind::Wolf | MobKind::Horse | MobKind::Ocelot => {
                    n.put("Age", Nbt::Int(c.age));
                    n.put("InLove", Nbt::Int(c.in_love));
                    if c.vil.vox_bred {
                        put_bool(&mut n, "VoxBred", true);
                    }
                }
                MobKind::Villager => {
                    // PassiveEntity.writeCustomNbt, VillagerEntity.writeCustomNbt
                    n.put("Age", Nbt::Int(c.age));
                    n.put("Profession", Nbt::Int(c.vil.profession));
                    n.put("Riches", Nbt::Int(c.vil.riches));
                    if let Some(o) = &c.vil.offers {
                        n.put("Offers", Nbt::Compound(crate::village::offers_to_nbt(o)));
                    }
                    // VOX: the `Vox` compound stays in the file whether or not the extension is on (dormant when off)
                    if let Some(v) = &c.vil.vox {
                        n.put("Vox", Nbt::Compound(crate::world::vox::nbt::vox_to_nbt(v)));
                    } else if let Some(raw) = &c.vil.vox_raw {
                        n.put("Vox", Nbt::Compound((**raw).clone()));
                    }
                }
                MobKind::IronGolem => put_bool(&mut n, "PlayerCreated", c.living.golem_player_created),
                _ => {}
            }
            if let Some(h) = &c.living.horse {
                // HorseBaseEntity.writeCustomNbt
                put_bool(&mut n, "EatingHaystack", h.flag(32));
                put_bool(&mut n, "ChestedHorse", h.flag(8));
                put_bool(&mut n, "HasReproduced", h.has_bred);
                put_bool(&mut n, "Bred", h.flag(16));
                n.put("Type", Nbt::Int(h.htype));
                n.put("Variant", Nbt::Int(h.variant));
                n.put("Temper", Nbt::Int(h.temper));
                put_bool(&mut n, "Tame", h.flag(2));
                n.put("OwnerName", Nbt::String(JString::from(h.owner.as_str())));
                if h.flag(8) {
                    let mut items = NbtList::new();
                    for (slot, st) in h.inventory.iter().enumerate().skip(2) {
                        if let Some(st) = st {
                            let mut c = NbtCompound::new();
                            c.put("Slot", Nbt::Byte(slot as i8));
                            st.write_nbt(&mut c);
                            items.add(Nbt::Compound(c));
                        }
                    }
                    n.put("Items", Nbt::List(items));
                }
                if let Some(st) = &h.inventory[1] {
                    let mut c = NbtCompound::new();
                    st.write_nbt(&mut c);
                    n.put("ArmorItem", Nbt::Compound(c));
                }
                if let Some(st) = &h.inventory[0] {
                    let mut c = NbtCompound::new();
                    st.write_nbt(&mut c);
                    n.put("SaddleItem", Nbt::Compound(c));
                }
            }
            if c.kind == MobKind::Wolf {
                // TameableEntity.writeCustomNbt, WolfEntity.writeCustomNbt
                n.put("Owner", Nbt::String(JString::from(c.tame.owner.as_str())));
                put_bool(&mut n, "Sitting", c.tame.sitting);
                put_bool(&mut n, "Angry", c.tame.angry);
                n.put("CollarColor", Nbt::Byte(c.tame.collar as i8));
            }
            if c.kind == MobKind::Ocelot {
                // TameableEntity.writeCustomNbt, OcelotEntity.writeCustomNbt
                n.put("Owner", Nbt::String(JString::from(c.tame.owner.as_str())));
                put_bool(&mut n, "Sitting", c.tame.sitting);
                n.put("CatType", Nbt::Int(c.tame.variant));
            }
            match (c.kind, &c.living.loot) {
                (MobKind::Sheep, Loot::Sheep { sheared, color }) => {
                    put_bool(&mut n, "Sheared", *sheared);
                    n.put("Color", Nbt::Byte(*color as i8));
                }
                (MobKind::Pig, Loot::Pig { saddled }) => put_bool(&mut n, "Saddle", *saddled),
                (MobKind::Zombie | MobKind::ZombiePigman, _) => {
                    if c.zombie_baby {
                        put_bool(&mut n, "IsBaby", true);
                    }
                    if c.zombie_villager {
                        put_bool(&mut n, "IsVillager", true);
                        if let Some(v) = &c.vil.vox {
                            n.put("Vox", Nbt::Compound(crate::world::vox::nbt::vox_to_nbt(v)));
                        } else if let Some(raw) = &c.vil.vox_raw {
                            n.put("Vox", Nbt::Compound((**raw).clone()));
                        }
                    }
                    n.put("ConversionTime", Nbt::Int(c.zombie_conversion));
                    if c.kind == MobKind::ZombiePigman {
                        n.put("Anger", Nbt::Short(c.pigman.anger as i16));
                    }
                }
                (MobKind::Skeleton, _) => n.put("SkeletonType", Nbt::Byte(c.skeleton_type as i8)),
                // WitherEntity.writeCustomNbt
                (MobKind::Wither, _) => n.put("Invul", Nbt::Int(c.living.wither.as_ref().expect("a wither").invulnerability)),
                // GhastEntity.writeCustomNbt
                (MobKind::Ghast, _) => n.put("ExplosionPower", Nbt::Int(c.ghast.fireball_strength)),
                // SlimeEntity.writeCustomNbt
                (MobKind::Slime | MobKind::MagmaCube, _) => n.put("Size", Nbt::Int(c.slime.size.wrapping_sub(1))),
                // EndermanEntity.writeCustomNbt
                (MobKind::Enderman, _) => {
                    n.put("carried", Nbt::Short(c.ender.carried_block as i16));
                    n.put("carriedData", Nbt::Short(c.ender.carried_meta as i16));
                }
                (MobKind::Creeper, _) => {
                    if c.creeper_powered {
                        put_bool(&mut n, "powered", true);
                    }
                    n.put("Fuse", Nbt::Short(c.creeper_fuse_time as i16));
                    n.put("ExplosionRadius", Nbt::Byte(c.creeper_radius as i8));
                }
                _ => {}
            }
        }
        Entity::Player(_) => unreachable!(),
        Entity::Minecart(m) => {
            // MinecartEntity.writeCustomNbt: the custom display block, the custom name
            if m.custom_display {
                put_bool(&mut n, "CustomDisplayTile", true);
                n.put("DisplayTile", Nbt::Int(m.display_block().unwrap_or(0)));
                n.put("DisplayData", Nbt::Int(m.display_block_meta()));
                n.put("DisplayOffset", Nbt::Int(m.display_block_offset()));
            }
            if let Some(name) = m.custom_name.as_ref().filter(|n| !n.is_empty()) {
                n.put("CustomName", Nbt::String(js(name)));
            }
            if matches!(m.variant, 1 | 5) {
                // InventoryMinecartEntity.writeCustomNbt
                let mut list = NbtList::new();
                for (i, s) in m.items.iter().enumerate() {
                    if let Some(s) = s {
                        let mut c = NbtCompound::new();
                        c.put("Slot", Nbt::Byte(i as i8));
                        s.write_nbt(&mut c);
                        list.add(Nbt::Compound(c));
                    }
                }
                n.put("Items", Nbt::List(list));
            }
            match m.variant {
                // FurnaceMinecartEntity.writeCustomNbt
                2 => {
                    n.put("PushX", Nbt::Double(m.push_x));
                    n.put("PushZ", Nbt::Double(m.push_z));
                    n.put("Fuel", Nbt::Short(m.fuel as i16));
                }
                // TntMinecartEntity.writeCustomNbt
                3 => n.put("TNTFuse", Nbt::Int(m.fuse_ticks)),
                // HopperMinecartEntity.writeCustomNbt
                5 => n.put("TransferCooldown", Nbt::Int(m.transfer_cooldown)),
                _ => {}
            }
            // SpawnerMinecartEntity.writeCustomNbt: the spawner's fields after the cart's own (a clone: `getType` may rename a "Minecart")
            if let Some(s) = &m.spawner {
                s.clone().write_nbt_into(&mut n);
            }
        }
        // BoatEntity.writeCustomNbt: nothing; `bp_leads` boats keep the `Leash` tag of a mob (only a led boat has one)
        Entity::Boat(b) => {
            if b.leash_holder.is_some() {
                let mut c = NbtCompound::new();
                match b.leash_tag {
                    Some(crate::entity::LeashTag::Living(most, least)) => {
                        c.put("UUIDMost", Nbt::Long(most));
                        c.put("UUIDLeast", Nbt::Long(least));
                    }
                    Some(crate::entity::LeashTag::Knot(x, y, z)) => {
                        c.put("X", Nbt::Int(x));
                        c.put("Y", Nbt::Int(y));
                        c.put("Z", Nbt::Int(z));
                    }
                    None => {}
                }
                n.put("Leash", Nbt::Compound(c));
            } else if let Some(c) = &b.leash_nbt {
                n.put("Leash", Nbt::Compound(c.clone()));
            }
        }
        Entity::Hanging(h) => {
            match &h.kind {
                crate::entity::HangingKind::LeashKnot => unreachable!("a knot is not saved"),
                crate::entity::HangingKind::Painting { motive } => {
                    n.put("Motive", Nbt::String(js(crate::entity::MOTIVES[motive.expect("NullPointerException: no motive")].0)));
                }
                crate::entity::HangingKind::CustomPainting { art } => {
                    // (CUSTOM-ART: the art instead of a motive)
                    n.put(crate::custom_art::tag::KEY, Nbt::Compound(art.to_nbt()));
                }
                crate::entity::HangingKind::ItemFrame { item, rotation, drop_chance, .. } => {
                    if let Some(it) = item {
                        let mut c = NbtCompound::new();
                        it.write_nbt(&mut c);
                        n.put("Item", Nbt::Compound(c));
                        n.put("ItemRotation", Nbt::Byte(*rotation as i8));
                        n.put("ItemDropChance", Nbt::Float(*drop_chance));
                    }
                }
            }
            // DecorationEntity.writeCustomNbt
            n.put("Direction", Nbt::Byte(h.dir as i8));
            n.put("TileX", Nbt::Int(h.block_x));
            n.put("TileY", Nbt::Int(h.block_y));
            n.put("TileZ", Nbt::Int(h.block_z));
            match h.dir {
                0 => n.put("Dir", Nbt::Byte(2)),
                1 => n.put("Dir", Nbt::Byte(1)),
                2 => n.put("Dir", Nbt::Byte(0)),
                3 => n.put("Dir", Nbt::Byte(3)),
                _ => {}
            }
        }
    }
    Some(n)
}

// ---- reading

/// `Entity.readNbt` into a freshly constructed entity's base: position, motion, angles and the shared fields. Returns
/// the pitch for the kinds that keep one.
fn read_base(b: &mut EntityBase, last: &mut [f64; 3], n: &NbtCompound) -> Option<(f32, f32)> {
    let pos = get_list(n, "Pos").ok()?;
    let mot = get_list(n, "Motion").ok()?;
    let rot = get_list(n, "Rotation").ok()?;
    let d = |l: &NbtList, i: usize| match l.elements.get(i)? {
        Nbt::Double(v) => Some(*v),
        _ => None,
    };
    let f = |l: &NbtList, i: usize| match l.elements.get(i)? {
        Nbt::Float(v) => Some(*v),
        _ => None,
    };
    let (mut vx, mut vy, mut vz) = (d(&mot, 0)?, d(&mot, 1)?, d(&mot, 2)?);
    if vx.abs() > 10.0 {
        vx = 0.0;
    }
    if vy.abs() > 10.0 {
        vy = 0.0;
    }
    if vz.abs() > 10.0 {
        vz = 0.0;
    }
    b.velocity_x = vx;
    b.velocity_y = vy;
    b.velocity_z = vz;
    let (x, y, z) = (d(&pos, 0)?, d(&pos, 1)?, d(&pos, 2)?);
    *last = [x, y, z];
    let (yaw, pitch) = (f(&rot, 0)?, f(&rot, 1)?);
    b.fall_distance = get_float(n, "FallDistance").ok()?;
    b.on_fire_timer = get_short(n, "Fire").ok()? as i32;
    b.on_ground = get_boolean(n, "OnGround").ok()?;
    b.dimension = get_int(n, "Dimension").ok()?;
    b.invulnerable = get_boolean(n, "Invulnerable").ok()?;
    b.portal_cooldown = get_int(n, "PortalCooldown").ok()?;
    if n.contains("UUIDMost") && n.contains("UUIDLeast") {
        b.uuid = (get_long(n, "UUIDMost").ok()?, get_long(n, "UUIDLeast").ok()?);
    }
    b.set_position(x, y, z);
    b.yaw = yaw % 360.0f32;
    // (`setBreath(getShort("Air"))` and `setRotation(yaw, pitch)`: a living entity keeps these in its LivingBase)
    b.air = get_short(n, "Air").ok()? as i32;
    b.pitch = pitch % 360.0f32;
    Some((yaw, pitch))
}

/// `LivingEntity.readCustomNbt` and `MobEntity.readCustomNbt`.
fn read_living(l: &mut LivingBase, n: &NbtCompound, zero_ids_stack: bool) -> Option<()> {
    // LivingEntity.setAbsorption: below 0 is 0 (-0.0 is not below 0)
    l.absorption = get_float(n, "AbsorptionAmount").ok()?;
    if l.absorption < 0.0 {
        l.absorption = 0.0;
    }
    if n.contains("Attributes") {
        for a in &get_list(n, "Attributes").ok()?.elements {
            let Nbt::Compound(c) = a else { return None };
            let name = get_string(c, "Name").ok()?.to_string();
            let base = get_double(c, "Base").ok()?;
            let mut mods = ModList::new();
            if c.contains("Modifiers") {
                for m in &get_list(c, "Modifiers").ok()?.elements {
                    let Nbt::Compound(mc) = m else { return None };
                    let m = AttrMod {
                        name: get_string(mc, "Name").ok()?,
                        amount: get_double(mc, "Amount").ok()?,
                        operation: get_int(mc, "Operation").ok()?,
                        id: (get_long(mc, "UUIDMost").ok()?, get_long(mc, "UUIDLeast").ok()?),
                    };
                    // (SharedMonsterAttributes.loadAttributes: a modifier with the id of one already on the attribute replaces it)
                    // (a live world's zero ids are ours, from the older saves that wrote one for every random-id modifier: those never replace each other;
                    // the oracle's probes zero every UUID, and there a repeated id replaces)
                    if !(zero_ids_stack && m.id == (0, 0)) {
                        mods.retain(|x: &AttrMod| x.id != m.id);
                    }
                    mods.push(m);
                }
            }
            // (`EntityAttributeInstance.setBase`: a base that equals the current one - 0.0 and -0.0 do - changes nothing; the
            // modifiers of the tag are added to the ones the attribute already has)
            let keep = |cur: f64| if base != cur { base } else { cur };
            let with = |old: &ModList, mods: ModList| {
                let mut all = old.clone();
                for m in mods.iter() {
                    if !(zero_ids_stack && m.id == (0, 0)) {
                        all.retain(|x: &AttrMod| x.id != m.id);
                    }
                    all.push(m.clone());
                }
                all
            };
            match name.as_str() {
                "generic.maxHealth" => {
                    // (`RangedAttribute` clamps the computed value, not the base: -1 is saved as -1)
                    let cur = l.horse.as_ref().and_then(|h| h.max_health_base).unwrap_or_else(|| l.max_health_base());
                    let base = keep(cur);
                    let mods = with(&l.health_mods, mods);
                    l.max_health = crate::entity::attribute_value(base, &mods) as f32;
                    l.health_base = Some(base);
                    l.health_mods = mods.into();
                    if let Some(h) = l.horse.as_mut() {
                        // (a horse keeps the double: a foal's base is a third of a sum)
                        h.max_health_base = Some(base);
                    }
                }
                "generic.knockbackResistance" => {
                    // RangedAttribute(0.0, 0.0, 1.0): the value is clamped to 0 .. 1 (the base is kept as it is)
                    let base = keep(l.kb_base);
                    let mods = with(&l.kb_mods, mods);
                    l.kb_base = base;
                    l.kb_resist = crate::entity::attribute_value(base, &mods).min(1.0);
                    l.kb_mods = mods.into();
                }
                "generic.movementSpeed" => {
                    l.movement_speed = keep(l.movement_speed);
                    l.speed_mods = with(&l.speed_mods, mods).into();
                    l.speed_dirty = true;
                }
                "generic.followRange" => {
                    l.follow_base = keep(l.follow_base);
                    l.follow_mods = with(&l.follow_mods, mods).into();
                }
                // (only the entities that register an attack damage attribute have one: the others "ignore the unknown attribute")
                "generic.attackDamage" => {
                    if let Some(cur) = l.attack_damage {
                        l.attack_damage = Some(keep(cur));
                        l.attack_mods = with(&l.attack_mods, mods).into();
                    }
                }
                "zombie.spawnReinforcements" => {
                    l.reinforcements = keep(l.reinforcements);
                    l.reinforce_mods = with(&l.reinforce_mods, mods).into();
                }
                "horse.jumpStrength" => {
                    if let Some(h) = l.horse.as_mut() {
                        h.jump_base = if base != h.jump_base { base } else { h.jump_base };
                        h.jump_mods = with(&h.jump_mods, mods);
                    }
                }
                _ => {}
            }
        }
    }
    if n.contains("ActiveEffects") {
        // StatusEffectInstance.fromNbt: put into the map as they are (no modifiers added: the attributes were read above)
        for e in &get_list(n, "ActiveEffects").ok()?.elements {
            let Nbt::Compound(c) = e else { return None };
            let id = get_byte(c, "Id").ok()? as i32;
            let amplifier = get_byte(c, "Amplifier").ok()? as i32;
            let duration = get_int(c, "Duration").ok()?;
            let ambient = get_boolean(c, "Ambient").ok()?;
            l.effects.insert(id, crate::entity::EffectInstance { id, duration, amplifier, ambient, permanent: false });
        }
    }
    if n.contains("HealF") {
        l.health = crate::math_helper::clamp_f(get_float(n, "HealF").ok()?, 0.0, l.max_health);
    } else {
        match n.get("Health") {
            None => l.health = l.max_health,
            Some(Nbt::Float(v)) => l.health = crate::math_helper::clamp_f(*v, 0.0, l.max_health),
            Some(Nbt::Short(v)) => l.health = crate::math_helper::clamp_f(*v as f32, 0.0, l.max_health),
            _ => {}
        }
    }
    l.damaged_timer = get_short(n, "HurtTime").ok()? as i32;
    l.death_ticks = get_short(n, "DeathTime").ok()? as i32;
    l.attack_timer = get_short(n, "AttackTime").ok()? as i32;
    // MobEntity
    l.pickup_loot = get_boolean(n, "CanPickUpLoot").ok()?;
    l.persistent = get_boolean(n, "PersistenceRequired").ok()?;
    if n.contains("CustomName") && !get_string(n, "CustomName").ok()?.is_empty() {
        l.custom_name = get_string(n, "CustomName").ok()?;
    }
    l.custom_name_visible = get_boolean(n, "CustomNameVisible").ok()?;
    if n.contains("Equipment") {
        let list = get_list(n, "Equipment").ok()?;
        for i in 0..5 {
            let Some(Nbt::Compound(c)) = list.elements.get(i) else { return None };
            l.equipment[i] = read_item_stack_pub(c).ok()?;
        }
    }
    if n.contains("DropChances") {
        let list = get_list(n, "DropChances").ok()?;
        for (i, e) in list.elements.iter().enumerate() {
            let Nbt::Float(v) = e else { return None };
            l.drop_chances[i] = *v;
        }
    }
    l.leashed = get_boolean(n, "Leashed").ok()?;
    if l.leashed && n.contains("Leash") {
        l.leash_nbt = Some(get_compound(n, "Leash").ok()?);
    }
    Some(())
}

impl World {
    /// The `Vox` compound of a villager or zombie villager: read with the overhaul on; kept raw (written back untouched) with it off.
    #[allow(clippy::arc_with_non_send_sync)]
    fn read_vox_compound(&self, n: &NbtCompound, vil: &mut crate::village::VillagerState) {
        if self.vox.is_some() {
            let raw = n.get_compound("Vox");
            vil.vox = raw.and_then(crate::world::vox::nbt::vox_from_nbt).map(crate::world::vox::share);
            // F2: a record of a newer format is kept verbatim and written back untouched (VOX acts as off for that villager).
            // COMPAT audit 1116 (8): so is a record that fails to parse for any other reason (a missing key): never dropped on the next save.
            if vil.vox.is_none() {
                vil.vox_raw = raw.map(|c| std::sync::Arc::new(c.clone()));
            }
        } else {
            vil.vox = None;
            vil.vox_raw = n.get_compound("Vox").map(|c| std::sync::Arc::new(c.clone()));
        }
    }

    /// `Entities.create(nbt, world)` for the ported kinds: the entity is constructed (its Random takes the next seed, the
    /// constructor's `Math.random()` calls are made), then `readNbt`. None for an unknown id or a damaged tag. The caller
    /// adds it (`add_loaded_entity`).
    pub fn read_entity(&mut self, n: &NbtCompound) -> Option<Entity> {
        let live = self.uuid_random.is_some();
        let mut id = get_string(n, "id").ok()?.to_string();
        // Entities.create: a pre-1.5 "Minecart" is a rideable, chest or furnace cart by its Type (any other Type stays unknown)
        if id == "Minecart" {
            match get_int(n, "Type").ok()? {
                0 => id = "MinecartRideable".to_string(),
                1 => id = "MinecartChest".to_string(),
                2 => id = "MinecartFurnace".to_string(),
                _ => {}
            }
        }
        // (`Entity.readNbt` does not read the `Riding` compound: the chunk and the player files re-mount the vehicle themselves)
        let seed = self.entity_randoms;
        let mut last = [0.0f64; 3];
        let (entity, pitch_yaw) = match id.as_str() {
            "Item" => {
                // ItemEntity(World): size, eye height; the field initializer's Math.random() (bobOffset)
                self.math_random.next_double();
                let mut it = ItemEntity::new(0.0, 0.0, 0.0, crate::item::ItemStack::new(1, 1, 0));
                it.base.velocity_y = 0.0;
                let py = read_base(&mut it.base, &mut last, n)?;
                it.health = get_short(n, "Health").ok()? as i32 & 255;
                it.age = get_short(n, "Age").ok()? as i32;
                let item = get_compound(n, "Item").ok()?;
                match read_item_stack_pub(&item).ok()? {
                    Some(s) => {
                        it.stack = s;
                        it.synced_version += 1;
                    }
                    None => it.base.removed = true,
                }
                it.random.set_seed(seed);
                (Entity::Item(it), py)
            }
            "FallingSand" => {
                let mut f = FallingBlockEntity::new(0.0, 0.0, 0.0, 0, 0);
                // new FallingBlockEntity(world): the base Entity's 0.6 x 1.8 and a yOffset of 0 (readNbt sets neither)
                f.base.set_size(0.6, 1.8);
                f.base.eye_height = 0.0;
                f.random = mc_jvm::JavaRandom::new(seed);
                let py = read_base(&mut f.base, &mut last, n)?;
                f.block = if n.contains("TileID") { get_int(n, "TileID").ok()? } else { get_byte(n, "Tile").ok()? as i32 & 255 };
                f.metadata = get_byte(n, "Data").ok()? as i32 & 255;
                f.falling_ticks = get_byte(n, "Time").ok()? as i32 & 255;
                if n.contains("HurtEntities") {
                    f.hurting_entities = get_boolean(n, "HurtEntities").ok()?;
                    f.fall_hurt_amount = get_float(n, "FallHurtAmount").ok()?;
                    f.max_fall_hurt = get_int(n, "FallHurtMax").ok()?;
                } else if f.block == 145 {
                    f.hurting_entities = true;
                }
                if n.contains("DropItem") {
                    f.dropping = get_boolean(n, "DropItem").ok()?;
                }
                if n.contains("TileEntityData") {
                    f.nbt = Some(get_compound(n, "TileEntityData").ok()?);
                }
                // (a block 0 is sand)
                if f.block == 0 {
                    f.block = 12;
                }
                (Entity::FallingBlock(f), py)
            }
            "XPOrb" => {
                // ExperienceOrbEntity(World): 0.25 x 0.25 (not the 0.5 of the other constructor), eye height
                let mut o = XpOrbEntity::new(0.0, 0.0, 0.0, 0, seed);
                o.base.set_size(0.25, 0.25);
                o.base.eye_height = o.base.height / 2.0;
                let py = read_base(&mut o.base, &mut last, n)?;
                o.health = get_short(n, "Health").ok()? as i32 & 255;
                o.age = get_short(n, "Age").ok()? as i32;
                o.xp = get_short(n, "Value").ok()? as i32;
                (Entity::XpOrb(o), py)
            }
            "FireworksRocketEntity" => {
                let mut f = crate::entity::FireworkEntity::bare(seed);
                let py = read_base(&mut f.base, &mut last, n)?;
                f.age = get_int(n, "Life").ok()?;
                f.max_age = get_int(n, "LifeTime").ok()?;
                if n.contains("FireworksItem") {
                    let c = get_compound(n, "FireworksItem").ok()?;
                    if let Some(s) = read_item_stack_pub(&c).ok()? {
                        f.item = Some(s);
                        f.item_version = 1;
                    }
                }
                (Entity::Firework(f), py)
            }
            "PrimedTnt" => {
                // PrimedTntEntity(World): size, eye height
                let mut t = PrimedTntEntity::new(0.0, 0.0, 0.0);
                t.base.velocity_y = 0.0;
                let py = read_base(&mut t.base, &mut last, n)?;
                t.fuse = get_byte(n, "Fuse").ok()? as i32;
                (Entity::PrimedTnt(t), py)
            }
            "Arrow" => {
                let mut a = ArrowEntity::new(0.0, 0.0, 0.0, seed);
                let py = read_base(&mut a.base, &mut last, n)?;
                a.block_x = get_short(n, "xTile").ok()? as i32;
                a.block_y = get_short(n, "yTile").ok()? as i32;
                a.block_z = get_short(n, "zTile").ok()? as i32;
                a.block = get_byte(n, "inTile").ok()? as i32 & 255;
                a.block_data = get_byte(n, "inData").ok()? as i32 & 255;
                a.shake = get_byte(n, "shake").ok()? as i32 & 255;
                a.in_ground = get_byte(n, "inGround").ok()? == 1;
                if n.contains("damage") {
                    a.damage = get_double(n, "damage").ok()?;
                }
                if n.contains("pickup") {
                    a.pickup = get_byte(n, "pickup").ok()? as i32;
                } else if n.contains("player") {
                    // (a 1.5 arrow: `player` told whether the shooter was a player)
                    a.pickup = get_boolean(n, "player").ok()? as i32;
                }
                (Entity::Arrow(a), py)
            }
            "Fireball" | "SmallFireball" | "WitherSkull" => {
                let small = id == "SmallFireball";
                let mut f = crate::entity::FireballEntity::new(small, seed);
                if small || id == "WitherSkull" {
                    f.base.set_size(0.3125, 0.3125);
                }
                f.wither = id == "WitherSkull";
                let py = read_base(&mut f.base, &mut last, n)?;
                f.block_x = get_short(n, "xTile").ok()? as i32;
                f.block_y = get_short(n, "yTile").ok()? as i32;
                f.block_z = get_short(n, "zTile").ok()? as i32;
                f.block = get_byte(n, "inTile").ok()? as i32 & 255;
                f.in_ground = get_byte(n, "inGround").ok()? == 1;
                if n.contains("direction") {
                    let dir = get_list(n, "direction").ok()?;
                    let d = |i: usize| match dir.elements.get(i)? {
                        Nbt::Double(v) => Some(*v),
                        _ => None,
                    };
                    f.base.velocity_x = d(0)?;
                    f.base.velocity_y = d(1)?;
                    f.base.velocity_z = d(2)?;
                } else {
                    f.base.removed = true;
                }
                if !small && !f.wither && n.contains("ExplosionPower") {
                    f.explosion_power = get_int(n, "ExplosionPower").ok()?;
                }
                (Entity::Fireball(f), py)
            }
            "Snowball" | "ThrownEnderpearl" | "ThrownPotion" | "ThrownExpBottle" => {
                let kind = match id.as_str() {
                    "Snowball" => ThrownKind::Snowball,
                    "ThrownPotion" => ThrownKind::Potion,
                    "ThrownExpBottle" => ThrownKind::XpBottle,
                    _ => ThrownKind::EnderPearl,
                };
                let mut t = ThrownEntity::new(kind, 0.0, 0.0, 0.0, seed);
                let py = read_base(&mut t.base, &mut last, n)?;
                t.block_x = get_short(n, "xTile").ok()? as i32;
                t.block_y = get_short(n, "yTile").ok()? as i32;
                t.block_z = get_short(n, "zTile").ok()? as i32;
                t.in_block = get_byte(n, "inTile").ok()? as i32 & 255;
                t.shake = get_byte(n, "shake").ok()? as i32 & 255;
                t.in_ground = get_byte(n, "inGround").ok()? == 1;
                // readCustomNbt: the owner's name; its entity is looked up when needed (ThrownEntity.getThrower)
                t.thrower_name = get_string(n, "ownerName").ok()?.to_string();
                if kind == ThrownKind::Potion {
                    // PotionEntity.readCustomNbt: the "Potion" stack, else the old "potionValue"
                    if n.contains("Potion") {
                        let c = get_compound(n, "Potion").ok()?;
                        match read_item_stack_pub(&c).ok()? {
                            Some(st) => {
                                t.potion = st.metadata;
                                t.potion_item = st.id;
                                t.potion_count = st.size;
                                t.potion_nbt = st.nbt.clone();
                            }
                            // (a potion with no item: the entity removes itself)
                            None => t.base.removed = true,
                        }
                    } else {
                        t.potion = get_int(n, "potionValue").ok()?;
                    }
                }
                (Entity::Thrown(t), py)
            }
            "EyeOfEnderSignal" => {
                let mut e = crate::entity::EnderEyeEntity::new(0.0, 0.0, 0.0, seed);
                let py = read_base(&mut e.base, &mut last, n)?;
                (Entity::EnderEye(e), py)
            }
            "EnderCrystal" => {
                let mut c = crate::entity::CrystalEntity::new(seed);
                let py = read_base(&mut c.base, &mut last, n)?;
                (Entity::Crystal(c), py)
            }
            "Bat" => {
                let mut b = self.new_bat(0.0, 0.0, 0.0);
                let py = read_base(&mut b.base, &mut last, n)?;
                read_living(&mut b.living, n, live)?;
                b.living.breath = get_short(n, "Air").ok()? as i32;
                let flags = get_byte(n, "BatFlags").ok()?;
                b.roosting = flags & 1 != 0;
                b.extra_flags = flags & !1;
                if n.contains(crate::world::variants::NBT_KEY) {
                    let key = get_string(n, crate::world::variants::NBT_KEY).ok()?.to_string();
                    let crate::entity::BatEntity { base, living, .. } = &mut b;
                    self.attach_variant(base, living, None, &key);
                }
                (Entity::Bat(b), py)
            }
            "Chicken" | "Pig" | "Cow" | "MushroomCow" | "Wolf" | "Ozelot" | "CaveSpider" | "Silverfish" | "Witch" | "EntityHorse" | "Sheep" | "Zombie" | "PigZombie" | "Skeleton" | "Creeper" | "Spider" | "Squid" | "Villager" | "VillagerGolem" | "SnowMan" | "Slime" | "LavaSlime" | "Ghast" | "Blaze" | "EnderDragon" | "Enderman" | "WitherBoss" => {
                let kind = match id.as_str() {
                    "Villager" => MobKind::Villager,
                    "VillagerGolem" => MobKind::IronGolem,
                    "SnowMan" => MobKind::SnowGolem,
                    "Chicken" => MobKind::Chicken,
                    "Pig" => MobKind::Pig,
                    "MushroomCow" => MobKind::MushroomCow,
                    "Wolf" => MobKind::Wolf,
                    "EntityHorse" => MobKind::Horse,
                    "Cow" => MobKind::Cow,
                    "Sheep" => MobKind::Sheep,
                    "Zombie" => MobKind::Zombie,
                    "PigZombie" => MobKind::ZombiePigman,
                    "Skeleton" => MobKind::Skeleton,
                    "Creeper" => MobKind::Creeper,
                    "Spider" => MobKind::Spider,
                    "CaveSpider" => MobKind::CaveSpider,
                    "Silverfish" => MobKind::Silverfish,
                    "Witch" => MobKind::Witch,
                    "Ozelot" => MobKind::Ocelot,
                    "Slime" => MobKind::Slime,
                    "LavaSlime" => MobKind::MagmaCube,
                    "Ghast" => MobKind::Ghast,
                    "Blaze" => MobKind::Blaze,
                    "EnderDragon" => MobKind::EnderDragon,
                    "Enderman" => MobKind::Enderman,
                    "WitherBoss" => MobKind::Wither,
                    _ => MobKind::Squid,
                };
                let mut m: PathMob = self.new_animal(kind, 0.0, 0.0, 0.0);
                let py = read_base(&mut m.base, &mut last, n)?;
                read_living(&mut m.living, n, live)?;
                m.living.breath = get_short(n, "Air").ok()? as i32;
                match kind {
                    MobKind::Chicken | MobKind::Cow | MobKind::Pig | MobKind::Sheep | MobKind::MushroomCow | MobKind::Wolf | MobKind::Horse | MobKind::Ocelot => {
                        m.age = get_int(n, "Age").ok()?;
                        m.in_love = get_int(n, "InLove").ok()?;
                        // (read with the overhaul off too, so the save keeps our own tag; only its use is gated)
                        m.vil.vox_bred = n.contains("VoxBred") && get_boolean(n, "VoxBred").unwrap_or(false);
                        if matches!(kind, MobKind::Wolf | MobKind::Ocelot | MobKind::MushroomCow | MobKind::Horse) {
                            // PassiveEntity.setBreedingAge: the baby's size
                            m.living.baby = m.age < 0;
                            let (w, h) = match kind {
                                MobKind::Wolf | MobKind::Ocelot => (0.6f32, 0.8f32),
                                MobKind::Horse => (1.4f32, 1.6f32),
                                _ => (0.9f32, 1.3f32),
                            };
                            let mut scale = if m.living.baby { 0.5f32 } else { 1.0f32 };
                            if kind == MobKind::Horse && m.living.baby {
                                scale = 0.5f32 + (-24000 - m.age) as f32 / -24000.0f32 * 0.5f32;
                            }
                            m.base.set_size(w * scale, h * scale);
                        }
                    }
                    _ => {}
                }
                if kind == MobKind::Villager {
                    // PassiveEntity.readCustomNbt: setBreedingAge (the baby's size); VillagerEntity.readCustomNbt
                    m.age = get_int(n, "Age").ok()?;
                    m.living.baby = m.age < 0;
                    let scale = if m.living.baby { 0.5f32 } else { 1.0f32 };
                    m.base.set_size(0.6f32 * scale, 1.8f32 * scale);
                    m.vil.profession = get_int(n, "Profession").ok()?;
                    m.vil.riches = get_int(n, "Riches").ok()?;
                    if n.contains("Offers") {
                        m.vil.offers = crate::village::offers_from_nbt(n.get_compound("Offers")?);
                        assert!(m.vil.offers.is_some(), "a villager's offers with an unregistered item are not ported");
                    }
                    self.read_vox_compound(n, &mut m.vil);
                }
                match kind {
                    MobKind::Sheep => {
                        m.living.loot = Loot::Sheep { sheared: get_boolean(n, "Sheared").ok()?, color: get_byte(n, "Color").ok()? as i32 & 15 };
                    }
                    MobKind::Pig => m.living.loot = Loot::Pig { saddled: get_boolean(n, "Saddle").ok()? },
                    MobKind::Horse => {
                        // HorseBaseEntity.readCustomNbt
                        let h = m.living.horse.as_mut().expect("a horse");
                        h.set_flag(32, get_boolean(n, "EatingHaystack").ok()?);
                        h.set_flag(16, get_boolean(n, "Bred").ok()?);
                        h.set_flag(8, get_boolean(n, "ChestedHorse").ok()?);
                        h.has_bred = get_boolean(n, "HasReproduced").ok()?;
                        // (setType: `(byte)type` in the synced data, read back as a signed byte)
                        h.htype = get_int(n, "Type").ok()? as i8 as i32;
                        h.variant = get_int(n, "Variant").ok()?;
                        h.temper = get_int(n, "Temper").ok()?;
                        h.set_flag(2, get_boolean(n, "Tame").ok()?);
                        if n.contains("OwnerName") {
                            h.owner = get_string(n, "OwnerName").ok()?.to_string();
                        }
                        // (the legacy "Speed" attribute does not exist: the lookup finds nothing)
                        if h.flag(8) {
                            let list = get_list(n, "Items").ok()?;
                            crate::world::World::horse_update_inventory(&mut m.living);
                            let h = m.living.horse.as_mut().expect("a horse");
                            for e in &list.elements {
                                let Nbt::Compound(c) = e else { return None };
                                let slot = get_byte(c, "Slot").ok()? as i32 & 255;
                                if slot >= 2 && (slot as usize) < h.inventory.len() {
                                    h.inventory[slot as usize] = capped(read_item_stack_pub(c).ok()?);
                                }
                            }
                        }
                        let h = m.living.horse.as_mut().expect("a horse");
                        if n.contains("ArmorItem") {
                            let c = get_compound(n, "ArmorItem").ok()?;
                            if let Some(st) = read_item_stack_pub(&c).ok()? {
                                if crate::world::is_horse_armor(st.id) {
                                    h.inventory[1] = capped(Some(st));
                                }
                            }
                        }
                        if n.contains("SaddleItem") {
                            let c = get_compound(n, "SaddleItem").ok()?;
                            if let Some(st) = read_item_stack_pub(&c).ok()? {
                                if st.id == 329 {
                                    h.inventory[0] = capped(Some(st));
                                }
                            }
                        } else if get_boolean(n, "Saddle").unwrap_or(false) {
                            h.inventory[0] = Some(crate::item::ItemStack::new(329, 1, 0));
                        }
                        crate::world::World::horse_update_saddle(&mut m.living);
                    }
                    MobKind::Wolf => {
                        // TameableEntity.readCustomNbt, WolfEntity.readCustomNbt
                        let owner = get_string(n, "Owner").ok()?.to_string();
                        if !owner.is_empty() {
                            m.tame.owner = owner;
                            m.tame.tamed = true;
                            // WolfEntity.setTamed(true): the maxHealth base becomes 20 (after the attributes of the tag were read; the
                            // health already read stays as it was clamped)
                            if m.living.health_base.is_some() {
                                m.living.health_base = Some(20.0);
                            }
                            m.living.max_health = crate::entity::attribute_value(20.0, &m.living.health_mods) as f32;
                        }
                        let sitting = get_boolean(n, "Sitting").ok()?;
                        m.living.sit_enabled = sitting;
                        m.tame.sitting = sitting;
                        m.tame.angry = get_boolean(n, "Angry").ok()?;
                        if n.contains("CollarColor") {
                            m.tame.collar = get_byte(n, "CollarColor").ok()? as i32 & 15;
                        }
                    }
                    MobKind::Ocelot => {
                        // TameableEntity.readCustomNbt, OcelotEntity.readCustomNbt
                        let owner = get_string(n, "Owner").ok()?.to_string();
                        if !owner.is_empty() {
                            m.tame.owner = owner;
                            m.tame.tamed = true;
                        }
                        let sitting = get_boolean(n, "Sitting").ok()?;
                        m.living.sit_enabled = sitting;
                        m.tame.sitting = sitting;
                        // (setCatVariant: `(byte)variant` in the synced data, read back as a signed byte)
                        m.tame.variant = get_int(n, "CatType").ok()? as i8 as i32;
                    }
                    MobKind::IronGolem => m.living.golem_player_created = get_boolean(n, "PlayerCreated").ok()?,
                    MobKind::Ghast => {
                        if n.contains("ExplosionPower") {
                            m.ghast.fireball_strength = get_int(n, "ExplosionPower").ok()?;
                        }
                    }
                    // SlimeEntity.readCustomNbt: setSize(Size + 1)
                    MobKind::Slime | MobKind::MagmaCube => Self::slime_set_size(&mut m, get_int(n, "Size").ok()?.wrapping_add(1)),
                    MobKind::Zombie | MobKind::ZombiePigman => {
                        // ZombieEntity.readCustomNbt: setBaby / setType / setConversionTime (the status event 16 reaches nobody: the
                        // entity is not tracked yet)
                        if get_boolean(n, "IsBaby").ok()? {
                            self.zombie_set_baby(&mut m);
                        }
                        if get_boolean(n, "IsVillager").ok()? {
                            m.zombie_villager = true;
                            self.read_vox_compound(n, &mut m.vil);
                        }
                        if n.contains("ConversionTime") && get_int(n, "ConversionTime").ok()? > -1 {
                            let time = get_int(n, "ConversionTime").ok()?;
                            self.zombie_start_conversion(&mut m, time, false);
                        }
                        if kind == MobKind::ZombiePigman {
                            // ZombiePigmanEntity.readCustomNbt: getShort("Anger") (0 when missing)
                            m.pigman.anger = get_short(n, "Anger").unwrap_or(0) as i32;
                        }
                    }
                    MobKind::Skeleton => {
                        if n.contains("SkeletonType") {
                            // SkeletonEntity.readCustomNbt: setType(type), then updateAttackType()
                            let t = get_byte(n, "SkeletonType").ok()? as i32;
                            Self::skeleton_set_type(&mut m, t);
                        }
                        let sword = m.living.equipment[0].clone();
                        Self::mob_set_equipment(&mut m, 0, sword);
                    }
                    // WitherEntity.readCustomNbt: setInvulnerabilityTimer(getInt("Invul"))
                    MobKind::Wither => {
                        m.living.wither.as_mut().expect("a wither").invulnerability = get_int(n, "Invul").unwrap_or(0);
                    }
                    MobKind::Enderman => {
                        // (setCarriedBlock / setCarriedBlockMetadata: `(byte)(v & 0xFF)` in the synced data, read back as a signed byte)
                        m.ender.carried_block = (get_short(n, "carried").ok()? as i32 & 0xFF) as u8 as i8 as i32;
                        m.ender.carried_meta = (get_short(n, "carriedData").ok()? as i32 & 0xFF) as u8 as i8 as i32;
                    }
                    MobKind::Creeper => {
                        m.creeper_powered = get_boolean(n, "powered").ok()?;
                        if n.contains("Fuse") {
                            m.creeper_fuse_time = get_short(n, "Fuse").ok()? as i32;
                        }
                        if n.contains("ExplosionRadius") {
                            m.creeper_radius = get_byte(n, "ExplosionRadius").ok()? as i32;
                        }
                    }
                    _ => {}
                }
                if n.contains(crate::world::variants::NBT_KEY) {
                    let key = get_string(n, crate::world::variants::NBT_KEY).ok()?.to_string();
                    let crate::entity::PathMob { base, living, targets, .. } = &mut m;
                    self.attach_variant(base, living, Some(&mut **targets), &key);
                }
                (Entity::PathMob(Box::new(m)), py)
            }
            "MinecartRideable" | "MinecartChest" | "MinecartFurnace" | "MinecartTNT" | "MinecartHopper" | "MinecartSpawner" => {
                let variant = match id.as_str() {
                    "MinecartRideable" => 0,
                    "MinecartChest" => 1,
                    "MinecartFurnace" => 2,
                    "MinecartTNT" => 3,
                    "MinecartSpawner" => 4,
                    _ => 5,
                };
                let mut m = crate::entity::MinecartEntity::bare(variant, seed);
                let py = read_base(&mut m.base, &mut last, n)?;
                // MinecartEntity.readCustomNbt
                if get_boolean(n, "CustomDisplayTile").unwrap_or(false) {
                    // setDisplayBlock(DisplayTile): the metadata half stays what the cart shows by default (a furnace cart's 2) ...
                    let gi = |k: &str| if n.contains(k) { get_int(n, k).ok() } else { Some(0) };
                    let meta = m.display_block_meta();
                    m.display_data = gi("DisplayTile")? & 65535 | meta.wrapping_shl(16);
                    m.custom_display = true;
                    // ... setDisplayBlockMetadata(DisplayData): the block (none when it does not exist) and the new metadata ...
                    let block = m.display_block().unwrap_or(0);
                    m.display_data = block & 65535 | gi("DisplayData")?.wrapping_shl(16);
                    // ... setDisplayBlockOffset(DisplayOffset)
                    m.display_offset = gi("DisplayOffset")?;
                }
                if n.contains("CustomName") && !get_string(n, "CustomName").ok()?.to_string().is_empty() {
                    m.custom_name = Some(get_string(n, "CustomName").ok()?.to_string());
                }
                if matches!(variant, 1 | 5) {
                    // InventoryMinecartEntity.readCustomNbt
                    let size = if variant == 1 { 27 } else { 5 };
                    m.items = vec![None; size];
                    for e in &get_list(n, "Items").ok()?.elements {
                        let Nbt::Compound(c) = e else { return None };
                        let slot = (get_byte(c, "Slot").ok()? as i32) & 255;
                        if (0..size as i32).contains(&slot) {
                            m.items[slot as usize] = read_item_stack_pub(c).ok()?;
                        }
                    }
                }
                match variant {
                    // FurnaceMinecartEntity.readCustomNbt
                    2 => {
                        m.push_x = get_double(n, "PushX").ok()?;
                        m.push_z = get_double(n, "PushZ").ok()?;
                        m.fuel = get_short(n, "Fuel").ok()? as i32;
                    }
                    // TntMinecartEntity.readCustomNbt
                    3 => {
                        if n.contains("TNTFuse") {
                            m.fuse_ticks = get_int(n, "TNTFuse").ok()?;
                        }
                    }
                    // HopperMinecartEntity.readCustomNbt
                    _ if variant == 5 => m.transfer_cooldown = get_int(n, "TransferCooldown").ok()?,
                    _ => {}
                }
                // SpawnerMinecartEntity.readCustomNbt: `spawner.readNbt(nbt)` after the cart's own fields
                if variant == 4 {
                    crate::chunk::read_spawner_nbt(m.spawner.get_or_insert_with(Default::default), n).ok()?;
                }
                (Entity::Minecart(m), py)
            }
            "Boat" => {
                let mut b = crate::entity::BoatEntity::bare(seed);
                let py = read_base(&mut b.base, &mut last, n)?;
                // (`bp_leads`: a led boat's tag; the boat resolves it in its first tick, and lets it go if the switch is off)
                if n.contains("Leash") {
                    b.leash_nbt = Some(get_compound(n, "Leash").ok()?);
                    b.leashed = true;
                }
                (Entity::Boat(b), py)
            }
            "Painting" | "ItemFrame" => {
                use crate::entity::{HangingEntity, HangingKind, MOTIVES};
                let mut h = HangingEntity::bare(id == "Painting", seed);
                let py = read_base(&mut h.base, &mut last, n)?;
                if let Some(art) = (id == "Painting").then(|| n.get_compound(crate::custom_art::tag::KEY)).flatten() {
                    // (F6: the simulated older build has no Custom Painting: the entity is kept raw)
                    if crate::fallback::older_build() {
                        return None;
                    }
                    // CUSTOM-ART: a Custom Painting (a tag that does not check out loses the entity, like a motive that cannot be read)
                    h.kind = HangingKind::CustomPainting { art: crate::custom_art::tag::PaintingTag::from_nbt(art)? };
                } else if id == "Painting" {
                    // PaintingEntity.readCustomNbt: the last motive of that name, Kebab by default
                    let name = get_string(n, "Motive").ok()?.to_string();
                    let mut motive = None;
                    for (i, m) in MOTIVES.iter().enumerate() {
                        if m.0 == name {
                            motive = Some(i);
                        }
                    }
                    h.kind = HangingKind::Painting { motive: Some(motive.unwrap_or(0)) };
                } else {
                    // ItemFrameEntity.readCustomNbt
                    let item = if n.contains("Item") { get_compound(n, "Item").ok()? } else { NbtCompound::new() };
                    if !item.is_empty() {
                        let stack = read_item_stack_pub(&item).ok()?.expect("NullPointerException: an item frame holding an unknown item");
                        h.set_display_item(&stack);
                        if let HangingKind::ItemFrame { rotation, drop_chance, .. } = &mut h.kind {
                            *rotation = (get_byte(n, "ItemRotation").ok()? as i32) % 4;
                            if n.contains("ItemDropChance") {
                                *drop_chance = get_float(n, "ItemDropChance").ok()?;
                            }
                        }
                    }
                }
                // DecorationEntity.readCustomNbt
                h.dir = if n.contains("Direction") {
                    get_byte(n, "Direction").ok()? as i32
                } else {
                    match get_byte(n, "Dir").unwrap_or(0) {
                        0 => 2,
                        1 => 1,
                        2 => 0,
                        3 => 3,
                        _ => h.dir,
                    }
                };
                h.block_x = get_int(n, "TileX").ok()?;
                h.block_y = get_int(n, "TileY").ok()?;
                h.block_z = get_int(n, "TileZ").ok()?;
                h.set_direction(h.dir);
                (Entity::Hanging(h), py)
            }
            _ => return None,
        };
        // Entity.readNbt: the previous positions and angles, the rotation
        let mut entity = entity;
        let (yaw, pitch) = pitch_yaw;
        match &mut entity {
            Entity::Item(_) | Entity::FallingBlock(_) | Entity::PrimedTnt(_) | Entity::XpOrb(_) => {}
            Entity::Firework(f) => {
                f.last_yaw = yaw;
                f.last_pitch = pitch;
                f.pitch = pitch % 360.0f32;
            }
            Entity::PathMob(c) => {
                // (`Entity.readNbt`: `shouldSetPositionOnLoad()` - `setPosition` once more after `readCustomNbt`, which resized a baby)
                c.base.set_position(c.base.x, c.base.y, c.base.z);
                c.living.last_x = last[0];
                c.living.last_y = last[1];
                c.living.last_z = last[2];
                c.living.last_yaw = yaw;
                c.living.last_pitch = pitch;
                c.living.pitch = pitch % 360.0f32;
            }
            Entity::Bat(b) => {
                b.living.last_x = last[0];
                b.living.last_y = last[1];
                b.living.last_z = last[2];
                b.living.last_yaw = yaw;
                b.living.last_pitch = pitch;
                b.living.pitch = pitch % 360.0f32;
            }
            Entity::Arrow(a) => {
                a.last_yaw = yaw;
                a.last_pitch = pitch;
                a.pitch = pitch % 360.0f32;
            }
            Entity::Thrown(t) => {
                t.last_yaw = yaw;
                t.last_pitch = pitch;
                t.pitch = pitch % 360.0f32;
            }
            Entity::Fireball(f) => {
                f.last_yaw = yaw;
                f.last_pitch = pitch;
                f.pitch = pitch % 360.0f32;
            }
            Entity::EnderEye(e) => {
                e.last_yaw = yaw;
                e.last_pitch = pitch;
                e.pitch = pitch % 360.0f32;
            }
            Entity::Crystal(_) => {}
            Entity::Bobber(_) => unreachable!("a fishing bobber is not loaded"),
            Entity::Minecart(m) => {
                m.last_x = last[0];
                m.last_y = last[1];
                m.last_z = last[2];
                m.last_yaw = yaw;
                m.last_pitch = pitch;
                m.pitch = pitch % 360.0f32;
            }
            Entity::Boat(b) => {
                b.last_x = last[0];
                b.last_y = last[1];
                b.last_z = last[2];
                b.last_yaw = yaw;
                b.last_pitch = pitch;
                b.pitch = pitch % 360.0f32;
            }
            // (setDirection set the yaw and its previous value)
            Entity::Hanging(_) => {}
            Entity::Player(_) => unreachable!(),
        }
        // the constructor took the next entity Random seed and network id
        self.entity_randoms += 1;
        entity.base_mut().network_id = self.next_network_id;
        self.next_network_id += 1;
        // (an ender dragon's seven parts are entities too, made after its own: seven more Randoms and network ids, as in
        // `add_entity_id`)
        if matches!(&entity, Entity::PathMob(m) if m.kind == MobKind::EnderDragon) {
            self.entity_randoms += 7;
            self.next_network_id += 7;
        }
        Some(entity)
    }
}

/// `Entity.writeNbtWithoutId` of a player (`AlphaWorldStorage.savePlayerData`): the shared base, `LivingEntity`'s
/// tags, `PlayerEntity`'s (inventory, xp, score, food, abilities, ender items) and `ServerPlayerEntity`'s game type.
pub fn write_player(p: &crate::entity::PlayerEntity) -> NbtCompound {
    let b = &p.base;
    let l = &p.living;
    let mut n = NbtCompound::new();
    n.put("Pos", doubles(&[b.x, b.y + b.eye_height_sneak_offset as f64, b.z]));
    n.put("Motion", doubles(&[b.velocity_x, b.velocity_y, b.velocity_z]));
    n.put("Rotation", floats(&[b.yaw, l.pitch]));
    n.put("FallDistance", Nbt::Float(b.fall_distance));
    n.put("Fire", Nbt::Short(b.on_fire_timer as i16));
    n.put("Air", Nbt::Short(l.breath as i16));
    put_bool(&mut n, "OnGround", b.on_ground);
    n.put("Dimension", Nbt::Int(b.dimension));
    put_bool(&mut n, "Invulnerable", b.invulnerable);
    n.put("PortalCooldown", Nbt::Int(b.portal_cooldown));
    n.put("UUIDMost", Nbt::Long(b.uuid.0));
    n.put("UUIDLeast", Nbt::Long(b.uuid.1));
    // LivingEntity.writeCustomNbt
    n.put("HealF", Nbt::Float(l.health));
    n.put("Health", Nbt::Short(java_short((l.health as f64).ceil())));
    n.put("HurtTime", Nbt::Short(l.damaged_timer as i16));
    n.put("DeathTime", Nbt::Short(l.death_ticks as i16));
    n.put("AttackTime", Nbt::Short(l.attack_timer as i16));
    n.put("AbsorptionAmount", Nbt::Float(l.absorption));
    // the player's attributes in registration order: LivingEntity's three, then attackDamage (base 1); the armour's modifiers
    // come off them for the save (`getEquipment()` of a player is its armour)
    let mut without = l.clone();
    let mut attack = p.attack_mods.clone();
    for s in p.inventory.armor.iter().flatten() {
        crate::item_attrs::swap_equipment(&mut without, Some(&mut attack), crate::item_attrs::Registered::PLAYER, Some(s), None);
    }
    let attrs = vec![
        // (a Health Boost effect is a modifier of the maximum health: the base stays what it was)
        ("generic.maxHealth", l.max_health_base(), (*without.health_mods).clone()),
        ("generic.knockbackResistance", l.kb_base, (*without.kb_mods).clone()),
        // (the sprinting boost is not serialized (`setSerialize(false)`): a Modifiers list is written, without it)
        ("generic.movementSpeed", l.movement_speed, (*without.speed_mods).clone()),
        ("generic.attackDamage", p.attack_base, attack),
    ];
    let list = attribute_list(&attrs);
    n.put("Attributes", list);
    put_active_effects(&mut n, l);
    // PlayerEntity.writeCustomNbt
    let mut inv = NbtList::new();
    for (i, s) in p.inventory.items.iter().enumerate() {
        if let Some(s) = s {
            let mut c = NbtCompound::new();
            c.put("Slot", Nbt::Byte(i as i8));
            s.write_nbt(&mut c);
            inv.add(Nbt::Compound(c));
        }
    }
    for (i, s) in p.inventory.armor.iter().enumerate() {
        if let Some(s) = s {
            let mut c = NbtCompound::new();
            c.put("Slot", Nbt::Byte((i + 100) as i8));
            s.write_nbt(&mut c);
            inv.add(Nbt::Compound(c));
        }
    }
    n.put("Inventory", Nbt::List(inv));
    n.put("SelectedItemSlot", Nbt::Int(p.selected_slot));
    put_bool(&mut n, "Sleeping", p.living.sleeping);
    n.put("SleepTimer", Nbt::Short(p.sleeping_time as i16));
    n.put("XpP", Nbt::Float(p.xp_progress));
    n.put("XpLevel", Nbt::Int(p.xp_level));
    n.put("XpTotal", Nbt::Int(p.xp));
    n.put("Score", Nbt::Int(p.score));
    if let Some((x, y, z)) = p.spawn_point {
        n.put("SpawnX", Nbt::Int(x));
        n.put("SpawnY", Nbt::Int(y));
        n.put("SpawnZ", Nbt::Int(z));
        put_bool(&mut n, "SpawnForced", p.respawn_forced);
    }
    n.put("foodLevel", Nbt::Int(p.food_level));
    n.put("foodTickTimer", Nbt::Int(p.starvation_timer));
    n.put("foodSaturationLevel", Nbt::Float(p.saturation));
    n.put("foodExhaustionLevel", Nbt::Float(p.exhaustion));
    let a = &p.abilities;
    let mut ab = NbtCompound::new();
    put_bool(&mut ab, "invulnerable", a.invulnerable);
    put_bool(&mut ab, "flying", a.flying);
    put_bool(&mut ab, "mayfly", a.allow_flying);
    put_bool(&mut ab, "instabuild", a.creative_mode);
    put_bool(&mut ab, "mayBuild", a.may_build);
    ab.put("flySpeed", Nbt::Float(a.fly_speed));
    ab.put("walkSpeed", Nbt::Float(a.walk_speed));
    n.put("abilities", Nbt::Compound(ab));
    // EnderChestInventory.toNbt
    let mut ender = NbtList::new();
    for (i, s) in p.ender_items.iter().enumerate() {
        if let Some(s) = s {
            let mut c = NbtCompound::new();
            c.put("Slot", Nbt::Byte(i as i8));
            s.write_nbt(&mut c);
            ender.add(Nbt::Compound(c));
        }
    }
    n.put("EnderItems", Nbt::List(ender));
    // ServerPlayerEntity.writeCustomNbt
    n.put("playerGameType", Nbt::Int(p.game_mode));
    n
}

/// `Entity.readNbt` of a player's save data into the freshly made player (`PlayerManager.load` on login): the base,
/// `LivingEntity`'s and `PlayerEntity`'s tags, the game type. None for data the port does not read.
pub fn read_player(p: &mut crate::entity::PlayerEntity, n: &NbtCompound) -> Option<()> {
    let mut last = [0.0f64; 3];
    let (yaw, pitch) = read_base(&mut p.base, &mut last, n)?;
    p.living.last_x = last[0];
    p.living.last_y = last[1];
    p.living.last_z = last[2];
    p.living.last_yaw = yaw;
    p.living.last_pitch = pitch;
    p.living.pitch = pitch % 360.0f32;
    p.living.breath = get_short(n, "Air").ok()? as i32;
    p.living.attack_damage = Some(p.attack_base);
    p.living.attack_mods = std::mem::take(&mut p.attack_mods).into();
    read_living(&mut p.living, n, false)?;
    // (the player keeps its attack damage attribute apart from the LivingBase: `read_living` put it where a mob's goes)
    if let Some(base) = p.living.attack_damage.take() {
        p.attack_base = base;
    }
    p.attack_mods = std::mem::take(&mut p.living.attack_mods);
    // PlayerEntity.readCustomNbt
    let mut inv = crate::inventory::PlayerInventory::default();
    for e in &get_list(n, "Inventory").ok()?.elements {
        let Nbt::Compound(c) = e else { return None };
        let slot = (get_byte(c, "Slot").ok()? as i32) & 255;
        if let Some(s) = read_item_stack_pub(c).ok()? {
            if (0..36).contains(&slot) {
                inv.items[slot as usize] = Some(s);
            } else if (100..104).contains(&slot) {
                inv.armor[(slot - 100) as usize] = Some(s);
            }
        }
    }
    p.inventory = inv;
    p.selected_slot = get_int(n, "SelectedItemSlot").ok()?;
    let sleeping = get_boolean(n, "Sleeping").ok()?;
    p.sleeping_time = get_short(n, "SleepTimer").ok()? as i32;
    // (a sleeper is woken by `World::player_read_asleep` as soon as the data is read: it needs the world)
    p.living.sleeping = sleeping;
    p.xp_progress = get_float(n, "XpP").ok()?;
    p.xp_level = get_int(n, "XpLevel").ok()?;
    p.xp = get_int(n, "XpTotal").ok()?;
    p.score = get_int(n, "Score").ok()?;
    if n.contains("SpawnX") && n.contains("SpawnY") && n.contains("SpawnZ") {
        p.spawn_point = Some((get_int(n, "SpawnX").ok()?, get_int(n, "SpawnY").ok()?, get_int(n, "SpawnZ").ok()?));
        p.respawn_forced = get_boolean(n, "SpawnForced").ok()?;
    }
    // PlayerEntity.readCustomNbt: EnderChestInventory.readNbt (setItem caps a stack at the inventory's 64)
    if n.contains("EnderItems") {
        p.ender_items = vec![None; 27];
        for e in &get_list(n, "EnderItems").ok()?.elements {
            let Nbt::Compound(c) = e else { return None };
            let slot = (get_byte(c, "Slot").ok()? as i32) & 255;
            if (0..27).contains(&slot) {
                let mut st = read_item_stack_pub(c).ok()?;
                if let Some(s) = st.as_mut() {
                    s.size = s.size.min(64);
                }
                p.ender_items[slot as usize] = st;
            }
        }
    }
    // HungerManager.readNbt (when foodLevel is there)
    if n.contains("foodLevel") {
        p.food_level = get_int(n, "foodLevel").ok()?;
        p.starvation_timer = get_int(n, "foodTickTimer").ok()?;
        p.saturation = get_float(n, "foodSaturationLevel").ok()?;
        p.exhaustion = get_float(n, "foodExhaustionLevel").ok()?;
    }
    // PlayerAbilities.readNbt (when abilities is there)
    if n.contains("abilities") {
        let a = get_compound(n, "abilities").ok()?;
        let ab = &mut p.abilities;
        ab.invulnerable = get_boolean(&a, "invulnerable").ok()?;
        ab.flying = get_boolean(&a, "flying").ok()?;
        ab.allow_flying = get_boolean(&a, "mayfly").ok()?;
        ab.creative_mode = get_boolean(&a, "instabuild").ok()?;
        if a.contains("flySpeed") {
            ab.fly_speed = get_float(&a, "flySpeed").ok()?;
            ab.walk_speed = get_float(&a, "walkSpeed").ok()?;
        }
        if a.contains("mayBuild") {
            ab.may_build = get_boolean(&a, "mayBuild").ok()?;
        }
    }
    // ServerPlayerEntity: the saved game type (the server does not force its own)
    // (`setGameMode(GameMode.byId(id))`: the mode's `apply(abilities)` follows what the abilities compound said)
    if n.contains("playerGameType") {
        p.game_mode = crate::entity::PlayerEntity::game_mode_by_id(get_int(n, "playerGameType").ok()?);
        p.apply_game_mode();
    }
    Some(())
}
