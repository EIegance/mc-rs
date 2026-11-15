//! The sound categories (EXT-SND; **not vanilla**, an extension): the modern game's volume sliders (Options > "Music & Sounds...") on top
//! of 1.6.4's two (`Music` and `Sound`, which stay as vanilla has them, in options.txt).
//!
//! Every sound the client plays has a category; its loudness is the vanilla gain (`volume x the Sound slider`, or the Music slider for
//! the background music) times the level of its category times the Master level. A level is a share, 0 to 100 per cent; at 100 % each
//! factor is exactly `1.0f32`, so the gain is the vanilla one bit for bit.
//!
//! The levels are kept in the Rust options file (`rust-graphics.txt`, keys `sound_<category>`, see `gfx_options.rs`): the original client
//! reads neither that file nor those keys, and options.txt keeps only vanilla's `music:` and `sound:`.
//!
//! Vanilla's "Sound" slider is not the Master level: in 1.6.4 it scales the sound effects and the jukebox but not the background music
//! (Sound 0 and Music 100 % plays music), so mapping it to Master would change what the vanilla screen does. Master is its own level that
//! scales everything, music included.
//!
//! The assignment of a sound name to a category follows the modern game's `SoundSource` of the same sound where the name tells it;
//! where 1.6.4 uses one name for several sources (`random.bow` for a player and a skeleton, `random.fuse` for TNT and a creeper) the
//! commoner source of the modern game decides. The table is [`category_of`].

/// A volume slider of the "Music & Sounds" screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    /// Everything: scales the other nine too.
    Master,
    /// The background music (`music/`), besides vanilla's Music slider.
    Music,
    /// Jukebox records and note blocks (modern: `RECORDS`).
    Jukebox,
    /// Rain and thunder.
    Weather,
    /// Blocks: steps, digging, doors, chests, pistons, fire, liquids, explosions, the click of buttons and dispensers.
    Blocks,
    /// Hostile creatures (modern: `HOSTILE`).
    Hostile,
    /// Friendly creatures (modern: `NEUTRAL`: animals, villagers, golems, bats, minecarts).
    Friendly,
    /// The player: damage, eating and drinking, experience, bows and tools.
    Players,
    /// Ambient / environment: cave noises, fireworks, the portal's sound.
    Ambient,
    /// Proximity voice chat (VOICE; not a 1.6.4 sound: no sound name maps here, [`category_of`] never returns it).
    Voice,
}

/// Every category in the order of the screen and of [`Levels`].
#[cfg(test)]
pub const ALL: [Category; 10] = [
    Category::Master,
    Category::Music,
    Category::Jukebox,
    Category::Weather,
    Category::Blocks,
    Category::Hostile,
    Category::Friendly,
    Category::Players,
    Category::Ambient,
    Category::Voice,
];

impl Category {
    /// The position in [`ALL`] and in [`Levels`].
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The suffix of the options file's key (`sound_<key>`).
    #[cfg(test)]
    pub const fn key(self) -> &'static str {
        match self {
            Category::Master => "master",
            Category::Music => "music",
            Category::Jukebox => "jukebox",
            Category::Weather => "weather",
            Category::Blocks => "blocks",
            Category::Hostile => "hostile",
            Category::Friendly => "friendly",
            Category::Players => "players",
            Category::Ambient => "ambient",
            Category::Voice => "voice",
        }
    }

    /// The slider's label (the modern game's words).
    #[cfg(test)]
    pub const fn label(self) -> &'static str {
        match self {
            Category::Master => "Master Volume",
            Category::Music => "Music",
            Category::Jukebox => "Jukebox/Note Blocks",
            Category::Weather => "Weather",
            Category::Blocks => "Blocks",
            Category::Hostile => "Hostile Creatures",
            Category::Friendly => "Friendly Creatures",
            Category::Players => "Players",
            Category::Ambient => "Ambient/Environment",
            Category::Voice => "Voice Chat",
        }
    }
}

/// The options file's keys, in the order of [`ALL`].
pub const KEYS: [&str; 10] = [
    "sound_master",
    "sound_music",
    "sound_jukebox",
    "sound_weather",
    "sound_blocks",
    "sound_hostile",
    "sound_friendly",
    "sound_players",
    "sound_ambient",
    "sound_voice",
];

/// Whether `key` is one of [`KEYS`].
#[cfg(test)]
pub fn is_key(key: &str) -> bool {
    KEYS.contains(&key)
}

/// The levels in per cent, in the order of [`ALL`].
pub type Levels = [u8; 10];

/// Every level at 100 %: vanilla.
pub const VANILLA: Levels = [100; 10];

/// The factor a category's level multiplies a gain by: `percent / 100` as an `f32`, exactly `1.0` at 100.
pub fn factor(percent: u8) -> f32 {
    f32::from(percent.min(100)) / 100.0
}

/// The volume levels the sound engine applies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mix {
    levels: [f32; 10],
}

impl Default for Mix {
    fn default() -> Self {
        Mix { levels: [1.0; 10] }
    }
}

impl Mix {
    pub fn from_levels(l: &Levels) -> Mix {
        let mut levels = [1.0; 10];
        for (f, p) in levels.iter_mut().zip(l) {
            *f = factor(*p);
        }
        Mix { levels }
    }

    /// The factor for a sound of `c`: its level times Master's (Master itself: only its own level).
    pub fn gain(&self, c: Category) -> f32 {
        match c {
            Category::Master => self.levels[0],
            _ => self.levels[c.index()] * self.levels[0],
        }
    }
}

/// The category of the sound `name` (a 1.6.4 sound name as `SoundEngine.play` gets it). The first rule that matches wins; a name no rule
/// knows is Ambient/Environment.
pub fn category_of(name: &str) -> Category {
    const RULES: &[(&str, Category)] = &[
        // (the pigman, the horses of the undead and the skeletons are caught before their families)
        // (BP-1: the ender chest's own sounds are the chest's, `random.chest*`, in the Blocks category)
        ("bp.enderchest.", Category::Blocks),
        // (`bp_stonecutter`: the cut is a block sound)
        ("bp.stonecutter.", Category::Blocks),
        // (the VOX barrel's open and close: the chest's sounds)
        ("bp.barrel.", Category::Blocks),
        ("bp.bell.", Category::Blocks),
        // (`bp_leads`: the lead's sounds are the animals' - modern plays them in the neutral category)
        ("bp.lead.", Category::Friendly),
        ("music.", Category::Music),
        ("note.", Category::Jukebox),
        ("records.", Category::Jukebox),
        ("ambient.weather.", Category::Weather),
        ("ambient.", Category::Ambient),
        ("fireworks.", Category::Ambient),
        ("portal.", Category::Ambient),
        ("step.", Category::Blocks),
        ("dig.", Category::Blocks),
        ("tile.", Category::Blocks),
        ("fire.fire", Category::Blocks),
        ("fire.", Category::Players),
        ("liquid.swim", Category::Players),
        ("liquid.splash", Category::Players),
        ("liquid.", Category::Blocks),
        ("minecart.", Category::Friendly),
        ("damage.", Category::Players),
        ("mob.zombiepig.", Category::Hostile),
        ("mob.zombie.", Category::Hostile),
        ("mob.skeleton.", Category::Hostile),
        ("mob.creeper.", Category::Hostile),
        ("mob.spider.", Category::Hostile),
        ("mob.endermen.", Category::Hostile),
        ("mob.enderdragon.", Category::Hostile),
        ("mob.ghast.", Category::Hostile),
        ("mob.blaze.", Category::Hostile),
        ("mob.slime.", Category::Hostile),
        ("mob.magmacube.", Category::Hostile),
        ("mob.silverfish.", Category::Hostile),
        ("mob.witch.", Category::Hostile),
        ("mob.wither.", Category::Hostile),
        ("mob.attack", Category::Hostile),
        ("mob.", Category::Friendly),
        ("random.door_", Category::Blocks),
        ("random.chest", Category::Blocks),
        ("random.click", Category::Blocks),
        ("random.fizz", Category::Blocks),
        ("random.explode", Category::Blocks),
        ("random.glass", Category::Blocks),
        ("random.anvil_", Category::Blocks),
        ("random.fuse", Category::Hostile),
        ("random.", Category::Players),
    ];
    RULES.iter().find(|(p, _)| name.starts_with(p)).map_or(Category::Ambient, |(_, c)| *c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_indexes_keys_and_labels_line_up() {
        for (i, c) in ALL.iter().enumerate() {
            assert_eq!(c.index(), i);
            assert_eq!(KEYS[i], format!("sound_{}", c.key()));
            assert!(!c.label().is_empty());
        }
        assert!(is_key("sound_weather") && !is_key("sound") && !is_key("music"));
    }

    #[test]
    fn the_levels_are_exactly_one_at_100_percent_and_scale_linearly() {
        assert_eq!(factor(100).to_bits(), 1.0f32.to_bits());
        assert_eq!(factor(0), 0.0);
        assert_eq!(factor(50), 0.5);
        assert_eq!(factor(250), 1.0, "above 100 is limited");
        let m = Mix::from_levels(&VANILLA);
        assert_eq!(m, Mix::default());
        for c in ALL {
            assert_eq!(m.gain(c).to_bits(), 1.0f32.to_bits(), "{c:?}");
        }
        // a gain at 100 % is the vanilla gain bit for bit, whatever the factor of the engine is multiplied with
        for v in [0.0f32, 0.18, 0.25, 0.3, 0.7, 1.0] {
            assert_eq!((v * 0.37f32 * m.gain(Category::Blocks)).to_bits(), (v * 0.37f32).to_bits());
        }
    }

    #[test]
    fn a_category_gain_is_its_level_times_master() {
        let mut l = VANILLA;
        l[Category::Master.index()] = 50;
        l[Category::Weather.index()] = 40;
        let m = Mix::from_levels(&l);
        assert_eq!(m.gain(Category::Master), 0.5);
        assert_eq!(m.gain(Category::Weather), 0.4f32 * 0.5);
        assert_eq!(m.gain(Category::Blocks), 0.5, "a category at 100 % follows Master");
        l[Category::Master.index()] = 0;
        let m = Mix::from_levels(&l);
        for c in ALL {
            assert_eq!(m.gain(c), 0.0, "Master 0 silences {c:?}");
        }
    }

    #[test]
    fn the_sounds_of_1_6_4_have_the_modern_categories() {
        use Category::*;
        for (name, want) in [
            ("ambient.weather.rain", Weather),
            ("ambient.weather.thunder", Weather),
            ("ambient.cave.cave", Ambient),
            ("mob.zombie.say", Hostile),
            ("mob.zombie.woodbreak", Hostile),
            ("mob.zombiepig.zpigangry", Hostile),
            ("mob.skeleton.hurt", Hostile),
            ("mob.creeper.say", Hostile),
            ("mob.spider.step", Hostile),
            ("mob.endermen.portal", Hostile),
            ("mob.enderdragon.growl", Hostile),
            ("mob.ghast.fireball", Hostile),
            ("mob.blaze.breathe", Hostile),
            ("mob.slime.big", Hostile),
            ("mob.magmacube.small", Hostile),
            ("mob.silverfish.kill", Hostile),
            ("mob.witch.idle", Hostile),
            ("mob.wither.spawn", Hostile),
            ("mob.attack", Hostile),
            ("mob.cow.say", Friendly),
            ("mob.pig.step", Friendly),
            ("mob.sheep.shear", Friendly),
            ("mob.chicken.plop", Friendly),
            ("mob.cat.meow", Friendly),
            ("mob.wolf.bark", Friendly),
            ("mob.horse.gallop", Friendly),
            ("mob.horse.zombie.idle", Friendly),
            ("mob.villager.haggle", Friendly),
            ("mob.irongolem.hit", Friendly),
            ("mob.bat.takeoff", Friendly),
            ("minecart.base", Friendly),
            ("step.grass", Blocks),
            ("dig.stone", Blocks),
            ("random.door_open", Blocks),
            ("random.chestopen", Blocks),
            ("random.click", Blocks),
            ("random.explode", Blocks),
            ("random.fizz", Blocks),
            ("random.anvil_land", Blocks),
            ("tile.piston.out", Blocks),
            ("tile.bed.occupied", Blocks),
            ("fire.fire", Blocks),
            ("liquid.water", Blocks),
            ("liquid.lavapop", Blocks),
            ("note.harp", Jukebox),
            ("records.cat", Jukebox),
            ("damage.hit", Players),
            ("damage.fallbig", Players),
            ("random.eat", Players),
            ("random.drink", Players),
            ("random.burp", Players),
            ("random.levelup", Players),
            ("random.orb", Players),
            ("random.pop", Players),
            ("random.bow", Players),
            ("random.break", Players),
            ("fire.ignite", Players),
            ("liquid.splash", Players),
            ("liquid.swim", Players),
            ("random.fuse", Hostile),
            ("portal.portal", Ambient),
            ("portal.trigger", Ambient),
            ("fireworks.launch", Ambient),
            ("music.menu", Music),
            ("something.unknown", Ambient),
        ] {
            assert_eq!(category_of(name), want, "{name}");
        }
    }

    #[test]
    fn the_vanilla_sound_names_are_all_in_a_category_on_purpose() {
        // a family that is not Ambient by default must not fall through to it by a typo in its prefix
        for name in ["mob.zombie.say", "step.sand", "dig.wood", "note.bass", "random.door_close"] {
            assert_ne!(category_of(name), Category::Ambient, "{name}");
        }
    }
}
