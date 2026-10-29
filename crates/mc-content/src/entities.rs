//! The `entities` and `spawns` sections of a pack (ST-5): entity **variants** - a vanilla base mob with your texture, scale, attributes, AI
//! preset, drops, sounds - and the rules that make them spawn. Data only: the code that applies a variant is `mc_core::variants`, the code that
//! draws one is the client's `content_entities`.
//!
//! * `entities/<name>.json` ([`EntityDef`]) is one variant, called `pack_id:name` in the world. Its texture is `textures/entity/<texture>.png`
//!   (the same layout as the base mob's own sheet, at 1x / 2x / 4x).
//! * `spawns.json` ([`SpawnsFile`]) holds the spawn rules of the pack: which variant joins which vanilla spawn list, in which biomes, light, y
//!   range and time of day, with which weight and group size.
//!
//! Removing a pack is safe: a mob saved with a variant tag loads as the plain base mob (the tag stays, inert; adding the pack back brings the
//! variant back).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::pack::{valid_item_name, ContentPack};

/// The `format` of the JSON files this code writes (a newer one is refused with a message).
pub const FORMAT: u32 = 1;
pub const MAX_JSON: usize = 64 << 10;
pub const MAX_DROPS: usize = 16;
pub const MAX_RULES: usize = 256;
/// The scale limits (render and hitbox).
pub const SCALE_MIN: f32 = 0.5;
pub const SCALE_MAX: f32 = 2.0;

/// The vanilla spawn lists a variant can join (`Biome.getSpawnEntries(category)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
#[serde(rename_all = "snake_case")]
pub enum SpawnList {
    #[default]
    Monster,
    Creature,
    Ambient,
    Water,
}

impl SpawnList {
    pub const ALL: [SpawnList; 4] = [SpawnList::Monster, SpawnList::Creature, SpawnList::Ambient, SpawnList::Water];

    pub fn label(self) -> &'static str {
        match self {
            SpawnList::Monster => "Monsters",
            SpawnList::Creature => "Creatures (animals)",
            SpawnList::Ambient => "Ambient (bats)",
            SpawnList::Water => "Water creatures",
        }
    }
}

/// A vanilla mob a variant can be based on.
#[derive(Clone, Copy, Debug)]
pub struct Base {
    /// The key in the JSON (`zombie`).
    pub key: &'static str,
    /// The name the natural spawner knows it by (`PigZombie`); empty = it cannot spawn naturally (only `/summon`).
    pub spawn_name: &'static str,
    pub label: &'static str,
    /// The list it belongs to in vanilla.
    pub list: SpawnList,
    /// The main texture sheet of the vanilla mob, in pixels. A variant's sheet has this shape at 1x, 2x or 4x.
    pub sheet: (u32, u32),
    /// The vanilla texture (for the Studio's hint).
    pub texture: &'static str,
    /// Attacks players by default.
    pub hostile: bool,
    /// Burns in daylight by default.
    pub burns: bool,
    /// `generic.maxHealth`, `generic.attackDamage` (0 = none), `generic.movementSpeed` of the vanilla mob, for the Studio's "makes it N".
    pub health: f32,
    pub damage: f32,
    pub speed: f32,
}

macro_rules! base {
    ($key:expr, $spawn:expr, $label:expr, $list:ident, ($w:expr, $h:expr), $tex:expr, $hostile:expr, $burns:expr, $hp:expr, $dmg:expr, $spd:expr) => {
        Base { key: $key, spawn_name: $spawn, label: $label, list: SpawnList::$list, sheet: ($w, $h), texture: $tex, hostile: $hostile, burns: $burns, health: $hp, damage: $dmg, speed: $spd }
    };
}

/// Every base mob (1.6.4 mobs with a normal model; the ender dragon and the wither are not offered).
pub const BASES: [Base; 26] = [
    base!("pig", "Pig", "Pig", Creature, (64, 32), "textures/entity/pig/pig.png", false, false, 10.0, 0.0, 0.25),
    base!("cow", "Cow", "Cow", Creature, (64, 32), "textures/entity/cow/cow.png", false, false, 10.0, 0.0, 0.2),
    base!("sheep", "Sheep", "Sheep", Creature, (64, 32), "textures/entity/sheep/sheep.png", false, false, 8.0, 0.0, 0.23),
    base!("chicken", "Chicken", "Chicken", Creature, (64, 32), "textures/entity/chicken.png", false, false, 4.0, 0.0, 0.25),
    base!("mooshroom", "MushroomCow", "Mooshroom", Creature, (64, 32), "textures/entity/cow/mooshroom.png", false, false, 10.0, 0.0, 0.2),
    base!("wolf", "Wolf", "Wolf", Creature, (64, 32), "textures/entity/wolf/wolf.png", false, false, 8.0, 2.0, 0.3),
    base!("ocelot", "Ocelot", "Ocelot", Creature, (64, 32), "textures/entity/cat/ocelot.png", false, false, 10.0, 3.0, 0.3),
    base!("horse", "EntityHorse", "Horse", Creature, (64, 64), "textures/entity/horse/horse_white.png", false, false, 53.0, 0.0, 0.225),
    base!("squid", "Squid", "Squid", Water, (64, 32), "textures/entity/squid.png", false, false, 10.0, 0.0, 0.7),
    base!("bat", "Bat", "Bat", Ambient, (64, 64), "textures/entity/bat.png", false, false, 6.0, 0.0, 0.7),
    base!("zombie", "Zombie", "Zombie", Monster, (64, 64), "textures/entity/zombie/zombie.png", true, true, 20.0, 4.0, 0.23),
    base!("zombie_pigman", "PigZombie", "Zombie pigman", Monster, (64, 64), "textures/entity/zombie_pigman.png", true, false, 20.0, 5.0, 0.5),
    base!("skeleton", "Skeleton", "Skeleton", Monster, (64, 32), "textures/entity/skeleton/skeleton.png", true, true, 20.0, 0.0, 0.25),
    base!("creeper", "Creeper", "Creeper", Monster, (64, 32), "textures/entity/creeper/creeper.png", true, false, 20.0, 0.0, 0.25),
    base!("spider", "Spider", "Spider", Monster, (64, 32), "textures/entity/spider/spider.png", true, false, 16.0, 0.0, 0.8),
    base!("cave_spider", "CaveSpider", "Cave spider", Monster, (64, 32), "textures/entity/spider/cave_spider.png", true, false, 12.0, 0.0, 0.8),
    base!("silverfish", "Silverfish", "Silverfish", Monster, (64, 32), "textures/entity/silverfish.png", true, false, 8.0, 1.0, 0.6),
    base!("witch", "Witch", "Witch", Monster, (64, 128), "textures/entity/witch.png", true, false, 26.0, 0.0, 0.25),
    base!("slime", "Slime", "Slime", Monster, (64, 32), "textures/entity/slime/slime.png", true, false, 1.0, 0.0, 0.6),
    base!("magma_cube", "LavaSlime", "Magma cube", Monster, (64, 32), "textures/entity/slime/magmacube.png", true, false, 1.0, 0.0, 0.2),
    base!("ghast", "Ghast", "Ghast", Monster, (64, 32), "textures/entity/ghast/ghast.png", true, false, 10.0, 0.0, 0.7),
    base!("blaze", "Blaze", "Blaze", Monster, (64, 32), "textures/entity/blaze.png", true, false, 20.0, 6.0, 0.23),
    base!("enderman", "Enderman", "Enderman", Monster, (64, 32), "textures/entity/enderman/enderman.png", false, false, 40.0, 7.0, 0.3),
    base!("villager", "", "Villager", Creature, (64, 64), "textures/entity/villager/villager.png", false, false, 20.0, 0.0, 0.5),
    base!("iron_golem", "", "Iron golem", Creature, (128, 128), "textures/entity/iron_golem.png", false, false, 100.0, 7.0, 0.25),
    base!("snow_golem", "", "Snow golem", Creature, (64, 64), "textures/entity/snowman.png", false, false, 4.0, 0.0, 0.2),
];

/// The base with this key.
pub fn base(key: &str) -> Option<&'static Base> {
    BASES.iter().find(|b| b.key == key)
}

/// The base a spawn-list name (`PigZombie`) belongs to.
pub fn base_by_spawn_name(name: &str) -> Option<&'static Base> {
    BASES.iter().find(|b| !b.spawn_name.is_empty() && b.spawn_name == name)
}

/// 1.6.4 sound events a variant can use for its idle / hurt / death sounds: (name, label). `""` (the base's own) and `none` (silent) are always
/// allowed too.
pub const SOUNDS: [(&str, &str); 52] = [
    ("mob.pig.say", "Pig"),
    ("mob.pig.death", "Pig death"),
    ("mob.cow.say", "Cow"),
    ("mob.cow.hurt", "Cow hurt"),
    ("mob.sheep.say", "Sheep"),
    ("mob.chicken.say", "Chicken"),
    ("mob.chicken.hurt", "Chicken hurt"),
    ("mob.wolf.growl", "Wolf growl"),
    ("mob.wolf.bark", "Wolf bark"),
    ("mob.wolf.hurt", "Wolf hurt"),
    ("mob.wolf.death", "Wolf death"),
    ("mob.wolf.whine", "Wolf whine"),
    ("mob.cat.meow", "Cat meow"),
    ("mob.cat.hitt", "Cat hurt"),
    ("mob.horse.idle", "Horse"),
    ("mob.horse.hit", "Horse hurt"),
    ("mob.horse.death", "Horse death"),
    ("mob.zombie.say", "Zombie"),
    ("mob.zombie.hurt", "Zombie hurt"),
    ("mob.zombie.death", "Zombie death"),
    ("mob.zombiepig.zpig", "Zombie pigman"),
    ("mob.zombiepig.zpighurt", "Zombie pigman hurt"),
    ("mob.zombiepig.zpigdeath", "Zombie pigman death"),
    ("mob.skeleton.say", "Skeleton"),
    ("mob.skeleton.hurt", "Skeleton hurt"),
    ("mob.skeleton.death", "Skeleton death"),
    ("mob.creeper.say", "Creeper hurt"),
    ("mob.creeper.death", "Creeper death"),
    ("mob.spider.say", "Spider"),
    ("mob.spider.death", "Spider death"),
    ("mob.silverfish.say", "Silverfish"),
    ("mob.silverfish.hit", "Silverfish hurt"),
    ("mob.silverfish.kill", "Silverfish death"),
    ("mob.witch.idle", "Witch"),
    ("mob.witch.hurt", "Witch hurt"),
    ("mob.witch.death", "Witch death"),
    ("mob.slime.small", "Slime"),
    ("mob.slime.big", "Big slime"),
    ("mob.ghast.moan", "Ghast"),
    ("mob.ghast.scream", "Ghast hurt"),
    ("mob.ghast.death", "Ghast death"),
    ("mob.blaze.breathe", "Blaze"),
    ("mob.blaze.hit", "Blaze hurt"),
    ("mob.blaze.death", "Blaze death"),
    ("mob.endermen.idle", "Enderman"),
    ("mob.endermen.hit", "Enderman hurt"),
    ("mob.endermen.death", "Enderman death"),
    ("mob.villager.idle", "Villager"),
    ("mob.villager.hit", "Villager hurt"),
    ("mob.villager.death", "Villager death"),
    ("mob.bat.idle", "Bat"),
    ("mob.bat.hurt", "Bat hurt"),
];

/// The sound event named `s` (`""` and `"none"` excluded), with its `'static` spelling.
pub fn sound(s: &str) -> Option<&'static str> {
    SOUNDS.iter().map(|x| x.0).find(|n| *n == s)
}

/// What the AI does with players.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Ai {
    /// The base mob's own AI.
    #[default]
    Default,
    /// Never picks a target (a hostile base becomes harmless).
    Passive,
    /// Fights back only: it picks the one who hurt it.
    Neutral,
}

impl Ai {
    pub const ALL: [Ai; 3] = [Ai::Default, Ai::Passive, Ai::Neutral];

    pub fn label(self) -> &'static str {
        match self {
            Ai::Default => "Like the base mob",
            Ai::Passive => "Passive (never attacks)",
            Ai::Neutral => "Neutral (fights back only)",
        }
    }
}

/// Burning in daylight (zombies and skeletons burn; the rest does not).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Daylight {
    #[default]
    Default,
    Burns,
    Safe,
}

impl Daylight {
    pub const ALL: [Daylight; 3] = [Daylight::Default, Daylight::Burns, Daylight::Safe];

    pub fn label(self) -> &'static str {
        match self {
            Daylight::Default => "Like the base mob",
            Daylight::Burns => "Burns in daylight",
            Daylight::Safe => "Safe in daylight",
        }
    }
}

/// Attribute changes. The multipliers are on the total (they stack with Dynamic Mob Difficulty and with the biome's `mobs` block, which
/// multiplies too); the knockback resistance is an added amount (0 to 1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Attributes {
    pub health: f64,
    /// When above 0: the maximum health becomes this number (the multiplier above is ignored).
    pub health_value: f64,
    pub damage: f64,
    pub speed: f64,
    pub follow_range: f64,
    pub knockback_resistance: f64,
}

impl Default for Attributes {
    fn default() -> Self {
        Attributes { health: 1.0, health_value: 0.0, damage: 1.0, speed: 1.0, follow_range: 1.0, knockback_resistance: 0.0 }
    }
}

/// One item the variant drops when it dies.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DropDef {
    /// The item id (1.6.4: blocks 1 to 255, items 256 to 2267).
    pub item: i32,
    pub damage: i32,
    pub min: i32,
    pub max: i32,
    /// The chance that the drop happens at all (0 to 1).
    pub chance: f64,
}

impl Default for DropDef {
    fn default() -> Self {
        DropDef { item: 265, damage: 0, min: 1, max: 1, chance: 1.0 }
    }
}

/// Idle / hurt / death sounds: `""` = the base mob's, `none` = silent, else a name of [`SOUNDS`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sounds {
    pub idle: String,
    pub hurt: String,
    pub death: String,
}

/// `entities/<name>.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EntityDef {
    pub format: u32,
    /// The name in death messages and tooltips (`Cave Zombie`).
    pub name: String,
    /// A key of [`BASES`].
    pub base: String,
    /// The file stem of `textures/entity/<texture>.png`; empty = the base mob's own texture.
    pub texture: String,
    /// Render and hitbox size, [`SCALE_MIN`] to [`SCALE_MAX`].
    pub scale: f32,
    pub attributes: Attributes,
    pub ai: Ai,
    pub daylight: Daylight,
    pub drops: Vec<DropDef>,
    /// A loot table (`pack_id:name`, or a vanilla table id) rolled when the variant dies, in addition to the `drops` above (ST-6). Empty = none.
    pub loot_table: String,
    /// The drops above replace the base mob's own (false: they come in addition).
    pub replace_drops: bool,
    /// Experience points; -1 = the base mob's.
    pub xp: i32,
    pub sounds: Sounds,
}

impl Default for EntityDef {
    fn default() -> Self {
        EntityDef {
            format: FORMAT,
            name: String::new(),
            base: "zombie".into(),
            texture: String::new(),
            scale: 1.0,
            attributes: Attributes::default(),
            ai: Ai::Default,
            daylight: Daylight::Default,
            drops: Vec::new(),
            loot_table: String::new(),
            replace_drops: false,
            xp: -1,
            sounds: Sounds::default(),
        }
    }
}

fn bad<T>(m: impl Into<String>) -> Result<T, String> {
    Err(m.into())
}

impl EntityDef {
    pub fn parse(bytes: &[u8]) -> Result<EntityDef, String> {
        if bytes.len() > MAX_JSON {
            return bad(format!("the entity file is {} bytes (the limit is {MAX_JSON})", bytes.len()));
        }
        let def: EntityDef = serde_json::from_slice(bytes).map_err(|e| format!("not an entity file: {e}"))?;
        if def.format > FORMAT {
            return bad(format!("entity format {} was made by a newer version of the game (this one reads up to {FORMAT})", def.format));
        }
        def.validate()?;
        Ok(def)
    }

    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).expect("an entity def serialises");
        s.push('\n');
        s
    }

    pub fn base_info(&self) -> Option<&'static Base> {
        base(&self.base)
    }

    /// The first thing wrong, in words.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() || self.name.chars().count() > 48 || self.name.chars().any(char::is_control) {
            return bad("the name must be 1 to 48 characters, no control characters");
        }
        if self.base_info().is_none() {
            return bad(format!("\"{}\" is not a base mob this game knows", self.base));
        }
        if !self.texture.is_empty() && !valid_item_name(&self.texture) {
            return bad(format!("the texture name \"{}\" must be 1 to 64 characters of a-z 0-9 _ -", self.texture));
        }
        if !(SCALE_MIN..=SCALE_MAX).contains(&self.scale) || self.scale.is_nan() {
            return bad(format!("the scale must be {SCALE_MIN} to {SCALE_MAX}"));
        }
        let a = &self.attributes;
        let in_range = |v: f64, lo: f64, hi: f64| v.is_finite() && v >= lo && v <= hi;
        if !in_range(a.health, 0.05, 100.0) || !in_range(a.damage, 0.0, 100.0) || !in_range(a.speed, 0.1, 5.0) || !in_range(a.follow_range, 0.1, 10.0) {
            return bad("the attribute multipliers are out of range (health 0.05 to 100, damage 0 to 100, speed 0.1 to 5, follow range 0.1 to 10)");
        }
        if !in_range(a.health_value, 0.0, 1024.0) || !in_range(a.knockback_resistance, 0.0, 1.0) {
            return bad("the health must be 0 (off) to 1024 and the knockback resistance 0 to 1");
        }
        if self.drops.len() > MAX_DROPS {
            return bad(format!("at most {MAX_DROPS} drops"));
        }
        for (i, d) in self.drops.iter().enumerate() {
            if !(1..=2267).contains(&d.item) || !(0..=32767).contains(&d.damage) {
                return bad(format!("drop {}: the item id must be 1 to 2267", i + 1));
            }
            if d.min < 0 || d.max < d.min || d.max > 64 {
                return bad(format!("drop {}: the count must be 0 to 64, the low end not above the high end", i + 1));
            }
            if !(0.0..=1.0).contains(&d.chance) || d.chance.is_nan() {
                return bad(format!("drop {}: the chance must be between 0 and 1", i + 1));
            }
        }
        if self.loot_table.len() > 128 || self.loot_table.chars().any(char::is_control) {
            return bad("the loot table name must be at most 128 characters");
        }
        if !(-1..=1000).contains(&self.xp) {
            return bad("the experience must be -1 (the base mob's) or 0 to 1000");
        }
        for (what, s) in [("idle", &self.sounds.idle), ("hurt", &self.sounds.hurt), ("death", &self.sounds.death)] {
            if !s.is_empty() && s != "none" && sound(s).is_none() {
                return bad(format!("the {what} sound \"{s}\" is not one of the sounds this game offers"));
            }
        }
        Ok(())
    }
}

/// The width and height of a PNG from its header, if it is one.
pub fn png_size(data: &[u8]) -> Option<(u32, u32)> {
    const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if data.len() < 33 || data[..8] != SIG || &data[12..16] != b"IHDR" {
        return None;
    }
    Some((u32::from_be_bytes(data[16..20].try_into().ok()?), u32::from_be_bytes(data[20..24].try_into().ok()?)))
}

/// Whether a texture of `w` x `h` has the layout of the base's sheet (the same shape at 1x, 2x or 4x). `Err` says what is expected.
pub fn texture_fits(base: &Base, w: u32, h: u32) -> Result<(), String> {
    let (bw, bh) = base.sheet;
    for k in [1u32, 2, 4] {
        if w == bw * k && h == bh * k {
            return Ok(());
        }
    }
    Err(format!("{} has a {bw}x{bh} sheet; a texture must be {bw}x{bh}, {}x{} or {}x{} (you gave {w}x{h})", base.label, bw * 2, bh * 2, bw * 4, bh * 4))
}

// ------------------------------------------------------------------------------------------------------------------------------ spawns

/// The time of day a rule works in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TimeOfDay {
    #[default]
    Any,
    Day,
    Night,
}

impl TimeOfDay {
    pub const ALL: [TimeOfDay; 3] = [TimeOfDay::Any, TimeOfDay::Day, TimeOfDay::Night];

    pub fn label(self) -> &'static str {
        match self {
            TimeOfDay::Any => "any time",
            TimeOfDay::Day => "day",
            TimeOfDay::Night => "night",
        }
    }
}

/// One spawn rule: a variant joins a vanilla spawn list in some places.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpawnRule {
    /// `pack_id:name`, or just `name` for a variant of this pack.
    pub mob: String,
    /// The vanilla list it joins; absent = its base mob's list.
    pub list: Option<SpawnList>,
    /// The weight in the biome's list (vanilla: zombie 100, pig 10, bat 10, squid 10; the weights of the list add up).
    pub weight: i32,
    /// The most of this kind one spawn group makes (a group is up to four tries around one spot).
    pub group: i32,
    /// Biome ids (the column's biome, or the band biome where the spot is in one); empty = every biome.
    pub biomes: Vec<i32>,
    /// The block light level range at the spot (0 to 15; the base mob's own light rule applies as well).
    pub light_min: i32,
    pub light_max: i32,
    pub y_min: i32,
    pub y_max: i32,
    pub time: TimeOfDay,
    /// 0 overworld, -1 nether, 1 end.
    pub dimension: i32,
    pub enabled: bool,
}

impl Default for SpawnRule {
    fn default() -> Self {
        SpawnRule { mob: String::new(), list: None, weight: 10, group: 4, biomes: Vec::new(), light_min: 0, light_max: 15, y_min: -128, y_max: 512, time: TimeOfDay::Any, dimension: 0, enabled: true }
    }
}

impl SpawnRule {
    /// The rule's full variant key given the pack it is in.
    pub fn key(&self, pack_id: &str) -> String {
        if self.mob.contains(':') {
            self.mob.clone()
        } else {
            format!("{pack_id}:{}", self.mob)
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let name = self.mob.rsplit(':').next().unwrap_or("");
        if !valid_item_name(name) {
            return bad(format!("the mob \"{}\" is not a variant name", self.mob));
        }
        if !(1..=1000).contains(&self.weight) {
            return bad("the weight must be 1 to 1000");
        }
        if !(1..=16).contains(&self.group) {
            return bad("the group size must be 1 to 16");
        }
        if self.biomes.len() > 256 || self.biomes.iter().any(|b| !(0..=255).contains(b)) {
            return bad("the biome list holds at most 256 biome ids (0 to 255)");
        }
        if !(0..=15).contains(&self.light_min) || !(self.light_min..=15).contains(&self.light_max) {
            return bad("the light range must be inside 0 to 15, the low end not above the high end");
        }
        if self.y_min < -4096 || self.y_max > 4096 || self.y_max < self.y_min {
            return bad("the y range must be inside -4096 to 4096, the low end not above the high end");
        }
        if !(-1..=1).contains(&self.dimension) {
            return bad("the dimension must be -1, 0 or 1");
        }
        Ok(())
    }
}

/// `spawns.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpawnsFile {
    pub format: u32,
    pub rules: Vec<SpawnRule>,
}

impl Default for SpawnsFile {
    fn default() -> Self {
        SpawnsFile { format: FORMAT, rules: Vec::new() }
    }
}

impl SpawnsFile {
    pub fn parse(bytes: &[u8]) -> Result<SpawnsFile, String> {
        let f: SpawnsFile = serde_json::from_slice(bytes).map_err(|e| format!("not a spawns file: {e}"))?;
        if f.format > FORMAT {
            return bad(format!("spawns format {} was made by a newer version of the game (this one reads up to {FORMAT})", f.format));
        }
        if f.rules.len() > MAX_RULES {
            return bad(format!("at most {MAX_RULES} spawn rules"));
        }
        for (i, r) in f.rules.iter().enumerate() {
            r.validate().map_err(|e| format!("rule {}: {e}", i + 1))?;
        }
        Ok(f)
    }

    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).expect("spawns serialise");
        s.push('\n');
        s
    }
}

// ------------------------------------------------------------------------------------------------------------------------------ packs

/// One variant of a pack: its name (the file name without extension), the definition and the texture's PNG bytes when it has one.
#[derive(Clone, Debug)]
pub struct EntityEntry {
    pub name: String,
    pub def: EntityDef,
    pub texture: Option<Vec<u8>>,
}

/// A spawn rule resolved to a variant key.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedRule {
    /// `pack_id:name`.
    pub key: String,
    pub rule: SpawnRule,
}

/// The path of a texture in a pack.
pub fn texture_path(stem: &str) -> String {
    format!("textures/entity/{stem}.png")
}

/// The variants of a pack. An entry that does not parse is reported (the pack still loads; the rest is used).
pub fn read_pack(pack: &ContentPack) -> (Vec<EntityEntry>, Vec<String>) {
    let mut out = Vec::new();
    let mut problems = Vec::new();
    for (path, json) in &pack.entries {
        let Some(name) = path.strip_prefix("entities/").and_then(|r| r.strip_suffix(".json")) else { continue };
        match EntityDef::parse(json) {
            Ok(def) => {
                let texture = if def.texture.is_empty() { None } else { pack.entries.get(&texture_path(&def.texture)).cloned() };
                if !def.texture.is_empty() && texture.is_none() {
                    problems.push(format!("{path}: there is no {} (the base mob's own texture is used)", texture_path(&def.texture)));
                }
                if let (Some(png), Some(b)) = (&texture, def.base_info()) {
                    if let Some((w, h)) = png_size(png) {
                        if let Err(e) = texture_fits(b, w, h) {
                            problems.push(format!("{path}: {e}; the mob may look scrambled"));
                        }
                    }
                }
                out.push(EntityEntry { name: name.to_string(), def, texture });
            }
            Err(e) => problems.push(format!("{path}: {e}")),
        }
    }
    (out, problems)
}

/// The spawn rules of a pack, resolved to variant keys. A file that does not parse is reported.
pub fn read_spawns(pack: &ContentPack) -> (Vec<ResolvedRule>, Vec<String>) {
    let Some(bytes) = pack.entries.get(crate::pack::SPAWNS) else { return (Vec::new(), Vec::new()) };
    match SpawnsFile::parse(bytes) {
        Ok(f) => (f.rules.into_iter().map(|rule| ResolvedRule { key: rule.key(&pack.manifest.id), rule }).collect(), Vec::new()),
        Err(e) => (Vec::new(), vec![format!("{}: {e}", crate::pack::SPAWNS)]),
    }
}

/// Everything a world's active packs say about variants.
#[derive(Clone, Debug, Default)]
pub struct WorldEntities {
    /// `pack_id:name` -> variant, in pack order (a later pack's variant of the same key replaces the earlier).
    pub variants: BTreeMap<String, EntityEntry>,
    pub rules: Vec<ResolvedRule>,
    pub problems: Vec<String>,
}

impl WorldEntities {
    pub fn is_empty(&self) -> bool {
        self.variants.is_empty()
    }
}

/// The variants and spawn rules of a world's active packs in order.
pub fn from_content(c: &crate::world::WorldContent) -> WorldEntities {
    let mut w = WorldEntities::default();
    for lp in c.active() {
        let (list, more) = read_pack(&lp.pack);
        w.problems.extend(more.into_iter().map(|m| format!("{}: {m}", lp.file)));
        for e in list {
            w.variants.insert(format!("{}:{}", lp.pack.manifest.id, e.name), e);
        }
        let (rules, more) = read_spawns(&lp.pack);
        w.problems.extend(more.into_iter().map(|m| format!("{}: {m}", lp.file)));
        w.rules.extend(rules);
    }
    // a rule for a variant nobody defines is reported and dropped
    let known: Vec<String> = w.variants.keys().cloned().collect();
    let mut dropped = Vec::new();
    w.rules.retain(|r| {
        let ok = known.contains(&r.key);
        if !ok {
            dropped.push(format!("a spawn rule names {}, which no pack defines", r.key));
        }
        ok
    });
    w.problems.extend(dropped);
    w
}

/// The pack entries of one variant (`entities/<name>.json`, and its texture when it has one), to hand to `ContentPack::build` as extra entries.
pub fn pack_entries(name: &str, def: &EntityDef, texture: Option<&[u8]>) -> Result<BTreeMap<String, Vec<u8>>, String> {
    if !valid_item_name(name) {
        return bad(format!("\"{name}\" is not a usable entity name (1 to 64 characters of a-z 0-9 _ -)"));
    }
    def.validate()?;
    let mut m = BTreeMap::new();
    m.insert(format!("entities/{name}.json"), def.to_json().into_bytes());
    if let Some(png) = texture {
        if def.texture.is_empty() {
            return bad("the entity names no texture file but a texture was given");
        }
        if png_size(png).is_none() {
            return bad("the texture is not a PNG file");
        }
        m.insert(texture_path(&def.texture), png.to_vec());
    }
    Ok(m)
}

/// `Cave Zombie!` -> `cave_zombie` (a valid name; `entity` when nothing is left).
pub fn name_from(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let out: String = out.trim_matches('_').chars().take(48).collect();
    if out.is_empty() {
        "entity".into()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::Meta;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut v = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
        v.extend_from_slice(b"IHDR");
        v.extend_from_slice(&w.to_be_bytes());
        v.extend_from_slice(&h.to_be_bytes());
        v.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        v
    }

    fn def() -> EntityDef {
        EntityDef { name: "Cave Zombie".into(), base: "zombie".into(), texture: "cave_zombie".into(), scale: 1.2, ..EntityDef::default() }
    }

    #[test]
    fn a_default_def_round_trips_and_missing_keys_take_defaults() {
        let d = def();
        d.validate().unwrap();
        assert_eq!(EntityDef::parse(d.to_json().as_bytes()).unwrap(), d);
        let p = EntityDef::parse(br#"{"name":"Big pig","base":"pig","scale":2.0,"from_the_future":1}"#).unwrap();
        assert_eq!((p.base.as_str(), p.scale, p.attributes.health, p.ai, p.xp), ("pig", 2.0, 1.0, Ai::Default, -1));
        assert!(EntityDef::parse(br#"{"format":99,"name":"x"}"#).unwrap_err().contains("newer"));
    }

    #[test]
    fn bad_numbers_and_names_are_refused_in_words() {
        let mut d = def();
        d.scale = 3.0;
        assert!(d.validate().unwrap_err().contains("scale"));
        let mut d = def();
        d.base = "dragon".into();
        assert!(d.validate().unwrap_err().contains("not a base mob"));
        let mut d = def();
        d.drops.push(DropDef { min: 3, max: 1, ..DropDef::default() });
        assert!(d.validate().unwrap_err().contains("count"));
        let mut d = def();
        d.sounds.hurt = "mob.nothing".into();
        assert!(d.validate().unwrap_err().contains("hurt sound"));
        d.sounds.hurt = "none".into();
        d.validate().unwrap();
        let mut d = def();
        d.name = "  ".into();
        assert!(d.validate().unwrap_err().contains("name"));
    }

    #[test]
    fn the_base_table_is_consistent() {
        for b in BASES {
            assert!(!b.label.is_empty() && b.sheet.0 > 0 && b.sheet.1 > 0, "{}", b.key);
            assert_eq!(base(b.key).unwrap().key, b.key);
        }
        let mut keys: Vec<_> = BASES.iter().map(|b| b.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), BASES.len());
        assert_eq!(base_by_spawn_name("PigZombie").unwrap().key, "zombie_pigman");
        assert!(base_by_spawn_name("").is_none());
        for (s, _) in SOUNDS {
            assert_eq!(sound(s), Some(s));
        }
    }

    #[test]
    fn a_texture_must_have_the_sheet_shape() {
        let zombie = base("zombie").unwrap();
        assert!(texture_fits(zombie, 64, 64).is_ok() && texture_fits(zombie, 128, 128).is_ok() && texture_fits(zombie, 256, 256).is_ok());
        let e = texture_fits(zombie, 64, 32).unwrap_err();
        assert!(e.contains("64x64") && e.contains("64x32"), "{e}");
        assert_eq!(png_size(&png(64, 32)), Some((64, 32)));
        assert_eq!(png_size(b"nope"), None);
    }

    #[test]
    fn a_pack_with_an_entity_a_texture_and_spawns_reads_back() {
        let mut extra = pack_entries("cave_zombie", &def(), Some(&png(64, 64))).unwrap();
        let rules = SpawnsFile { rules: vec![SpawnRule { mob: "cave_zombie".into(), biomes: vec![1, 4], ..SpawnRule::default() }], ..SpawnsFile::default() };
        extra.insert(crate::pack::SPAWNS.into(), rules.to_json().into_bytes());
        let pack = ContentPack::build(&Meta { name: "Deep Mobs".into(), ..Meta::default() }, "test", None, extra).unwrap();
        assert_eq!(pack.summary().entities, 1);
        assert_eq!(pack.summary().textures, 1);
        assert!(pack.summary().spawns);
        assert_eq!(pack.provides(), vec![("entity", "cave_zombie".to_string())]);
        let (list, problems) = read_pack(&pack);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!((list[0].name.as_str(), list[0].def.scale, list[0].texture.is_some()), ("cave_zombie", 1.2, true));
        let (rules, problems) = read_spawns(&pack);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!((rules[0].key.as_str(), rules[0].rule.biomes.clone()), ("deep_mobs:cave_zombie", vec![1, 4]));
        // the bytes survive a write and a read
        let again = crate::read(&pack.to_bytes().unwrap()).unwrap();
        assert_eq!(again.to_bytes().unwrap(), pack.to_bytes().unwrap());
        assert!(pack.client_facing());
    }

    #[test]
    fn a_missing_or_misshapen_texture_is_reported_not_fatal() {
        let mut extra = BTreeMap::new();
        extra.insert("entities/a.json".to_string(), def().to_json().into_bytes());
        let pack = ContentPack::build(&Meta { name: "P".into(), ..Meta::default() }, "test", None, extra).unwrap();
        let (list, problems) = read_pack(&pack);
        assert_eq!(list.len(), 1);
        assert!(problems[0].contains("no textures/entity/cave_zombie.png"), "{problems:?}");
        let extra = pack_entries("a", &def(), Some(&png(64, 32))).unwrap();
        let pack = ContentPack::build(&Meta { name: "P".into(), ..Meta::default() }, "test", None, extra).unwrap();
        let (_, problems) = read_pack(&pack);
        assert!(problems[0].contains("scrambled"), "{problems:?}");
    }

    #[test]
    fn spawn_rules_resolve_and_validate() {
        let r = SpawnRule { mob: "x".into(), ..SpawnRule::default() };
        assert_eq!(r.key("p"), "p:x");
        assert_eq!(SpawnRule { mob: "q:y".into(), ..SpawnRule::default() }.key("p"), "q:y");
        for bad in [
            SpawnRule { mob: "x".into(), weight: 0, ..SpawnRule::default() },
            SpawnRule { mob: "x".into(), light_min: 9, light_max: 3, ..SpawnRule::default() },
            SpawnRule { mob: "x".into(), y_min: 10, y_max: 5, ..SpawnRule::default() },
            SpawnRule { mob: "x".into(), group: 0, ..SpawnRule::default() },
            SpawnRule { mob: "Bad Name".into(), ..SpawnRule::default() },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
        assert!(SpawnsFile::parse(br#"{"rules":[{"mob":"x","weight":5000}]}"#).unwrap_err().contains("rule 1"));
        assert!(SpawnsFile::parse(br#"{"rules":[{"mob":"x","list":"water"}]}"#).is_ok());
    }

    #[test]
    fn names_are_made_from_text() {
        assert_eq!(name_from("Cave Zombie!"), "cave_zombie");
        assert_eq!(name_from("???"), "entity");
        assert!(valid_item_name(&name_from("Ünï 12")));
    }
}
