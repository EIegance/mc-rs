//! SECTION-UNIFORM: uniform nibble arrays of a section behave exactly like dense ones (reads, writes, save / load bytes).
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::{Chunk, Section};
use mc_core::nibbles::Nibbles;
use mc_core::world::{ChunkSource, World};

fn model_get(a: &[u8], i: usize) -> i32 {
    let b = a[i >> 1] as i32;
    if i & 1 == 0 { b & 15 } else { b >> 4 & 15 }
}

fn model_set(a: &mut [u8], i: usize, v: i32) {
    let b = a[i >> 1] as i32;
    a[i >> 1] = if i & 1 == 0 { b & 240 | v & 15 } else { b & 15 | (v & 15) << 4 } as u8;
}

#[test]
fn a_new_section_reads_zero_everywhere_with_no_heap() {
    let s = Section::new(32, true);
    for (x, y, z) in [(0, 0, 0), (15, 15, 15), (3, 9, 12)] {
        assert_eq!(s.get_metadata(x, y, z), 0);
        assert_eq!(s.get_block_light(x, y, z), 0);
        assert_eq!(s.get_sky_light(x, y, z), 0);
        assert_eq!(s.get_block(x, y, z), 0);
    }
    assert!(!s.data.is_dense() && !s.block_light.is_dense() && !s.sky_light.as_ref().unwrap().is_dense());
    assert!(!s.carries_light(2));
    let mut full = Section::new(32, true);
    full.sky_light.as_mut().unwrap().fill(0xFF);
    assert!((0..4096).all(|i| full.get_sky_light(i & 15, i >> 8, i >> 4 & 15) == 15));
    assert!(!full.carries_light(20) && full.carries_light(2));
    // a section without sky light
    assert!(Section::new(0, false).sky_light.is_none());
}

#[test]
fn random_writes_match_a_dense_model_through_every_transition() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for round in 0..40 {
        let mut s = Section::new(0, true);
        if round % 2 == 1 {
            s.sky_light.as_mut().unwrap().fill(0xFF);
        }
        let mut sky = vec![if round % 2 == 1 { 0xFF } else { 0u8 }; 2048];
        let (mut blk, mut meta) = (vec![0u8; 2048], vec![0u8; 2048]);
        for _ in 0..300 {
            let r = next();
            let (x, y, z) = ((r & 15) as i32, (r >> 4 & 15) as i32, (r >> 8 & 15) as i32);
            let i = (y << 8 | z << 4 | x) as usize;
            // half of the writes store what is already there (the no-op path of a uniform array)
            let v = if r >> 12 & 1 == 0 { (r >> 16 & 15) as i32 } else { model_get(&sky, i) };
            match r >> 20 & 3 {
                0 => {
                    s.set_sky_light(x, y, z, v);
                    model_set(&mut sky, i, v);
                }
                1 => {
                    s.set_block_light(x, y, z, v);
                    model_set(&mut blk, i, v);
                }
                2 => {
                    s.set_metadata(x, y, z, v & 15);
                    model_set(&mut meta, i, v & 15);
                }
                _ => {
                    // reads of every kind
                    assert_eq!(s.get_sky_light(x, y, z), model_get(&sky, i));
                    assert_eq!(s.get_block_light(x, y, z), model_get(&blk, i));
                    assert_eq!(s.get_metadata(x, y, z), model_get(&meta, i));
                }
            }
        }
        assert_eq!(s.sky_light.as_ref().unwrap(), &sky);
        assert_eq!(s.block_light, blk);
        assert_eq!(s.data, meta);
        let c = s.clone();
        assert_eq!((c.data.is_dense(), c.block_light.is_dense()), (s.data.is_dense(), s.block_light.is_dense()));
        assert_eq!(c.block_light, blk);
    }
}

#[test]
fn writing_the_value_a_uniform_array_holds_does_not_allocate() {
    let mut s = Section::new(0, true);
    s.set_sky_light(1, 2, 3, 0);
    s.set_block_light(1, 2, 3, 0);
    s.set_metadata(1, 2, 3, 0);
    assert!(!s.data.is_dense() && !s.block_light.is_dense() && !s.sky_light.as_ref().unwrap().is_dense());
    s.set_block_light(1, 2, 3, 7);
    assert!(s.block_light.is_dense() && !s.data.is_dense(), "only the written array turns dense");
    assert_eq!(s.get_block_light(1, 2, 3), 7);
    assert_eq!(s.get_block_light(2, 2, 3), 0);
}

fn dense_copy(c: &Chunk) -> Chunk {
    let mut d = c.clone();
    for s in d.sections.iter_mut().flatten() {
        s.data.make_dense();
        s.block_light.make_dense();
        if let Some(sky) = s.sky_light.as_mut() {
            sky.make_dense();
        }
    }
    d
}

#[test]
fn a_generated_area_saves_the_same_bytes_dense_or_uniform_and_loads_back_equal() {
    let mut world = World::new(true);
    world.source = Some(Box::new(ChunkSource::new(4242, WorldGeneratorType::Default, true)));
    world.seed_unpinned(4242);
    for cx in -2..=2 {
        for cz in -2..=2 {
            world.load_chunk(cx, cz);
        }
    }
    let (mut uniform_arrays, mut chunks) = (0, 0);
    for cx in -2..=2 {
        for cz in -2..=2 {
            let c = world.chunk(cx, cz).expect("loaded");
            if !c.terrain_populated {
                continue;
            }
            chunks += 1;
            for s in c.sections.iter().flatten() {
                uniform_arrays += [!s.data.is_dense(), !s.block_light.is_dense(), s.sky_light.as_ref().is_some_and(|k| !k.is_dense())].iter().filter(|&&b| b).count();
            }
            let level = c.write_nbt(100, true, &[]);
            let bytes = mc_core::nbt::write_ref(&mc_jvm::JString::new(), &level).expect("encodes");
            let dense_bytes = mc_core::nbt::write_ref(&mc_jvm::JString::new(), &dense_copy(c).write_nbt(100, true, &[])).expect("encodes");
            assert_eq!(bytes, dense_bytes, "chunk {cx},{cz}: the saved bytes do not depend on the representation");
            let mut ticks = Vec::new();
            let back = Chunk::load_level(level, cx, cz, true, &mut ticks).expect("loads").expect("a chunk");
            for (a, b) in c.sections.iter().zip(back.sections.iter()) {
                match (a, b) {
                    (Some(a), Some(b)) => {
                        assert_eq!(a.blocks, b.blocks);
                        assert_eq!((&a.data, &a.block_light, &a.sky_light), (&b.data, &b.block_light, &b.sky_light));
                        // loaded uniform arrays hold no heap
                        assert_eq!(a.sky_light.as_ref().map(|k| k.is_dense()), b.sky_light.as_ref().map(|k| k.is_dense()));
                    }
                    (None, None) => {}
                    _ => panic!("section presence differs"),
                }
            }
            let again = mc_core::nbt::write_ref(&mc_jvm::JString::new(), &back.write_nbt(100, true, &[])).expect("encodes");
            assert_eq!(bytes, again, "chunk {cx},{cz}: save, load, save");
        }
    }
    assert!(chunks > 0 && uniform_arrays > 0, "the generated area has uniform arrays ({uniform_arrays} in {chunks} chunks)");
    // the shared static slices were never written through (the light engine and the setters densify first)
    assert!(Nibbles::ZERO.iter().all(|&b| b == 0) && Nibbles::FULL.iter().all(|&b| b == 0xFF));
}
