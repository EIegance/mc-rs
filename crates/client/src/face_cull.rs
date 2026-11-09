//! CULL-FACES (performance; **not vanilla**, invisible): the terrain mesher leaves out the faces of a partial block that lie on the wall of its cell
//! and look into a neighbour that is an opaque cube, which vanilla still makes.
//!
//! **The rule.** A face on the wall of its cell (the bound of the box it belongs to is 0 or 1 on that axis) faces the neighbour. Terrain is drawn with
//! back faces culled, so the face can only be seen from inside the neighbour; when that is an opaque cube no viewer outside the blocks is there, and the
//! quad can go. Vanilla's own `shouldSideBeRendered` reasons the same way, but only for the blocks whose rule is the plain one; what it still draws
//! and this leaves out: the underside of a slab on the ground and the top of a hanging slab, a stair's base on the floor or its back against a wall,
//! the caps of a wall post, an anvil or a hopper against a floor or ceiling, the sides of a repeater or comparator between blocks, the edge of a
//! snow layer or a trapdoor against a block, and so on, every block drawn through `tesselate_block` with a box that is not the whole cube.
//!
//! **Where it does not apply** (the picture gate, `tools/scripts/cull_faces_diff.py`, decides: any removal that changed a pixel was dropped):
//! - cells that touch a section's wall (local x, y or z 0 or 15): the quads of two sections are joined by different float translates, so a hairline can
//!   open between them and show what the hidden quad behind it plugs;
//! - fences, fence gates and doors: a few random cameras in a village saw a hairline through them (the cause is not known: they are thin, and the
//!   rails of two fences and a door's edges are the only quads that were left out there);
//! - faces against another partial block (a stair's side next to a stair or a slab, the rails of two fences that meet): a stair beside a stair
//!   showed 1 pixel in a scene and 16 % of random cameras in a village;
//! - fancy leaves (their inner faces show), glass against glass, ice against ice and one stained colour against itself (vanilla culls those already; two
//!   colours are drawn both and blend, so they are not identical), entity backs (item frames, paintings, signs: not terrain).
//!
//! Off, the mesh is vanilla's, byte for byte. The mesher reads [`enabled`] when it makes its renderer; a change bumps [`generation`], which the game
//! sees and meshes every section again (Video > Performance > Culling > Cull Hidden Faces, live).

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
}
