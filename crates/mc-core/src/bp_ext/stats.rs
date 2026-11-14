//! `bp_more_stats`: the modern statistics 1.6.4 does not keep (BP-4, `docs/extensions/backports/PLAN.md` item 16).
//!
//! 1.6.4 keeps its statistics on the client: the server sends each non-local one as packet 200 (`Stat { id, amount }`), the client adds it to its
//! `PlayerStats` (the file `stats_<user>.dat` or the per-world record) and counts the local ones (distances, jumps, minutes played) itself. The new
//! counters travel the same way, with ids in their own range so a vanilla statistic is never touched and a world written with the feature off
//! has no new key:
//!
//! | ids | meaning |
//! |---|---|
//! | `BASE + n` | picked up, item id `n` (server) |
//! | `BASE + 4096 + n` | dropped, item id `n` (server) |
//! | `BASE + 8192 + n` | mobs of type `n` killed by the player (server; `0` is a player) |
//! | `BASE + 12288 + n` | killed by a mob of type `n` (server) |
//! | `BASE + 16384 + n` | the custom counters of [`CUSTOM`] |
//! | `BASE + 20480 + n` | block `n` mined, every block (server; the vanilla "mined" skips crops and merges grass into dirt) |
//!
//! Every hook in the game tests [`Feature::MoreStats`](mc_backports::Feature::MoreStats) first: with it off nothing is counted, sent or written.
//! A counter that restarts (time since death, time since rest) is local and counted per tick by the client's body; the server restarts it with
//! the amount [`RESET`].

use crate::entity::{Entity, MobKind};
use crate::stats::Formatter;
use mc_backports::ids::STAT_BASE;

/// The first id of the range.
pub const BASE: i32 = STAT_BASE as i32;
/// The size of each block of ids.
pub const KIND: i32 = 4096;
/// The amount of a packet 200 that sets a restartable counter back to 0.
pub const RESET: i32 = i32::MIN;

pub const PICKED_UP: i32 = BASE;
pub const DROPPED: i32 = BASE + KIND;
pub const KILLED: i32 = BASE + 2 * KIND;
pub const KILLED_BY: i32 = BASE + 3 * KIND;
pub const CUSTOM_BASE: i32 = BASE + 4 * KIND;
pub const MINED_ANY: i32 = BASE + 5 * KIND;
/// One past the last id of the range.
pub const END: i32 = BASE + 6 * KIND;

/// A custom counter: its offset, its English name (modern wording), how it prints, whether the client counts it itself and whether the server can
/// restart it.
pub struct Custom {
    pub n: i32,
    pub name: &'static str,
    pub formatter: Formatter,
    pub local: bool,
    pub resettable: bool,
}

const fn c(n: i32, name: &'static str, formatter: Formatter, local: bool, resettable: bool) -> Custom {
    Custom { n, name, formatter, local, resettable }
}

pub const OPEN_CHEST: i32 = CUSTOM_BASE;
pub const OPEN_ENDER_CHEST: i32 = CUSTOM_BASE + 1;
pub const TRIGGER_TRAPPED_CHEST: i32 = CUSTOM_BASE + 2;
pub const CRAFTING_TABLE: i32 = CUSTOM_BASE + 3;
pub const FURNACE: i32 = CUSTOM_BASE + 4;
pub const BREWING_STAND: i32 = CUSTOM_BASE + 5;
pub const BEACON: i32 = CUSTOM_BASE + 6;
pub const ANVIL: i32 = CUSTOM_BASE + 7;
pub const ENCHANTING_TABLE: i32 = CUSTOM_BASE + 8;
pub const INSPECT_DISPENSER: i32 = CUSTOM_BASE + 9;
pub const INSPECT_DROPPER: i32 = CUSTOM_BASE + 10;
pub const INSPECT_HOPPER: i32 = CUSTOM_BASE + 11;
pub const PLAY_NOTEBLOCK: i32 = CUSTOM_BASE + 12;
pub const TUNE_NOTEBLOCK: i32 = CUSTOM_BASE + 13;
pub const EAT_CAKE_SLICE: i32 = CUSTOM_BASE + 14;
pub const FILL_CAULDRON: i32 = CUSTOM_BASE + 15;
pub const USE_CAULDRON: i32 = CUSTOM_BASE + 16;
pub const POT_FLOWER: i32 = CUSTOM_BASE + 17;
pub const SLEEP_IN_BED: i32 = CUSTOM_BASE + 18;
pub const TALKED_TO_VILLAGER: i32 = CUSTOM_BASE + 19;
pub const TRADED_WITH_VILLAGER: i32 = CUSTOM_BASE + 20;
pub const PLAY_RECORD: i32 = CUSTOM_BASE + 21;
pub const ENCHANT_ITEM: i32 = CUSTOM_BASE + 22;
pub const DAMAGE_ABSORBED: i32 = CUSTOM_BASE + 23;
pub const DAMAGE_RESISTED: i32 = CUSTOM_BASE + 24;
pub const DAMAGE_BLOCKED: i32 = CUSTOM_BASE + 25;
pub const SNEAK_TIME: i32 = CUSTOM_BASE + 26;
pub const TIME_SINCE_DEATH: i32 = CUSTOM_BASE + 27;
pub const TIME_SINCE_REST: i32 = CUSTOM_BASE + 28;
pub const CM_SPRINT: i32 = CUSTOM_BASE + 29;
pub const CM_CROUCH: i32 = CUSTOM_BASE + 30;
pub const CM_HORSE: i32 = CUSTOM_BASE + 31;

/// The custom counters, in the order the General tab lists them after the vanilla ones.
pub const CUSTOM: [Custom; 32] = [
    c(0, "Chests Opened", Formatter::Number, false, false),
    c(1, "Ender Chests Opened", Formatter::Number, false, false),
    c(2, "Trapped Chests Triggered", Formatter::Number, false, false),
    c(3, "Interactions with Crafting Table", Formatter::Number, false, false),
    c(4, "Interactions with Furnace", Formatter::Number, false, false),
    c(5, "Interactions with Brewing Stand", Formatter::Number, false, false),
    c(6, "Interactions with Beacon", Formatter::Number, false, false),
    c(7, "Interactions with Anvil", Formatter::Number, false, false),
    c(8, "Interactions with Enchanting Table", Formatter::Number, false, false),
    c(9, "Dispensers Searched", Formatter::Number, false, false),
    c(10, "Droppers Searched", Formatter::Number, false, false),
    c(11, "Hoppers Searched", Formatter::Number, false, false),
    c(12, "Note Blocks Played", Formatter::Number, false, false),
    c(13, "Note Blocks Tuned", Formatter::Number, false, false),
    c(14, "Cake Slices Eaten", Formatter::Number, false, false),
    c(15, "Cauldrons Filled", Formatter::Number, false, false),
    c(16, "Water Taken from Cauldron", Formatter::Number, false, false),
    c(17, "Plants Potted", Formatter::Number, false, false),
    c(18, "Times Slept in a Bed", Formatter::Number, false, false),
    c(19, "Talked to Villagers", Formatter::Number, false, false),
    c(20, "Traded with Villagers", Formatter::Number, false, false),
    c(21, "Music Discs Played", Formatter::Number, false, false),
    c(22, "Items Enchanted", Formatter::Number, false, false),
    c(23, "Damage Absorbed", Formatter::DivideByTen, false, false),
    c(24, "Damage Resisted", Formatter::DivideByTen, false, false),
    c(25, "Damage Blocked with Sword", Formatter::DivideByTen, false, false),
    c(26, "Sneak Time", Formatter::Time, true, false),
    c(27, "Time Since Last Death", Formatter::Time, true, true),
    c(28, "Time Since Last Rest", Formatter::Time, true, true),
    c(29, "Distance Sprinted", Formatter::Distance, true, false),
    c(30, "Distance Crouched", Formatter::Distance, true, false),
    c(31, "Distance by Horse", Formatter::Distance, true, false),
];

/// The custom counter of an id, if it is one.
pub fn custom_of(stat: i32) -> Option<&'static Custom> {
    stat.checked_sub(CUSTOM_BASE).and_then(|n| CUSTOM.get(usize::try_from(n).ok()?))
}

/// The mobs the kill counters know: (`Entities.getId`, the 1.6.4 language key `entity.<name>.name`'s name). `0` is a player.
pub const MOBS: [(i32, &str); 30] = [
    (0, "Player"),
    (50, "Creeper"),
    (51, "Skeleton"),
    (52, "Spider"),
    (53, "Giant"),
    (54, "Zombie"),
    (55, "Slime"),
    (56, "Ghast"),
    (57, "PigZombie"),
    (58, "Enderman"),
    (59, "CaveSpider"),
    (60, "Silverfish"),
    (61, "Blaze"),
    (62, "LavaSlime"),
    (63, "EnderDragon"),
    (64, "WitherBoss"),
    (65, "Bat"),
    (66, "Witch"),
    (90, "Pig"),
    (91, "Sheep"),
    (92, "Cow"),
    (93, "Chicken"),
    (94, "Squid"),
    (95, "Wolf"),
    (96, "MushroomCow"),
    (97, "SnowMan"),
    (98, "Ozelot"),
    (99, "VillagerGolem"),
    (100, "EntityHorse"),
    (120, "Villager"),
];

/// Whether `stat` is in the range at all and a valid counter of it (an unknown id of the range is not kept by a stats file).
pub fn is_valid(stat: i32) -> bool {
    if !(BASE..END).contains(&stat) {
        return false;
    }
    let (kind, n) = ((stat - BASE) / KIND, (stat - BASE) % KIND);
    match kind {
        0 | 1 => crate::item::registered(n).is_some(),
        2 | 3 => MOBS.iter().any(|m| m.0 == n),
        4 => (n as usize) < CUSTOM.len(),
        _ => n > 0 && crate::block::registered(n).is_some(),
    }
}

/// `Stat.local` of a new counter: the client counts it, a packet 200 for it is ignored (except the [`RESET`] of a restartable one).
pub fn is_local(stat: i32) -> bool {
    custom_of(stat).is_some_and(|c| c.local)
}

/// Whether the server can restart this counter with [`RESET`].
pub fn is_resettable(stat: i32) -> bool {
    custom_of(stat).is_some_and(|c| c.resettable)
}

/// The id of the counter of an item in a block of ids (`PICKED_UP`, `DROPPED`, `KILLED`, `KILLED_BY`, `MINED_ANY`), if the item fits the block.
pub fn of(block_base: i32, n: i32) -> Option<i32> {
    (0..KIND).contains(&n).then_some(block_base + n)
}

/// The `Entities.getId` of a mob kind.
pub fn mob_type_of_kind(kind: MobKind) -> i32 {
    match kind {
        MobKind::Chicken => 93,
        MobKind::Pig => 90,
        MobKind::Cow => 92,
        MobKind::Sheep => 91,
        MobKind::Zombie => 54,
        MobKind::ZombiePigman => 57,
        MobKind::Skeleton => 51,
        MobKind::Creeper => 50,
        MobKind::Spider => 52,
        MobKind::CaveSpider => 59,
        MobKind::Silverfish => 60,
        MobKind::Witch => 66,
        MobKind::Ocelot => 98,
        MobKind::Squid => 94,
        MobKind::Slime => 55,
        MobKind::MagmaCube => 62,
        MobKind::Ghast => 56,
        MobKind::Blaze => 61,
        MobKind::EnderDragon => 63,
        MobKind::Enderman => 58,
        MobKind::MushroomCow => 96,
        MobKind::Wolf => 95,
        MobKind::Horse => 100,
        MobKind::Villager => 120,
        MobKind::IronGolem => 99,
        MobKind::SnowGolem => 97,
        MobKind::Wither => 64,
    }
}

/// The mob type a killer or a victim is counted as: its `Entities.getId`, `0` for a player, none for anything that is no mob.
pub fn type_of(e: &Entity) -> Option<i32> {
    match e {
        Entity::Player(_) => Some(0),
        Entity::Bat(_) => Some(65),
        Entity::PathMob(m) => Some(mob_type_of_kind(m.kind)),
        _ => None,
    }
}

/// `Math.round(amount * 10)`: the tenths a damage counter adds (the vanilla damage counters' unit).
pub fn tenths(amount: f32) -> i32 {
    (amount * 10.0f32 + 0.5f32).floor() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ranges_do_not_overlap_the_vanilla_ids() {
        // vanilla's highest id is the items-broken base plus an item id
        const { assert!(BASE > crate::stats::ITEMS_BROKEN_BASE + 32000) };
        assert!(!is_valid(crate::stats::CM_WALKED) && !is_valid(crate::stats::ITEMS_USED_BASE + 276));
        assert!(is_valid(PICKED_UP + 276) && is_valid(DROPPED + 4) && is_valid(KILLED + 50) && is_valid(KILLED_BY));
        assert!(is_valid(MINED_ANY + 59), "wheat is a block with no vanilla mined counter");
        assert!(!is_valid(KILLED + 49) && !is_valid(CUSTOM_BASE + 32) && !is_valid(END) && !is_valid(MINED_ANY));
    }

    #[test]
    fn the_custom_table_is_in_id_order_and_the_local_ones_are_the_ones_the_client_counts() {
        for (i, c) in CUSTOM.iter().enumerate() {
            assert_eq!(c.n, i as i32);
        }
        assert!(is_local(SNEAK_TIME) && is_local(CM_SPRINT) && is_local(TIME_SINCE_DEATH));
        assert!(!is_local(OPEN_CHEST) && !is_local(DAMAGE_ABSORBED) && !is_local(PICKED_UP + 1));
        assert!(is_resettable(TIME_SINCE_REST) && !is_resettable(SNEAK_TIME));
    }

    #[test]
    fn the_new_ids_are_known_to_the_stats_file_and_survive_it() {
        use crate::stats::{self, Deserialized, UuidMap};
        use std::collections::HashMap;
        let uuids = UuidMap::parse("");
        let mut m = HashMap::new();
        m.insert(stats::CM_WALKED, 12_345);
        m.insert(PICKED_UP + 264, 7);
        m.insert(DROPPED + 276, 1);
        m.insert(KILLED + 50, 3);
        m.insert(KILLED_BY + 51, 2);
        m.insert(OPEN_CHEST, 40);
        m.insert(SNEAK_TIME, 600);
        m.insert(MINED_ANY + 59, 9);
        assert!(m.keys().all(|k| stats::is_known(*k)), "known to the file's reader");
        assert!(stats::is_local(SNEAK_TIME) && !stats::is_local(OPEN_CHEST));
        let text = stats::serialize(Some("Steve"), "local", &m, &uuids);
        let joined: String = text.split("\r\n").collect();
        assert_eq!(stats::deserialize(&joined, &uuids), Deserialized::Stats(m), "every key comes back with its value");
        // a file of a game with the feature off has no key of the range, and an id that is no counter of it is dropped by the reader
        let vanilla: HashMap<i32, i32> = [(stats::CM_WALKED, 5), (stats::MOBS_KILLED, 1)].into_iter().collect();
        assert!(vanilla.keys().all(|k| !(BASE..END).contains(k)));
        assert!(!stats::is_known(KILLED + 49) && !stats::is_known(END));
    }

    #[test]
    fn every_mob_kind_has_a_type_the_kill_counters_know() {
        use MobKind::*;
        for k in [Chicken, Pig, Cow, Sheep, Zombie, ZombiePigman, Skeleton, Creeper, Spider, CaveSpider, Silverfish, Witch, Ocelot, Squid, Slime, MagmaCube, Ghast, Blaze, EnderDragon, Enderman, MushroomCow, Wolf, Horse, Villager, IronGolem, SnowGolem, Wither] {
            assert!(MOBS.iter().any(|m| m.0 == mob_type_of_kind(k)), "{k:?}");
        }
    }

    #[test]
    fn tenths_round_like_math_round() {
        assert_eq!(tenths(0.0), 0);
        assert_eq!(tenths(2.5), 25);
        assert_eq!(tenths(0.04), 0);
        assert_eq!(tenths(0.05), 1);
    }
}
