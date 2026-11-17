//! A newly generated village is block for block the vanilla 1.6.4 village, with the Balanced Villager Overhaul on or off (user 2026-11-16: the village kit and the
//! well bell were removed; only hostile villages, `hostile.rs`, add anything). The player places beds, workstations and bells.

use super::*;

fn flat_world(overhaul: bool) -> World {
    let flat = crate::server::start_flat(1, "", true);
    let mut world = flat.world;
    world.backports = mc_backports::Backports::all();
    if overhaul {
        let mut cfg = crate::vox_ext::VoxConfig::default();
        // (a hostile village is the one exception, and is covered by its own tests)
        cfg.parts.hostile = false;
        world.vox = Some(Box::new(crate::vox_ext::VoxWorld::new(std::sync::Arc::new(cfg))));
    }
    world
}

fn built(kind: Kind, facing: i32, overhaul: bool) -> (Vec<(i32, u8)>, i32) {
    let mut world = flat_world(overhaul);
    let b = StructureBox { min_x: 8, min_y: 63, min_z: 8, max_x: 8 + 12, max_y: 63, max_z: 8 + 12 };
    let clip = StructureBox { min_x: -1000, min_y: 0, min_z: -1000, max_x: 1000, max_y: 255, max_z: 1000 };
    let mut piece = VillagePiece::new(kind, 0, false, b, facing);
    if matches!(kind, Kind::Start | Kind::Well) {
        piece.start = Some((0, 0));
    }
    let random = JavaRandom::new(7);
    assert!(piece.post_process(&mut world, &random, &clip));
    let next = random.next_int_bounded(1_000_000);
    let mut cells = Vec::new();
    for y in 56..96 {
        for z in 0..36 {
            for x in 0..36 {
                cells.push((world.get_block(x, y, z), world.get_block_metadata(x, y, z) as u8));
            }
        }
    }
    (cells, next)
}

#[test]
fn every_village_piece_is_the_vanilla_one_with_the_overhaul_on() {
    let kinds = [
        Kind::Start,
        Kind::Well,
        Kind::Road,
        Kind::SmallHouse,
        Kind::PriestHouse,
        Kind::LibrarianHouse,
        Kind::FarmerHouse,
        Kind::ButcherHouse,
        Kind::DoubleFarm,
        Kind::Farm,
        Kind::BlacksmithHouse,
        Kind::LargeHouse,
        Kind::LampPost,
    ];
    // (a world is costly to start, so two facings of each kind: the kit was the only thing that ever depended on them)
    for facing in [0, 3] {
        for kind in kinds {
            let (on, next_on) = built(kind, facing, true);
            let (off, next_off) = built(kind, facing, false);
            assert_eq!(next_on, next_off, "{kind:?} facing {facing}: the vanilla Random");
            if let Some(i) = (0..on.len()).find(|&i| on[i] != off[i]) {
                panic!("{kind:?} facing {facing}: cell {i} differs, overhaul on {:?} vs off {:?}", on[i], off[i]);
            }
        }
    }
}

#[test]
fn a_new_village_has_no_bed_bell_or_vox_workstation() {
    use crate::bp_ext::vox_blocks as vox;
    for kind in [Kind::Start, Kind::ButcherHouse, Kind::BlacksmithHouse, Kind::Farm] {
        let (cells, _) = built(kind, 0, true);
        for id in [26, vox::BELL, vox::COMPOSTER, vox::BUTCHER_BLOCK, vox::KILN, vox::GRINDSTONE, vox::SMITHING_TABLE] {
            assert!(cells.iter().all(|c| c.0 != id), "{kind:?}: block {id}");
        }
    }
}
