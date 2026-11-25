//! The backport features, their setting keys and their client flag bits.

/// One backport. The order is the plan's (`docs/extensions/backports/PLAN.md` section 5); the numbers of [`Feature::flag_bit`] never change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Feature {
    GhastAim,
    MushroomSilk,
    EnderChestSound,
    WitchSounds,
    HoeSpeed,
    AxeLadder,
    PetDeath,
    FloorButtons,
    PostMounts,
    PanePost,
    CartStacking,
    EggSpawner,
    DyeWool,
    PickNbt,
    ModernF3,
    MoreStats,
    Tempt,
    ArrowMomentum,
    RodPull,
    ExplosionDrops,
    Sponge,
    Fishing,
    FishingEnchants,
    Leads,
    Boats,
    InvertedDetector,
    StainedGlass,
    WitherRose,
    Observer,
    Stonecutter,
    /// Server-only (no flag bit): baby zombies, pigmen and villager zombies drop and give experience as adults do.
    BabyZombies,
    DustDots,
    /// Server-only in the game logic (flag bit 21 tells a client to predict it): out of the water the air rises by 4 a tick, not 300 at once.
    AirRefill,
    /// Server-only: a dispenser facing an empty jukebox puts a music disc (a vanilla record or a Custom Disc) into it and it plays.
    DispenserJukebox,
    /// Beds are wood (`bp_bed_wood`): the bed's sounds are the planks', and an axe digs it at its tier speed (flag bit 22: a client predicts both).
    BedWood,
    /// Server-only: witches join the overworld's hostile spawn pool at weight 1 (zombie, skeleton, creeper and spider have 10); not in the Nether, the End or on mushroom islands.
    WitchSpawn,
    /// Client-only (`bp_beacon_tint`, live): stained glass and panes in a beacon's column tint the beam above them, each averaging its colour with the beam's.
    BeaconTint,
    /// Server-only (`bp_jukebox_automation`): a playing jukebox gives redstone power 15 until its song ends, hoppers and droppers put a disc into an empty
    /// jukebox, and a hopper below takes the disc out once the song is over.
    JukeboxAutomation,
    /// Client-only (`bp_jukebox_multi`, live): every jukebox keeps its own record stream, so several play at once (vanilla has one stream that the
    /// newest record takes over).
    JukeboxMulti,
    /// Client-only (`bp_beacon_tall_beam`, live): a beacon's beam reaches 1024 blocks above the beacon (vanilla 256).
    BeaconTallBeam,
    /// The VOX workstation blocks (`bp_vox_blocks`, VOX WP-B): the butcher block, kiln, composter, grindstone, smithing table, fletching table, loom,
    /// cartography table, barrel, ledger and guard post - their recipes, creative entries and the user's textures (and the Easel's and Disc Lathe's).
    VoxBlocks,
    /// Server-only (`bp_dupe_guards`): item duplications and losses that 1.6.4 has are closed (a chest or hopper minecart sent through a portal while a
    /// player has it open can no longer be emptied twice).
    DupeGuards,
    /// Server-only (`bp_hopper_bowl`): a hopper is a bowl, not a full cube, for what an item or an orb does inside it (no push-out through the sides of the
    /// kill chamber), and a hopper takes the items lying in its bowl as well as those above it (modern 1.13 hopper shape).
    HopperBowl,
    /// Packed ice (`bp_packed_ice`, block 219): an opaque, slippery cube that drops only with Silk Touch (modern 1.7); no recipe.
    PackedIce,
    /// Coarse dirt (`bp_coarse_dirt`, dirt 3:1, modern 1.8): grass and mycelium never spread onto it, a hoe turns it into dirt; 2 dirt and 2 gravel craft 4.
    CoarseDirt,
}

/// `(feature, setting key, bit in the MCRS|Ext v2 flags)`. A bit is given to the features a client predicts or draws (pane posts, floor buttons,
/// post mounts, cart stacking, re-dye wool (the crafting grid's result), pick NBT, hoe and axe speeds, boats, fishing, leads, more stats, sponge, mushrooms, dust dots, air refill, bed wood and each new block); a client
/// predicts vanilla for every bit its server does not set, so a vanilla or older server stays safe.
const TABLE: [(Feature, &str, Option<u8>); 45] = [
    (Feature::GhastAim, "bp_ghast_aim", None),
    (Feature::MushroomSilk, "bp_mushroom_silk", Some(0)),
    (Feature::EnderChestSound, "bp_ender_chest_sound", None),
    (Feature::WitchSounds, "bp_witch_sounds", None),
    (Feature::HoeSpeed, "bp_hoe_speed", Some(1)),
    (Feature::AxeLadder, "bp_axe_ladder", Some(2)),
    (Feature::PetDeath, "bp_pet_death", None),
    (Feature::FloorButtons, "bp_floor_buttons", Some(3)),
    (Feature::PostMounts, "bp_post_mounts", Some(4)),
    (Feature::PanePost, "bp_pane_post", Some(5)),
    (Feature::CartStacking, "bp_cart_stacking", Some(6)),
    (Feature::EggSpawner, "bp_egg_spawner", None),
    (Feature::DyeWool, "bp_dye_wool", Some(18)),
    (Feature::PickNbt, "bp_pick_nbt", Some(7)),
    (Feature::ModernF3, "bp_modern_f3", None),
    (Feature::MoreStats, "bp_more_stats", Some(8)),
    (Feature::Tempt, "bp_tempt", None),
    (Feature::ArrowMomentum, "bp_arrow_momentum", None),
    (Feature::RodPull, "bp_rod_pull", None),
    (Feature::ExplosionDrops, "bp_explosion_drops", None),
    (Feature::Sponge, "bp_sponge", Some(9)),
    (Feature::Fishing, "bp_fishing", Some(10)),
    (Feature::FishingEnchants, "bp_fishing_enchants", Some(19)),
    (Feature::Leads, "bp_leads", Some(11)),
    (Feature::Boats, "bp_boats", Some(12)),
    (Feature::InvertedDetector, "bp_inverted_detector", Some(13)),
    (Feature::StainedGlass, "bp_stained_glass", Some(14)),
    (Feature::WitherRose, "bp_wither_rose", Some(15)),
    (Feature::Observer, "bp_observer", Some(16)),
    (Feature::Stonecutter, "bp_stonecutter", Some(17)),
    (Feature::BabyZombies, "bp_baby_zombies", None),
    (Feature::DustDots, "bp_dust_dots", Some(20)),
    (Feature::AirRefill, "bp_air_refill", Some(21)),
    (Feature::DispenserJukebox, "bp_dispenser_jukebox", None),
    (Feature::BedWood, "bp_bed_wood", Some(22)),
    (Feature::WitchSpawn, "bp_witch_spawn", None),
    (Feature::BeaconTint, "bp_beacon_tint", None),
    (Feature::JukeboxAutomation, "bp_jukebox_automation", None),
    (Feature::JukeboxMulti, "bp_jukebox_multi", None),
    (Feature::BeaconTallBeam, "bp_beacon_tall_beam", None),
    (Feature::VoxBlocks, "bp_vox_blocks", Some(23)),
    (Feature::DupeGuards, "bp_dupe_guards", None),
    (Feature::HopperBowl, "bp_hopper_bowl", None),
    (Feature::PackedIce, "bp_packed_ice", Some(24)),
    (Feature::CoarseDirt, "bp_coarse_dirt", Some(25)),
];

/// The master switch's setting key (`backports`): off turns every feature off.
pub const MASTER_KEY: &str = "backports";

/// The master switch's key in `server.properties`.
pub const MASTER_SERVER_KEY: &str = "bp-master";

/// The version of the `MCRS|Ext` message that carries the flags: `[2][u32 flags]` (the wire change itself comes with the first feature that needs it).
pub const EXT_VERSION: u8 = 2;

/// A bit of the `MCRS|Ext` v2 flags that is no feature: the world has had a floor / ceiling button or lever placed on a post
/// ([`mounts_used`]), so its buttons of metadata 0 and 5-7 are flat plates on a client whatever `bp_floor_buttons` says.
pub const MOUNTS_USED_BIT: u8 = 26;

/// `flags` with the mounts-used bit set when `used`.
pub fn with_mounts_used(flags: u32, used: bool) -> u32 {
    if used {
        flags | (1 << MOUNTS_USED_BIT)
    } else {
        flags
    }
}

/// Whether the announced flags say the world has floor buttons ([`with_mounts_used`]).
pub fn mounts_used(flags: u32) -> bool {
    flags & (1 << MOUNTS_USED_BIT) != 0
}

impl Feature {
    /// Every feature, in the table's order.
    pub const ALL: [Feature; 45] = {
        let mut all = [Feature::GhastAim; 45];
        let mut i = 0;
        while i < 45 {
            all[i] = TABLE[i].0;
            i += 1;
        }
        all
    };

    /// The index in [`Feature::ALL`].
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The registry key of the feature's switch (`bp_ghast_aim`).
    pub const fn key(self) -> &'static str {
        TABLE[self as usize].1
    }

    /// The bit in the `MCRS|Ext` flags, for the features a client predicts or draws.
    pub const fn flag_bit(self) -> Option<u8> {
        TABLE[self as usize].2
    }

    /// The key of the feature's switch in a dedicated server's `server.properties` (`bp-ghast-aim`: the registry's `.integrated(..)` key).
    pub fn server_key(self) -> String {
        self.key().replace('_', "-")
    }

    /// The feature of a setting key.
    pub fn from_key(key: &str) -> Option<Feature> {
        TABLE.iter().find(|t| t.1 == key).map(|t| t.0)
    }
}

/// Every feature's bit: all 64 bits once there are 64 features (a shift by 64 would overflow). The set is 64 bits since the 33rd feature.
const ALL_BITS: u64 = if Feature::ALL.len() >= 64 { u64::MAX } else { (1u64 << Feature::ALL.len()) - 1 };

/// The set of backports in force. **`Backports::default()` is none**: the faithful core, the oracle tests and every world of a server that did
/// not switch them on see vanilla 1.6.4. The settings are all on by default, so a game started by the launcher has [`Backports::all`] unless
/// the player switched some off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Backports(u64);

impl Backports {
    pub const fn none() -> Backports {
        Backports(0)
    }

    pub const fn all() -> Backports {
        Backports(ALL_BITS)
    }

    pub const fn is(self, f: Feature) -> bool {
        self.0 & (1 << f.index()) != 0
    }

    pub const fn with(self, f: Feature, on: bool) -> Backports {
        if on {
            Backports(self.0 | (1 << f.index()))
        } else {
            Backports(self.0 & !(1 << f.index()))
        }
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The set as bits (bit `Feature::index()`), for a flag a thread other than the world's reads (the mesher's, `mc_core::bp_ext::render`).
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// The set of [`Backports::bits`].
    pub const fn from_bits(bits: u64) -> Backports {
        Backports(bits & (ALL_BITS))
    }

    /// The set the settings give: `get(key)` is the switch's value (`None`: the key is not set, so its default, on). The master switch off gives none.
    pub fn from_settings(get: &dyn Fn(&str) -> Option<bool>) -> Backports {
        if !get(MASTER_KEY).unwrap_or(true) {
            return Backports::none();
        }
        Feature::ALL.iter().fold(Backports::none(), |b, f| b.with(*f, get(f.key()).unwrap_or(true)))
    }

    /// The set a dedicated server's `server.properties` gives: `get(key)` is the value of a `bp-*` key (`None`: absent, so on, as in the game's own
    /// settings). The master `bp-master` off gives none.
    pub fn from_server_props(get: &dyn Fn(&str) -> Option<bool>) -> Backports {
        if !get(MASTER_SERVER_KEY).unwrap_or(true) {
            return Backports::none();
        }
        Feature::ALL.iter().fold(Backports::none(), |b, f| b.with(*f, get(&f.server_key()).unwrap_or(true)))
    }

    /// The `MCRS|Ext` v2 flags a server announces for this set.
    pub fn flags(self) -> u32 {
        Feature::ALL.iter().filter(|f| self.is(**f)).filter_map(|f| f.flag_bit()).fold(0, |m, b| m | (1 << b))
    }

    /// The features a client sees announced: only the ones with a flag bit that is set.
    pub fn from_flags(flags: u32) -> Backports {
        Feature::ALL.iter().fold(Backports::none(), |b, f| b.with(*f, f.flag_bit().is_some_and(|bit| flags & (1 << bit) != 0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_table_is_in_enum_order_with_unique_keys_and_bits() {
        assert_eq!(Feature::ALL.len(), TABLE.len());
        let mut keys = HashSet::new();
        let mut bits = HashSet::new();
        for (i, f) in Feature::ALL.iter().enumerate() {
            assert_eq!(f.index(), i);
            assert_eq!(TABLE[i].0, *f);
            assert!(f.key().starts_with("bp_") && keys.insert(f.key()), "{}", f.key());
            assert_eq!(Feature::from_key(f.key()), Some(*f));
            if let Some(b) = f.flag_bit() {
                assert!(b < 32 && bits.insert(b), "{f:?} bit {b}");
            }
        }
        assert_eq!(Feature::from_key("backports"), None);
        // the bits are frozen: they are a wire format
        assert_eq!(Feature::MushroomSilk.flag_bit(), Some(0));
        assert_eq!(Feature::Stonecutter.flag_bit(), Some(17));
        assert_eq!((Feature::PackedIce.flag_bit(), Feature::CoarseDirt.flag_bit()), (Some(24), Some(25)));
    }

    #[test]
    fn the_server_keys_are_the_registry_ones() {
        let master = mc_settings::setting(MASTER_KEY).unwrap();
        assert_eq!(master.side, mc_settings::Side::Integrated { server_key: MASTER_SERVER_KEY });
        for f in Feature::ALL {
            let s = mc_settings::setting(f.key()).unwrap();
            match s.side {
                mc_settings::Side::Integrated { server_key } => assert_eq!(server_key, f.server_key()),
                mc_settings::Side::Client => {} // witch sounds, modern F3, beacon tint: the client alone
                other => panic!("{}: {other:?}", f.key()),
            }
        }
        // a missing key is on; the master switch off turns everything off; one key off turns one feature off
        assert_eq!(Backports::from_server_props(&|_| None), Backports::all());
        assert_eq!(Backports::from_server_props(&|k| (k == "bp-master").then_some(false)), Backports::none());
        let b = Backports::from_server_props(&|k| (k == "bp-ghast-aim").then_some(false));
        assert!(!b.is(Feature::GhastAim) && b.is(Feature::MushroomSilk));
    }

    #[test]
    fn every_feature_is_a_setting_that_is_on_by_default_and_the_master_exists() {
        let master = mc_settings::setting(MASTER_KEY).expect("the master switch");
        assert_eq!(master.default_values(), ["on"]);
        for f in Feature::ALL {
            let s = mc_settings::setting(f.key()).unwrap_or_else(|| panic!("{} is not in the registry", f.key()));
            assert_eq!(s.default_values(), ["on"], "{}", f.key());
            // (the modern debug screen is also a button in the game, where the launcher-only master switch cannot be reached: BP-3)
            if f == Feature::ModernF3 {
                assert_eq!((s.needs, s.shown), (None, mc_settings::Shown::Everywhere), "{}", f.key());
                continue;
            }
            assert_eq!(s.needs, Some(MASTER_KEY), "{}", f.key());
            assert_eq!(s.shown, mc_settings::Shown::Launcher, "{}", f.key());
        }
        // ... and every bp_ row of the registry is a feature
        let rows = mc_settings::SETTINGS.iter().filter(|s| s.key.starts_with("bp_")).count();
        assert_eq!(rows, Feature::ALL.len());
    }

    #[test]
    fn the_core_default_is_all_off_and_the_settings_default_is_all_on() {
        // parity: nothing is on unless a setting turns it on
        assert_eq!(Backports::default(), Backports::none());
        assert!(Backports::default().is_empty() && Backports::default().flags() == 0);
        for f in Feature::ALL {
            assert!(!Backports::default().is(f), "{f:?}");
            assert!(Backports::all().is(f), "{f:?}");
        }
        // no key set: every key at its default, on
        assert_eq!(Backports::from_settings(&|_| None), Backports::all());
        // the master switch off wins over every row
        assert_eq!(Backports::from_settings(&|k| (k == MASTER_KEY).then_some(false)), Backports::none());
        let b = Backports::from_settings(&|k| (k == "bp_boats").then_some(false));
        assert!(!b.is(Feature::Boats) && b.is(Feature::Leads) && b != Backports::all());
    }

    #[test]
    fn flags_round_trip_for_the_features_that_have_a_bit() {
        let all = Backports::all().flags();
        assert_eq!(all.count_ones() as usize, Feature::ALL.iter().filter(|f| f.flag_bit().is_some()).count());
        let seen = Backports::from_flags(all);
        for f in Feature::ALL {
            assert_eq!(seen.is(f), f.flag_bit().is_some(), "{f:?}");
        }
        assert_eq!(Backports::none().flags(), 0);
        assert_eq!(Backports::from_flags(0), Backports::none());
        let one = Backports::none().with(Feature::PanePost, true).with(Feature::GhastAim, true);
        assert_eq!(one.flags(), 1 << 5, "a feature with no bit adds none");
        assert_eq!(Backports::from_flags(one.flags()), Backports::none().with(Feature::PanePost, true));
        assert_eq!(EXT_VERSION, 2);
    }
}
