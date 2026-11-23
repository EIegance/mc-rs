//! VOX-SND (**not vanilla**; a client sound option, "Villager Sounds..."): which sounds a villager caused.
//!
//! A sound packet (62) carries a name, a place, a volume and a pitch, and nothing about who made it. The server tags the sounds the villagers cause by
//! putting a prefix on the name (`vox:<kind>|random.door_open`): the client splits it off, plays the sound under its plain name (so the same file, the same
//! category and the same random choice) and multiplies the gain by the level of the kind's slider. Sounds that have a name of their own need no tag:
//! `mob.villager.*` are the voices and `bp.bell.*` the bell ([`kind_of`]).
//!
//! Only the villagers' sounds are tagged, a player's door or bow keeps its plain name. Names are interned (a set of a few dozen at most), so a tagged name
//! is a `&'static str` like every other sound name of the world's events.

use std::sync::Mutex;

/// A slider of the Villager Sounds screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Idle, trade (yes, no, haggle), hurt and death: the `mob.villager.*` sounds of an adult.
    Voices,
    /// A door or a gate a villager opens or closes (a player's keeps its sound).
    Doors,
    /// The village bell, and the celebrations that ring it.
    Bell,
    /// Work: stations, the farmer's harvest, the fisher's rod, a drop-off in a store, the mason's scaffold.
    Work,
    /// A guard's armour on and off, its bow.
    Guards,
    /// A child's voice and play.
    Children,
}

/// Every kind, in the order of the screen and of [`Levels`].
pub const ALL: [Kind; 6] = [Kind::Voices, Kind::Doors, Kind::Bell, Kind::Work, Kind::Guards, Kind::Children];

/// The levels in per cent, in the order of [`ALL`].
pub type Levels = [u8; 6];

/// The default levels: every kind at 100 % (today's loudness) but the doors, at 25 % (the user found 50 % of the door sound too loud).
pub const DEFAULTS: Levels = [100, 25, 100, 100, 100, 100];

impl Kind {
    /// The position in [`ALL`] and in [`Levels`].
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The registry key of the kind's slider.
    pub const fn key(self) -> &'static str {
        match self {
            Kind::Voices => "sound_villager_voices",
            Kind::Doors => "sound_villager_doors",
            Kind::Bell => "sound_villager_bell",
            Kind::Work => "sound_villager_work",
            Kind::Guards => "sound_villager_guards",
            Kind::Children => "sound_villager_children",
        }
    }

    /// The word in a tagged name.
    const fn tag(self) -> &'static str {
        match self {
            Kind::Voices => "voices",
            Kind::Doors => "doors",
            Kind::Bell => "bell",
            Kind::Work => "work",
            Kind::Guards => "guards",
            Kind::Children => "children",
        }
    }

    fn from_tag(t: &str) -> Option<Kind> {
        ALL.into_iter().find(|k| k.tag() == t)
    }
}

const PREFIX: &str = "vox:";

/// The first client build (`mc_update::COMPAT`) that understands the tag; a client below it is sent the plain name.
pub const TAG_LEVEL: u32 = 46;

static INTERNED: Mutex<Vec<(Kind, &'static str, &'static str)>> = Mutex::new(Vec::new());

/// `name` marked as a sound of `kind` (`vox:doors|random.door_open`). The same pair always gives the same string.
pub fn tagged(kind: Kind, name: &'static str) -> &'static str {
    let mut t = INTERNED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = t.iter().find(|(k, n, _)| *k == kind && *n == name) {
        return found.2;
    }
    let full: &'static str = Box::leak(format!("{PREFIX}{}|{name}", kind.tag()).into_boxed_str());
    t.push((kind, name, full));
    full
}

/// A child's voice: a baby villager's `mob.villager.*` is tagged [`Kind::Children`], any other sound keeps its name.
pub fn child_voice(name: &'static str, baby: bool) -> &'static str {
    if baby && name.starts_with("mob.villager.") {
        tagged(Kind::Children, name)
    } else {
        name
    }
}

/// The plain name and the tag of a name from the wire. A name without a tag comes back whole; a tag this build does not know (a newer server's kind)
/// is cut off and the sound plays as its plain name, with no kind.
pub fn split(name: &str) -> (Option<Kind>, &str) {
    if let Some((tag, plain)) = name.strip_prefix(PREFIX).and_then(|r| r.split_once('|')) {
        return (Kind::from_tag(tag), plain);
    }
    (None, name)
}

/// The kind a sound belongs to: its tag, else the kind its plain name tells (`mob.villager.*` the voices, `bp.bell.*` the bell). `None`: not a villager's.
pub fn kind_of(name: &str) -> Option<Kind> {
    let (tag, plain) = split(name);
    tag.or_else(|| {
        if plain.starts_with("mob.villager.") {
            Some(Kind::Voices)
        } else if plain.starts_with("bp.bell.") {
            Some(Kind::Bell)
        } else {
            None
        }
    })
}

/// The bit of a world event 2001's data that marks the block a villager broke (the farmer's harvest): bits 0-11 are the block, 12-19 its metadata.
pub const BREAK_BY_VILLAGER: i32 = 1 << 20;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tagged_name_splits_back_and_is_interned() {
        let t = tagged(Kind::Doors, "random.door_open");
        assert_eq!(t, "vox:doors|random.door_open");
        assert!(std::ptr::eq(t, tagged(Kind::Doors, "random.door_open")));
        assert_eq!(split(t), (Some(Kind::Doors), "random.door_open"));
        assert_eq!(split("random.door_open"), (None, "random.door_open"));
        assert_eq!(split("vox:nonsense|x"), (None, "x"), "an unknown tag (a newer server's kind) plays as the plain name");
        assert_eq!(kind_of("vox:newkind|mob.villager.yes"), Some(Kind::Voices), "and has the plain name's own kind");
        assert_eq!(split("vox:doors"), (None, "vox:doors"));
    }

    #[test]
    fn every_kind_round_trips_and_has_its_own_key() {
        for (i, k) in ALL.into_iter().enumerate() {
            assert_eq!(k.index(), i);
            assert_eq!(kind_of(tagged(k, "random.pop")), Some(k));
            assert!(k.key().starts_with("sound_villager_"));
        }
        let mut keys: Vec<_> = ALL.iter().map(|k| k.key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 6);
    }

    #[test]
    fn untagged_names_are_classified_by_what_they_say() {
        assert_eq!(kind_of("mob.villager.idle"), Some(Kind::Voices));
        assert_eq!(kind_of("mob.villager.haggle"), Some(Kind::Voices));
        assert_eq!(kind_of("bp.bell.ring"), Some(Kind::Bell));
        for plain in ["random.door_open", "random.door_close", "random.bow", "mob.horse.armor", "random.pop", "mob.irongolem.hit", "dig.gravel"] {
            assert_eq!(kind_of(plain), None, "{plain}: a player's or another mob's sound is not a villager's");
        }
    }

    #[test]
    fn only_a_baby_villager_voice_becomes_a_childs() {
        assert_eq!(kind_of(child_voice("mob.villager.hit", true)), Some(Kind::Children));
        assert_eq!(child_voice("mob.villager.hit", false), "mob.villager.hit");
        assert_eq!(child_voice("mob.pig.say", true), "mob.pig.say");
    }

    #[test]
    fn the_doors_default_is_a_quarter_and_the_others_are_full() {
        assert_eq!(DEFAULTS, [100, 25, 100, 100, 100, 100]);
        assert_eq!(DEFAULTS[Kind::Doors.index()], 25);
    }
}
