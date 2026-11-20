//! Biome mob modifiers (WG-G2, `docs/extensions/worldgen/PLAN.md` section 13): a biome whose definition has a `mobs` block makes the mobs that spawn into it
//! stronger (or weaker): health, melee damage, speed, follow range and knockback resistance, as attribute modifiers with five fixed UUIDs (a set of
//! their own, not Dynamic Mob Difficulty's). The multipliers are operation 2 (they multiply the total after every other modifier), so they stack
//! multiplicatively with DMD's bonuses and with weapon, baby and potion modifiers. The modifiers are saved with the mob like any attribute modifier,
//! so a reload keeps them. A world whose config has no biome with a `mobs` block never gets here (`has_biome_mobs` is false).

use super::dmd::set_modifier;
use crate::math_helper::floor_d;
use super::*;
use crate::entity::{attribute_value, Entity, LivingBase};
use mc_worldgen_config::{BiomeMobs, MobScale};

/// The five modifier UUIDs as `(most, least)` significant bits.
pub const HEALTH_UUID: (i64, i64) = (0x7c1e_5d3a_2b94_4f6e_u64 as i64, 0x9a0d_3e8b_51c4_f7a1_u64 as i64);
pub const DAMAGE_UUID: (i64, i64) = (0xb4a9_7e20_6d1c_4c8f_u64 as i64, 0xa3e5_0f92_d6b8_1c34_u64 as i64);
pub const SPEED_UUID: (i64, i64) = (0x1f6d_8b95_e3a7_4d02_u64 as i64, 0x8c4b_97a5_e0d3_f268_u64 as i64);
pub const FOLLOW_UUID: (i64, i64) = (0xd93c_0a47_58be_4e1f_u64 as i64, 0xb6a2_4c71_f8e5_093b_u64 as i64);
pub const KNOCKBACK_UUID: (i64, i64) = (0x5ae2_f71c_0b83_4a9d_u64 as i64, 0x9e66_d1c0_4b7a_38f5_u64 as i64);

pub const HEALTH_NAME: &str = "Biome mobs health";
pub const DAMAGE_NAME: &str = "Biome mobs damage";
pub const SPEED_NAME: &str = "Biome mobs speed";
pub const FOLLOW_NAME: &str = "Biome mobs follow range";
pub const KNOCKBACK_NAME: &str = "Biome mobs knockback resistance";

/// Puts `s` on a mob (replacing the modifiers a first call put there, found by their UUIDs). A multiplier of exactly 1 adds no modifier. A fresh
/// mob (spawn) is healed to its new maximum health; the attack damage modifier only goes to a mob that has an attack damage attribute.
pub fn apply_scale(l: &mut LivingBase, s: &MobScale) {
    // maximum health
    let base = l.max_health_base();
    l.health_base = Some(base);
    if set_modifier(&mut l.health_mods, HEALTH_UUID, HEALTH_NAME, 2, s.health - 1.0) {
        l.max_health = attribute_value(base, &l.health_mods) as f32;
        l.set_health(l.max_health);
    }
    if l.attack_damage.is_some() {
        set_modifier(&mut l.attack_mods, DAMAGE_UUID, DAMAGE_NAME, 2, s.damage - 1.0);
    }
    if set_modifier(&mut l.speed_mods, SPEED_UUID, SPEED_NAME, 2, s.speed - 1.0) {
        l.speed_dirty = true;
    }
    set_modifier(&mut l.follow_mods, FOLLOW_UUID, FOLLOW_NAME, 2, s.follow_range - 1.0);
    if set_modifier(&mut l.kb_mods, KNOCKBACK_UUID, KNOCKBACK_NAME, 0, s.knockback_resistance) {
        l.kb_resist = attribute_value(l.kb_base, &l.kb_mods).min(1.0);
    }
}

impl World {
    /// Whether the world's generator config has any biome with a `mobs` block (a client has no generator: false).
    pub(super) fn has_biome_mobs(&self) -> bool {
        self.source.as_ref().is_some_and(|s| s.config.band_biomes.iter().any(|b| b.mobs.is_some()))
    }

    /// The `mobs` block of the biome at (x, y, z): the band biome of the cell, else the column's biome when it is a custom (surface) one.
    pub fn biome_mobs_at(&mut self, x: i32, y: i32, z: i32) -> Option<BiomeMobs> {
        if !self.has_biome_mobs() {
            return None;
        }
        let id = match self.band_id_at(x, y, z) {
            Some(id) => i32::from(id),
            None => self.get_biome(x, z).id,
        };
        self.source.as_ref()?.config.band_biome(id)?.mobs
    }

    /// The spawn-attempt count the biome at the spot gives a monster attempt (`spawn_weight`): 1 is one attempt, 0.5 one in two, 2.5 two and
    /// one more with probability 0.5, 0 none. Draws from `World.random` only for a fractional part.
    pub(super) fn biome_spawn_attempts(&mut self, x: i32, y: i32, z: i32) -> u32 {
        let Some(m) = self.biome_mobs_at(x, y, z) else { return 1 };
        if m.spawn_weight == 1.0 {
            return 1;
        }
        let whole = m.spawn_weight.floor();
        let frac = m.spawn_weight - whole;
        whole as u32 + u32::from(frac > 0.0 && self.random.next_double() < frac)
    }

    /// [`World::apply_biome_mobs`] for the result of `add_entity_id`.
    pub(super) fn apply_biome_mobs_opt(&mut self, id: Option<u64>) {
        if let Some(id) = id {
            self.apply_biome_mobs(id);
        }
    }

    /// A mob that was just spawned (naturally, or by a spawner) into a biome with a `mobs` block gets the block's modifiers, or the elite's with the
    /// block's `elite_chance`. The mob's biome is the one at its feet.
    pub(super) fn apply_biome_mobs(&mut self, id: u64) {
        if !self.has_biome_mobs() {
            return;
        }
        let Some(e) = self.entity_map.get(&id) else { return };
        let b = e.base();
        let (x, y, z) = (floor_d(b.x), floor_d(b.y), floor_d(b.z));
        let Some(m) = self.biome_mobs_at(x, y, z) else { return };
        let elite = m.elite_chance > 0.0 && self.random.next_double() < m.elite_chance;
        let scale = if elite { m.elite } else { m.scale() };
        match self.entity_map.get_mut(&id) {
            Some(Entity::PathMob(p)) => apply_scale(&mut p.living, &scale),
            Some(Entity::Bat(p)) => apply_scale(&mut p.living, &scale),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    //! WG-G2: the attributes of a mob spawned into the Deep, their stacking with DMD, the NBT round trip, and the worlds that must not notice.
    use super::*;
    use crate::biome_layer::WorldGeneratorType;
    use crate::chunk::Chunk;
    use crate::dmd_ext::{DmdConfig, DmdMobState};
    use crate::entity::MobKind;
    use mc_worldgen_config::GenConfig;
    use std::sync::Arc;

    const DEEP_Y: i32 = -20;

    fn deep_config(edit: impl FnOnce(&mut BiomeMobs)) -> GenConfig {
        let mut c = GenConfig::default();
        assert!(c.ensure_deep_biome());
        edit(c.band_biomes[0].mobs.as_mut().unwrap());
        c
    }

    /// A world with chunk (0, 0): the cells at y -20 are the Deep (id 40), the column elsewhere is biome 0.
    fn world(cfg: GenConfig) -> World {
        let mut w = World::new(true);
        w.source = Some(Box::new(ChunkSource::with_config(7, WorldGeneratorType::Default, false, Arc::new(cfg))));
        w.seed_unpinned(7);
        let mut c = Chunk::empty(0, 0);
        c.biome3d.get_or_insert_with(Default::default).set(1, DEEP_Y, 1, 40);
        w.chunks.insert((0, 0), c);
        w
    }

    fn mob(w: &mut World, kind: MobKind, y: f64) -> u64 {
        let mut m = w.new_animal(kind, 1.5, y, 1.5);
        World::set_position_and_angles(&mut m.base, &mut m.living, 1.5, y, 1.5, 0.0, 0.0);
        w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the chunk is loaded")
    }

    fn living(w: &World, id: u64) -> &LivingBase {
        match &w.entity_map[&id] {
            Entity::PathMob(m) => &m.living,
            _ => panic!("a mob"),
        }
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    #[test]
    fn a_zombie_in_the_deep_has_the_multiplied_attributes() {
        let mut w = world(deep_config(|m| m.elite_chance = 0.0));
        assert!(w.has_biome_mobs());
        let id = mob(&mut w, MobKind::Zombie, DEEP_Y as f64);
        let (hp, dmg, speed, follow) = {
            let l = living(&w, id);
            (l.max_health as f64, l.attack_damage_value().unwrap(), l.speed_attribute(), l.follow_range())
        };
        w.apply_biome_mobs(id);
        let l = living(&w, id);
        close(l.max_health as f64, hp * 1.5);
        assert_eq!(l.health, l.max_health, "spawns at its new full health");
        close(l.attack_damage_value().unwrap(), dmg * 1.3);
        close(l.speed_attribute(), speed * 1.1);
        close(l.follow_range(), follow * 1.5);
        assert!(l.speed_dirty, "the speed goes to the clients");
        // applying again changes nothing (the same UUIDs are replaced)
        w.apply_biome_mobs(id);
        let l = living(&w, id);
        close(l.max_health as f64, hp * 1.5);
        assert_eq!(l.health_mods.iter().filter(|m| m.id == HEALTH_UUID).count(), 1);
    }

    #[test]
    fn the_modifiers_stack_with_dmd_and_leave_its_uuids_alone() {
        let mut w = world(deep_config(|m| m.elite_chance = 0.0));
        let id = mob(&mut w, MobKind::Zombie, DEEP_Y as f64);
        let base_speed = living(&w, id).speed_attribute();
        w.apply_biome_mobs(id);
        // DMD reconciles later (a target): its speed bonus is operation 1, ours operation 2 multiplies the total
        let cfg = DmdConfig::default();
        let mut st = DmdMobState::new(0);
        let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) else { panic!() };
        super::super::dmd::dmd_apply(&cfg, &mut m.living, &mut st, Some(50));
        let dmd = crate::dmd_ext::Unlocks::for_level(&cfg, 50).speed;
        assert!(dmd > 0.0);
        close(m.living.speed_attribute(), base_speed * (1.0 + dmd) * 1.1);
        assert!(m.living.speed_mods.iter().any(|a| a.id == SPEED_UUID) && m.living.speed_mods.iter().any(|a| a.id == crate::dmd_ext::SPEED_UUID));
        // the target goes: DMD's modifier leaves, ours stays
        super::super::dmd::dmd_apply(&cfg, &mut m.living, &mut st, None);
        close(m.living.speed_attribute(), base_speed * 1.1);
        assert_ne!(SPEED_UUID, crate::dmd_ext::SPEED_UUID);
    }

    #[test]
    fn an_elite_has_the_elite_numbers_instead() {
        let mut w = world(deep_config(|m| m.elite_chance = 1.0));
        let id = mob(&mut w, MobKind::Zombie, DEEP_Y as f64);
        let (hp, dmg) = (living(&w, id).max_health as f64, living(&w, id).attack_damage_value().unwrap());
        w.apply_biome_mobs(id);
        close(living(&w, id).max_health as f64, hp * 2.5);
        close(living(&w, id).attack_damage_value().unwrap(), dmg * 1.8);
        // a mob without an attack damage attribute (a pig) gets no damage modifier, and the rest
        let c = mob(&mut w, MobKind::Pig, DEEP_Y as f64);
        w.apply_biome_mobs(c);
        assert!(living(&w, c).attack_mods.is_empty());
        assert!(living(&w, c).health_mods.iter().any(|m| m.id == HEALTH_UUID));
    }

    #[test]
    fn the_modifiers_are_saved_and_a_reload_keeps_them() {
        let mut w = world(deep_config(|m| {
            m.elite_chance = 0.0;
            m.knockback_resistance = 0.4;
        }));
        let id = mob(&mut w, MobKind::Zombie, DEEP_Y as f64);
        w.apply_biome_mobs(id);
        let before = living(&w, id).clone();
        let nbt = crate::entity_nbt::write_entity(&w.entity_map[&id]).expect("saved");
        let Some(Entity::PathMob(back)) = w.read_entity(&nbt) else { panic!("reads back") };
        let l = &back.living;
        close(l.max_health as f64, before.max_health as f64);
        close(l.max_health as f64, 30.0);
        for (a, b) in [(&l.health_mods, &before.health_mods), (&l.attack_mods, &before.attack_mods), (&l.speed_mods, &before.speed_mods), (&l.follow_mods, &before.follow_mods), (&l.kb_mods, &before.kb_mods)] {
            for want in b.iter().filter(|m| [HEALTH_UUID, DAMAGE_UUID, SPEED_UUID, FOLLOW_UUID, KNOCKBACK_UUID].contains(&m.id)) {
                let got = a.iter().find(|m| m.id == want.id).unwrap_or_else(|| panic!("{} is lost", want.name.to_string_lossy()));
                assert_eq!((got.amount, got.operation), (want.amount, want.operation));
            }
        }
        close(l.kb_resist, 0.4);
        close(l.speed_attribute(), before.speed_attribute());
    }

    #[test]
    fn nothing_changes_outside_the_deep_or_without_a_mobs_block() {
        // a column of plains biome 0 in a world that has the Deep: vanilla
        let mut w = world(deep_config(|_| {}));
        let id = mob(&mut w, MobKind::Zombie, 64.0);
        w.apply_biome_mobs(id);
        let l = living(&w, id);
        assert!(l.health_mods.is_empty() && l.attack_mods.is_empty() && l.follow_mods.is_empty() && l.kb_mods.is_empty());
        // a Deep without the block (mobs: None): same
        let mut cfg = deep_config(|_| {});
        cfg.band_biomes[0].mobs = None;
        let mut w = world(cfg);
        assert!(!w.has_biome_mobs());
        let id = mob(&mut w, MobKind::Zombie, DEEP_Y as f64);
        w.apply_biome_mobs(id);
        assert!(living(&w, id).health_mods.is_empty());
        // a world with no generator (a client) never asks
        let mut w = World::new(true);
        w.chunks.insert((0, 0), Chunk::empty(0, 0));
        assert!(!w.has_biome_mobs() && w.biome_mobs_at(1, DEEP_Y, 1).is_none());
        // an identity block adds no modifier at all
        let mut w = world(deep_config(|m| *m = BiomeMobs::default()));
        let id = mob(&mut w, MobKind::Zombie, DEEP_Y as f64);
        w.apply_biome_mobs(id);
        assert!(living(&w, id).health_mods.is_empty() && living(&w, id).speed_mods.is_empty());
    }

    #[test]
    fn the_spawn_weight_scales_the_attempts() {
        for (weight, want) in [(1.0, 1), (0.0, 0), (2.0, 2), (3.0, 3)] {
            let mut w = world(deep_config(|m| m.spawn_weight = weight));
            assert_eq!(w.biome_spawn_attempts(1, DEEP_Y, 1), want, "weight {weight}");
        }
        // half: about half of many tries
        let mut w = world(deep_config(|m| m.spawn_weight = 0.5));
        let n: u32 = (0..2000).map(|_| w.biome_spawn_attempts(1, DEEP_Y, 1)).sum();
        assert!((800..1200).contains(&n), "{n}");
        // outside the Deep: one, and no draw
        let mut w = world(deep_config(|m| m.spawn_weight = 0.0));
        assert_eq!(w.biome_spawn_attempts(1, 64, 1), 1);
    }

    #[test]
    fn the_natural_spawner_applies_the_modifiers() {
        let mut w = world(deep_config(|m| m.elite_chance = 0.0));
        let mut data = None;
        let before = w.entity_order.len();
        if w.natural_spawn_one("Zombie", 1.5, DEEP_Y as f64, 1.5, &mut data) {
            let id = w.entity_order[before];
            assert!(living(&w, id).health_mods.iter().any(|m| m.id == HEALTH_UUID));
            close(living(&w, id).max_health as f64, 20.0 * 1.5);
        }
    }
}
