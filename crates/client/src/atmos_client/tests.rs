//! ATM-2: the biome atmosphere on the client. Everything here runs on hand-built worlds and packs; the process-wide registry and dust statics
//! are not used (the tests hand their packs to `tick_with`), so other tests that drop a connection (which clears the registry) cannot disturb them.

use super::*;
use mc_content::atmos::def::{Blend, EmitterDef, ProfileDef};
use mc_content::atmos::sim::Cell;
use mc_content::atmos;
use mc_content::{ContentPack, Meta};
use mc_core::chunk::Chunk;

fn colors() -> crate::render_world::Colormaps {
    crate::render_world::Colormaps { grass: vec![0xFF48_B518; 256 * 256], foliage: vec![0xFF48_B518; 256 * 256] }
}

fn lit(_: i32, _: i32, _: i32) -> i32 {
    15 << 20 | 3 << 4
}

/// A client world of 7 x 7 chunks, stone up to y 63, every column of `biome`, with a heightmap of 64.
fn world(biome: u8) -> World {
    let mut blocks = vec![0u8; 16 * 16 * 128];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = 1;
            }
        }
    }
    // chunk (0, 0): water at local (1, 64, 1), leaves at (2, 64, 2), a flower at (3, 64, 3)
    let mut first = blocks.clone();
    first[1 << 11 | 1 << 7 | 64] = 9;
    first[2 << 11 | 2 << 7 | 64] = 18;
    first[3 << 11 | 3 << 7 | 64] = 38;
    let mut w = World::new(true);
    for cx in -3..=3 {
        for cz in -3..=3 {
            let mut c = Chunk::from_blocks(if (cx, cz) == (0, 0) { &first } else { &blocks }, cx, cz, true);
            c.biomes.fill(biome);
            c.height_map.fill(64);
            w.insert_chunk(c);
        }
    }
    w
}

/// A pack with one profile on `biomes`: an alpha emitter with a 4-frame strip of its own and an additive one with a vanilla frame.
fn mixed_pack(biomes: &[&str], replaces_void_dust: bool) -> ContentPack {
    let a = EmitterDef { name: "A".into(), sprite: "tex".into(), frames: 4, rate: 30.0, lifetime: [60, 100], ..EmitterDef::default() };
    let b = EmitterDef { name: "B".into(), blend: Blend::Additive, rate: 30.0, lifetime: [60, 100], emissive: true, ..EmitterDef::default() };
    let profile = ProfileDef { name: "Mix".into(), biomes: biomes.iter().map(|s| s.to_string()).collect(), emitters: vec!["a".into(), "b".into()], replaces_void_dust, ..ProfileDef::default() };
    let strip = strip_png(4, 8, |f| [f as u8 * 60, 100, 200, 255]);
    let extra = atmos::pack_entries("mix", &profile, &[("a", &a), ("b", &b)], &[("tex", &strip)]).unwrap();
    ContentPack::build(&Meta { name: "Atmos Test".into(), author: "t".into(), version: "1".into(), ..Meta::default() }, "test 1", None, extra).unwrap()
}

/// A strip of `frames` square frames of `h` px, each one colour.
fn strip_png(frames: u32, h: u32, color: impl Fn(u32) -> [u8; 4]) -> Vec<u8> {
    let w = frames * h;
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for _y in 0..h {
        for x in 0..w {
            px.extend_from_slice(&color(x / h));
        }
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().unwrap();
    wr.write_image_data(&px).unwrap();
    drop(wr);
    out
}

fn input<'a>(w: &'a World, light: &'a dyn Fn(i32, i32, i32) -> i32) -> TickInput<'a> {
    TickInput { world: w, cam: [8.5, 70.5, 8.5], light, entity_id: 7 }
}

/// The tests that tick read the process-wide band generation (`client_bands::generation`): a parallel test that sets or clears the bands would make
/// a tick rebuild the set and clear the simulation.
fn lock() -> std::sync::MutexGuard<'static, ()> {
    mc_core::client_bands::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

// ------------------------------------------------------------------------------------------------------------------- options

#[test]
fn the_atmosphere_is_off_by_default_and_reads_its_two_keys() {
    let none = |_: &str| None;
    let mut w = Vec::new();
    assert_eq!(resolve(&none, &mut w), AtmosOptions { on: false, particles: ParticleSetting::Auto, fog: FogSetting::Auto, shafts: false });
    assert!(w.is_empty());
    let file = |k: &str| match k {
        "biome_atmosphere" => Some("on".to_string()),
        "atmos_particles" => Some("High".to_string()),
        "atmos_fog" => Some("Simple".to_string()),
        "light_shafts" => Some("on".to_string()),
        _ => None,
    };
    assert_eq!(resolve(&file, &mut w), AtmosOptions { on: true, particles: ParticleSetting::High, fog: FogSetting::Simple, shafts: true });
    // a bad value warns and keeps the default
    let bad = |k: &str| (k == "atmos_particles").then(|| "lots".to_string());
    assert_eq!(resolve(&bad, &mut w).particles, ParticleSetting::Auto);
    assert_eq!(w.len(), 1);
    let bad = |k: &str| (k == "atmos_fog").then(|| "thick".to_string());
    assert_eq!(resolve(&bad, &mut w).fog, FogSetting::Auto);
    assert_eq!(w.len(), 2);
    let bad = |k: &str| (k == "light_shafts").then(|| "bright".to_string());
    assert!(!resolve(&bad, &mut w).shafts);
    assert_eq!(w.len(), 3);
    let e = entries(&AtmosOptions { on: true, particles: ParticleSetting::Low, fog: FogSetting::Off, shafts: true });
    assert_eq!(e.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), KEYS);
    assert_eq!((e[1].1.as_str(), e[2].1.as_str(), e[3].1.as_str()), ("low", "off", "on"));
    assert!(FogSetting::Auto.simple() && FogSetting::Simple.simple() && !FogSetting::Off.simple());
}

#[test]
fn the_quality_follows_the_setting_the_device_and_the_native_pass() {
    // not the native Vulkan pass (OpenGL, `particle_path=emulated`): nothing is drawn whatever the setting says
    for s in [ParticleSetting::Auto, ParticleSetting::High, ParticleSetting::Low] {
        assert_eq!(quality_for(s, "DISCRETE_GPU", false), Quality::Off);
    }
    assert_eq!(quality_for(ParticleSetting::High, "x", true), Quality::High);
    assert_eq!(quality_for(ParticleSetting::Medium, "x", true), Quality::Medium);
    assert_eq!(quality_for(ParticleSetting::Low, "x", true), Quality::Low);
    assert_eq!(quality_for(ParticleSetting::Off, "DISCRETE_GPU", true), Quality::Off);
    // auto: the device type, as ash prints it or in words
    assert_eq!(quality_for(ParticleSetting::Auto, "DISCRETE_GPU", true), Quality::Medium);
    assert_eq!(quality_for(ParticleSetting::Auto, "DiscreteGpu", true), Quality::Medium);
    assert_eq!(quality_for(ParticleSetting::Auto, "INTEGRATED_GPU", true), Quality::Low);
    assert_eq!(quality_for(ParticleSetting::Auto, "CPU", true), Quality::Off);
    assert_eq!(quality_for(ParticleSetting::Auto, "", true), Quality::Off);
    assert_eq!(quality_for(ParticleSetting::Auto, "VIRTUAL_GPU", true), Quality::Off);
}

// ------------------------------------------------------------------------------------------------------------------- the adapter

#[test]
fn the_adapter_reads_cells_biomes_heights_and_light() {
    let mut w = world(2);
    {
        // a band cell of id 77 at (5, 70, 5), and the snowy plains' column byte (12) in chunk (1, 0)
        let c = w.chunk_mut(0, 0).unwrap();
        let mut cells = mc_core::band_cells::BiomeCells::new();
        cells.set(5, 70, 5, 77);
        c.biome3d = Some(Box::new(cells));
        w.chunk_mut(1, 0).unwrap().biomes.fill(12);
    }
    let light = lit;
    let a = ClientAtmosWorld { w: &w, light: &light };
    assert_eq!(a.cell(8, 10, 8), Some(Cell::Solid));
    assert_eq!(a.cell(8, 70, 8), Some(Cell::Air));
    assert_eq!(a.cell(1, 64, 1), Some(Cell::Water));
    assert_eq!(a.cell(2, 64, 2), Some(Cell::Leaves));
    assert_eq!(a.cell(3, 64, 3), Some(Cell::Other));
    // outside the world's rows, and in a chunk that is not loaded
    assert_eq!(a.cell(8, 256, 8), None);
    assert_eq!(a.cell(8, -1, 8), None);
    assert_eq!(a.cell(1000, 70, 1000), None);
    // the band cell before the column; the column elsewhere; an unloaded chunk reads as no biome at all
    assert_eq!(a.biome(5, 70, 5), 77);
    assert_eq!(a.biome(5, 72, 5), 2, "the cell above is the column's");
    assert_eq!(a.biome(9, 70, 9), 2);
    assert_eq!(a.biome(1000, 70, 1000), u32::MAX);
    // the heightmap
    assert_eq!(a.height(8, 8), Some(64));
    assert_eq!(a.height(1000, 8), None);
    // the light of the game's accessor, unpacked
    assert_eq!(a.light(8, 70, 8), (15, 3));
    // snow where the biome is cold (ice plains), rain in the desert
    assert!(a.cold(20, 70, 8));
    assert!(!a.cold(8, 70, 8));
    assert!(!a.cold(1000, 70, 1000));
}

#[test]
fn biome_names_are_found_in_the_worlds_registry_in_the_form_profiles_write_them() {
    let w = world(1);
    let names = biome_names(&w);
    assert_eq!(names["plains"], 1);
    assert_eq!(names["desert"], 2);
    assert_eq!(names["swampland"], 6);
    assert_eq!(names["extreme_hills"], 3);
    // an unregistered id reads as plains: plains keeps its own id (the first wins)
    assert_eq!(names.values().filter(|&&id| id == 1).count(), 1);
}

#[test]
fn the_wind_is_a_pure_slow_drift_and_stronger_in_weather() {
    assert_eq!(wind(12345, Weather::Clear), wind(12345, Weather::Clear));
    for t in (0..100_000).step_by(997) {
        let c = wind(t, Weather::Clear);
        let r = wind(t, Weather::Rain);
        let s = wind(t, Weather::Thunder);
        assert!(c[0].abs() <= 0.0201 && c[1].abs() <= 0.0201);
        assert!((r[0] - 2.0 * c[0]).abs() < 1e-6 && (s[1] - 3.0 * c[1]).abs() < 1e-6);
    }
}

// --------------------------------------------------------------------------------------------------------------------- the atlas

fn set_of(emitters: Vec<(EmitterDef, Option<Vec<u8>>)>) -> AtmosSet {
    let mut set = AtmosSet::default();
    for (i, (def, texture)) in emitters.into_iter().enumerate() {
        set.emitters.push(mc_content::atmos::EmitterEntry { key: format!("t:e{i}"), def, texture });
    }
    set
}

#[test]
fn the_atlas_packs_every_frame_and_vanilla_frames_use_the_sheet() {
    let strip = strip_png(4, 8, |f| [f as u8 * 60, 100, 200, 255]);
    let set = set_of(vec![
        (EmitterDef { sprite: "tex".into(), frames: 4, ..EmitterDef::default() }, Some(strip.clone())),
        (EmitterDef { sprite: "vanilla:17".into(), frames: 2, ..EmitterDef::default() }, None),
        // the same strip again: packed once
        (EmitterDef { sprite: "tex".into(), frames: 4, ..EmitterDef::default() }, Some(strip)),
    ]);
    let atlas = build_atlas(&set);
    assert!(atlas.problems.is_empty(), "{:?}", atlas.problems);
    assert_eq!(atlas.rgba.len(), (ATLAS_SIZE * ATLAS_SIZE * 4) as usize);
    let own = &atlas.sprites[0];
    assert_eq!((own.sheet, own.frames.len()), (Sheet::Content, 4));
    // each frame's texels are the strip's: the frame's top left pixel has its colour
    for (f, uv) in own.frames.iter().enumerate() {
        let (u0, v0) = ((uv[1] * ATLAS_SIZE as f32).round() as usize, (uv[2] * ATLAS_SIZE as f32).round() as usize);
        let at = (v0 * ATLAS_SIZE as usize + u0) * 4;
        assert_eq!(atlas.rgba[at..at + 4], [f as u8 * 60, 100, 200, 255], "frame {f}");
        // the rectangle is 8 x 8 px
        assert!(((uv[0] - uv[1]) * ATLAS_SIZE as f32 - 8.0).abs() < 1e-3 && ((uv[3] - uv[2]) * ATLAS_SIZE as f32 - 8.0).abs() < 1e-3);
    }
    // vanilla:17 = row 1, column 1 of the 16 x 16 sheet, then the next cell
    assert_eq!(atlas.sprites[1].sheet, Sheet::Vanilla);
    let (u, v) = (1.0 / 16.0, 1.0 / 16.0);
    assert_eq!(atlas.sprites[1].frames, vec![[u + CELL, u, v, v + CELL], [2.0 / 16.0 + CELL, 2.0 / 16.0, v, v + CELL]]);
    assert_eq!(atlas.sprites[2].frames, own.frames, "the same strip shares its place");
}

#[test]
fn a_strip_that_does_not_fit_is_left_out_with_a_problem_line() {
    // 17 distinct strips of 16 frames of 32 px: the atlas (512 x 512) holds 256 such frames, 16 strips
    let mut emitters = Vec::new();
    for i in 0..17u32 {
        emitters.push((EmitterDef { sprite: format!("s{i}"), frames: 16, ..EmitterDef::default() }, Some(strip_png(16, 32, |f| [i as u8, f as u8, 9, 255]))));
    }
    let atlas = build_atlas(&set_of(emitters));
    assert!(atlas.sprites[..16].iter().all(|s| s.frames.len() == 16));
    assert!(atlas.sprites[16].frames.is_empty());
    assert_eq!(atlas.problems.len(), 1);
    assert!(atlas.problems[0].contains("does not fit"), "{:?}", atlas.problems);
    // a strip that is not a PNG is a problem too, and draws nothing
    let bad = build_atlas(&set_of(vec![(EmitterDef { sprite: "x".into(), frames: 1, ..EmitterDef::default() }, Some(b"nope".to_vec()))]));
    assert!(bad.sprites[0].frames.is_empty() && bad.problems.len() == 1);
}

// ------------------------------------------------------------------------------------------------------------------ the tick

#[test]
fn a_pack_in_the_cameras_biome_spawns_and_draws_alpha_before_additive() {
    let _g = lock();
    let loaded = load_packs([&mixed_pack(&["desert"], false)]).unwrap();
    let w = world(2);
    let mut at = AtmosClient::default();
    assert!(at.idle() && !at.active());
    let i = input(&w, &lit);
    for _ in 0..80 {
        at.tick_with(Quality::High, false, Some(loaded.clone()), &i);
    }
    assert!(at.active() && !at.idle());
    let s = at.stats();
    assert!(s.alive > 20, "{s:?}");
    assert!(s.alive_cost <= Quality::High.budget().alive);
    let cam = (8.5, 70.5, 8.5);
    let list = at.draw_list(0.5, cam, &w, &colors(), &lit, None);
    assert_eq!(list.len() as u32, s.alive);
    // alpha first, additive last, both kinds there
    let first_additive = list.iter().position(|p| p.additive).expect("additive particles");
    assert!(first_additive > 0 && list[first_additive..].iter().all(|p| p.additive) && list[..first_additive].iter().all(|p| !p.additive));
    for p in &list {
        // relative to the camera, within the sim's reach, a sensible size and a frame of the right sheet
        assert!(p.pos.iter().all(|c| c.abs() < 81.0));
        assert!(p.half > 0.0 && p.half <= 0.5);
        assert_eq!(p.sheet, if p.additive { Sheet::Vanilla } else { Sheet::Content });
        assert_eq!(p.light, if p.additive { 0x00F0_00F0 } else { lit(0, 0, 0) }, "emissive is full bright, the rest takes the cell's light");
    }
    let line = at.f3_text(&at.set.clone().unwrap(), true);
    assert!(line.starts_with("Atmos: ") && line.contains(&format!("/{}", Quality::High.budget().alive)), "{line}");
}

#[test]
fn nothing_spawns_outside_the_profiles_biome_and_nothing_runs_when_off() {
    let _g = lock();
    let loaded = load_packs([&mixed_pack(&["desert"], false)]).unwrap();
    let plains = world(1);
    let mut at = AtmosClient::default();
    for _ in 0..60 {
        at.tick_with(Quality::High, false, Some(loaded.clone()), &input(&plains, &lit));
    }
    assert_eq!(at.stats().alive, 0, "plains has no profile");
    assert!(at.draw_list(0.0, (8.5, 70.5, 8.5), &plains, &colors(), &lit, None).is_empty());
    // the master off / quality Off: the state is dropped, the draw list is empty, a later tick is a no-op
    let desert = world(2);
    for _ in 0..40 {
        at.tick_with(Quality::Medium, false, Some(loaded.clone()), &input(&desert, &lit));
    }
    assert!(at.stats().alive > 0);
    at.tick_with(Quality::Off, false, Some(loaded.clone()), &input(&desert, &lit));
    assert!(at.idle() && !at.active());
    assert!(at.draw_list(0.5, (8.5, 70.5, 8.5), &desert, &colors(), &lit, None).is_empty());
    // no packs at all (a disconnect): idle too
    at.tick_with(Quality::High, false, None, &input(&desert, &lit));
    assert!(at.idle());
}

#[test]
fn a_rebuilt_set_clears_the_simulation_and_the_quality_caps_it() {
    let _g = lock();
    let w = world(2);
    let mut at = AtmosClient::default();
    let first = load_packs([&mixed_pack(&["desert"], false)]).unwrap();
    for _ in 0..60 {
        at.tick_with(Quality::High, false, Some(first.clone()), &input(&w, &lit));
    }
    assert!(at.sim.particles.iter().any(|p| p.age > 10), "particles that have lived a while");
    // a new set (a new join sync): its emitter indices are not the old set's, so nothing of the old simulation may be kept
    let second = load_packs([&mixed_pack(&["desert"], false)]).unwrap();
    assert_ne!(first.generation, second.generation);
    at.tick_with(Quality::High, false, Some(second.clone()), &input(&w, &lit));
    assert!(at.sim.particles.iter().all(|p| p.age <= 1), "only what the first tick after the rebuild spawned");
    // the band list changing (a `MCRS|Biomes` message) rebuilds the set as well
    for _ in 0..30 {
        at.tick_with(Quality::High, false, Some(second.clone()), &input(&w, &lit));
    }
    assert!(at.sim.particles.iter().any(|p| p.age > 10));
    mc_core::client_bands::clear();
    at.tick_with(Quality::High, false, Some(second), &input(&w, &lit));
    assert!(at.sim.particles.iter().all(|p| p.age <= 1));
    // quality Low caps the alive particles at 512 (an additive one counts double)
    let mut low = AtmosClient::default();
    for _ in 0..400 {
        low.tick_with(Quality::Low, false, Some(first.clone()), &input(&w, &lit));
    }
    assert!(low.stats().alive_cost <= Quality::Low.budget().alive, "{:?}", low.stats());
}

#[test]
fn a_teleport_snaps_the_blend_and_drops_the_particles() {
    let _g = lock();
    let loaded = load_packs([&mixed_pack(&["desert"], false)]).unwrap();
    let w = world(2);
    let mut at = AtmosClient::default();
    for _ in 0..60 {
        at.tick_with(Quality::High, false, Some(loaded.clone()), &input(&w, &lit));
    }
    let before = at.stats().alive;
    assert!(before > 0);
    let far = TickInput { world: &w, cam: [8.5 + 40.0, 70.5, 8.5], light: &lit, entity_id: 7 };
    at.tick_with(Quality::High, false, Some(loaded), &far);
    assert!(at.sim.particles.iter().all(|p| p.age <= 1), "a move of more than 32 blocks in a tick clears the simulation");
}

// ----------------------------------------------------------------------------------------------------------- the Deep's dust

#[test]
fn only_the_replacing_profiles_biomes_replace_the_dust() {
    // two profiles: the first (desert) replaces the dust, the second (forest) does not; the later profile wins a shared biome
    let strip = strip_png(1, 8, |_| [1, 2, 3, 255]);
    let e = EmitterDef { name: "E".into(), sprite: "t".into(), frames: 1, ..EmitterDef::default() };
    let mk = |id: &str, biomes: &[&str], dust: bool| {
        let p = ProfileDef { name: id.into(), biomes: biomes.iter().map(|s| s.to_string()).collect(), emitters: vec!["e".into()], replaces_void_dust: dust, ..ProfileDef::default() };
        let extra = atmos::pack_entries(id, &p, &[("e", &e)], &[("t", &strip)]).unwrap();
        ContentPack::build(&Meta { id: id.into(), name: id.into(), author: "t".into(), version: "1".into(), ..Meta::default() }, "t 1", None, extra).unwrap()
    };
    let (a, b, c) = (mk("one", &["desert", "swampland"], true), mk("two", &["forest", "swampland"], false), mk("three", &["taiga"], true));
    let mut set = AtmosSet::from_packs([&a, &b, &c]);
    let names = biome_names(&world(1));
    set.resolve_biomes(|n| names.get(&normalize_biome_name(n)).copied());
    // desert (2) and taiga (5) replace; forest (4) does not; swampland (6) is the later, non-replacing profile's
    assert_eq!(dust_ids(&set), vec![2, 5]);
    let ids = dust_ids(&set);
    let desert = world(2);
    assert!(dust_replaced(&ids, &desert, 8, -20, 8));
    assert!(!dust_replaced(&ids, &world(4), 8, -20, 8), "forest");
    assert!(!dust_replaced(&ids, &world(6), 8, -20, 8), "swampland: a later profile without the flag took the biome");
    assert!(!dust_replaced(&ids, &desert, 1000, -20, 1000), "an unloaded chunk");
    assert!(!dust_replaced(&[], &desert, 8, -20, 8), "no profile asks for it");
    // a set without the flag publishes no biome
    let plain = AtmosSet::from_packs([&mixed_pack(&["desert"], false)]);
    assert!(dust_ids(&plain).is_empty());
    // (the process-wide switch is off unless a running atmosphere published a replacing profile: `replaces_dust_at` answers false at once)
    assert!(!replaces_dust_at(&world(1), 8, -20, 8));
}

// ----------------------------------------------------------------------------------------------------------------- vanilla

/// With the atmosphere running over the same world, the vanilla particles' tick is what it is without it: the layers' contents and the
/// particle manager's own Math.random stream (the atmosphere keeps its own `SplitMix64` and its own `AtmosSim`; nothing is shared).
#[test]
fn the_atmosphere_leaves_the_vanilla_particles_and_their_random_streams_alone() {
    let _g = lock();
    let loaded = load_packs([&mixed_pack(&["desert"], false)]).unwrap();
    let run = |with_atmosphere: bool| {
        let mut w = world(2);
        let mut pm = crate::particles::ParticleManager::new(99);
        pm.settings.particles = 0;
        let mut at = AtmosClient::default();
        for _ in 0..200 {
            // (the player's cell: the 1000 random display cells, below y 0 the void dust)
            crate::particles::client_tick(&mut pm, &mut w, &colors(), (8.5, -10.0, 8.5), None);
            if with_atmosphere {
                at.tick_with(Quality::High, false, Some(loaded.clone()), &TickInput { world: &w, cam: [8.5, -10.0, 8.5], light: &lit, entity_id: 1 });
            }
        }
        (pm.counts(), pm.math.next_double().to_bits())
    };
    let without = run(false);
    let with = run(true);
    assert_eq!(without, with);
    assert!(without.0[0] > 0, "the void dust is there in both runs: {:?}", without.0);
}

// ---------------------------------------------------------------------------------------------------------- ATM-3: the Simple fog

/// A pack with one fog-only profile on `biomes`.
fn fog_pack(biomes: &[&str], fog: atmos::def::FogDef) -> ContentPack {
    let profile = ProfileDef { name: "Haze".into(), biomes: biomes.iter().map(|s| s.to_string()).collect(), fog: Some(fog), ..ProfileDef::default() };
    let extra = atmos::pack_entries("haze", &profile, &[], &[]).unwrap();
    ContentPack::build(&Meta { name: "Fog Test".into(), author: "t".into(), version: "1".into(), ..Meta::default() }, "test 1", None, extra).unwrap()
}

fn haze() -> atmos::def::FogDef {
    atmos::def::FogDef { color: atmos::def::FogColor::Rgb([0.2, 0.6, 0.3]), density: 0.04, start: 10.0, sky_tint: 0.5, fade: 0.0, max_opacity: 1.0, ..atmos::def::FogDef::default() }
}

#[test]
fn fog_without_a_profile_or_with_the_setting_off_asks_for_nothing() {
    let _g = lock();
    let loaded = load_packs([&fog_pack(&["desert"], haze())]).unwrap();
    let (plains, desert) = (world(1), world(2));
    let mut at = AtmosClient::default();
    // fog on, but the camera's biome has no profile: no fog values at all
    for _ in 0..30 {
        at.tick_with(Quality::Off, true, Some(loaded.clone()), &input(&plains, &lit));
    }
    assert!(at.simple_fog(0.5, 70.0, 160.0).is_none());
    // fog off, in the profile's biome: nothing either, and nothing is kept
    let mut off = AtmosClient::default();
    for _ in 0..30 {
        off.tick_with(Quality::Off, false, Some(loaded.clone()), &input(&desert, &lit));
    }
    assert!(off.simple_fog(0.5, 70.0, 160.0).is_none() && off.idle());
    // a fresh client has none
    assert!(AtmosClient::default().simple_fog(0.0, 70.0, 160.0).is_none());
}

#[test]
fn fog_runs_without_particles_and_leaves_the_dust_alone() {
    let _g = lock();
    let loaded = load_packs([&fog_pack(&["desert"], haze())]).unwrap();
    let desert = world(2);
    let mut at = AtmosClient::default();
    at.tick_with(Quality::Off, true, Some(loaded.clone()), &input(&desert, &lit));
    // (the first tick snaps to the biome's weights)
    let s = at.simple_fog(1.0, 70.0, 160.0).expect("fog in the desert");
    assert!(s.far < 160.0 && s.mix > 0.0 && s.sky_tint == 0.5 && s.color == [0.2, 0.6, 0.3], "{s:?}");
    // no particles run: the simulation is off, the draw list is empty, and the dust replacement was not published
    assert!(!at.active());
    assert!(at.draw_list(0.5, (8.5, 70.5, 8.5), &desert, &colors(), &lit, None).is_empty());
    assert_eq!(at.stats().alive, 0);
    assert!(!at.dust_published);
    assert!(at.f3_text(&at.set.clone().unwrap(), false).contains("fog"));
}

#[test]
fn the_fog_eases_in_when_the_camera_enters_the_profiles_biome() {
    let _g = lock();
    let loaded = load_packs([&fog_pack(&["desert"], haze())]).unwrap();
    let (plains, desert) = (world(1), world(2));
    let mut at = AtmosClient::default();
    at.tick_with(Quality::Off, true, Some(loaded.clone()), &input(&plains, &lit));
    assert!(at.simple_fog(1.0, 70.0, 160.0).is_none());
    let mut last_end = 160.0f32;
    let mut ends = Vec::new();
    for _ in 0..24 {
        at.tick_with(Quality::Off, true, Some(loaded.clone()), &input(&desert, &lit));
        let end = at.simple_fog(1.0, 70.0, 160.0).map_or(160.0, |s| s.far);
        assert!(end <= last_end + 1e-3, "the fog end only comes closer: {end} after {last_end}");
        last_end = end;
        ends.push(end);
    }
    // a second to cross (20 ticks), no jump: the first tick moves a twentieth
    assert!(ends[0] > 120.0, "{ends:?}");
    assert!(*ends.last().unwrap() < 90.0, "{ends:?}");
    // between two ticks the value moves smoothly: the half step lies between the ends
    let mid = at.simple_fog(0.5, 70.0, 160.0).map_or(160.0, |s| s.far);
    assert!(mid >= *ends.last().unwrap() - 1e-3 && mid <= 160.0);
    // and leaving again lets it go
    for _ in 0..30 {
        at.tick_with(Quality::Off, true, Some(loaded.clone()), &input(&plains, &lit));
    }
    assert!(at.simple_fog(1.0, 70.0, 160.0).is_none());
}

#[test]
fn the_fog_end_stays_under_the_games_own_whatever_the_height() {
    let _g = lock();
    let loaded = load_packs([&fog_pack(&["desert"], haze())]).unwrap();
    let desert = world(2);
    let mut at = AtmosClient::default();
    at.tick_with(Quality::Off, true, Some(loaded.clone()), &input(&desert, &lit));
    // `far` is the game's fog end after the Deep's void clamp: the profile may only bring it closer
    for far in [5.0f32, 12.0, 48.0, 100.0, 512.0] {
        for y in [-60.0f64, -1.0, 0.0, 30.0, 70.0, 200.0] {
            let s = at.simple_fog(1.0, y, far).unwrap();
            assert!(s.far <= far && s.mix >= 0.0 && s.mix <= 1.0 + 1e-6, "y {y} far {far}: {s:?}");
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------- ATM-4: the Full tier

#[test]
fn the_full_setting_resolves_by_renderer_and_device() {
    assert_eq!(FogSetting::parse("Full"), Some(FogSetting::Full));
    assert_eq!(FogSetting::Full.key(), "full");
    assert!(FogSetting::Full.simple(), "any tier but Off reads the profiles' fog");
    // Off and Simple are what they say, on either renderer
    for vulkan in [false, true] {
        assert_eq!(FogSetting::Off.tier(vulkan, "DISCRETE_GPU"), FogTier::Off);
        assert_eq!(FogSetting::Simple.tier(vulkan, "DISCRETE_GPU"), FogTier::Simple);
    }
    // OpenGL: Full and Auto fall back to Simple
    assert_eq!(FogSetting::Full.tier(false, "DISCRETE_GPU"), FogTier::Simple);
    assert_eq!(FogSetting::Auto.tier(false, "DISCRETE_GPU"), FogTier::Simple);
    // Vulkan: Full is Full (an explicit ask, whatever the device says); Auto is Full on a real GPU, integrated included, Simple on a CPU rasteriser / unknown
    assert_eq!(FogSetting::Full.tier(true, ""), FogTier::Full);
    assert_eq!(FogSetting::Auto.tier(true, "DISCRETE_GPU"), FogTier::Full);
    assert_eq!(FogSetting::Auto.tier(true, "INTEGRATED_GPU"), FogTier::Full);
    assert_eq!(FogSetting::Auto.tier(true, "CPU"), FogTier::Simple);
    assert_eq!(FogSetting::Auto.tier(true, ""), FogTier::Simple);
    // the value is written back as it was read
    assert_eq!(entries(&AtmosOptions { on: true, particles: ParticleSetting::Auto, fog: FogSetting::Full, shafts: false })[2].1, "full");
}

#[test]
fn the_full_tier_hands_the_renderer_the_haze_and_leaves_the_fog_end_to_the_game() {
    let _g = lock();
    let noisy = atmos::def::FogDef { noise: atmos::def::FogNoise { amount: 0.5, scale: 8.0, speed: 2.0, wind: 0.0 }, ..haze() };
    let loaded = load_packs([&fog_pack(&["desert"], noisy)]).unwrap();
    let (plains, desert) = (world(1), world(2));
    let ident: [f32; 16] = std::array::from_fn(|i| if i % 5 == 0 { 1.0 } else { 0.0 });
    let cam = [8.5, 70.0, 8.5];
    // not running (the default): no frame, and `simple_fog` is the Simple tier
    let mut off = AtmosClient::default();
    off.tick_with(Quality::Off, true, Some(loaded.clone()), &input(&desert, &lit));
    assert!(!off.full_active() && off.full_frame(1.0, cam, ident).is_none());
    assert!(off.simple_fog(1.0, 70.0, 160.0).unwrap().far < 160.0, "Simple shortens the fog end");
    // no profile at the camera: no frame, no tint
    let mut at = AtmosClient { full: true, ..Default::default() };
    at.tick_with(Quality::Off, true, Some(loaded.clone()), &input(&plains, &lit));
    assert!(at.full_frame(1.0, cam, ident).is_none() && at.simple_fog(1.0, 70.0, 160.0).is_none());
    // in the desert: the haze goes to the renderer as the profile has it, the fog end is the game's, the colour and the sky take the tint
    let mut at = AtmosClient { full: true, ..Default::default() };
    for _ in 0..10 {
        at.tick_with(Quality::Off, true, Some(loaded.clone()), &input(&desert, &lit));
    }
    let f = at.full_frame(1.0, cam, ident).expect("haze in the desert");
    assert!((f.fog.density - 0.04).abs() < 1e-6 && (f.fog.start - 10.0).abs() < 1e-4 && (f.fog.noise_amount - 0.5).abs() < 1e-5 && (f.fog.noise_scale - 8.0).abs() < 1e-4, "{f:?}");
    assert_eq!((f.cam, f.modelview), (cam, ident));
    let s = at.simple_fog(1.0, 70.0, 160.0).expect("the tint");
    assert_eq!(s.far, 160.0, "the Full tier never moves the game's fog end");
    assert!(s.mix > 0.5 && s.mix <= 1.0 && s.color == [0.2, 0.6, 0.3] && s.sky_tint == 0.5, "{s:?}");
    // the noise drifts 2 blocks a second along +x: a tenth of a block a tick; the frame blends the two ticks
    assert!((f.drift[0] - 1.0).abs() < 1e-9, "10 ticks: {}", f.drift[0]);
    assert!((at.full_frame(0.0, cam, ident).unwrap().drift[0] - 0.9).abs() < 1e-9);
    assert!((at.full_frame(0.5, cam, ident).unwrap().drift[0] - 0.95).abs() < 1e-9);
    assert_eq!(f.drift[1], 0.0);
}

// ---------------------------------------------------------------------------------------------------------------- ATM-6: live re-offers

/// `mixed_pack` with the one profile's biome changed (a changed atmosphere), and the same pack with an entity file added (an unchanged one).
#[test]
fn a_live_re_offer_swaps_the_registry_only_when_the_atmosphere_changed() {
    let desert = mixed_pack(&["desert"], false);
    let forest = mixed_pack(&["forest"], false);
    let mut with_entity = desert.entries.clone();
    with_entity.insert("entities/x.json".into(), b"{}".to_vec());
    let desert_plus = ContentPack::build(&Meta { name: "Atmos Test".into(), author: "t".into(), version: "1".into(), ..Meta::default() }, "test 1", None, with_entity).unwrap();

    let key = |p: &ContentPack| atmos::atmos_key([p]);
    assert!(key(&desert).is_some());
    assert_eq!(key(&desert), key(&mixed_pack(&["desert"], false)), "the same atmosphere, the same key");
    assert_eq!(key(&desert), key(&desert_plus), "an entity file is not an atmosphere change");
    assert_ne!(key(&desert), key(&forest), "another biome is");
    assert_ne!(key(&desert), key(&mixed_pack(&["desert"], true)), "so is the dust flag");
    assert_eq!(key(&ContentPack::build(&Meta { name: "Plain".into(), ..Meta::default() }, "t", None, std::collections::BTreeMap::new()).unwrap()), None, "a pack without an atmosphere has no key");

    // the registry's gate: the first set loads, the same one and the entity-only change are no-ops, another one loads, none clears, none again is a no-op
    let mut last = None;
    assert!(take_new_key(&mut last, key(&desert), false));
    assert!(!take_new_key(&mut last, key(&desert), true));
    assert!(!take_new_key(&mut last, key(&desert_plus), true));
    assert!(take_new_key(&mut last, key(&forest), true));
    assert!(take_new_key(&mut last, None, true));
    assert!(!take_new_key(&mut last, None, false));
    // (a set whose profiles did not load leaves the registry empty: it is tried again rather than trusted)
    assert!(take_new_key(&mut last, key(&desert), false));
    assert!(take_new_key(&mut last, key(&desert), false));
}

/// The running sim is not touched by a no-op and is by a change: `tick_with` on the same `Loaded` keeps the particles, a new generation clears them.
#[test]
fn a_swapped_atmosphere_replaces_the_profiles_in_a_running_world() {
    let _g = lock();
    let w = world(2);
    let mut at = AtmosClient::default();
    let first = load_packs([&mixed_pack(&["desert"], false)]).unwrap();
    for _ in 0..60 {
        at.tick_with(Quality::High, false, Some(first.clone()), &input(&w, &lit));
    }
    assert!(at.stats().alive > 0);
    // the profile moves to a biome the camera is not in: after the swap nothing new spawns, and what was alive is gone (no rejoin, one client)
    let second = load_packs([&mixed_pack(&["forest"], false)]).unwrap();
    assert!(second.generation > first.generation);
    for _ in 0..60 {
        at.tick_with(Quality::High, false, Some(second.clone()), &input(&w, &lit));
    }
    assert_eq!(at.stats().alive, 0, "the old profile is gone, the new one does not cover this biome");
}
