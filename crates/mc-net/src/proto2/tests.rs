use super::*;
use crate::packets::PlayerUse;
use crate::packets_gen::{BlockUpdate, PlayerHandAction, PlayerSleep, WorldEvent};

/// The bytes a packet writes after its id, and the packet read back from them through the registry.
fn round_trip(p: &dyn Packet) -> (Vec<u8>, Box<dyn Packet>) {
    let mut o = Out::new();
    p.write(&mut o).unwrap();
    if p.id() >= 240 {
        // (the v1 packets keep the original's getSize, which is not always their length)
        assert_eq!(p.size().unwrap() as usize, o.buf.len(), "packet {} size", p.id());
    }
    let mut back = crate::create(p.id()).expect("registered");
    let mut r = In::new(&o.buf);
    back.read(&mut r).unwrap();
    assert_eq!(r.remaining(), 0, "packet {} read all its bytes", p.id());
    (o.buf, back)
}

fn assert_same(p: &dyn Packet) {
    let (bytes, back) = round_trip(p);
    assert_eq!(p.dump(), back.dump(), "packet {}", p.id());
    let mut o = Out::new();
    back.write(&mut o).unwrap();
    assert_eq!(bytes, o.buf, "packet {} writes the same bytes again", p.id());
}

fn encode_bounds_raw(a: i16, b: i16) -> Vec<u8> {
    let mut v = vec![VERSION];
    v.extend_from_slice(&a.to_be_bytes());
    v.extend_from_slice(&b.to_be_bytes());
    v
}

#[test]
fn the_negotiation_payload_round_trips_and_refuses_what_the_rules_refuse() {
    for b in [WorldBounds::TALL, WorldBounds { min_y: 0, max_y: 512 }, WorldBounds { min_y: -64, max_y: 320 }] {
        assert_eq!(decode_bounds(&encode_bounds(b)), Some(b));
    }
    assert_eq!(decode_bounds(&[VERSION + 1, 0, 0, 1, 0]), None, "another version");
    assert_eq!(decode_bounds(&[VERSION, 0, 0, 1]), None, "short");
    assert_eq!(decode_bounds(&[VERSION, 0, 0, 1, 0, 0]), None, "long");
    // 0..255 does not contain the core band; -17..512 is no multiple of 16; -144 is below the deepest bottom
    assert_eq!(decode_bounds(&[VERSION, 0, 0, 0, 255]), None);
    assert_eq!(decode_bounds(&encode_bounds_raw(-17, 512)), None);
    assert_eq!(decode_bounds(&encode_bounds_raw(-144, 512)), None);
    assert!(registers(b"MCRS|Skin\0MCRS|Proto2") && registers(CHANNEL.as_bytes()));
    assert!(!registers(b"MCRS|Proto22") && !registers(b"xMCRS|Proto2") && !registers(&vec![b'a'; MAX_PAYLOAD + 1]));
}

#[test]
fn the_block_packets_carry_a_y_far_outside_a_byte() {
    for y in [-128, -50, -1, 0, 255, 256, 300, 511] {
        assert_same(&BlockChangeV2 { x: -30_000_000, y, z: 29_999_999, block: 4095, metadata: 15 });
        assert_same(&DigV2 { action: 2, x: 5, y, z: -7, face: 1 });
        assert_same(&UseBedV2 { id: 77, action: 0, x: 5, y, z: -7 });
        assert_same(&EffectV2 { event: 2001, x: 5, y, z: -7, data: 4 + (3 << 12), global: true });
    }
    let changes = (0..63u8).map(|i| ColumnChange { x: i % 16, z: (i / 4) % 16, y: i as i16 * 9 - 128, block: 4095 - i as u16, metadata: i % 16 }).collect();
    assert_same(&BlocksChangeV2 { chunk_x: -3, chunk_z: 9, changes });
    assert_same(&BlocksChangeV2 { chunk_x: 0, chunk_z: 0, changes: vec![] });
    // the values come back as sent
    let (_, back) = round_trip(&BlockChangeV2 { x: 1, y: -50, z: 2, block: 98, metadata: 3 });
    assert_eq!(back.dump(), "x=1;y=-50;z=2;block=98;metadata=3;");
}

#[test]
fn the_place_packet_is_the_use_packet_with_a_wide_y() {
    let item = Some(crate::NetItem { id: 1, size: 3, metadata: 0, nbt: None });
    let use_ = PlayerUse { x: 10, y: 300, z: -20, face: 1, itemInHand: item.clone(), faceX: 0.5, faceY: 0.25, faceZ: 0.75 };
    assert_same(&PlaceV2(use_.clone()));
    let (_, back) = round_trip(&PlaceV2(PlayerUse { y: -90, ..use_.clone() }));
    assert!(back.dump().contains("y=-90;"), "{}", back.dump());
    // the exact cursor of an in-process game follows the packet, as for packet 15
    assert_eq!(PlaceV2(use_.clone()).exact_cursor(), use_.exact_cursor());
}

#[test]
fn a_wrong_packet_cannot_be_read_as_too_long() {
    let mut too_many = Out::new();
    too_many.int(0);
    too_many.int(0);
    too_many.short(64);
    assert!(BlocksChangeV2::default().read(&mut In::new(&too_many.buf)).is_err(), "more than 63 changes");
    let mut unload = Out::new();
    unload.int(0);
    unload.int(0);
    unload.byte(25);
    assert!(BandUnload::default().read(&mut In::new(&unload.buf)).is_err(), "more than 24 sections");
    let mut huge = Out::new();
    huge.int(0);
    huge.int(0);
    huge.boolean(true);
    huge.byte(1);
    huge.int(i32::MAX);
    huge.int(10);
    assert!(BandSections::default().read(&mut In::new(&huge.buf)).is_err(), "a raw length over the limit");
    let mut cut = Out::new();
    DigV2::default().write(&mut cut).unwrap();
    cut.buf.pop();
    assert!(DigV2::default().read(&mut In::new(&cut.buf)).is_err());
}

fn some_section(sy: i32, seed: u8, add: bool, sky: bool) -> Section {
    let mut s = Section::new(sy << 4, sky);
    for (i, b) in s.blocks.iter_mut().enumerate() {
        *b = if i % 3 == 0 { 1 + (i as u8).wrapping_add(seed) % 90 } else { 0 };
    }
    for (i, b) in s.data.iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(7).wrapping_add(seed);
    }
    for (i, b) in s.block_light.iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(3).wrapping_add(seed);
    }
    if let Some(sky) = s.sky_light.as_mut() {
        for (i, b) in sky.iter_mut().enumerate() {
            *b = (i as u8).wrapping_add(seed).wrapping_mul(5);
        }
    }
    if add {
        s.add = Some((0..2048).map(|i| (i as u8) ^ seed).collect());
    }
    s.recount_blocks();
    s
}

#[test]
fn band_sections_round_trip_with_light_and_the_add_array() {
    for has_sky in [true, false] {
        let a = some_section(-3, 1, false, has_sky);
        let b = some_section(-8, 2, true, has_sky);
        let c = some_section(16, 3, false, has_sky);
        let d = some_section(31, 4, true, has_sky);
        let p = BandSections::build(-5, 12, &[(-3, &a), (-8, &b), (16, &c), (31, &d)], has_sky);
        assert_eq!(p.count, 4);
        let (bytes, back) = round_trip(&p);
        assert!(bytes.len() < p.raw_len as usize, "the sections are compressed");
        assert_eq!(p.dump(), back.dump());
        let mut again = BandSections::default();
        again.read(&mut In::new(&bytes)).unwrap();
        assert_eq!((again.chunk_x, again.chunk_z, again.has_sky), (-5, 12, has_sky));
        let got = again.sections().unwrap();
        assert_eq!(got.iter().map(|(sy, _)| *sy).collect::<Vec<_>>(), vec![-3, -8, 16, 31]);
        for ((sy, g), want) in got.iter().zip([&a, &b, &c, &d]) {
            assert_eq!(g.offset_y(), sy << 4);
            assert_eq!(g.blocks, want.blocks, "blocks of {sy}");
            assert_eq!(g.data, want.data, "metadata of {sy}");
            assert_eq!(g.block_light, want.block_light, "block light of {sy}");
            assert_eq!(g.sky_light, want.sky_light, "sky light of {sy}");
            assert_eq!(g.add, want.add, "add of {sy}");
            assert_eq!(g.non_air_block_count(), want.non_air_block_count(), "counter of {sy}");
        }
    }
    // an empty packet is legal; a core band index, a repeat and cut-short data are not
    assert!(BandSections::build(0, 0, &[], true).sections().unwrap().is_empty());
    let core = some_section(5, 1, false, true);
    assert!(BandSections::build(0, 0, &[(5, &core)], true).sections().is_err(), "section 5 is the core band's");
    let s = some_section(-1, 1, false, true);
    assert!(BandSections::build(0, 0, &[(-1, &s), (-1, &s)], true).sections().is_err(), "a repeat");
    let mut cut = BandSections::build(0, 0, &[(-1, &s)], true);
    cut.raw_len -= 1;
    assert!(cut.sections().is_err(), "data cut short");
    let mut under = BandSections::build(0, 0, &[(-1, &s)], true);
    under.raw_len += 1;
    assert!(under.sections().is_err(), "less data than said");
}

#[test]
fn band_light_round_trips_and_carries_no_blocks() {
    for has_sky in [true, false] {
        let a = some_section(-3, 1, false, has_sky);
        let b = some_section(17, 2, true, has_sky);
        let p = BandLight::build(7, -2, &[(-3, &a), (17, &b)], has_sky);
        let (bytes, back) = round_trip(&p);
        assert_eq!(p.dump(), back.dump());
        let mut again = BandLight::default();
        again.read(&mut In::new(&bytes)).unwrap();
        let got = again.light().unwrap();
        assert_eq!(got.iter().map(|(sy, _, _)| *sy).collect::<Vec<_>>(), vec![-3, 17]);
        for ((_, block, sky), want) in got.iter().zip([&a, &b]) {
            assert_eq!(block, &want.block_light);
            assert_eq!(sky.as_deref(), want.sky_light.as_deref());
        }
        // the packet is the light only: much shorter than the same sections whole
        assert!(p.raw_len < BandSections::build(7, -2, &[(-3, &a), (17, &b)], has_sky).raw_len);
    }
    let core = some_section(5, 1, false, true);
    assert!(BandLight::build(0, 0, &[(5, &core)], true).light().is_err(), "section 5 is the core band's");
    let s = some_section(-1, 1, false, true);
    assert!(BandLight::build(0, 0, &[(-1, &s), (-1, &s)], true).light().is_err(), "a repeat");
    let mut cut = BandLight::build(0, 0, &[(-1, &s)], true);
    cut.raw_len -= 1;
    assert!(cut.light().is_err(), "data cut short");
    assert!(BandLight::build(0, 0, &[], true).light().unwrap().is_empty());
}

#[test]
fn unload_round_trips() {
    assert_same(&BandUnload { chunk_x: 4, chunk_z: -4, sections: vec![-8, -1, 16, 31] });
    assert_same(&BandUnload::default());
}

#[test]
fn the_v1_packets_keep_their_bytes_and_the_v2_ids_are_registered() {
    // the byte of a v1 packet is the low 8 bits of y as before; v2 changes none of them
    let mut o = Out::new();
    BlockUpdate { x: 1, y: 300, z: 2, block: 7, metadata: 1 }.write(&mut o).unwrap();
    assert_eq!(o.buf, [0, 0, 0, 1, 44, 0, 0, 0, 2, 0, 7, 1], "packet 53: y is a byte");
    let mut o = Out::new();
    PlayerHandAction { x: 1, y: 64, z: 2, face: 3, action: 2 }.write(&mut o).unwrap();
    assert_eq!(o.buf, [2, 0, 0, 0, 1, 64, 0, 0, 0, 2, 3]);
    let mut o = Out::new();
    PlayerSleep { id: 5, x: 1, y: 64, z: 2, action: 0 }.write(&mut o).unwrap();
    assert_eq!(o.buf.len(), 14);
    let mut o = Out::new();
    WorldEvent { event: 2001, data: 1, x: 1, y: 64, z: 2, global: false }.write(&mut o).unwrap();
    assert_eq!(o.buf.len(), 18);
    for id in (240..=247u8).chain([249]) {
        assert_eq!(crate::create(id).expect("registered").id(), id);
    }
    // (248 is the voice chat's `VoiceFrame`, not a proto2 packet)
    assert!(crate::create(239).is_none());
}

/// The packets whose y already has the range (doubles, fixed-point ints, relative bytes) need no v2 version: they carry y 300 and y -50 as they are.
#[test]
fn the_position_packets_already_carry_the_whole_range() {
    use crate::packets::{BlockPos, Explosion};
    use crate::packets_gen::{EntityMovePosition, EntityTeleport, PlayerMovePositionAndAngles};
    for y in [-127.5f64, -50.0, 0.0, 300.25, 511.9] {
        assert_same(&PlayerMovePositionAndAngles { x: 1.5, minY: y, z: -2.5, y: y + 1.62, yaw: 10.0, pitch: -5.0, onGround: true, hasPos: true, hasAngles: true });
        assert_same(&EntityTeleport { id: 4, x: 32, y: (y * 32.0) as i32, z: 64, yaw: 3, pitch: 4 });
        let ex = Explosion {
            x: 5.5,
            y,
            z: 6.5,
            power: 4.0,
            // (the records are absolute rows, written as bytes relative to the explosion's own row: any y works)
            damagedBlocks: Some(vec![BlockPos { x: 2, y: y as i32 - 4, z: 8 }, BlockPos { x: 8, y: y as i32 + 4, z: 4 }]),
            playerVelocityX: 0.0,
            playerVelocityY: 1.0,
            playerVelocityZ: 0.0,
        };
        assert_same(&ex);
    }
    let (_, back) = round_trip(&EntityTeleport { id: 4, x: 0, y: 300 * 32, z: 0, yaw: 0, pitch: 0 });
    assert!(back.dump().contains(&format!("y={};", 300 * 32)), "{}", back.dump());
    assert_same(&EntityMovePosition { id: 4, dx: 1, dy: -128, dz: 127, yaw: 0, pitch: 0, hasAngles: false });
}

#[test]
fn uniform_light_sections_send_the_same_bytes_as_dense_ones() {
    // SECTION-UNIFORM: a section whose nibble arrays are uniform packs to the bytes of the same section with dense arrays, and decodes uniform
    use mc_core::nibbles::Nibbles;
    for has_sky in [true, false] {
        let mut uni = Section::new(-16, has_sky);
        uni.blocks[5] = 3;
        uni.set_block_light(1, 2, 3, 4);
        uni.set_block_light(1, 2, 3, 0); // dense again, all 0
        if has_sky {
            uni.sky_light = Some(Nibbles::Full);
        }
        let mut dense = Section::new(-16, has_sky);
        dense.blocks[5] = 3;
        dense.data = Nibbles::Dense(vec![0; 2048]);
        dense.block_light = Nibbles::Dense(vec![0; 2048]);
        if has_sky {
            dense.sky_light = Some(Nibbles::Dense(vec![0xFF; 2048]));
        }
        assert!(!uni.data.is_dense() && !uni.sky_light.as_ref().is_some_and(|s| s.is_dense()));
        let (a, b) = (BandSections::build(1, 2, &[(-1, &uni)], has_sky), BandSections::build(1, 2, &[(-1, &dense)], has_sky));
        assert_eq!((a.raw_len, &a.compressed), (b.raw_len, &b.compressed));
        let (l, m) = (BandLight::build(1, 2, &[(-1, &uni)], has_sky), BandLight::build(1, 2, &[(-1, &dense)], has_sky));
        assert_eq!((l.raw_len, &l.compressed), (m.raw_len, &m.compressed));
        let got = a.sections().unwrap();
        assert_eq!(got.len(), 1);
        let g = &got[0].1;
        assert!(!g.data.is_dense() && !g.block_light.is_dense(), "decoded uniform arrays hold no heap");
        assert_eq!((&g.data, &g.block_light, &g.sky_light), (&uni.data, &uni.block_light, &uni.sky_light));
    }
}
