//! VOX alpha 2, package E5: pure rules (no world access), the hostile-village chance hash, the bandit roles and counts, the vault site and its loot
//! (`docs/extensions/villagers/ALPHA2.md` E5). Every choice here is a SplitMix64 hash of the world seed and a position: no draw from the world's or the
//! generator's Random, so a village generates (and the world plays) exactly as before whether the chance hits or not.

use super::books;
use super::config::VoxConfig;
use crate::item::ItemStack;
use mc_jvm::JavaRandom;

/// The shipped default of `hostile.one-in` (`VoxConfig`): one new village in this many is held by bandits.
pub const DEFAULT_ONE_IN: i32 = 40;
const SALT_START: u64 = 0x5E17_E500;
const SALT_ROLE: u64 = 0x5E17_E501;
const SALT_LEVEL: u64 = 0x5E17_E502;
const SALT_VAULT: u64 = 0x5E17_E503;
const SALT_LOOT: u64 = 0x5E17_E504;

/// The `conquest` state codes of `VoxVillage::bandit_guards` when it is not a live count: the village was conquered and the vault still has to be filled, and
/// the vault was filled (both saved with the village, so a restart never fills it twice).
pub const CONQUERED_UNFILLED: i32 = -1;
pub const CONQUERED_FILLED: i32 = -2;

/// The flag bit of `VoxVillager::flags` a bandit being cured carries (`claim_time` then holds the world time the cure ends).
pub const FLAG_CURING: i32 = 64;

/// The flag bit of a bandit guard that holds the vault door (`POSTS` of them per village, saved with the villager).
pub const FLAG_POST: i32 = 128;
/// How many bandit guards hold the cell in front of the vault door, and how far (blocks) from that cell they chase before they walk back.
pub const POSTS: usize = 2;
pub const LEASH: f64 = 6.0;

/// The cell a post guard stands on: the one in front of the vault's iron door. The vault is built facing north, its chest at (x0 + 2, y, z0 + 3) and its door
/// at (x0 + 2, y, z0), so the front cell is 4 blocks north of the chest.
pub fn post_of_vault(chest: (i32, i32, i32)) -> (i32, i32, i32) {
    (chest.0, chest.1, chest.2 - 4)
}

/// Whether (x, z) is within `LEASH + slack` blocks of the post cell (the middle of its block).
pub fn within_leash(post: (i32, i32, i32), x: f64, z: f64, slack: f64) -> bool {
    let (dx, dz) = (x - (post.0 as f64 + 0.5), z - (post.2 as f64 + 0.5));
    let r = LEASH + slack;
    dx * dx + dz * dz <= r * r
}

/// SplitMix64's finaliser.
fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The hash of (seed, salt, a, b, c).
pub fn hash(seed: i64, salt: u64, a: i64, b: i64, c: i64) -> u64 {
    let s = mix64(seed as u64 ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    mix64(mix64(mix64(s ^ a as u64) ^ (b as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93)) ^ (c as u64).wrapping_mul(0xA24B_AED4_963E_E407))
}

/// Whether the village that starts in chunk (cx, cz) is a hostile one: 1 in `one_in`, by the hash of the seed and the start chunk.
pub fn start_is_hostile(seed: i64, cx: i32, cz: i32, one_in: i32) -> bool {
    one_in > 0 && hash(seed, SALT_START, cx as i64, cz as i64, 0).is_multiple_of(one_in as u64)
}

/// What a villager spawned at a cell of a hostile village is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Bandit,
    Guard,
}

/// The role of a villager spawned at (x, y, z): 1 in `hostile.guard-one-in` is a bandit guard.
pub fn role_at(seed: i64, x: i32, y: i32, z: i32, cfg: &VoxConfig) -> Role {
    if cfg.hostile_guard_one_in > 0 && hash(seed, SALT_ROLE, x as i64, y as i64, z as i64).is_multiple_of(cfg.hostile_guard_one_in as u64) {
        Role::Guard
    } else {
        Role::Bandit
    }
}

/// A bandit guard's level, 3 or 4.
pub fn guard_level_at(seed: i64, x: i32, y: i32, z: i32) -> i32 {
    3 + (hash(seed, SALT_LEVEL, x as i64, y as i64, z as i64) & 1) as i32
}

/// How many bandit guards a village with `have` of them should gain (positive) or lose (negative) to stay within `hostile.guards-min..=max` (`bandits`
/// bandits that are not guards can be promoted).
pub fn guard_adjust(have: i32, bandits: i32, cfg: &VoxConfig) -> i32 {
    if have < cfg.hostile_guards_min {
        (cfg.hostile_guards_min - have).min(bandits)
    } else if have > cfg.hostile_guards_max {
        cfg.hostile_guards_max - have
    } else {
        0
    }
}

/// The cells (x, z) a vault's 5x5 footprint is tried at, around a village centre, in order: rings 8..=24 blocks out in steps of 2, 16 angles each from a
/// hashed start angle. The first flat one wins.
pub fn vault_candidates(seed: i64, centre: (i32, i32)) -> Vec<(i32, i32)> {
    let start = (hash(seed, SALT_VAULT, centre.0 as i64, centre.1 as i64, 0) % 16) as i32;
    let mut out = Vec::new();
    let mut d = 8;
    while d <= 24 {
        for k in 0..16 {
            let a = (start + k) as f64 * std::f64::consts::TAU / 16.0;
            out.push((centre.0 + (a.cos() * d as f64).round() as i32 - 2, centre.1 + (a.sin() * d as f64).round() as i32 - 2));
        }
        d += 2;
    }
    out
}

/// Whether column heights are flat within one block (the vault's footprint).
pub fn flat_within_one(heights: &[i32]) -> bool {
    match (heights.iter().min(), heights.iter().max()) {
        (Some(lo), Some(hi)) => hi - lo <= 1,
        _ => false,
    }
}

/// The blocks a vault may stand on: natural ground (stone, grass, dirt, sand, sandstone, clay, snow-covered ground is grass below the layer).
pub fn vault_ground(id: i32) -> bool {
    matches!(id, 1 | 2 | 3 | 12 | 24 | 82 | 110)
}

const EMERALD_BLOCK: i32 = 133;
const IRON_INGOT: i32 = 265;
/// Diamond sword, helmet, chestplate, leggings, boots.
const DIAMOND_GEAR: [i32; 5] = [276, 310, 311, 312, 313];

/// The vault's loot (review 11, hash-seeded by the seed and the village centre): emerald blocks, enchanted books (one at the enchantment's maximum, the
/// others as a level-4 librarian sells them, none rare), one diamond armour piece or sword enchanted as at `vault.gear-level`, and iron ingots. The list
/// is in chest order (27 slots at most, the stacks spread by the hash).
pub fn vault_loot(seed: i64, centre: (i32, i32), cfg: &VoxConfig) -> Vec<Option<ItemStack>> {
    let h = hash(seed, SALT_LOOT, centre.0 as i64, centre.1 as i64, 0);
    let rng = JavaRandom::new(h as i64);
    let range = |rng: &JavaRandom, lo: i32, hi: i32| if hi <= lo { lo } else { lo + rng.next_int_bounded(hi - lo + 1) };
    let mut stacks: Vec<ItemStack> = Vec::new();
    let emeralds = range(&rng, cfg.vault_emerald_min, cfg.vault_emerald_max);
    if emeralds > 0 {
        stacks.push(ItemStack::new(EMERALD_BLOCK, emeralds, 0));
    }
    let mut taken: Vec<usize> = Vec::new();
    for i in 0..cfg.vault_books.clamp(0, 12) {
        // the first book is a maximum-level one (a level-5 draw), the others are level-4 books
        let tier = if i == 0 { 5 } else { 4 };
        let p = books::pick(&rng, tier, 0.0, false, &taken, cfg);
        taken.push(p.ench);
        stacks.push(books::make_book(&p));
    }
    let gear = DIAMOND_GEAR[rng.next_int_bounded(DIAMOND_GEAR.len() as i32) as usize];
    let mut g = ItemStack::new(gear, 1, 0);
    crate::enchant::add_random_enchantment(&rng, &mut g, cfg.vault_gear_level);
    stacks.push(g);
    let iron = range(&rng, cfg.vault_iron_min, cfg.vault_iron_max);
    if iron > 0 {
        stacks.push(ItemStack::new(IRON_INGOT, iron, 0));
    }
    // the slots: a hash shuffle of the 27, the first n taken
    let mut slots: Vec<usize> = (0..27).collect();
    for i in (1..slots.len()).rev() {
        let j = rng.next_int_bounded(i as i32 + 1) as usize;
        slots.swap(i, j);
    }
    let mut chest: Vec<Option<ItemStack>> = vec![None; 27];
    for (s, slot) in stacks.into_iter().zip(slots) {
        chest[slot] = Some(s);
    }
    chest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chance_hash_is_stable_per_seed_and_about_one_in_the_given_number() {
        let hits = (0..4000).filter(|i| start_is_hostile(12345, i % 64 - 32, i / 64 - 32, 20)).count();
        assert!((130..270).contains(&hits), "{hits}");
        for (cx, cz) in [(0, 0), (5, -9), (-100, 77)] {
            assert_eq!(start_is_hostile(99, cx, cz, 20), start_is_hostile(99, cx, cz, 20));
        }
        // another seed gives another pattern, and one-in 0 never hits
        let a: Vec<bool> = (0..200).map(|i| start_is_hostile(1, i, 3, 20)).collect();
        let b: Vec<bool> = (0..200).map(|i| start_is_hostile(2, i, 3, 20)).collect();
        assert_ne!(a, b);
        assert!(!start_is_hostile(1, 0, 0, 0));
        assert!(start_is_hostile(1, 0, 0, 1));
    }

    /// The start chunk of region (rx, rz) of the overworld's village grid (`grid_chunk`, distance 32, gap 8, salt 10387312).
    fn village_chunk(seed: i64, rx: i32, rz: i32) -> (i32, i32) {
        let s = (rx as i64).wrapping_mul(341873128712).wrapping_add((rz as i64).wrapping_mul(132897987541)).wrapping_add(seed).wrapping_add(10387312);
        let r = JavaRandom::new(s);
        (rx * 32 + r.next_int_bounded(24), rz * 32 + r.next_int_bounded(24))
    }

    #[test]
    fn measured_over_many_seeds_and_regions_the_real_village_starts_are_hostile_at_the_configured_rate() {
        assert_eq!(VoxConfig::default().hostile_one_in, DEFAULT_ONE_IN);
        // the chunks the generator really starts villages at (one per 32x32-chunk region), over 200 seeds x 21x21 regions; 20 was the rate before
        // 2026-11-25 and measures as designed, 40 is the shipped one
        for one_in in [20, DEFAULT_ONE_IN] {
            let (mut starts, mut hostile) = (0u32, 0u32);
            let (mut per_seed_min, mut per_seed_max) = (u32::MAX, 0u32);
            for seed in 0..200i64 {
                let mut h = 0u32;
                for rx in -10..=10 {
                    for rz in -10..=10 {
                        let (cx, cz) = village_chunk(seed * 7919 + 13, rx, rz);
                        starts += 1;
                        if start_is_hostile(seed * 7919 + 13, cx, cz, one_in) {
                            h += 1;
                        }
                    }
                }
                hostile += h;
                (per_seed_min, per_seed_max) = (per_seed_min.min(h), per_seed_max.max(h));
            }
            let rate = hostile as f64 / starts as f64;
            println!("MEASURED hostile rate at one-in {one_in}: {hostile} / {starts} = {rate:.4} (one in {:.1}); per seed (441 villages) {per_seed_min}..{per_seed_max}", 1.0 / rate);
            let want = 1.0 / one_in as f64;
            assert!((rate - want).abs() < want * 0.12, "{rate}");
        }
    }

    #[test]
    fn about_one_in_three_is_a_guard_and_the_counts_are_clamped() {
        let cfg = VoxConfig::default();
        let guards = (0..900).filter(|i| role_at(7, *i, 64, 3, &cfg) == Role::Guard).count();
        assert!((240..360).contains(&guards), "{guards}");
        assert!([3, 4].contains(&guard_level_at(7, 1, 2, 3)));
        assert_eq!(guard_adjust(0, 5, &cfg), 2);
        assert_eq!(guard_adjust(1, 0, &cfg), 0);
        assert_eq!(guard_adjust(3, 5, &cfg), 0);
        assert_eq!(guard_adjust(9, 5, &cfg), -3);
    }

    #[test]
    fn the_post_is_the_cell_in_front_of_the_door_and_the_leash_is_six_blocks() {
        assert_eq!(post_of_vault((12, 61, 33)), (12, 61, 29));
        let post = (10, 61, 10);
        assert!(within_leash(post, 10.5, 16.4, 0.0));
        assert!(!within_leash(post, 10.5, 16.6, 0.0));
        assert!(within_leash(post, 10.5, 18.0, 2.0));
        assert!(!within_leash(post, 10.5, 18.6, 2.0));
    }

    #[test]
    fn the_vault_candidates_run_from_8_to_24_blocks_out_and_flatness_is_one_block() {
        let c = vault_candidates(5, (100, -40));
        assert_eq!(c.len(), 9 * 16);
        let d = |p: (i32, i32)| (((p.0 + 2 - 100).pow(2) + (p.1 + 2 + 40).pow(2)) as f64).sqrt();
        assert!(d(c[0]) < 9.0 && d(*c.last().unwrap()) > 23.0);
        assert!(flat_within_one(&[63, 64, 63, 64]));
        assert!(!flat_within_one(&[63, 65]));
        assert!(!flat_within_one(&[]));
    }

    #[test]
    fn the_vault_loot_is_the_reviewed_one_and_the_same_every_time() {
        let cfg = VoxConfig::default();
        let a = vault_loot(42, (10, 20), &cfg);
        let b = vault_loot(42, (10, 20), &cfg);
        assert_eq!(a.len(), 27);
        let key = |v: &[Option<ItemStack>]| v.iter().map(|s| s.as_ref().map(|s| (s.id, s.size))).collect::<Vec<_>>();
        assert_eq!(key(&a), key(&b));
        let items: Vec<&ItemStack> = a.iter().flatten().collect();
        let count = |id: i32| items.iter().filter(|s| s.id == id).map(|s| s.size).sum::<i32>();
        assert!((6..=10).contains(&count(EMERALD_BLOCK)));
        assert!((8..=16).contains(&count(IRON_INGOT)));
        assert_eq!(items.iter().filter(|s| s.id == crate::item::ENCHANTED_BOOK).count(), 3);
        assert_eq!(items.iter().filter(|s| DIAMOND_GEAR.contains(&s.id)).count(), 1);
        // another village centre gets other slots
        assert_ne!(key(&a), key(&vault_loot(42, (11, 20), &cfg)));
    }
}
