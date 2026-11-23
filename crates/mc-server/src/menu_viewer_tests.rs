//! SRV-TICK-PKG3 finding 8: the validity check reads the viewer's id, position and menu kind only; the answers are what the full-player check gave (a block
//! menu is valid while the block stands and the player is within 8, a menu-less player is valid).

use crate::menu_net::MenuViewer;
use mc_core::menu::MenuKind;

#[test]
fn the_menu_check_answers_from_the_viewer_alone() {
    let started = mc_core::server::start_with(3, mc_core::biome_layer::WorldGeneratorType::Default, true);
    let mut server = crate::Server::new(started.world, 3, 20, 16);
    let viewer = |kind: Option<MenuKind>, x: f64| MenuViewer { id: 7, x, y: 70.5, z: 8.5, kind };
    server.with_net(|net, world| {
        world.set_block_with_metadata(8, 70, 8, 58, 0, 3);
        assert_eq!(world.get_block(8, 70, 8), 58, "the spawn area is loaded");
        assert!(net.check_open_menu(world, &viewer(None, 8.5)), "no menu: valid");
        assert!(net.check_open_menu(world, &viewer(Some(MenuKind::CraftingTable(8, 70, 8)), 8.5)), "at the table");
        assert!(net.check_open_menu(world, &viewer(Some(MenuKind::CraftingTable(8, 70, 8)), 16.4)), "7.9 away");
        assert!(!net.check_open_menu(world, &viewer(Some(MenuKind::CraftingTable(8, 70, 8)), 16.6)), "8.1 away");
        assert!(!net.check_open_menu(world, &viewer(Some(MenuKind::Anvil(8, 70, 8)), 8.5)), "the block is not an anvil");
        world.set_block_with_metadata(8, 70, 8, 145, 0, 3);
        assert!(net.check_open_menu(world, &viewer(Some(MenuKind::Anvil(8, 70, 8)), 8.5)), "an anvil now");
        assert!(!net.check_open_menu(world, &viewer(Some(MenuKind::CraftingTable(8, 70, 8)), 8.5)), "no longer a table");
        world.set_block_with_metadata(8, 70, 8, 0, 0, 3);
        assert!(!net.check_open_menu(world, &viewer(Some(MenuKind::Anvil(8, 70, 8)), 8.5)), "the block is gone");
    });
}
