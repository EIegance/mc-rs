//! BUGS-QUEUED: the sheep's dye mix reads its world's backports (not the process-wide set), and a client's predicted zoom of a
//! map (`FilledMapItem.onResult` in prediction) matches the server's result for every scale 0..4 without touching the map it
//! zooms from.
use super::*;
use crate::crafting::{result_with, Grid};
use crate::item::ItemStack;
use crate::nbt::{Nbt, NbtCompound};
use crate::world::maps::{MapData, FILLED_MAP};

fn zoom_item(src: i32) -> ItemStack {
    let mut s = ItemStack::new(FILLED_MAP, 1, src);
    s.nbt.get_or_insert_with(NbtCompound::new).put("map_is_scaling", Nbt::Byte(1));
    s
}

fn map_at(w: &mut World, id: i32, scale: i8) {
    let mut d = MapData::new();
    d.scale = scale;
    d.center_x = 128;
    d.center_z = -128;
    w.maps.insert(id, d);
}

#[test]
fn the_predicted_zoom_matches_the_server_for_every_scale_and_leaves_the_source_map_alone() {
    for scale in 0..=4i8 {
        let mut server = World::new(true);
        map_at(&mut server, 0, scale);
        let sid = server.map_on_result(&zoom_item(0));
        let server_scale = server.maps[&sid].scale;

        let mut client = World::new(true);
        client.is_multiplayer = true;
        map_at(&mut client, 0, scale);
        // a map id the client has (its counter starts at 0): the prediction must not overwrite it
        map_at(&mut client, 1, 2);
        let pid = client.map_on_result(&zoom_item(0));
        assert_eq!(client.maps[&pid].scale, server_scale, "scale {scale}: the predicted zoom is the server's");
        assert_eq!(client.maps[&pid].center_x, 128, "scale {scale}: the centre is the source's");
        assert_eq!(client.maps[&0].scale, scale, "scale {scale}: the source map keeps its own scale");
        assert_eq!(client.maps[&1].scale, 2, "scale {scale}: another map of the client is not overwritten");
        assert_ne!(pid, 0);
        assert_ne!(pid, 1);
    }
}

fn dyes(a: i32, b: i32) -> [Option<ItemStack>; 2] {
    [Some(ItemStack::new(351, 1, a)), Some(ItemStack::new(351, 1, b))]
}

fn mixed(a: i32, b: i32, bp: mc_backports::Backports) -> Option<(i32, i32, i32)> {
    let items = dyes(a, b);
    result_with(&Grid { width: 2, height: 1, items: &items }, bp).map(|s| (s.id, s.size, s.metadata))
}

#[test]
fn the_sheep_dye_mix_is_the_same_under_each_worlds_own_backports_whatever_the_process_set() {
    let on = mc_backports::Backports::all();
    let off = mc_backports::Backports::none();
    // the process-wide set (this thread's scope) says ON for everything: a mix that read it would differ from the worlds' own
    crate::bp_ext::render::scoped(on, || {
        for (a, b) in [(15, 0), (1, 11), (4, 2)] {
            let vanilla = mixed(a, b, off);
            assert!(vanilla.is_some(), "two dyes mix");
            assert_eq!(mixed(a, b, on), vanilla, "the world with the switches on mixes the same");
            assert_eq!(mixed(a, b, off), vanilla);
        }
    });
}
