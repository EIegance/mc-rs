//! Seed search for the LOD-PT0718-B well shots (ignored; run by hand): the nearest plains village start of a seed from its spawn.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::structure::StartKind;

#[test]
fn locate_plains_village_near_spawn() {
    let mut all = String::new();
    for seed in [4242i64, 1, 2, 3, 5, 7, 11, 13, 21, 42] {
        let mut w = mc_core::server::start_with(seed, WorldGeneratorType::Default, true);
        let (sx, sz) = (w.spawn.0, w.spawn.2);
        let hit = w.world.locate_structure(StartKind::Village, &[1], sx, sz, 40);
        all += &format!("LODPT18B seed {seed}: spawn ({sx}, {sz}) plains village {hit:?}
");
    }
    panic!("{all}");
}
