//! A hand-edited player file never crashes the server (parity-read-player C1, C2): `MinecraftServer.getWorld` maps any
//! dimension id but -1 and 1 to the overworld (the player keeps the odd id), and `PlayerInventory.getSelectedItem` is
//! null for a `selectedSlot` outside the hotbar.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_core::item::ItemStack;
use mc_server::Server;

fn login_with(tag: &str, dimension: i32, slot: i32) -> (Server, usize, std::path::PathBuf) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let spawn = world.spawn_point;
    let mut p = world.new_server_player("alice", spawn, 16, 0);
    p.base.dimension = dimension;
    p.selected_slot = slot;
    p.food_level = 5;
    p.inventory.items[0] = Some(ItemStack::new(260, 3, 0));
    p.inventory.items[20] = Some(ItemStack::new(260, 3, 0));
    let raw = mc_core::nbt::write_ref(&mc_jvm::JString::new(), &mc_core::entity_nbt::write_player(&p)).unwrap();
    let dir = std::env::temp_dir().join(format!("mc-player-odd-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("players")).unwrap();
    std::fs::write(dir.join("players").join("alice.dat"), mc_core::compression::gzip_compress(&raw)).unwrap();
    let mut server = Server::new(world, 3, 20, 16);
    server.net().player_dir = Some(dir.join("players"));
    let idx = server.login("alice");
    (server, idx, dir)
}

#[test]
fn an_unknown_dimension_id_is_the_overworld() {
    for (tag, dim) in [("d5", 5), ("dm9", -9)] {
        let (mut server, idx, dir) = login_with(tag, dim, 0);
        let eid = server.net().players[idx].eid;
        assert_eq!(server.net().players[idx].dim, 0);
        assert!(matches!(server.world.entity_map.get(&eid), Some(Entity::Player(_))));
        for _ in 0..40 {
            server.tick();
        }
        // the player keeps the odd id until a respawn: the next save writes it back
        server.save_players();
        let bytes = std::fs::read(dir.join("players").join("alice.dat")).unwrap();
        let root = mc_core::nbt::read_compressed(&bytes).unwrap().compound;
        assert_eq!(root.get_int("Dimension").unwrap(), dim);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_selected_slot_outside_the_hotbar_is_an_empty_hand() {
    for (tag, slot) in [("s40", 40), ("sm1", -1), ("s20", 20), ("smin", i32::MIN)] {
        let (mut server, idx, dir) = login_with(tag, 0, slot);
        let eid = server.net().players[idx].eid;
        for _ in 0..5 {
            server.tick();
        }
        // a right-click with the "held" apple (the client thinks it holds one): the server's hand is empty
        let mut pkt = vec![15u8];
        pkt.extend_from_slice(&(-1i32).to_be_bytes());
        pkt.push(255);
        pkt.extend_from_slice(&(-1i32).to_be_bytes());
        pkt.push(255);
        pkt.extend_from_slice(&260i16.to_be_bytes());
        pkt.push(1);
        pkt.extend_from_slice(&0i16.to_be_bytes());
        pkt.extend_from_slice(&(-1i16).to_be_bytes());
        pkt.extend_from_slice(&[0, 0, 0]);
        let t = server.net().ticks + 1;
        server.queue_incoming(idx, t, pkt);
        for _ in 0..5 {
            server.tick();
        }
        let Some(Entity::Player(p)) = server.world.entity_map.get(&eid) else { panic!("the player is there") };
        assert_eq!(p.inventory.items[0].as_ref().map(|s| s.size), Some(3), "nothing was eaten");
        assert_eq!(p.inventory.items[20].as_ref().map(|s| s.size), Some(3), "nothing was eaten");
        // dying (the death message reads the killer's hand) and the save do not index the slot either
        assert!(server.damage_player_at(idx, t + 6, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0));
        for _ in 0..30 {
            server.tick();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
