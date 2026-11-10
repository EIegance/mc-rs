//! LOD-SERVER-CACHE (`docs/decisions/pending/lod-server-cache.md`): what the server sends of a **column node** (the vertical stack of sections at
//! one level over one `32 << level` block square) and how both sides tell whether the client's copy is current.
//!
//! - [`column_version`]: one `u32` over the (y, content version) of the sections a column holds, 0 for none. The client computes it from what its
//!   cache holds, the server from what it would send; the same number means "nothing to send".
//! - [`is_buried`]: a section whose six neighbours all have a fully opaque layer towards it cannot be seen from outside (every face it could show
//!   points at an opaque layer, and its inside cannot be looked into), so the server leaves it out of a column (L0 surface-only data: underground
//!   stone and caves are most of a world's volume and none of what the distance shows).

use crate::key::SectionKey;
use crate::section::{FACE_NEG_X, FACE_NEG_Y, FACE_NEG_Z, FACE_POS_X, FACE_POS_Y, FACE_POS_Z};

/// The version of a column: FNV-1a over the `(y, version)` pairs in ascending y. 0 when `parts` is empty (no section: nothing to have).
pub fn column_version(parts: &[(i32, u32)]) -> u32 {
    if parts.is_empty() {
        return 0;
    }
    let mut sorted: Vec<(i32, u32)> = parts.to_vec();
    sorted.sort_unstable();
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for (y, v) in sorted {
        for w in [y as u32 as u64, v as u64] {
            h = (h ^ w).wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    let f = (h ^ (h >> 32)) as u32;
    f.max(1) // (0 is "none")
}

/// Whether section `key` is hidden by its neighbours. `edges_of` gives the opaque-edge mask of a stored section (`None`: absent, which is open sky or
/// void and hides nothing).
pub fn is_buried(key: SectionKey, edges_of: &dyn Fn(SectionKey) -> Option<u8>) -> bool {
    // (the neighbour on each side, and the bit of ITS face that points back at us)
    const SIDES: [((i32, i32, i32), u8); 6] = [
        ((-1, 0, 0), FACE_POS_X),
        ((1, 0, 0), FACE_NEG_X),
        ((0, -1, 0), FACE_POS_Y),
        ((0, 1, 0), FACE_NEG_Y),
        ((0, 0, -1), FACE_POS_Z),
        ((0, 0, 1), FACE_NEG_Z),
    ];
    SIDES.iter().all(|&((dx, dy, dz), bit)| {
        let y = key.y() + dy;
        (-256..256).contains(&y) && edges_of(SectionKey::new(key.dim(), key.level(), key.x() + dx, y, key.z() + dz)).is_some_and(|e| e & bit != 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn the_version_is_order_independent_nonzero_and_sensitive() {
        assert_eq!(column_version(&[]), 0);
        let a = column_version(&[(0, 5), (1, 9)]);
        assert_ne!(a, 0);
        assert_eq!(a, column_version(&[(1, 9), (0, 5)]), "the order the sections were listed in does not matter");
        assert_ne!(a, column_version(&[(0, 5), (1, 10)]), "a section changed");
        assert_ne!(a, column_version(&[(0, 5)]), "a section less");
        assert_ne!(a, column_version(&[(0, 5), (2, 9)]), "the same content one row up");
    }

    #[test]
    fn a_section_is_buried_only_when_all_six_neighbours_shield_it() {
        let k = SectionKey::new(0, 0, 4, 2, 4);
        let all = FACE_NEG_X | FACE_POS_X | FACE_NEG_Y | FACE_POS_Y | FACE_NEG_Z | FACE_POS_Z;
        let mut m: HashMap<SectionKey, u8> = HashMap::new();
        for (dx, dy, dz) in [(-1, 0, 0), (1, 0, 0), (0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1)] {
            m.insert(SectionKey::new(0, 0, 4 + dx, 2 + dy, 4 + dz), all);
        }
        assert!(is_buried(k, &|n| m.get(&n).copied()));
        // one neighbour absent (open air): visible
        let top = SectionKey::new(0, 0, 4, 3, 4);
        m.remove(&top);
        assert!(!is_buried(k, &|n| m.get(&n).copied()));
        // one neighbour present but its layer towards us is not opaque: visible
        m.insert(top, all & !FACE_NEG_Y);
        assert!(!is_buried(k, &|n| m.get(&n).copied()));
        m.insert(top, FACE_NEG_Y);
        assert!(is_buried(k, &|n| m.get(&n).copied()));
    }
}
