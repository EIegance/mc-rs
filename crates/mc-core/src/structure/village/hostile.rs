//! The hostile village's kit (VOX alpha 2, package E5, `docs/extensions/villagers/ALPHA2.md`): about 1 village in 40 (`hostile.one-in`, user 2026-11-25; it was 1 in 20) is a bandit village.
//! Which one is a hash of the world seed and the start chunk (`vox_ext::hostile::start_is_hostile`), so **no number is drawn from the vanilla Random** and a
//! village's blocks are the same whether it is hostile or not except for the skulls on its well; only while the overhaul and `vox_hostile` are on, and only
//! in chunks that generate from now on (an old village is never turned hostile). Its villagers are spawned as bandits (`World::vox_hostile_spawned`); the
//! vault is built by the world when the village is first seen (`world/vox/hostile.rs`), where the terrain is known.

use super::*;
use crate::block_entity::BlockEntity;
use crate::vox_ext::hostile as rules;

const SKULL: i32 = 144;

impl VillagePiece {
    /// Whether this piece's village is a hostile one: decided once from the start chunk (set by `create_start`; a piece loaded without it is never
    /// hostile) and remembered in `hostile`. False unless the overhaul and `vox_hostile` are on.
    pub(super) fn vox_is_hostile(&mut self, world: &World) -> bool {
        if self.hostile {
            return true;
        }
        let Some(vox) = world.vox.as_ref().filter(|v| v.cfg.parts.hostile) else { return false };
        let Some((cx, cz)) = self.start else { return false };
        let seed = world.source.as_ref().map_or(0, |s| s.seed);
        if rules::start_is_hostile(seed, cx, cz, vox.cfg.hostile_one_in) {
            self.hostile = true;
        }
        self.hostile
    }

    /// A skull on each of the four corners of the well's roof (a hostile village's mark).
    pub(super) fn vox_hostile_well(&mut self, world: &mut World, clip: &StructureBox) {
        if !self.vox_is_hostile(world) {
            return;
        }
        let seed = world.source.as_ref().map_or(0, |s| s.seed);
        let b = self.base.clone();
        for (x, z) in [(1, 1), (4, 1), (1, 4), (4, 4)] {
            let (wx, wy, wz) = (b.transform_x(x, z), b.transform_y(16), b.transform_z(x, z));
            if !clip.contains(wx, wy, wz) {
                continue;
            }
            world.set_block_with_metadata(wx, wy, wz, SKULL, 1, 2);
            let rotation = (rules::hash(seed, 0x5E17_E505, wx as i64, wz as i64, 0) % 16) as i32;
            world.set_block_entity(wx, wy, wz, BlockEntity::Skull { skull_type: 0, rotation, extra_type: mc_jvm::JString::new() });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vox_ext::{VoxConfig, VoxWorld};

    /// A well piece post-processed on a flat world with the chance forced to always (`hit`) or never hit (the start chunk is (0, 0)).
    fn well(overhaul: bool, hit: bool) -> (World, VillagePiece, i32) {
        let flat = crate::server::start_flat(1, "", true);
        let mut world = flat.world;
        if overhaul {
            let cfg = VoxConfig { hostile_one_in: if hit { 1 } else { i32::MAX }, ..VoxConfig::default() };
            world.vox = Some(Box::new(VoxWorld::new(std::sync::Arc::new(cfg))));
        }
        let b = StructureBox::new(2, 64, 2, 7, 78, 7);
        let clip = StructureBox { min_x: -1000, min_y: 0, min_z: -1000, max_x: 1000, max_y: 255, max_z: 1000 };
        let mut piece = VillagePiece::new(Kind::Start, 0, false, b, 0);
        piece.start = Some((0, 0));
        let random = JavaRandom::new(7);
        assert!(piece.post_process(&mut world, &random, &clip));
        let next = random.next_int_bounded(1_000_000);
        (world, piece, next)
    }

    fn skulls(world: &mut World, b: &StructureBox) -> usize {
        let mut n = 0;
        for y in b.min_y..b.max_y + 8 {
            for z in b.min_z..=b.max_z {
                for x in b.min_x..=b.max_x {
                    if world.get_block(x, y, z) == SKULL {
                        n += 1;
                    }
                }
            }
        }
        n
    }

    #[test]
    fn a_hostile_start_gets_four_skulls_on_its_well_and_the_flag_is_saved() {
        let (mut w, p, _) = well(true, true);
        assert!(p.hostile);
        assert_eq!(skulls(&mut w, &p.base.bounds), 4);
        assert!(p.to_nbt().get("VoxHostile").is_some());
        let back = VillagePiece::from_nbt(Kind::Start.id(), &p.to_nbt()).expect("a piece");
        assert!(back.hostile);
    }

    #[test]
    fn a_village_that_is_not_hostile_or_has_no_overhaul_has_no_skulls_and_no_new_nbt() {
        let (mut w, p, _) = well(true, false);
        assert!(!p.hostile);
        assert_eq!(skulls(&mut w, &p.base.bounds), 0);
        assert!(p.to_nbt().get("VoxHostile").is_none());
        let (mut w, p, _) = well(false, true);
        assert!(!p.hostile);
        assert_eq!(skulls(&mut w, &p.base.bounds), 0);
        assert!(p.to_nbt().get("VoxHostile").is_none());
    }

    #[test]
    fn a_start_read_back_from_a_save_knows_its_chunk_so_its_pieces_stay_hostile() {
        // a hostile village saved with pieces that were not generated yet: `start` is in memory only, the start's chunk is in its NBT
        let piece = VillagePiece::new(Kind::Start, 0, false, StructureBox::new(2, 64, 2, 7, 78, 7), 0);
        let start = StructureStart { kind: StartKind::Village, chunk_x: 0, chunk_z: 0, pieces: vec![Piece::Village(piece)], bounds: StructureBox::infinite(), valid: Some(true) };
        let back = StructureStart::from_nbt(&start.to_nbt(0, 0));
        let Piece::Village(mut p) = back.pieces.into_iter().next().expect("a piece") else { panic!("a village piece") };
        assert_eq!(p.start, Some((0, 0)));
        let (world, _, _) = well(true, true);
        assert!(p.vox_is_hostile(&world), "decided again from the seed and the start chunk");
        // the start is never written (a vanilla village's NBT is untouched)
        assert!(p.to_nbt().get("VoxStart").is_none());
    }

    #[test]
    fn the_well_draws_the_same_vanilla_random_numbers_hostile_or_not_or_without_the_overhaul() {
        let vanilla = well(false, false).2;
        assert_eq!(vanilla, well(true, false).2);
        assert_eq!(vanilla, well(true, true).2);
    }
}
