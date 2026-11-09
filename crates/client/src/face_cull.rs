//! CULL-FACES (performance; **not vanilla**, invisible by construction): the terrain mesher leaves out the faces of a partial block that
//! lie on the wall of its cell and look into a neighbour that is solid there, which vanilla still makes.
//!
//! **The rule.** A face on the wall of its cell (the bound of the box it belongs to is 0 or 1 on that axis) faces the neighbour. Terrain is drawn
//! with back faces culled, so the face can only be seen from inside the neighbour. When the neighbour is solid in front of the face's whole
//! rectangle - an opaque full cube (vanilla's own `shouldSideBeRendered` reasons the same way, but only for blocks whose rule is the plain one),
//! the base box of a stair, a slab, or the rail of a fence of the same kind that meets it - no viewer outside the blocks is there, and the quad
//! can go: the picture does not change. What vanilla still draws and this leaves out: the underside of a slab on the ground and the top of a
//! hanging slab, the caps of fence and wall posts and of an anvil or a hopper against a ceiling or floor, the sides of a repeater or comparator
//! between blocks, a door's edges and its foot, and the ends of fence rails and the sides of stairs and slabs that meet each other.
//!
//! **Not done, on purpose** (each would change a pixel or is already vanilla's): fancy leaves (their inner faces show), glass against glass, ice
//! against ice and one stained colour against itself (vanilla culls those already; two colours are drawn both and blend, so they are not
//! identical), the faces of a stair's upper step against the next stair (its shape depends on blocks two cells away, so a stale section could
//! show a hole), entity backs (item frames, paintings, signs: not terrain).
//!
//! Off, the mesh is vanilla's, byte for byte. The mesher reads [`enabled`] when it makes its renderer; a change bumps [`generation`], which the
//! game sees and meshes every section again (Video > Performance > Culling > Cull Hidden Faces, live).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Whether the mesher leaves out the hidden faces.
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Switches it; a change counts for [`generation`].
pub fn set_enabled(on: bool) {
    if ENABLED.swap(on, Ordering::Relaxed) != on {
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

/// How many times the switch changed since the start (the game meshes the sections again when its copy is old).
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// Whether a quad on the wall of its cell, whose box has the bounds `mine` (`[min x, min y, min z, max x, max y, max z]`), is covered on the
/// side `face` (0 down, 1 up, 2 north, 3 south, 4 west, 5 east) by the wall of the neighbour's box `nb` (in the neighbour's own cell), which must
/// touch the shared wall and hold the whole rectangle of the quad.
pub fn box_covers(nb: &[f64; 6], face: i32, mine: &[f64; 6]) -> bool {
    let (touches, a, b) = match face {
        0 => (nb[4] == 1.0, (0, 3), (2, 5)),
        1 => (nb[1] == 0.0, (0, 3), (2, 5)),
        2 => (nb[5] == 1.0, (0, 3), (1, 4)),
        3 => (nb[2] == 0.0, (0, 3), (1, 4)),
        4 => (nb[3] == 1.0, (1, 4), (2, 5)),
        _ => (nb[0] == 0.0, (1, 4), (2, 5)),
    };
    touches && nb[a.0] <= mine[a.0] && nb[a.1] >= mine[a.1] && nb[b.0] <= mine[b.0] && nb[b.1] >= mine[b.1]
}

/// The boxes of the neighbour block `nid` (metadata `nmeta`; in its own cell's coordinates) that are there whatever the blocks round it are, for
/// the block `id` that meets it on the side `face` of `id`'s cell. None for any block not listed (its faces are drawn as before).
pub fn neighbour_boxes(id: i32, nid: i32, nmeta: i32, face: i32) -> ([[f64; 6]; 2], usize) {
    const NONE: [f64; 6] = [0.0; 6];
    match nid {
        // a single slab: its half
        44 | 126 => ([if nmeta & 8 != 0 { [0.0, 0.5, 0.0, 1.0, 1.0, 1.0] } else { [0.0, 0.0, 0.0, 1.0, 0.5, 1.0] }, NONE], 1),
        // a stair's base slab (the vanilla stairs: oak, cobblestone, brick, stone brick, nether brick, sandstone, spruce, birch, jungle, quartz); its
        // step depends on the blocks beside it, the base does not
        53 | 67 | 108 | 109 | 114 | 128 | 134 | 135 | 136 | 156 => {
            ([if nmeta & 4 != 0 { [0.0, 0.5, 0.0, 1.0, 1.0, 1.0] } else { [0.0, 0.0, 0.0, 1.0, 0.5, 1.0] }, NONE], 1)
        }
        // a fence of the same kind: the two rails that run to this block (they are there because a fence connects to a fence of its own kind)
        85 | 113 if id == nid && (2..6).contains(&face) => {
            if face < 4 {
                // the rails along z
                ([[0.4375, 0.75, 0.0, 0.5625, 0.9375, 1.0], [0.4375, 0.375, 0.0, 0.5625, 0.5625, 1.0]], 2)
            } else {
                ([[0.0, 0.75, 0.4375, 1.0, 0.9375, 0.5625], [0.0, 0.375, 0.4375, 1.0, 0.5625, 0.5625]], 2)
            }
        }
        _ => (Default::default(), 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_counts_only_its_changes() {
        set_enabled(false);
        let g = generation();
        set_enabled(true);
        assert_eq!(generation(), g + 1);
        set_enabled(true);
        assert_eq!(generation(), g + 1);
        set_enabled(false);
        assert_eq!(generation(), g + 2);
    }

    #[test]
    fn a_box_covers_the_wall_it_touches() {
        let bottom = [0.0, 0.0, 0.0, 1.0, 0.5, 1.0];
        let top = [0.0, 0.5, 0.0, 1.0, 1.0, 1.0];
        // a stair's lower box with a bottom slab to its east: the slab's west wall holds it
        assert!(box_covers(&bottom, 5, &bottom));
        // its upper step is higher than the slab
        assert!(!box_covers(&bottom, 5, &[0.0, 0.5, 0.5, 1.0, 1.0, 1.0]));
        // a block under a bottom slab (the slab above, its floor on the shared wall) is covered; under a top slab it is not
        assert!(box_covers(&bottom, 1, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]));
        assert!(!box_covers(&top, 1, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]));
        // above a top slab (it is below): its ceiling touches
        assert!(box_covers(&top, 0, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]));
        assert!(!box_covers(&bottom, 0, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]));
        // a rect that sticks out of the neighbour's wall is not covered
        assert!(!box_covers(&bottom, 3, &[0.0, 0.0, 0.0, 1.0, 0.75, 1.0]));
    }

    #[test]
    fn only_listed_neighbours_have_boxes() {
        assert_eq!(neighbour_boxes(1, 44, 0, 5).1, 1);
        assert_eq!(neighbour_boxes(1, 1, 0, 5).1, 0);
        assert_eq!(neighbour_boxes(85, 85, 0, 5).1, 2);
        assert_eq!(neighbour_boxes(85, 85, 0, 1).1, 0, "no rails above");
        assert_eq!(neighbour_boxes(85, 113, 0, 5).1, 0, "a nether fence does not meet an oak fence");
        assert_eq!(neighbour_boxes(1, 85, 0, 5).1, 0, "a fence that this block meets is not known to reach it");
        assert_eq!(neighbour_boxes(1, 53, 4, 5).0[0], [0.0, 0.5, 0.0, 1.0, 1.0, 1.0]);
    }
}
