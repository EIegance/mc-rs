//! Deterministic decay of a placed structure (STRUCTURES-1, `StructureDef::decay`): mossy and cracked variants, crumbled column tops,
//! vines on the walls. Every choice is a SplitMix64 hash of (world seed, structure salt, world position), never a `Random` draw: a
//! structure placed chunk by chunk, in any order, decays the same way, and a vanilla world (no decay anywhere) draws nothing.

use mc_content::structures::Decay;

const SALT_WEATHER: u64 = 0xDE_CA_0001;
const SALT_CRUMBLE: u64 = 0xDE_CA_0002;
const SALT_CRUMBLE_DEPTH: u64 = 0xDE_CA_0003;
const SALT_VINE: u64 = 0xDE_CA_0004;

/// SplitMix64's finaliser.
pub fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A hash of (seed, salt, x, y, z).
pub fn hash(seed: i64, salt: u64, x: i32, y: i32, z: i32) -> u64 {
    let h = mix64(seed as u64 ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let h = mix64(h ^ (x as i64 as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93));
    let h = mix64(h ^ (y as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F));
    mix64(h ^ (z as i64 as u64).wrapping_mul(0x1656_67B1_9E37_79F9))
}

/// 0 <= u < 1.
pub fn unit(h: u64) -> f64 {
    (h >> 11) as f64 / (1u64 << 53) as f64
}

/// The blocks that crumble and carry vines: the masonry of a ruin (bricks, cobble, walls, slabs, stairs, fences, torches, bars, planks, logs,
/// bookshelves, cobwebs). Chests, spawners and the like never go.
pub fn is_ruin_block(id: u16) -> bool {
    matches!(id, 4 | 5 | 17 | 30 | 43 | 44 | 47 | 48 | 50 | 53 | 67 | 85 | 98 | 101 | 109 | 126 | 139)
}

/// The block a cell weathers to: stone bricks go mossy or cracked, cobblestone mossy, a cobblestone wall mossy.
pub fn weathered(d: &Decay, seed: i64, salt: i32, (x, y, z): (i32, i32, i32), id: u16, meta: u8) -> (u16, u8) {
    let u = || unit(hash(seed, SALT_WEATHER ^ salt as u64, x, y, z));
    match (id, meta) {
        (98, 0) if d.mossy > 0.0 || d.cracked > 0.0 => {
            let u = u();
            if u < d.mossy {
                (98, 1)
            } else if u < d.mossy + d.cracked {
                (98, 2)
            } else {
                (98, 0)
            }
        }
        (4, _) if d.mossy > 0.0 && u() < d.mossy => (48, 0),
        (139, 0) if d.mossy > 0.0 && u() < d.mossy => (139, 1),
        _ => (id, meta),
    }
}

/// How many ruin blocks the column at (x, z) loses from its top: 0, or 1 to `crumble_max`.
pub fn crumble_depth(d: &Decay, seed: i64, salt: i32, x: i32, z: i32) -> i32 {
    if d.crumble <= 0.0 || d.crumble_max <= 0 {
        return 0;
    }
    if unit(hash(seed, SALT_CRUMBLE ^ salt as u64, x, 0, z)) >= d.crumble {
        return 0;
    }
    1 + (hash(seed, SALT_CRUMBLE_DEPTH ^ salt as u64, x, 0, z) % d.crumble_max as u64) as i32
}

/// Whether an air cell next to a ruin block grows a vine.
pub fn vine_here(d: &Decay, seed: i64, salt: i32, (x, y, z): (i32, i32, i32)) -> bool {
    d.vines > 0.0 && unit(hash(seed, SALT_VINE ^ salt as u64, x, y, z)) < d.vines
}

/// The vine metadata bit for a vine hanging on the block in direction `(dx, dz)` from it (1.6.4 `BlockVine`: 1 south, 2 west, 4 north, 8 east).
pub fn vine_bit(dx: i32, dz: i32) -> u8 {
    match (dx, dz) {
        (0, 1) => 1,
        (-1, 0) => 2,
        (0, -1) => 4,
        (1, 0) => 8,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d() -> Decay {
        Decay { mossy: 0.3, cracked: 0.2, crumble: 0.5, crumble_max: 3, vines: 0.2 }
    }

    #[test]
    fn decay_is_a_function_of_seed_and_place() {
        let a = weathered(&d(), 7, 1, (10, 64, -5), 98, 0);
        assert_eq!(a, weathered(&d(), 7, 1, (10, 64, -5), 98, 0));
        let mut seen = std::collections::HashSet::new();
        for x in 0..200 {
            seen.insert(weathered(&d(), 7, 1, (x, 64, 0), 98, 0));
        }
        assert_eq!(seen.len(), 3, "mossy, cracked and plain all occur");
        let n: usize = (0..1000).filter(|&x| weathered(&d(), 7, 1, (x, 64, 0), 4, 0).0 == 48).count();
        assert!((200..400).contains(&n), "{n} of 1000 cobble went mossy at 0.3");
        assert_ne!(
            (0..64).map(|x| crumble_depth(&d(), 7, 1, x, 0)).collect::<Vec<_>>(),
            (0..64).map(|x| crumble_depth(&d(), 8, 1, x, 0)).collect::<Vec<_>>(),
            "another seed crumbles elsewhere"
        );
        assert!((0..64).all(|x| (0..=3).contains(&crumble_depth(&d(), 7, 1, x, 0))));
    }

    #[test]
    fn no_decay_changes_nothing() {
        let none = Decay::default();
        assert!(none.is_none());
        for x in 0..100 {
            assert_eq!(weathered(&none, 7, 1, (x, 64, 0), 98, 0), (98, 0));
            assert_eq!(weathered(&none, 7, 1, (x, 64, 0), 4, 0), (4, 0));
            assert_eq!(crumble_depth(&none, 7, 1, x, 0), 0);
            assert!(!vine_here(&none, 7, 1, (x, 64, 0)));
        }
    }

    #[test]
    fn unknown_blocks_do_not_weather() {
        assert_eq!(weathered(&d(), 7, 1, (1, 1, 1), 54, 2), (54, 2));
        assert_eq!(weathered(&d(), 7, 1, (1, 1, 1), 98, 3), (98, 3), "chiseled bricks stay");
        assert!(!is_ruin_block(54) && !is_ruin_block(52) && is_ruin_block(98));
        assert_eq!(vine_bit(0, 1) | vine_bit(-1, 0) | vine_bit(0, -1) | vine_bit(1, 0), 15);
    }
}
