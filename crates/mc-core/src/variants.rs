//! Entity variants of content packs (ST-5, `docs/extensions/studio/PLAN.md` section 2.3): a vanilla base mob with a texture, scale,
//! attributes, AI preset, drops, sounds and spawn rules from a pack. This is the data side (built once from a world's packs); the code that puts
//! a variant on a mob and spawns it is `world/variants.rs`.
//!
//! A mob that is a variant carries a [`VariantTag`] (saved as the NBT string `McsVariant`, the key `pack_id:name`). When the world no longer has
//! the pack the tag stays on the mob but is inert: the mob is the plain base mob (its variant modifiers are removed when it loads).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use mc_content::entities::{self as ce, Ai, Daylight, SpawnList, TimeOfDay, WorldEntities};

use crate::entity::MobKind;

/// What the sound fields of a variant ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundChoice {
    /// The base mob's own.
    Base,
    Silent,
    Named(&'static str),
}

fn sound_choice(s: &str) -> SoundChoice {
    match s {
        "" => SoundChoice::Base,
        "none" => SoundChoice::Silent,
        other => ce::sound(other).map_or(SoundChoice::Base, SoundChoice::Named),
    }
}

/// A string as a `'static` one: each distinct text is leaked once (entity names and spawn-list names are `&'static str` in the game).
pub fn intern(s: &str) -> &'static str {
    static NAMES: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut names = NAMES.get_or_init(|| Mutex::new(HashSet::new())).lock().expect("the name table");
    if let Some(n) = names.get(s) {
        return n;
    }
    let leaked: &'static str = Box::leak(s.to_string().into_boxed_str());
    names.insert(leaked);
    leaked
}

/// What a mob keeps of its variant (cheap to clone: an `Arc`).
#[derive(Clone, Debug, PartialEq)]
pub struct VariantTag {
    /// `pack_id:name`.
    pub key: String,
    /// The name in death messages (empty while inert).
    pub name: &'static str,
    /// 1.0 while inert.
    pub scale: f32,
    pub idle: SoundChoice,
    pub daylight: Daylight,
    pub ai: Ai,
    /// The world has this variant (false: the pack is gone, the mob is the plain base mob).
    pub active: bool,
}

impl VariantTag {
    /// The tag of a mob whose pack is not here.
    pub fn inert(key: &str) -> VariantTag {
        VariantTag { key: key.to_string(), name: "", scale: 1.0, idle: SoundChoice::Base, daylight: Daylight::Default, ai: Ai::Default, active: false }
    }
}

/// One variant, ready to apply.
#[derive(Clone, Debug)]
pub struct Variant {
    pub tag: Arc<VariantTag>,
    /// The base mob's kind; `None` is a bat.
    pub kind: Option<MobKind>,
    pub base: &'static ce::Base,
    pub attrs: ce::Attributes,
    pub drops: Vec<ce::DropDef>,
    /// A loot table (any name the world's loot registry knows) rolled in addition to `drops`; empty = none.
    pub loot_table: String,
    pub replace_drops: bool,
    pub xp: i32,
    pub hurt: SoundChoice,
    pub death: SoundChoice,
    /// The PNG of the texture, for the client.
    pub texture: Option<Arc<Vec<u8>>>,
}

/// One spawn rule, ready to evaluate.
#[derive(Clone, Debug)]
pub struct Rule {
    pub key: &'static str,
    pub list: SpawnList,
    pub weight: i32,
    pub group: i32,
    pub biomes: Vec<i32>,
    pub light: (i32, i32),
    pub y: (i32, i32),
    pub time: TimeOfDay,
    pub dimension: i32,
}

/// The mob kind of a base key; `Ok(None)` is the bat (a separate entity type).
pub fn kind_of_base(key: &str) -> Option<Option<MobKind>> {
    Some(Some(match key {
        "pig" => MobKind::Pig,
        "cow" => MobKind::Cow,
        "sheep" => MobKind::Sheep,
        "chicken" => MobKind::Chicken,
        "mooshroom" => MobKind::MushroomCow,
        "wolf" => MobKind::Wolf,
        "ocelot" => MobKind::Ocelot,
        "horse" => MobKind::Horse,
        "squid" => MobKind::Squid,
        "bat" => return Some(None),
        "zombie" => MobKind::Zombie,
        "zombie_pigman" => MobKind::ZombiePigman,
        "skeleton" => MobKind::Skeleton,
        "creeper" => MobKind::Creeper,
        "spider" => MobKind::Spider,
        "cave_spider" => MobKind::CaveSpider,
        "silverfish" => MobKind::Silverfish,
        "witch" => MobKind::Witch,
        "slime" => MobKind::Slime,
        "magma_cube" => MobKind::MagmaCube,
        "ghast" => MobKind::Ghast,
        "blaze" => MobKind::Blaze,
        "enderman" => MobKind::Enderman,
        "villager" => MobKind::Villager,
        "iron_golem" => MobKind::IronGolem,
        "snow_golem" => MobKind::SnowGolem,
        _ => return None,
    }))
}

/// A world's variants and their spawn rules.
#[derive(Clone, Debug, Default)]
pub struct VariantTable {
    by_key: HashMap<String, Arc<Variant>>,
    rules: Vec<Rule>,
}

impl VariantTable {
    /// Build the table from what a world's packs say. A variant or rule that cannot be used is left out and reported.
    pub fn build(w: &WorldEntities) -> (VariantTable, Vec<String>) {
        let mut t = VariantTable::default();
        let mut problems = w.problems.clone();
        for (key, e) in &w.variants {
            let Some(base) = e.def.base_info() else {
                problems.push(format!("{key}: unknown base mob \"{}\"", e.def.base));
                continue;
            };
            let Some(kind) = kind_of_base(base.key) else {
                problems.push(format!("{key}: the base mob \"{}\" is not available", base.key));
                continue;
            };
            let d = &e.def;
            let sounds = &d.sounds;
            let tag = Arc::new(VariantTag { key: key.clone(), name: intern(&d.name), scale: d.scale, idle: sound_choice(&sounds.idle), daylight: d.daylight, ai: d.ai, active: true });
            t.by_key.insert(
                key.clone(),
                Arc::new(Variant {
                    tag,
                    kind,
                    base,
                    attrs: d.attributes.clone(),
                    drops: d.drops.clone(),
                    loot_table: d.loot_table.clone(),
                    replace_drops: d.replace_drops,
                    xp: d.xp,
                    hurt: sound_choice(&sounds.hurt),
                    death: sound_choice(&sounds.death),
                    texture: e.texture.clone().map(Arc::new),
                }),
            );
        }
        for r in &w.rules {
            if !r.rule.enabled {
                continue;
            }
            let Some(v) = t.by_key.get(&r.key) else { continue };
            let list = r.rule.list.unwrap_or(v.base.list);
            if v.base.spawn_name.is_empty() {
                problems.push(format!("a spawn rule names {}, whose base mob ({}) cannot spawn naturally", r.key, v.base.label));
                continue;
            }
            t.rules.push(Rule {
                key: intern(&r.key),
                list,
                weight: r.rule.weight,
                group: r.rule.group,
                biomes: r.rule.biomes.clone(),
                light: (r.rule.light_min, r.rule.light_max),
                y: (r.rule.y_min, r.rule.y_max),
                time: r.rule.time,
                dimension: r.rule.dimension,
            });
        }
        (t, problems)
    }

    pub fn get(&self, key: &str) -> Option<&Arc<Variant>> {
        self.by_key.get(key)
    }

    pub fn is_empty(&self) -> bool {
        self.by_key.is_empty()
    }

    pub fn len(&self) -> usize {
        self.by_key.len()
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    pub fn keys(&self) -> Vec<&str> {
        let mut k: Vec<&str> = self.by_key.keys().map(String::as_str).collect();
        k.sort_unstable();
        k
    }
}

impl Rule {
    /// Whether the rule allows a spawn here (everything but the light, which the world reads).
    pub fn allows(&self, dimension: i32, biome: i32, y: i32, night: bool) -> bool {
        self.dimension == dimension
            && (self.biomes.is_empty() || self.biomes.contains(&biome))
            && (self.y.0..=self.y.1).contains(&y)
            && match self.time {
                TimeOfDay::Any => true,
                TimeOfDay::Day => !night,
                TimeOfDay::Night => night,
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_content::entities::{EntityDef, EntityEntry, ResolvedRule, SpawnRule};

    fn entries(defs: Vec<(&str, EntityDef)>, rules: Vec<(&str, SpawnRule)>) -> WorldEntities {
        let mut w = WorldEntities::default();
        for (key, def) in defs {
            w.variants.insert(key.into(), EntityEntry { name: key.rsplit(':').next().unwrap().into(), def, texture: None });
        }
        for (key, rule) in rules {
            w.rules.push(ResolvedRule { key: key.into(), rule });
        }
        w
    }

    fn zombie(name: &str) -> EntityDef {
        EntityDef { name: name.into(), base: "zombie".into(), ..EntityDef::default() }
    }

    #[test]
    fn a_table_is_built_from_the_packs_data() {
        let w = entries(vec![("p:cave_zombie", zombie("Cave Zombie")), ("p:big_pig", EntityDef { name: "Big Pig".into(), base: "pig".into(), scale: 2.0, ..EntityDef::default() })], vec![("p:cave_zombie", SpawnRule { mob: "cave_zombie".into(), biomes: vec![1], y_max: 40, ..SpawnRule::default() })]);
        let (t, problems) = VariantTable::build(&w);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(t.len(), 2);
        assert_eq!(t.get("p:big_pig").unwrap().tag.scale, 2.0);
        assert_eq!(t.get("p:cave_zombie").unwrap().kind, Some(MobKind::Zombie));
        // the rule joins the base's list, and only allows what it says
        let r = &t.rules()[0];
        assert_eq!((r.key, r.list), ("p:cave_zombie", SpawnList::Monster));
        assert!(r.allows(0, 1, 30, true));
        assert!(!r.allows(0, 2, 30, true), "another biome");
        assert!(!r.allows(0, 1, 60, true), "too high");
        assert!(!r.allows(-1, 1, 30, true), "another dimension");
    }

    #[test]
    fn a_rule_of_a_base_that_cannot_spawn_is_reported() {
        let w = entries(vec![("p:v", EntityDef { name: "V".into(), base: "villager".into(), ..EntityDef::default() })], vec![("p:v", SpawnRule { mob: "v".into(), ..SpawnRule::default() })]);
        let (t, problems) = VariantTable::build(&w);
        assert!(t.rules().is_empty() && problems[0].contains("cannot spawn naturally"), "{problems:?}");
        assert!(t.get("p:v").is_some(), "the variant itself is usable (/summon)");
    }

    #[test]
    fn day_and_night_rules() {
        let r = Rule { key: "a:b", list: SpawnList::Monster, weight: 1, group: 1, biomes: vec![], light: (0, 15), y: (0, 255), time: TimeOfDay::Night, dimension: 0 };
        assert!(r.allows(0, 5, 10, true) && !r.allows(0, 5, 10, false));
    }

    #[test]
    fn every_base_has_a_kind() {
        for b in ce::BASES {
            assert!(kind_of_base(b.key).is_some(), "{}", b.key);
        }
        assert_eq!(kind_of_base("bat"), Some(None));
        assert_eq!(kind_of_base("dragon"), None);
    }

    #[test]
    fn interning_returns_the_same_text() {
        assert!(std::ptr::eq(intern("some:name"), intern("some:name")));
    }

    #[test]
    fn sound_choices() {
        assert_eq!(sound_choice(""), SoundChoice::Base);
        assert_eq!(sound_choice("none"), SoundChoice::Silent);
        assert_eq!(sound_choice("mob.pig.say"), SoundChoice::Named("mob.pig.say"));
    }
}
