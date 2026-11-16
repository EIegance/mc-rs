//! LOD-V2 V2-0 (docs/extensions/lod/V2-PLAN.md section 1 "L2 seam" and 3 "V2-0"): headless checks of the seam faults of the 0.7.13 screenshots, written
//! *before* the fixes. A test that names a fault FAILS today and must pass after the slice that fixes it (V2-1: seams and water); the controls beside them
//! pass today and pin the behaviour the fix must keep.
//!
//! * thin dark line across water at the LOD / real seam: the cause is in the real mesher's fluid side walls against a column the real renderer does not
//!   draw; it needs the game's resources and the GPU, so it is the picture metric `water streaks` of `tools/scripts/lod_look_shots.py` (spot OS) and the
//!   `#[ignore]`d test in `client/src/lod_shots.rs`.
//! * light-blue outline at shallow-water borders: mip rule 2 ("water keeps its surface") lets one water voxel in a group's top layer turn a group that is
//!   mostly beach into water ([`a_beach_group_with_one_water_column_is_not_water`]).
//! * dark gaps at sand terraces: a section is meshed against its same-level neighbour as it is in the store, but the plan draws that neighbour's finer
//!   children, whose ground lies below the coarse neighbour's rounded-up top; the wall between them is culled on the coarse side and the finer side has none
//!   ([`the_wall_towards_a_refined_neighbour_reaches_its_ground`]).

use crate::key::SectionKey;
use crate::mesh::{mesh_section, unpack_quad, Neighbors, Quad, FACE_EAST};
use crate::mip::{downsample, reduce_group};
use crate::section::{Section, Source};
use crate::testutil::{table, v, STONE, WATER};
use crate::voxel::{self, Class, Voxel};
use crate::SECTION_VOLUME;

const AIR: Voxel = 0;

/// A level-0 section from a function of the block coordinates (blocks, world space).
fn level0(key: SectionKey, f: &dyn Fn(i64, i64, i64) -> Voxel) -> Section {
    let [ox, oy, oz] = key.origin();
    let mut vox = vec![0u32; SECTION_VOLUME];
    for y in 0..32usize {
        for z in 0..32usize {
            for x in 0..32usize {
                vox[voxel::index(x, y, z)] = f(ox + x as i64, oy + y as i64, oz + z as i64);
            }
        }
    }
    Section::from_voxels(key, Source::Real, 1, vox, &table())
}

/// The level-1 section `key`, made the way the pyramid makes it: from its eight level-0 children.
fn level1(key: SectionKey, f: &dyn Fn(i64, i64, i64) -> Voxel) -> Section {
    let kids: Vec<Section> = (0..8).map(|i| level0(key.child(i), f)).collect();
    let refs: [Option<&Section>; 8] = std::array::from_fn(|i| Some(&kids[i]));
    downsample(key, &refs, &table())
}

/// The lowest block y of the +X wall quads of `m` that touch the section's east edge (x = 31), as blocks of `block` (the voxel size); None = no wall.
fn east_wall_bottom(quads: &[Quad], block: u32) -> Option<u32> {
    quads
        .iter()
        .map(|&q| unpack_quad(q))
        .filter(|&(x, _, _, _, _, face, ..)| face == FACE_EAST && x == 31)
        .map(|(_, y, ..)| y * block)
        .min()
}

/// Ground heights of the terrace scene (blocks, the topmost solid block): the west section A stands higher than the east one B.
const GROUND_A: i64 = 22;
const GROUND_B: i64 = 16;

fn terrace(bx: i64, by: i64, _bz: i64) -> Voxel {
    let ground = if bx < 64 { GROUND_A } else { GROUND_B };
    if by <= ground {
        v(STONE)
    } else {
        AIR
    }
}

fn the_two_terrace_sections() -> (Section, Section) {
    let a = level1(SectionKey::new(0, 1, 0, 0, 0), &terrace);
    let b = level1(SectionKey::new(0, 1, 1, 0, 0), &terrace);
    (a, b)
}

#[test]
fn control_without_a_neighbour_the_wall_is_the_full_cliff() {
    let (a, _) = the_two_terrace_sections();
    let m = mesh_section(&a, &Neighbors::default(), &table(), &|_, _| false);
    assert_eq!(east_wall_bottom(&m.solid, 2), Some(0), "an absent neighbour is open: the wall runs from the bottom of the section");
}

#[test]
fn control_the_coarse_voxels_round_the_ground_up() {
    // (the premise of the terrace fault: the level-1 voxel (blocks 16 and 17) is stone although the ground is block 16 only)
    let (_, b) = the_two_terrace_sections();
    assert!(!voxel::is_air(b.get(0, 8, 0)), "voxel y 8 = blocks 16..17 holds the ground block 16");
    assert!(voxel::is_air(b.get(0, 9, 0)), "voxel y 9 = blocks 18..19 is air");
}

/// FAULT 3 (dark gaps at sand terraces), headless form. A is drawn at level 1 with its east neighbour B refined to level 0 (the plan's border). B's ground
/// is block 16 (its top at y = 17); the wall that closes A towards it must reach down to 17. Meshed against B as stored (level 1, top at y = 18) the wall
/// starts at y = 18: a one-block slit through which the terrace's inside shows. FAILS today; V2-1 (a skirt for every exposed step, or the wall drawn
/// against the refined side) fixes it.
#[test]
#[ignore = "V2-1 seams pending"]
fn the_wall_towards_a_refined_neighbour_reaches_its_ground() {
    let (a, b) = the_two_terrace_sections();
    let nb = Neighbors { sides: [None, None, None, None, None, Some(&b)] };
    let m = mesh_section(&a, &nb, &table(), &|_, _| false);
    let bottom = east_wall_bottom(&m.solid, 2).expect("A's east wall exists (A stands above B)");
    let fine_top = (GROUND_B + 1) as u32;
    assert!(bottom <= fine_top, "the wall of A towards the refined B starts at block {bottom}, the fine ground's top is {fine_top}: a {}-block slit", bottom - fine_top);
}

/// FAULT 2 (light-blue outline at shallow-water borders), headless form. A 2 x 2 x 2 group whose bottom layer is sand and whose top layer has one water
/// column (shallow water over a sand column) and three open columns (the beach) is mostly land. Mip rule 2 ("a water voxel in the top layer and no opaque
/// one: the group is water") turns the whole group, beach included, into water: at levels >= 1 water spreads over the sand beside it and shows as a pale-blue
/// outline round the shallows. The fix: water wins only when at least half of the group's top layer is water. FAILS today.
#[test]
fn a_beach_group_with_one_water_column_is_not_water() {
    let t = table();
    let g = [v(STONE), v(STONE), v(STONE), v(STONE), v(WATER), AIR, AIR, AIR];
    let out = reduce_group(&g, &t);
    assert_eq!(t.class(out), Class::Opaque, "three of four columns are sand: the voxel is sand, not water (block id {})", voxel::block_id(out));
}

#[test]
fn control_water_keeps_its_surface_when_half_the_top_layer_is_water() {
    let t = table();
    // a sea over its floor: the whole top layer is water; half of it (a shore line through the group) too
    for top in [[v(WATER); 4], [v(WATER), v(WATER), AIR, AIR]] {
        let g = [v(STONE), v(STONE), v(STONE), v(STONE), top[0], top[1], top[2], top[3]];
        assert_eq!(voxel::block_id(reduce_group(&g, &t)), WATER, "{top:?}");
    }
}

#[test]
fn control_sand_still_beats_water_beside_it_in_the_top_layer() {
    let t = table();
    // (one water column beside two sand ones: sand; two water over one sand column is water since the seam fix)
    let g = [v(STONE), v(STONE), v(STONE), v(STONE), v(WATER), v(STONE), v(STONE), AIR];
    assert_eq!(t.class(reduce_group(&g, &t)), Class::Opaque);
}
