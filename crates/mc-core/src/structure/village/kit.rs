//! The village kit (VOX WP-B, `docs/extensions/villagers/PLAN.md` section 1.13): under the Balanced Villager Overhaul a newly generated village gets, after each
//! piece's vanilla post-processing, one bed per villager the piece spawns and the workstation of its role - a library an enchanting table, a smithy a kiln,
//! a grindstone or a smithing table (one, chosen by the piece's own hash), a church a brewing stand, a butcher shop a butcher block, a field a composter at a
//! corner; the well gets the village's bell on its roof ([`VillagePiece::vox_well_bell`], A3-1).
//!
//! **Vanilla is untouched**: the kit runs only while `World::vox` is set (the overhaul is on), draws no number from the vanilla Random (the smithy's choice
//! has a Random of its own, seeded from the piece's position), and each cell is a fixed one of the piece's layout (read from its drawing code), so what a chunk
//! writes does not depend on which chunks are loaded or in which order they were generated: a piece is post-processed once per chunk it covers, each call
//! writing only the cells inside its box (`clip`). Old villages get nothing: the player builds.

use super::*;
use crate::bp_ext::vox_blocks as vox;
use crate::structure::PieceBase;

const BED: i32 = 26;
const BREWING_STAND: i32 = 117;
const ENCHANTING_TABLE: i32 = 116;

/// One bed: the cell of its foot `(x, z)` in the piece's own frame; the head is the next cell along the piece's z.
type BedAt = (i32, i32);

/// What the kit puts in a piece: `(block, x, z)` for the workstation (a block with a front faces into the room), and the beds.
struct Plan {
    station: Option<(i32, i32, i32)>,
    beds: &'static [BedAt],
}

/// The smithy's workstation, a pick of the kiln, the grindstone and the smithing table by the piece's position (its own Random, not the world's).
fn smithy_station(b: &PieceBase) -> i32 {
    let seed = (b.bounds.min_x as i64).wrapping_mul(341_873_128_712) ^ (b.bounds.min_z as i64).wrapping_mul(132_897_987_541) ^ 0x0056_4F58;
    let r = JavaRandom::new(seed);
    [vox::KILN, vox::GRINDSTONE, vox::SMITHING_TABLE][r.next_int_bounded(3) as usize]
}

/// The plan of a piece kind (`None`: nothing). Cells are on the floor, row y = 1, and were chosen free of the piece's furniture and of the line from the
/// door in: the small house (interior x 1..=3, z 1..=3, door at x 2), the farmer's (x 1..=2, z 1..=3, door x 1), the church (x 1..=3, z 1..=4 on the ground floor,
/// ladder at x 3 z 3, door x 2), the library (x 1..=7, z 1..=4, door x 1, crafting table at 7,1; shelves, stairs and fences along z 3..=4), the butcher's (x 1..=7,
/// z 1..=4, doors at 2,0 and 6,5, counter at 6,1 and 6,2, bench at x 1..=2 z 3..=4), the smithy (the chamber x 1..=2 z 1..=2, the forge room x 6..=9 z 1..=3) and
/// the large house (x 1..=7, z 1..=4, door x 2).
fn plan(kind: Kind, base: &PieceBase) -> Option<Plan> {
    Some(match kind {
        Kind::SmallHouse => Plan { station: None, beds: &[(3, 2)] },
        Kind::FarmerHouse => Plan { station: None, beds: &[(2, 1)] },
        Kind::PriestHouse => Plan { station: Some((BREWING_STAND, 1, 3)), beds: &[(3, 1)] },
        Kind::LibrarianHouse => Plan { station: Some((ENCHANTING_TABLE, 5, 1)), beds: &[(1, 3)] },
        Kind::ButcherHouse => Plan { station: Some((vox::BUTCHER_BLOCK, 7, 1)), beds: &[(7, 3), (4, 3)] },
        Kind::BlacksmithHouse => Plan { station: Some((smithy_station(base), 8, 2)), beds: &[(1, 1)] },
        Kind::LargeHouse => Plan { station: None, beds: &[(7, 1), (7, 3)] },
        // a field's corner above the log of its border
        Kind::Farm | Kind::DoubleFarm => Plan { station: Some((vox::COMPOSTER, 0, 0)), beds: &[] },
        _ => return None,
    })
}

/// The way the piece's local +z runs in the world, as the metadata of a bed's foot (0 head towards +z, 1 -x, 2 -z, 3 +x: the beds' own numbering, which is also
/// the front of a VOX workstation: 0 south, 1 west, 2 north, 3 east). Read from the piece's own transform, so it holds for every facing.
fn local_z_meta(b: &PieceBase) -> i32 {
    let (dx, dz) = (b.transform_x(0, 1) - b.transform_x(0, 0), b.transform_z(0, 1) - b.transform_z(0, 0));
    match (dx, dz) {
        (0, 1) => 0,
        (-1, 0) => 1,
        (0, -1) => 2,
        _ => 3,
    }
}

impl VillagePiece {
    /// The kit of this piece (see the module doc), called after its vanilla drawing; nothing unless the overhaul is on.
    pub(super) fn vox_kit(&mut self, world: &mut World, clip: &StructureBox) {
        if world.vox.is_none() {
            return;
        }
        let base = self.base.clone();
        let Some(plan) = plan(self.kind, &base) else { return };
        let d = Draw { b: &base, desert: self.desert, clip };
        // the way the piece's own z runs, as a bed direction: the head of a bed lies at local z + 1, which is also the way a workstation faces (into the room,
        // away from the front wall)
        let foot = local_z_meta(&base);
        if let Some((block, x, z)) = plan.station {
            // the VOX workstation blocks exist only with `bp_vox_blocks` (and the Backports master) on; the vanilla stations (brewing stand, enchanting table) always
            if vox::is_vox(block) && !world.backports.is(mc_backports::Feature::VoxBlocks) {
                return self.vox_kit_beds(world, &d, plan.beds, foot);
            }
            let meta = if vox::has_front(block) { foot } else { 0 };
            d.set(world, block, meta, x, 1, z);
        }
        self.vox_kit_beds(world, &d, plan.beds, foot);
    }

    /// The village's bell: hanging over the middle of the well's roof (the cobblestone slab at local y 15; the hostile village's skulls sit on its corners) from a
    /// small gallows of fences, where the village's centre is. Only with the overhaul on and `bp_vox_blocks` on (the block exists only then); draws no number from any Random.
    pub(super) fn vox_well_bell(&mut self, world: &mut World, clip: &StructureBox) {
        if world.vox.is_none() || !world.backports.is(mc_backports::Feature::VoxBlocks) {
            return;
        }
        let base = self.base.clone();
        let d = Draw { b: &base, desert: self.desert, clip };
        // (playtest 1115 V1: a bell works only hanging: a small gallows of fences on the roof, the bell under its arm; the bell keeps its cell)
        for (x, y, z) in [(3, 16, 2), (3, 17, 2), (2, 17, 2)] {
            d.set(world, FENCE, 0, x, y, z);
        }
        d.set(world, vox::BELL, vox::BELL_CEILING, 2, 16, 2);
    }

    fn vox_kit_beds(&self, world: &mut World, d: &Draw, beds: &[BedAt], foot: i32) {
        for &(x, z) in beds {
            d.set(world, BED, foot, x, 1, z);
            d.set(world, BED, foot | 8, x, 1, z + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat stone world with a piece of `kind` built on it by the vanilla code and then the kit; returns the world and the piece.
    fn built(kind: Kind, facing: i32, overhaul: bool) -> (World, VillagePiece, StructureBox) {
        built_bp(kind, facing, overhaul, true)
    }

    /// The same, with `bp_vox_blocks` (the workstation blocks) on or off.
    fn built_bp(kind: Kind, facing: i32, overhaul: bool, vox_blocks: bool) -> (World, VillagePiece, StructureBox) {
        let flat = crate::server::start_flat(1, "", true);
        let mut world = flat.world;
        world.backports = mc_backports::Backports::none().with(mc_backports::Feature::VoxBlocks, vox_blocks);
        if overhaul {
            world.vox = Some(Box::new(crate::vox_ext::VoxWorld::new(std::sync::Arc::new(crate::vox_ext::VoxConfig::default()))));
        }
        // (a box of no height: the piece settles with its floor above the ground, where a flat test world leaves room below it)
        let b = StructureBox { min_x: 8, min_y: 63, min_z: 8, max_x: 8 + 12, max_y: 63, max_z: 8 + 12 };
        let clip = StructureBox { min_x: -1000, min_y: 0, min_z: -1000, max_x: 1000, max_y: 255, max_z: 1000 };
        let mut piece = VillagePiece::new(kind, 0, false, b, facing);
        let random = JavaRandom::new(7);
        assert!(piece.post_process(&mut world, &random, &clip));
        (world, piece, clip)
    }

    fn count(world: &mut World, id: i32) -> usize {
        let mut n = 0;
        for y in 0..120 {
            for z in 0..30 {
                for x in 0..30 {
                    if world.get_block(x, y, z) == id {
                        n += 1;
                    }
                }
            }
        }
        n
    }

    #[test]
    fn without_the_overhaul_a_village_house_has_no_kit() {
        for kind in [Kind::SmallHouse, Kind::ButcherHouse, Kind::Farm, Kind::LibrarianHouse] {
            let (mut w, _, _) = built(kind, 0, false);
            assert_eq!(count(&mut w, BED), 0, "{kind:?}");
            for id in [vox::COMPOSTER, vox::BUTCHER_BLOCK, vox::KILN, vox::GRINDSTONE, vox::SMITHING_TABLE, ENCHANTING_TABLE] {
                assert_eq!(count(&mut w, id), 0, "{kind:?} {id}");
            }
        }
    }

    #[test]
    fn without_bp_vox_blocks_the_workstation_blocks_are_not_placed_but_the_beds_are() {
        for (kind, beds) in [(Kind::ButcherHouse, 2), (Kind::Farm, 0), (Kind::DoubleFarm, 0), (Kind::SmallHouse, 1)] {
            let (mut w, _, _) = built_bp(kind, 0, true, false);
            assert_eq!(count(&mut w, BED), beds * 2, "{kind:?}");
            for id in [vox::COMPOSTER, vox::BUTCHER_BLOCK, vox::KILN, vox::GRINDSTONE, vox::SMITHING_TABLE] {
                assert_eq!(count(&mut w, id), 0, "{kind:?} {id}");
            }
        }
        // a vanilla station (the library's enchanting table) does not depend on the switch
        let (mut w, _, _) = built_bp(Kind::LibrarianHouse, 0, true, false);
        assert_eq!(count(&mut w, ENCHANTING_TABLE), 1);
    }

    #[test]
    fn with_the_overhaul_each_piece_gets_its_beds_and_its_workstation_whatever_way_it_faces() {
        // (kind, beds = villagers spawned, the workstation)
        let cases = [
            (Kind::SmallHouse, 1, None),
            (Kind::FarmerHouse, 1, None),
            (Kind::PriestHouse, 1, Some(BREWING_STAND)),
            (Kind::LibrarianHouse, 1, Some(ENCHANTING_TABLE)),
            (Kind::ButcherHouse, 2, Some(vox::BUTCHER_BLOCK)),
            (Kind::LargeHouse, 2, None),
            (Kind::Farm, 0, Some(vox::COMPOSTER)),
            (Kind::DoubleFarm, 0, Some(vox::COMPOSTER)),
        ];
        for facing in 0..4 {
            for (kind, beds, station) in cases {
                let (mut w, _, _) = built(kind, facing, true);
                // (a bed is two blocks: foot and head)
                assert_eq!(count(&mut w, BED), beds * 2, "{kind:?} facing {facing}: beds");
                if let Some(s) = station {
                    // (the library's enchanting table: the vanilla library has none)
                    assert_eq!(count(&mut w, s), 1, "{kind:?} facing {facing}: station {s}");
                }
            }
        }
    }

    #[test]
    fn a_bed_is_a_foot_and_a_head_side_by_side_and_the_workstation_faces_into_the_room() {
        for facing in 0..4 {
            let (mut w, p, _) = built(Kind::ButcherHouse, facing, true);
            let mut heads = 0;
            for y in 0..120 {
                for z in 0..30 {
                    for x in 0..30 {
                        if w.get_block(x, y, z) == BED && w.get_block_metadata(x, y, z) & 8 == 0 {
                            // the foot: its head lies one step along its direction
                            let m = w.get_block_metadata(x, y, z);
                            let (dx, dz) = [(0, 1), (-1, 0), (0, -1), (1, 0)][(m & 3) as usize];
                            assert_eq!((w.get_block(x + dx, y, z + dz), w.get_block_metadata(x + dx, y, z + dz)), (BED, m | 8), "facing {facing}");
                            heads += 1;
                        }
                    }
                }
            }
            assert_eq!(heads, 2);
            // the butcher block of the piece faces the way the piece's z runs
            let want = local_z_meta(p.base());
            let mut seen = None;
            for y in 0..120 {
                for z in 0..30 {
                    for x in 0..30 {
                        if w.get_block(x, y, z) == vox::BUTCHER_BLOCK {
                            seen = Some(w.get_block_metadata(x, y, z));
                        }
                    }
                }
            }
            assert_eq!(seen, Some(want), "facing {facing}");
        }
    }

    #[test]
    fn the_smithy_gets_one_of_three_workstations_by_its_position_and_the_kit_is_the_same_each_time() {
        let mut kinds = std::collections::BTreeSet::new();
        for x0 in 0..24 {
            let mut b = StructureBox { min_x: x0 * 5, min_y: 63, min_z: 3, max_x: x0 * 5 + 10, max_y: 77, max_z: 9 };
            let base = PieceBase::new(0, b);
            let pick = smithy_station(&base);
            assert!([vox::KILN, vox::GRINDSTONE, vox::SMITHING_TABLE].contains(&pick));
            assert_eq!(pick, smithy_station(&base), "deterministic");
            kinds.insert(pick);
            b.min_y += 1;
            assert_eq!(pick, smithy_station(&PieceBase::new(0, b)), "the height does not matter (the piece settles in y later)");
        }
        assert_eq!(kinds.len(), 3, "all three occur over a village's worth of smithies");
    }

    #[test]
    fn a_chunk_clip_writes_only_its_own_cells_and_two_clips_make_the_whole() {
        // the whole piece in one go against the same piece post-processed in two halves
        let (mut whole, _, _) = built(Kind::ButcherHouse, 0, true);
        let mut halves = {
            let flat = crate::server::start_flat(1, "", true);
            flat.world
        };
        halves.backports = mc_backports::Backports::none().with(mc_backports::Feature::VoxBlocks, true);
        halves.vox = Some(Box::new(crate::vox_ext::VoxWorld::new(std::sync::Arc::new(crate::vox_ext::VoxConfig::default()))));
        let b = StructureBox { min_x: 8, min_y: 63, min_z: 8, max_x: 8 + 12, max_y: 63, max_z: 8 + 12 };
        let mut piece = VillagePiece::new(Kind::ButcherHouse, 0, false, b, 0);
        let random = JavaRandom::new(7);
        for (lo, hi) in [(-1000, 13), (14, 1000)] {
            let clip = StructureBox { min_x: lo, min_y: 0, min_z: -1000, max_x: hi, max_y: 255, max_z: 1000 };
            piece.post_process(&mut halves, &random, &clip);
        }
        for id in [BED, vox::BUTCHER_BLOCK] {
            assert_eq!(count(&mut whole, id), count(&mut halves, id), "block {id}");
        }
    }
    /// A well piece post-processed on a flat world with the overhaul and `bp_vox_blocks` as given; also the next number of the vanilla Random afterwards.
    fn well_built(overhaul: bool, vox_blocks: bool) -> (World, VillagePiece, i32) {
        let flat = crate::server::start_flat(1, "", true);
        let mut world = flat.world;
        world.backports = mc_backports::Backports::none().with(mc_backports::Feature::VoxBlocks, vox_blocks);
        if overhaul {
            world.vox = Some(Box::new(crate::vox_ext::VoxWorld::new(std::sync::Arc::new(crate::vox_ext::VoxConfig::default()))));
        }
        let clip = StructureBox { min_x: -1000, min_y: 0, min_z: -1000, max_x: 1000, max_y: 255, max_z: 1000 };
        let mut piece = VillagePiece::new(Kind::Start, 0, false, StructureBox::new(2, 64, 2, 7, 78, 7), 0);
        piece.start = Some((0, 0));
        let random = JavaRandom::new(7);
        assert!(piece.post_process(&mut world, &random, &clip));
        let next = random.next_int_bounded(1_000_000);
        (world, piece, next)
    }

    /// A3-1: the well's roof carries the village's bell (one, at the middle of the roof) with the overhaul and `bp_vox_blocks` on; with either off nothing changes,
    /// and the vanilla Random is in the same state in every case (the bell draws nothing).
    #[test]
    fn the_well_gets_a_bell_on_its_roof_and_the_random_is_not_touched() {
        let (mut on, piece, next_on) = well_built(true, true);
        let (mut no_overhaul, _, next_off) = well_built(false, true);
        let (mut no_blocks, _, next_nb) = well_built(true, false);
        assert_eq!((next_on, next_nb), (next_off, next_off), "no number is drawn from the vanilla Random");
        let b = piece.base.clone();
        let at = (b.transform_x(2, 2), b.transform_y(16), b.transform_z(2, 2));
        assert_eq!(on.get_block(at.0, at.1, at.2), vox::BELL);
        assert_eq!(on.get_block(at.0, at.1 - 1, at.2), COBBLESTONE, "over the roof");
        assert_eq!(on.get_block_metadata(at.0, at.1, at.2), vox::BELL_CEILING, "hanging (a ground bell is inert)");
        assert_eq!(on.get_block(at.0, at.1 + 1, at.2), FENCE, "from the arm of a gallows");
        let bells = |w: &mut World| (0..120).flat_map(|y| (0..30).flat_map(move |z| (0..30).map(move |x| (x, y, z)))).filter(|&(x, y, z)| w.get_block(x, y, z) == vox::BELL).count();
        assert_eq!(bells(&mut on), 1);
        assert_eq!(bells(&mut no_overhaul), 0, "the overhaul off: the vanilla well");
        assert_eq!(bells(&mut no_blocks), 0, "no bell block without bp_vox_blocks");
        // everything else of the well is the same with and without the bell
        for y in 60..80 {
            for z in 0..12 {
                for x in 0..12 {
                    let gallows = |dx: i32, dz: i32| {
                        let g = (b.transform_x(2 + dx, 2 + dz), b.transform_z(2 + dx, 2 + dz));
                        (x, z) == g && (y == at.1 || y == at.1 + 1)
                    };
                    if (x, y, z) != at && !gallows(1, 0) && !gallows(0, 0) {
                        assert_eq!(on.get_block(x, y, z), no_overhaul.get_block(x, y, z), "({x}, {y}, {z})");
                    }
                }
            }
        }
    }
}
