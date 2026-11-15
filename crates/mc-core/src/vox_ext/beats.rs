//! VOX beats (alpha 3, A3-6; `docs/extensions/villagers/LIVING-VILLAGE.md` section 1): the pure rules and the runtime state of the small scenes of a village
//! day: work visits (a fisherman takes its catch to the fletcher), the nitwit's loafing, the children's play and bed, friends at the bell.
//!
//! Every decision is a pure function of a hash (the villager's uuid, the day, a slot or a hop): no `Random` draw, nothing saved, a beat stays the same while
//! its slot lasts so the schedule goal does not restart. `world/vox/beats.rs` applies the rules.

use super::{Prof, VoxConfig};
use std::collections::HashMap;

/// The kinds of beat (`Cur::kind`).
pub const K_WORK: u8 = 1;
pub const K_SIT: u8 = 2;
pub const K_WATCH: u8 = 3;
pub const K_PLAY: u8 = 4;
pub const K_BED: u8 = 5;

/// A beat target that was given up (unreachable, or the sleeper was woken): the villager's own schedule runs till the key changes.
pub const DEAD: [i32; 3] = [i32::MIN; 3];

/// The maps of the runtime hold at most this many entries; one that grows past it is cleared (the entries are caches, rebuilt on use).
pub const KEEP: usize = 2048;

/// The beat a villager is in (by entity id): the key of the slot / hop / day it was made for, the target and the kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cur {
    pub key: u64,
    pub pt: [i32; 3],
    pub kind: u8,
}

/// A workstation: its block id and position.
pub type Station = (u16, [i32; 3]);

/// A child's home of the day: the bell and the bed of the family (the nearest adult's) it found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Home {
    pub day: i64,
    pub bell: Option<[i32; 3]>,
    pub bed: Option<[i32; 3]>,
}

/// The runtime state of the beats (`VoxRuntime::beats`; never saved, rebuilt on use).
#[derive(Clone, Debug, Default)]
pub struct BeatRt {
    /// The beat of each villager.
    pub cur: HashMap<u64, Cur>,
    /// The workstations around an anchor (a job site or a bell), looked up once a day from the POI index: (day, (block id, position)).
    pub points: HashMap<[i32; 3], (i64, Vec<Station>)>,
    /// The home of each child.
    pub homes: HashMap<u64, Home>,
    /// The meeting spot at the bell of each villager with a friend today: (day, spot).
    pub friends: HashMap<u64, (i64, Option<[i32; 3]>)>,
}

impl BeatRt {
    /// Drops what is not needed any more (called when a map is large).
    pub fn prune(&mut self) {
        if self.cur.len() > KEEP {
            self.cur.clear();
        }
        if self.points.len() > KEEP {
            self.points.clear();
        }
        if self.homes.len() > KEEP {
            self.homes.clear();
        }
        if self.friends.len() > KEEP {
            self.friends.clear();
        }
    }
}

/// A stable 64-bit mix (splitmix64 finaliser).
pub fn mix(a: u64, b: u64) -> u64 {
    let mut h = a ^ b.wrapping_add(0x9E37_79B9_7F4A_7C15).wrapping_add(a << 6).wrapping_add(a >> 2);
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^ (h >> 31)
}

/// The hash of a villager's uuid.
pub fn uuid_hash(uuid: (i64, i64)) -> u64 {
    mix(uuid.0 as u64, (uuid.1 as u64).rotate_left(23))
}

/// The hash of a pair (the same for both of them).
pub fn pair_hash(a: u64, b: u64) -> u64 {
    mix(a.min(b), a.max(b))
}

/// The beat slot `rel` ticks into the window `st` is in, for the villager with hash `uh` on `day`: `Some(h)` while a beat is on (`h` is the slot's hash: the
/// beat's key and the source of its choices). The window is cut into slots of `beats.slot-ticks`; a slot holds a beat with `chance` percent, lasting
/// `beats.min-ticks ..= beats.max-ticks` (never more than the slot) from a hash-chosen start inside it.
pub fn slot_beat(cfg: &VoxConfig, uh: u64, day: i64, st: i32, from: i32, chance: i32) -> Option<u64> {
    let rel = st - from;
    if rel < 0 || chance <= 0 {
        return None;
    }
    let slot = cfg.beats_slot_ticks.max(1);
    let (n, pos) = (rel / slot, rel % slot);
    let h = mix(mix(uh, day as u64), n as u64 + 1);
    if (h % 100) as i32 >= chance {
        return None;
    }
    let min = cfg.beats_min_ticks.clamp(1, slot);
    let max = cfg.beats_max_ticks.clamp(min, slot);
    let dur = min + ((h >> 8) % (max - min + 1) as u64) as i32;
    let off = ((h >> 24) % (slot - dur + 1) as u64) as i32;
    (pos >= off && pos < off + dur).then_some(h)
}

/// Whether a child plays at the (shifted) time of day.
pub fn in_play(cfg: &VoxConfig, st: i32) -> bool {
    (cfg.schedule_child_play1_start..cfg.schedule_child_play1_end).contains(&st) || (cfg.schedule_child_play2_start..cfg.schedule_child_play2_end).contains(&st)
}

/// The professions whose workstations a profession walks to in its work beats (none: the profession has no work beat yet).
pub fn partners(p: Prof) -> &'static [Prof] {
    match p {
        Prof::Fisherman => &[Prof::Fletcher, Prof::Butcher, Prof::Consul],
        Prof::Shepherd => &[Prof::Leatherworker, Prof::Fletcher],
        Prof::Librarian => &[Prof::Cartographer, Prof::Consul, Prof::Cleric],
        Prof::Cartographer => &[Prof::Consul, Prof::Librarian],
        Prof::Mason => &[Prof::Guard, Prof::Toolsmith, Prof::Armorer],
        Prof::Toolsmith => &[Prof::Farmer, Prof::Fisherman, Prof::Shepherd, Prof::Mason],
        _ => &[],
    }
}

/// Whether the block is a workstation of one of the professions.
pub fn is_partner_station(block: u16, of: &[Prof]) -> bool {
    Prof::for_workstation(block).is_some_and(|q| of.contains(&q))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> VoxConfig {
        VoxConfig::default()
    }

    #[test]
    fn a_slot_holds_one_beat_of_the_configured_length_and_the_chance_is_the_share_of_slots() {
        let c = cfg();
        let mut slots_with = 0;
        for i in 0..600u64 {
            let uh = uuid_hash((i as i64 * 31 + 7, i as i64 * 977));
            // the 6000-tick work window of one day = 5 whole slots
            for slot in 0..5 {
                let n = (0..c.beats_slot_ticks).filter(|t| slot_beat(&c, uh, 3, 2000 + slot * c.beats_slot_ticks + t, 2000, c.beats_work_chance).is_some()).count() as i32;
                if n > 0 {
                    slots_with += 1;
                    assert!(n >= c.beats_min_ticks && n <= c.beats_max_ticks, "{n}");
                }
            }
        }
        // 600 villagers x 5 slots of 40 %: about 1200 beats
        assert!((1100..=1300).contains(&slots_with), "{slots_with}");
    }

    #[test]
    fn a_beat_key_is_stable_through_its_slot_and_zero_chance_means_none() {
        let c = cfg();
        let uh = uuid_hash((1, 2));
        let mut keys = std::collections::BTreeSet::new();
        for st in 2000..2000 + c.beats_slot_ticks {
            if let Some(h) = slot_beat(&c, uh, 0, st, 2000, 100) {
                keys.insert(h);
            }
        }
        assert_eq!(keys.len(), 1);
        for st in 2000..9000 {
            assert!(slot_beat(&c, uh, 0, st, 2000, 0).is_none());
        }
        assert!(slot_beat(&c, uh, 0, 1999, 2000, 100).is_none(), "before the window");
    }

    #[test]
    fn the_pair_hash_is_symmetric_and_the_play_windows_are_the_configs() {
        assert_eq!(pair_hash(5, 9), pair_hash(9, 5));
        assert_ne!(pair_hash(5, 9), pair_hash(5, 10));
        let c = cfg();
        assert!(in_play(&c, 3000) && in_play(&c, 5999) && !in_play(&c, 6000) && in_play(&c, 10000) && in_play(&c, 11999) && !in_play(&c, 12000) && !in_play(&c, 2999));
    }

    #[test]
    fn six_professions_have_work_beats_and_every_partner_has_a_workstation() {
        let with: Vec<Prof> = Prof::ALL.iter().copied().filter(|p| !partners(*p).is_empty()).collect();
        assert_eq!(with.len(), 6, "{with:?}");
        for p in with {
            for q in partners(p) {
                let ws = q.workstation().expect("a workstation");
                assert!(is_partner_station(ws, partners(p)));
            }
        }
    }
}
