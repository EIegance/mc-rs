//! Entity variants of content packs on the server (ST-5): putting a variant on a mob (size, AI preset, sounds, attribute modifiers with fixed UUIDs),
//! the spawn rules joining the natural spawner's lists, `/summon`, the variant's drops and the NBT round trip. The data is `crate::variants`.
//!
//! A world without variants (`World::variants` is `None`) never gets here: the spawner, the death and the loading of a mob take their vanilla paths
//! and draw the same random numbers as before.

use super::dmd::set_modifier;
use super::*;
use crate::entity::{attribute_value, BatEntity, Entity, EntityBase, LivingBase, PathMob, TargetGoal, TargetSelector};
use crate::variants::{SoundChoice, Variant, VariantTable, VariantTag};
use mc_content::entities::{Ai, Attributes, SpawnList};
use std::sync::Arc;

/// The five modifier UUIDs as `(most, least)` significant bits (a set of their own: not Dynamic Mob Difficulty's, not the biomes').
pub const HEALTH_UUID: (i64, i64) = (0x3e5a_91c4_7d02_4b18_u64 as i64, 0x8f6d_1a73_c2e5_b094_u64 as i64);
pub const DAMAGE_UUID: (i64, i64) = (0x91d4_20be_6a37_4f55_u64 as i64, 0xb2c8_73e1_0d4a_96f7_u64 as i64);
pub const SPEED_UUID: (i64, i64) = (0xc7b3_5e18_f294_4a60_u64 as i64, 0x84a1_d96c_3b0e_725f_u64 as i64);
pub const FOLLOW_UUID: (i64, i64) = (0x2a68_f0d5_91c3_4e87_u64 as i64, 0xa5e9_3c47_b8d1_0f26_u64 as i64);
pub const KNOCKBACK_UUID: (i64, i64) = (0x6f13_b8a2_e450_4d9c_u64 as i64, 0x97d0_52f8_1ac6_e43b_u64 as i64);

pub const HEALTH_NAME: &str = "Variant health";
pub const DAMAGE_NAME: &str = "Variant damage";
pub const SPEED_NAME: &str = "Variant speed";
pub const FOLLOW_NAME: &str = "Variant follow range";
pub const KNOCKBACK_NAME: &str = "Variant knockback resistance";

/// The NBT string that names a mob's variant.
pub const NBT_KEY: &str = "McsVariant";

/// Puts the variant's attribute modifiers on a mob (replacing the ones a first call put there, found by their UUIDs). A multiplier of exactly 1
/// adds no modifier; the default [`Attributes`] take them all off. `heal`: a fresh mob is healed to its new maximum health, a loaded one keeps its
/// health (cut to the maximum).
pub fn apply_attributes(l: &mut LivingBase, a: &Attributes, heal: bool) {
    let base = l.max_health_base();
    l.health_base = Some(base);
    let health = if a.health_value > 0.0 && base > 0.0 { a.health_value / base } else { a.health };
    if set_modifier(&mut l.health_mods, HEALTH_UUID, HEALTH_NAME, 2, health - 1.0) {
        l.max_health = attribute_value(base, &l.health_mods) as f32;
        if heal || l.health > l.max_health {
            l.set_health(l.max_health);
        }
    }
    if l.attack_damage.is_some() {
        set_modifier(&mut l.attack_mods, DAMAGE_UUID, DAMAGE_NAME, 2, a.damage - 1.0);
    }
    if set_modifier(&mut l.speed_mods, SPEED_UUID, SPEED_NAME, 2, a.speed - 1.0) {
        l.speed_dirty = true;
    }
    set_modifier(&mut l.follow_mods, FOLLOW_UUID, FOLLOW_NAME, 2, a.follow_range - 1.0);
    if set_modifier(&mut l.kb_mods, KNOCKBACK_UUID, KNOCKBACK_NAME, 0, a.knockback_resistance) {
        l.kb_resist = attribute_value(l.kb_base, &l.kb_mods).min(1.0);
    }
}

/// `setSize` times the scale at the same position (a freshly made mob: its size is the base mob's).
fn scale_size(e: &mut EntityBase, scale: f32) {
    if scale == 1.0 {
        return;
    }
    let (x, y, z) = (e.x, e.y, e.z);
    e.set_size(e.width * scale, e.height * scale);
    e.set_position(x, y, z);
}

/// The AI preset on a goal-AI mob's target selector.
fn apply_ai(t: &mut TargetSelector, ai: Ai) {
    match ai {
        Ai::Default => {}
        Ai::Passive => {
            t.goals.clear();
            t.active.clear();
        }
        Ai::Neutral => {
            t.goals.retain(|g| matches!(g.1, TargetGoal::Revenge { .. }));
            t.active.clear();
        }
    }
}

/// Everything of a variant but its attribute modifiers, on a freshly made mob: the tag, the size, the AI preset, the sounds, the experience.
fn prepare(e: &mut EntityBase, l: &mut LivingBase, targets: Option<&mut TargetSelector>, v: &Variant) {
    l.variant = Some(v.tag.clone());
    scale_size(e, v.tag.scale);
    if let Some(t) = targets {
        apply_ai(t, v.tag.ai);
    }
    match v.hurt {
        SoundChoice::Base => {}
        SoundChoice::Silent => l.hurt_sound = None,
        SoundChoice::Named(n) => l.hurt_sound = Some(n),
    }
    match v.death {
        SoundChoice::Base => {}
        SoundChoice::Silent => l.death_sound = None,
        SoundChoice::Named(n) => l.death_sound = Some(n),
    }
    match v.tag.idle {
        SoundChoice::Base => {}
        SoundChoice::Silent => l.has_ambient_sound = false,
        SoundChoice::Named(_) => l.has_ambient_sound = true,
    }
    if v.xp >= 0 {
        l.xp_drop = v.xp;
    }
}

/// [`prepare`] for an entity that is a mob.
pub(super) fn prepare_entity(e: &mut Entity, v: &Variant) {
    match e {
        Entity::PathMob(m) => {
            let PathMob { base, living, targets, .. } = &mut **m;
            prepare(base, living, Some(&mut **targets), v);
        }
        Entity::Bat(b) => prepare(&mut b.base, &mut b.living, None, v),
        _ => {}
    }
}

fn living_of_mut(e: &mut Entity) -> Option<&mut LivingBase> {
    match e {
        Entity::PathMob(m) => Some(&mut m.living),
        Entity::Bat(b) => Some(&mut b.living),
        _ => None,
    }
}

impl World {
    /// The variants of the world's content packs (`None` = vanilla). A world with an empty table keeps `None`.
    pub fn set_variants(&mut self, t: Option<Arc<VariantTable>>) {
        self.variants = t.filter(|t| !t.is_empty());
    }

    /// The active variant a mob's tag names, if the world has it.
    pub fn variant_of(&self, l: &LivingBase) -> Option<Arc<Variant>> {
        let tag = l.variant.as_ref().filter(|t| t.active)?;
        self.variants.as_ref()?.get(&tag.key).cloned()
    }

    /// The spawn entries the packs' rules add to a vanilla list at (x, y, z): `(variant key, weight, 1, group size)`. The biome is the band
    /// biome of the cell, else the column's. The light is the block light level at the spot.
    pub(super) fn variant_spawn_entries(&mut self, list: SpawnList, x: i32, y: i32, z: i32, biome: i32) -> Vec<(&'static str, i32, i32, i32)> {
        let Some(t) = self.variants.clone() else { return Vec::new() };
        let biome = self.band_id_at(x, y, z).map_or(biome, i32::from);
        let night = self.ambient_darkness >= 4;
        let mut light: Option<i32> = None;
        let mut out = Vec::new();
        for r in t.rules() {
            if r.list != list || !r.allows(self.dimension, biome, y, night) {
                continue;
            }
            if r.light != (0, 15) {
                let lv = *light.get_or_insert_with(|| self.get_raw_brightness(x, y, z));
                if lv < r.light.0 || lv > r.light.1 {
                    continue;
                }
            }
            out.push((r.key, r.weight, 1, r.group));
        }
        out
    }

    /// The attribute modifiers of the variant a spawned mob carries (when the key is `key`): healed to the new maximum.
    pub(super) fn variant_attributes_of(&mut self, id: u64, key: &str) {
        let Some(t) = self.variants.clone() else { return };
        let Some(v) = t.get(key) else { return };
        if let Some(l) = self.entity_map.get_mut(&id).and_then(living_of_mut) {
            if l.variant.as_ref().is_some_and(|tag| tag.key == key) {
                apply_attributes(l, &v.attrs, true);
            }
        }
    }

    /// A mob read from NBT with a `McsVariant` tag: the variant when the world has it (the pack's numbers applied again, so an edited pack takes
    /// effect), else the plain base mob with an inert tag (the modifiers of the pack are taken off; the tag is kept, so the pack coming back
    /// restores the variant).
    pub(crate) fn attach_variant(&mut self, e: &mut EntityBase, l: &mut LivingBase, targets: Option<&mut TargetSelector>, key: &str) {
        let found = self.variants.as_ref().and_then(|t| t.get(key)).cloned();
        match found {
            Some(v) => {
                prepare(e, l, targets, &v);
                apply_attributes(l, &v.attrs, false);
            }
            None => {
                l.variant = Some(Arc::new(VariantTag::inert(key)));
                apply_attributes(l, &Attributes::default(), false);
            }
        }
    }

    /// The variant's drops, rolled with the mob's own Random (an item is dropped with its chance, a count between min and max); no draw is made
    /// for a certain drop or a fixed count.
    pub(super) fn variant_drops(&mut self, e: &EntityBase, l: &mut LivingBase, v: &Variant, by_player: bool, looting: i32) {
        let mut stacks = Vec::new();
        for d in &v.drops {
            if d.chance < 1.0 && l.random.next_double() >= d.chance {
                continue;
            }
            let n = if d.max > d.min { d.min + l.random.next_int_bounded(d.max - d.min + 1) } else { d.min };
            if n > 0 {
                stacks.push(crate::item::ItemStack::new(d.item, n, d.damage));
            }
        }
        // (ST-6) the variant's loot table, rolled with the mob's own Random after the list above
        if !v.loot_table.is_empty() {
            if let Some(h) = self.loot_lookup(&v.loot_table) {
                let ctx = Self::drop_context(e, l, by_player, looting);
                stacks.extend(h.drops(&l.random, &ctx));
            }
        }
        for s in stacks {
            self.entity_drop_stack(e, s, 0.0);
        }
    }

    /// `/summon pack:name x y z`: a mob of the variant, made like a spawn egg's (placed at a random yaw, initialized, added). The error says what
    /// is wrong in words.
    pub fn summon_variant(&mut self, key: &str, x: f64, y: f64, z: f64) -> Result<u64, String> {
        let Some(t) = self.variants.clone() else { return Err("this world has no entity variants (content packs are off, or no pack has any)".into()) };
        let Some(v) = t.get(key).cloned() else {
            let names = t.keys().join(", ");
            return Err(format!("there is no entity variant called {key}; this world has: {names}"));
        };
        let yaw = crate::math_helper::wrap_degrees_f(self.random.next_float() * 360.0f32);
        let mut entity = match v.kind {
            Some(kind) => {
                let mut m = self.new_animal(kind, 0.0, 0.0, 0.0);
                Self::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                m.living.head_yaw = m.base.yaw;
                m.living.body_yaw = m.base.yaw;
                self.initialize_kind(&mut m);
                Entity::PathMob(Box::new(m))
            }
            None => {
                let mut b: BatEntity = self.new_bat(0.0, 0.0, 0.0);
                Self::set_position_and_angles(&mut b.base, &mut b.living, x, y, z, yaw, 0.0);
                b.living.head_yaw = b.base.yaw;
                b.living.body_yaw = b.base.yaw;
                let g = b.living.random.next_gaussian();
                b.living.follow_mods.push(crate::entity::AttrMod { name: mc_jvm::JString::from("Random spawn bonus"), amount: g * 0.05, operation: 1, id: (0, 0) });
                Entity::Bat(b)
            }
        };
        prepare_entity(&mut entity, &v);
        let Some(id) = self.add_entity_id(entity) else { return Err("the spot is in a chunk that is not loaded".into()) };
        if let Some(l) = self.entity_map.get_mut(&id).and_then(living_of_mut) {
            apply_attributes(l, &v.attrs, true);
        }
        self.apply_biome_mobs(id);
        Ok(id)
    }

    /// The natural spawner made `name` (a variant key `pack:name`, taken from a spawn list): the base mob with the variant on it before its spawn
    /// spot is checked (so a big one needs room), its modifiers after the mob's own initialisation. `false` when the variant is gone or the spot
    /// is no good.
    pub(super) fn natural_spawn_variant(&mut self, key: &str, x: f64, y: f64, z: f64, data: &mut Option<super::monsters::SpawnData>) -> bool {
        let Some(v) = self.variants.as_ref().and_then(|t| t.get(key)).cloned() else { return false };
        let first = self.entity_order.len();
        let spawned = self.natural_spawn_one_vanilla(v.base.spawn_name, x, y, z, data, Some(&*v));
        if spawned {
            let ids: Vec<u64> = self.entity_order.iter().skip(first).copied().collect();
            for id in ids {
                self.variant_attributes_of(id, key);
                self.apply_biome_mobs(id);
            }
        }
        spawned
    }

    /// The name a mob is known by in death messages and tooltips: its variant's, when it is an active one.
    pub fn variant_name(l: &LivingBase) -> Option<&'static str> {
        l.variant.as_ref().filter(|t| t.active).map(|t| t.name)
    }
}

#[cfg(test)]
mod tests {
    //! ST-5: a variant spawns with its attributes, its tag survives the NBT, and a world without the pack loads the base mob.
    use super::*;
    use crate::biome_layer::WorldGeneratorType;
    use crate::chunk::Chunk;
    use crate::entity::MobKind;
    use mc_content::entities::{EntityDef, EntityEntry, ResolvedRule, SpawnRule, WorldEntities};

    fn table(f: impl FnOnce(&mut EntityDef)) -> Arc<VariantTable> {
        let mut def = EntityDef { name: "Cave Zombie".into(), base: "zombie".into(), scale: 1.5, ..EntityDef::default() };
        def.attributes.health = 2.0;
        def.attributes.damage = 1.5;
        def.attributes.speed = 1.2;
        f(&mut def);
        let mut w = WorldEntities::default();
        w.variants.insert("deep:cave_zombie".into(), EntityEntry { name: "cave_zombie".into(), def, texture: None });
        w.rules.push(ResolvedRule { key: "deep:cave_zombie".into(), rule: SpawnRule { mob: "cave_zombie".into(), weight: 100, ..SpawnRule::default() } });
        let (t, problems) = VariantTable::build(&w);
        assert!(problems.is_empty(), "{problems:?}");
        Arc::new(t)
    }

    fn world(t: Option<Arc<VariantTable>>) -> World {
        let mut w = World::new(true);
        w.source = Some(Box::new(ChunkSource::with_config(7, WorldGeneratorType::Default, false, Arc::new(mc_worldgen_config::GenConfig::default()))));
        w.seed_unpinned(7);
        w.chunks.insert((0, 0), Chunk::empty(0, 0));
        w.set_variants(t);
        w
    }

    fn living(w: &World, id: u64) -> &LivingBase {
        match &w.entity_map[&id] {
            Entity::PathMob(m) => &m.living,
            _ => panic!("a mob"),
        }
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} != {b}");
    }

    #[test]
    fn a_summoned_variant_has_its_attributes_size_and_tag() {
        let mut w = world(Some(table(|_| {})));
        let plain = w.new_animal(MobKind::Zombie, 0.0, 0.0, 0.0);
        let (hp, speed, dmg) = (plain.living.max_health as f64, plain.living.speed_attribute(), plain.living.attack_damage_value().unwrap());
        let id = w.summon_variant("deep:cave_zombie", 1.5, 70.0, 1.5).unwrap();
        let l = living(&w, id);
        close(l.max_health as f64, hp * 2.0);
        assert_eq!(l.health, l.max_health, "spawns at its new full health");
        close(l.speed_attribute(), speed * 1.2);
        close(l.attack_damage_value().unwrap(), dmg * 1.5);
        assert_eq!(World::variant_name(l), Some("Cave Zombie"));
        let b = w.entity_map[&id].base();
        close(b.width as f64, 0.6 * 1.5);
        close(b.height as f64, 1.8 * 1.5);
        assert!(w.summon_variant("deep:nope", 0.0, 70.0, 0.0).unwrap_err().contains("no entity variant called deep:nope"));
        assert!(world(None).summon_variant("deep:cave_zombie", 0.0, 70.0, 0.0).is_err());
    }

    #[test]
    fn health_can_be_an_absolute_number() {
        let mut w = world(Some(table(|d| d.attributes.health_value = 100.0)));
        let id = w.summon_variant("deep:cave_zombie", 1.5, 70.0, 1.5).unwrap();
        close(living(&w, id).max_health as f64, 100.0);
    }

    #[test]
    fn the_variant_nbt_round_trips_and_the_pack_gone_loads_the_base_mob() {
        let mut w = world(Some(table(|_| {})));
        let id = w.summon_variant("deep:cave_zombie", 1.5, 70.0, 1.5).unwrap();
        let hp = living(&w, id).max_health;
        let nbt = crate::entity_nbt::write_entity(&w.entity_map[&id]).unwrap();
        assert_eq!(nbt.get_string(NBT_KEY).map(|s| s.to_string()), Some("deep:cave_zombie".to_string()));
        // the same world loads it back as the variant, with its attributes and size (and without being healed)
        let back = w.read_entity(&nbt).unwrap();
        let Entity::PathMob(m) = &back else { panic!("a mob") };
        assert_eq!(World::variant_name(&m.living), Some("Cave Zombie"));
        assert_eq!(m.living.max_health, hp);
        close(m.base.width as f64, 0.9);
        // a world whose pack is gone: the base mob (its numbers and size), the tag kept and inert
        let mut gone = world(None);
        let back = gone.read_entity(&nbt).unwrap();
        let Entity::PathMob(m) = &back else { panic!("a mob") };
        let plain = gone.new_animal(MobKind::Zombie, 0.0, 0.0, 0.0);
        assert_eq!(m.living.max_health, plain.living.max_health, "the pack's health is taken off");
        assert!(m.living.health <= m.living.max_health);
        close(m.base.width as f64, 0.6);
        assert_eq!(World::variant_name(&m.living), None);
        assert_eq!(m.living.variant.as_ref().map(|t| (t.key.as_str(), t.active)), Some(("deep:cave_zombie", false)));
        assert!(m.living.health_mods.iter().all(|a| a.id != HEALTH_UUID) && m.living.speed_mods.iter().all(|a| a.id != SPEED_UUID));
        // the inert tag is written again: adding the pack back restores the variant
        let nbt2 = crate::entity_nbt::write_entity(&back).unwrap();
        assert_eq!(nbt2.get_string(NBT_KEY).map(|s| s.to_string()), Some("deep:cave_zombie".to_string()));
        let again = w.read_entity(&nbt2).unwrap();
        let Entity::PathMob(m) = &again else { panic!("a mob") };
        assert_eq!(m.living.max_health, hp);
    }

    #[test]
    fn a_variant_spawns_through_the_natural_spawner_list() {
        let mut w = world(Some(table(|_| {})));
        // the rule joins the monster list with its weight, in any biome at any light
        let e = w.variant_spawn_entries(SpawnList::Monster, 1, 70, 1, 1);
        assert_eq!(e, vec![("deep:cave_zombie", 100, 1, 4)]);
        assert!(w.variant_spawn_entries(SpawnList::Creature, 1, 70, 1, 1).is_empty());
    }

    #[test]
    fn the_natural_spawner_makes_the_variant_with_its_attributes() {
        // a magma cube is the base that spawns anywhere there is room (no light or floor rule), so the test needs no lit, solid ground
        let mut w = world(Some(table(|d| {
            d.base = "magma_cube".into();
            d.scale = 1.0;
        })));
        w.difficulty = 2;
        let mut data = None;
        assert!(w.natural_spawn_one("deep:cave_zombie", 1.5, 70.0, 1.5, &mut data), "a variant spawns in the open");
        let id = *w.entity_order.last().expect("a mob");
        let l = living(&w, id);
        assert_eq!(World::variant_name(l), Some("Cave Zombie"));
        close(l.max_health as f64, l.health_base.expect("a base") * 2.0);
        assert_eq!(l.health, l.max_health, "spawns at its new full health");
        // a name the world does not know never spawns
        assert!(!w.natural_spawn_one("gone:thing", 1.5, 70.0, 1.5, &mut data));
    }

    #[test]
    fn rules_respect_biome_height_and_time() {
        let t = {
            let mut def = EntityDef { name: "N".into(), base: "pig".into(), ..EntityDef::default() };
            def.scale = 1.0;
            let mut w = WorldEntities::default();
            w.variants.insert("p:n".into(), EntityEntry { name: "n".into(), def, texture: None });
            w.rules.push(ResolvedRule { key: "p:n".into(), rule: SpawnRule { mob: "n".into(), biomes: vec![4], y_min: 60, y_max: 90, time: mc_content::entities::TimeOfDay::Night, ..SpawnRule::default() } });
            Arc::new(VariantTable::build(&w).0)
        };
        let mut w = world(Some(t));
        w.ambient_darkness = 0;
        assert!(w.variant_spawn_entries(SpawnList::Creature, 1, 70, 1, 4).is_empty(), "day");
        w.ambient_darkness = 11;
        assert_eq!(w.variant_spawn_entries(SpawnList::Creature, 1, 70, 1, 4).len(), 1);
        assert!(w.variant_spawn_entries(SpawnList::Creature, 1, 70, 1, 5).is_empty(), "biome");
        assert!(w.variant_spawn_entries(SpawnList::Creature, 1, 20, 1, 4).is_empty(), "y");
    }

    #[test]
    fn drops_follow_the_chance_and_count() {
        let mut w = world(Some(table(|d| {
            d.drops = vec![mc_content::entities::DropDef { item: 264, damage: 0, min: 2, max: 2, chance: 1.0 }, mc_content::entities::DropDef { item: 265, damage: 0, min: 1, max: 1, chance: 0.0 }];
        })));
        let id = w.summon_variant("deep:cave_zombie", 1.5, 70.0, 1.5).unwrap();
        let v = w.variant_of(living(&w, id)).unwrap();
        let (e, mut l) = match w.entity_map.remove(&id).unwrap() {
            Entity::PathMob(m) => (m.base, m.living),
            _ => panic!(),
        };
        w.variant_drops(&e, &mut l, &v, false, 0);
        let items = |id: i32| w.entity_map.values().filter(|e| matches!(e, Entity::Item(i) if i.stack.id == id)).count();
        assert_eq!(items(264), 1, "a stack of diamonds dropped");
        assert!(w.entity_map.values().any(|e| matches!(e, Entity::Item(i) if i.stack.id == 264 && i.stack.size == 2)));
        assert_eq!(items(265), 0, "the iron with chance 0 did not");
    }

    /// ST-6: a variant that names a loot table rolls it with the mob's Random when it dies (by name, here a short one).
    #[test]
    fn a_variant_rolls_its_loot_table() {
        use mc_content::loot::{Entry, Func, FuncKind, LootTable, Num, Pool, WorldLoot};
        let mut w = world(Some(table(|d| d.loot_table = "bonus".into())));
        let mut e = Entry::item("emerald", 1);
        e.functions.push(Func::new(FuncKind::SetCount { count: Num::Uniform(2.0, 4.0), add: false, max_per_looting: 0 }));
        let mut wl = WorldLoot::default();
        wl.tables.insert("deep:bonus".into(), LootTable { pools: vec![Pool { entries: vec![e], ..Pool::default() }], ..LootTable::default() });
        let (reg, problems) = crate::loot::LootRegistry::build(&wl);
        assert!(problems.is_empty(), "{problems:?}");
        w.set_loot(Some(Arc::new(reg)));
        let id = w.summon_variant("deep:cave_zombie", 1.5, 70.0, 1.5).unwrap();
        let v = w.variant_of(living(&w, id)).unwrap();
        let (e, mut l) = match w.entity_map.remove(&id).unwrap() {
            Entity::PathMob(m) => (m.base, m.living),
            _ => panic!(),
        };
        w.variant_drops(&e, &mut l, &v, true, 0);
        let sizes: Vec<i32> = w.entity_map.values().filter_map(|e| match e {
            Entity::Item(i) if i.stack.id == 388 => Some(i.stack.size),
            _ => None,
        }).collect();
        assert_eq!(sizes.len(), 1);
        assert!((2..=4).contains(&sizes[0]), "{sizes:?}");
        // a table nobody has drops nothing (and does not panic)
        let mut w2 = world(Some(table(|d| d.loot_table = "nothing_here".into())));
        let id = w2.summon_variant("deep:cave_zombie", 1.5, 70.0, 1.5).unwrap();
        let v = w2.variant_of(living(&w2, id)).unwrap();
        let (e, mut l) = match w2.entity_map.remove(&id).unwrap() {
            Entity::PathMob(m) => (m.base, m.living),
            _ => panic!(),
        };
        w2.variant_drops(&e, &mut l, &v, true, 0);
        assert!(!w2.entity_map.values().any(|e| matches!(e, Entity::Item(_))));
    }

    #[test]
    fn the_ai_presets_trim_the_target_goals() {
        let mut w = world(Some(table(|d| d.ai = Ai::Passive)));
        let id = w.summon_variant("deep:cave_zombie", 1.5, 70.0, 1.5).unwrap();
        let Entity::PathMob(m) = &w.entity_map[&id] else { panic!() };
        assert!(m.targets.goals.is_empty());
        let mut w = world(Some(table(|d| d.ai = Ai::Neutral)));
        let id = w.summon_variant("deep:cave_zombie", 1.5, 70.0, 1.5).unwrap();
        let Entity::PathMob(m) = &w.entity_map[&id] else { panic!() };
        assert!(!m.targets.goals.is_empty() && m.targets.goals.iter().all(|g| matches!(g.1, TargetGoal::Revenge { .. })));
    }

    #[test]
    fn a_world_without_variants_is_untouched() {
        let mut w = world(None);
        assert!(w.variants.is_none());
        assert!(w.variant_spawn_entries(SpawnList::Monster, 0, 70, 0, 1).is_empty());
        w.set_variants(Some(Arc::new(VariantTable::default())));
        assert!(w.variants.is_none(), "an empty table is no table");
    }
}
