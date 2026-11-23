//! SEEDGEN-LOD S3 (playtest 1115 L4): `MCRS|Gen`. A Rust client that registered the channel is sent the overworld's seed, bounds and generator config, whole and
//! decodable by `SeedInfo::from_wire`; a client that did not register, a server with `lod-share-worldgen` off and a world with no seed generator send nothing; a
//! changed config is sent again as a new message.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::lod_seed::SeedInfo;
use mc_net::gen_channel as gc;
use mc_net::packets::CustomPayload;
use mc_net::{In, JString, Out, Packet};
use mc_server::Server;
use std::sync::Arc;

fn payload(channel: &str, data: Vec<u8>) -> Vec<u8> {
    let p = CustomPayload { channel: JString::from(channel), size: data.len() as i32, data: Some(data) };
    let mut o = Out::new();
    p.write(&mut o).expect("the packet encodes");
    let mut bytes = vec![p.id()];
    bytes.extend_from_slice(&o.buf);
    bytes
}

/// A server with one player, not ticked yet.
fn stage(seed: i64) -> (Server, usize) {
    let started = mc_core::server::start_with(seed, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 4, 20, 0);
    server.net().arbitrary_attr_hashes = true;
    // (the test keeps the bytes of every packet it was sent, however long: a fragment is 30 kB)
    server.net().keep_bytes_up_to = usize::MAX;
    let idx = server.login("gen");
    (server, idx)
}

fn register(s: &mut Server, idx: usize, channels: &[&str]) {
    let t = s.net().ticks + 1;
    s.queue_incoming(idx, t, payload(mc_net::skin_channel::REGISTER, mc_net::ench_channel::register_list(channels)));
}

/// The `MCRS|Gen` payloads sent to the player so far, in order.
fn gen_payloads(s: &mut Server, idx: usize) -> Vec<Vec<u8>> {
    s.net().players[idx]
        .sent
        .iter()
        .filter(|p| p.id == 250)
        .filter_map(|p| {
            let mut r = In::new(p.bytes.as_deref()?);
            let mut c = CustomPayload::default();
            c.read(&mut r).ok()?;
            (c.channel.to_string() == gc::CHANNEL).then(|| c.data.clone()).flatten()
        })
        .collect()
}

/// The whole messages the payloads make (the client's assembler), with their serials.
fn messages(parts: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut a = gc::Assembler::default();
    parts.iter().filter_map(|p| a.push(p)).collect()
}

fn ticks(s: &mut Server, n: usize) {
    for _ in 0..n {
        s.tick();
    }
}

#[test]
fn a_registered_client_is_sent_the_seed_the_bounds_and_the_config() {
    let (mut s, idx) = stage(4242);
    register(&mut s, idx, &[gc::CHANNEL]);
    ticks(&mut s, 6);
    let parts = gen_payloads(&mut s, idx);
    assert!(!parts.is_empty(), "the generator message was sent");
    let msgs = messages(&parts);
    assert_eq!(msgs.len(), 1, "one whole message, once");
    let info = SeedInfo::from_wire(&msgs[0]).expect("a client can read it");
    let source = s.world.source.as_ref().expect("a generator");
    assert_eq!(info.seed, 4242);
    assert_eq!(info.bounds, s.world.bounds());
    assert_eq!(*info.config, *source.config);
    // it is not sent again while nothing changes
    ticks(&mut s, 10);
    assert_eq!(gen_payloads(&mut s, idx).len(), parts.len());
}

#[test]
fn a_client_that_did_not_register_and_a_server_with_the_switch_off_send_nothing() {
    let (mut s, idx) = stage(5);
    register(&mut s, idx, &[mc_net::biome_channel::CHANNEL]);
    ticks(&mut s, 6);
    assert!(gen_payloads(&mut s, idx).is_empty(), "the client listed other channels only");

    let (mut s, idx) = stage(5);
    s.net().lod_share_worldgen = false;
    register(&mut s, idx, &[gc::CHANNEL]);
    ticks(&mut s, 6);
    assert!(gen_payloads(&mut s, idx).is_empty(), "lod-share-worldgen=false");
}

#[test]
fn a_changed_config_is_sent_again_as_a_new_message() {
    let (mut s, idx) = stage(77);
    register(&mut s, idx, &[gc::CHANNEL]);
    ticks(&mut s, 6);
    assert_eq!(messages(&gen_payloads(&mut s, idx)).len(), 1);
    // a published config: a new Arc with other terrain
    let mut cfg = (*s.world.source.as_ref().unwrap().config).clone();
    cfg.terrain.height_scale = 2.5;
    let cfg = Arc::new(cfg);
    s.world.source.as_mut().unwrap().config = cfg.clone();
    ticks(&mut s, 6);
    let all = messages(&gen_payloads(&mut s, idx));
    assert_eq!(all.len(), 2, "the old message, then the new one");
    assert_eq!(*SeedInfo::from_wire(&all[1]).unwrap().config, *cfg);
    assert_ne!(all[0], all[1]);
}

#[test]
fn a_world_without_a_seed_generator_sends_nothing() {
    let (mut s, idx) = stage(9);
    s.world.source.as_mut().unwrap().flat = Some(mc_core::flat::FlatGenerator::new(""));
    register(&mut s, idx, &[gc::CHANNEL]);
    ticks(&mut s, 6);
    assert!(gen_payloads(&mut s, idx).is_empty(), "a superflat world");
}

/// WORLDGEN-FIX-A #1: a stamp published to the server (it is in the server's library) travels with the generator message, so a client that never saw the pack can
/// make the same terrain: after reading the message every stamp the config refers to is in its library.
#[test]
fn a_published_stamp_rides_the_generator_message() {
    use mc_worldgen_config::stamps::{self, Shape, Stamp, StampRef, StampScatter};
    use mc_worldgen_config::{BandBiome, BiomeColors, BiomeKind, BiomePlacement, Climate};
    let side = 16usize;
    let samples = vec![37i16; side * side];
    let bytes = Stamp::new(Shape::Height { w: side, h: side, cell: 4, unit: 8, samples }).encode();
    let sha = stamps::register(&bytes).unwrap();
    let (mut s, idx) = stage(31);
    let mut cfg = (*s.world.source.as_ref().unwrap().config).clone();
    let mut b = BandBiome::frozen_peaks();
    b.id = 41;
    b.name = "hills_fixa".into();
    b.title = "hills fixa".into();
    b.kind = BiomeKind::ExtremeHills;
    b.temperature = 0.4;
    b.rainfall = 0.5;
    b.snowy = false;
    b.rainy = true;
    b.top_block = 2;
    b.filler_block = 3;
    b.colors = BiomeColors::new(0x66AA66, 0x449944, 0x3F76E4, 0x78A7FF);
    b.decorator.biome = 41;
    b.decorator.kind = BiomeKind::ExtremeHills;
    b.base_height = Some(0.2);
    b.height_variation = Some(0.2);
    b.stamps = vec![StampScatter { spacing: 64, chance: 1.0, ..StampScatter::new(StampRef { name: "flat".into(), sha: sha.clone() }) }];
    cfg.band_biomes.push(b);
    cfg.layers.placements.push(BiomePlacement { biome: 41, climate: Climate::Any, weight: 1.0 });
    let cfg = Arc::new(cfg);
    s.world.source.as_mut().unwrap().config = cfg.clone();
    register(&mut s, idx, &[gc::CHANNEL]);
    ticks(&mut s, 12);
    let msgs = messages(&gen_payloads(&mut s, idx));
    assert_eq!(msgs.len(), 1);
    // the client has no stamp library of its own
    stamps::forget(&sha);
    assert!(stamps::lookup(&sha).is_none());
    let info = SeedInfo::from_wire(&msgs[0]).expect("a client can read it");
    assert_eq!(*info.config, *cfg);
    assert!(info.missing_stamps().is_empty(), "the stamp came with the message");
    assert_eq!(stamps::raw(&sha).map(|r| r.to_vec()), Some(bytes), "byte for byte");
}
