//! The biome atmosphere sections of a content pack (ATM-1): the pack round trip, the limits and errors, the set of a world's packs with biome
//! names resolved, a Deep dust replacement, and every preset running in the simulation within its budget.

use std::collections::BTreeMap;

use mc_content::atmos::blend::{target_weights, BlendState};
use mc_content::atmos::def::{EmitterDef, ProfileDef};
use mc_content::atmos::fog::FogBlender;
use mc_content::atmos::presets;
use mc_content::atmos::sim::{AtmosSim, AtmosWorld, Cell, Env, Quality};
use mc_content::atmos::{self, AtmosSet};
use mc_content::{pack, ContentPack, Meta, PackError, Section};

fn meta(name: &str) -> Meta {
    Meta { name: name.into(), author: "tester".into(), version: "1".into(), ..Meta::default() }
}

fn png(w: u32, h: u32, noise: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().unwrap();
    let mut state = 0x2545_F491u32;
    let data: Vec<u8> = (0..w * h * 4)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            if noise {
                (state >> 8) as u8
            } else {
                200
            }
        })
        .collect();
    wr.write_image_data(&data).unwrap();
    wr.finish().unwrap();
    out
}

fn build(extra: BTreeMap<String, Vec<u8>>) -> Result<ContentPack, PackError> {
    ContentPack::build(&meta("Atmos Test"), "test 1", None, extra)
}

/// A pack with a preset on two biomes, a custom emitter with a texture strip and a profile that uses it.
fn rich() -> ContentPack {
    let mut extra = presets::get("swamp_mist").unwrap().pack_entries(&["swamp".into(), "mypack:bog".into()]).unwrap();
    let glow = EmitterDef { name: "Glow".into(), sprite: "glow".into(), frames: 4, ..EmitterDef::default() };
    let profile = ProfileDef { name: "Glow".into(), biomes: vec!["the_deep".into()], emitters: vec!["glow".into()], replaces_void_dust: true, ..ProfileDef::default() };
    extra.extend(atmos::pack_entries("deep_glow", &profile, &[("glow", &glow)], &[("glow", &png(64, 16, false))]).unwrap());
    build(extra).expect("builds")
}

#[test]
fn pack_round_trip_keeps_every_byte() {
    let p = rich();
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    let bytes = p.to_bytes().unwrap();
    let again = pack::read(&bytes).unwrap();
    assert_eq!(again.to_bytes().unwrap(), bytes);
    assert_eq!(again.entries, p.entries);
    assert_eq!(p.sha256().unwrap(), again.sha256().unwrap());
    let s = p.summary();
    assert_eq!((s.particles, s.atmospheres, s.unknown), (2, 2, 0));
    assert_eq!(s.describe(), "2 particle emitters, 2 atmospheres");
    assert!(p.client_facing(), "a client draws it: a publish marks it pending");
    // the sections
    assert_eq!(pack::classify("particles/x.json").0, Section::Particles);
    assert_eq!(pack::classify("atmosphere/x.json").0, Section::Atmosphere);
    assert_eq!(pack::classify("textures/particle/x.png").0, Section::ParticleTextures);
    assert_eq!(pack::classify("particles/Bad Name.json").0, Section::Unknown);
    // what the pack says, parsed
    let read = atmos::read_pack(&again);
    assert!(read.problems.is_empty(), "{:?}", read.problems);
    assert_eq!((read.emitters.len(), read.profiles.len()), (2, 2));
    assert!(read.emitters.iter().any(|e| e.0 == "glow" && e.2.is_some()));
}

#[test]
fn a_pack_without_atmosphere_is_unchanged() {
    let p = build(BTreeMap::new()).unwrap();
    let s = p.summary();
    assert_eq!((s.particles, s.atmospheres), (0, 0));
    assert_eq!(s.describe(), "empty");
    assert!(!p.client_facing());
    assert!(AtmosSet::from_packs([&p]).is_empty());
}

#[test]
fn entries_over_their_limit_are_refused() {
    let mut extra = BTreeMap::new();
    extra.insert("particles/big.json".to_string(), format!("{{\"name\":\"{}\"}}", "x".repeat(33 << 10)).into_bytes());
    let e = build(extra).unwrap_err();
    assert!(matches!(e, PackError::TooBig(_)), "{e}");
    let mut extra = BTreeMap::new();
    extra.insert("atmosphere/big.json".to_string(), format!("{{\"name\":\"{}\"}}", "x".repeat(65 << 10)).into_bytes());
    assert!(matches!(build(extra).unwrap_err(), PackError::TooBig(_)));
    // 512 x 32 of noise does not compress under 64 KiB
    let mut extra = BTreeMap::new();
    extra.insert("textures/particle/big.png".to_string(), png(512, 32, true));
    assert!(matches!(build(extra).unwrap_err(), PackError::TooBig(_)));
}

#[test]
fn broken_entries_say_which_entry_and_why() {
    let bad = |name: &str, bytes: &[u8]| {
        let mut extra = BTreeMap::new();
        extra.insert(name.to_string(), bytes.to_vec());
        build(extra)
    };
    // not JSON / not an object / not a PNG / a picture that is no strip: the pack is refused
    for (name, bytes, needle) in [
        ("particles/a.json", &b"{"[..], "not valid JSON"),
        ("atmosphere/a.json", &b"[1]"[..], "must be a JSON object"),
        ("textures/particle/a.png", &b"not a png at all, but long enough to have a header, honestly"[..], "not a PNG"),
    ] {
        let e = bad(name, bytes).unwrap_err().to_string();
        assert!(e.starts_with(name) && e.contains(needle), "{e}");
    }
    let e = bad("textures/particle/a.png", &png(64, 64, false)).unwrap_err().to_string();
    assert!(e.contains("square frames of 8 to 32 px"), "{e}");
    let e = bad("textures/particle/a.png", &png(20, 16, false)).unwrap_err().to_string();
    assert!(e.contains("a.png") && e.contains("20x16"), "{e}");
    // a wrong emitter / profile keeps the pack and warns with the entry and the reason
    let mut extra = BTreeMap::new();
    extra.insert("particles/typo.json".to_string(), br#"{"rat": 3}"#.to_vec());
    extra.insert("particles/big_rate.json".to_string(), br#"{"rate": 9000}"#.to_vec());
    extra.insert("particles/no_tex.json".to_string(), br#"{"sprite": "missing"}"#.to_vec());
    extra.insert("particles/fine.json".to_string(), b"{}".to_vec());
    extra.insert("atmosphere/p.json".to_string(), br#"{"biomes": ["swamp"], "emitters": ["typo", "fine"]}"#.to_vec());
    extra.insert("atmosphere/nothing.json".to_string(), br#"{"biomes": ["swamp"]}"#.to_vec());
    extra.insert("atmosphere/only_bad.json".to_string(), br#"{"biomes": ["swamp"], "emitters": ["typo"]}"#.to_vec());
    let p = build(extra).unwrap();
    let w = p.warnings.join("\n");
    assert!(w.contains("particles/typo.json: not an emitter file: unknown field `rat`"), "{w}");
    assert!(w.contains("particles/big_rate.json") && w.contains("rate must be 0 to 400"), "{w}");
    assert!(w.contains("particles/no_tex.json: there is no textures/particle/missing.png"), "{w}");
    assert!(w.contains("atmosphere/p.json: the emitter \"typo\" is not in the pack"), "{w}");
    assert!(w.contains("atmosphere/nothing.json") && w.contains("does nothing"), "{w}");
    assert!(w.contains("atmosphere/only_bad.json: left out"), "{w}");
    // what is good is still used: p (with fine only)
    let set = AtmosSet::from_packs([&p]);
    assert_eq!(set.profiles.len(), 1);
    assert_eq!(set.profiles[0].key, format!("{}:p", p.manifest.id));
    assert_eq!(set.profiles[0].emitters.len(), 1);
}

#[test]
fn a_strip_must_match_the_frame_count() {
    let mut extra = BTreeMap::new();
    extra.insert("textures/particle/s.png".to_string(), png(64, 16, false));
    extra.insert("particles/three.json".to_string(), br#"{"sprite": "s", "frames": 3}"#.to_vec());
    extra.insert("particles/four.json".to_string(), br#"{"sprite": "s", "frames": 4}"#.to_vec());
    let p = build(extra).unwrap();
    let w = p.warnings.join("\n");
    assert!(w.contains("particles/three.json") && w.contains("need a width of 48"), "{w}");
    assert_eq!(atmos::read_pack(&p).emitters.len(), 1);
}

/// Resolve names the way the client will: vanilla names, band biomes, `pack:name` custom biomes.
fn registry(name: &str) -> Option<u32> {
    match atmos::def::normalize_biome_name(name).as_str() {
        "swamp" | "swampland" => Some(6),
        "the_deep" => Some(200),
        "mypack:bog" => Some(130),
        _ => None,
    }
}

#[test]
fn set_resolves_names_and_unknown_ones_warn() {
    let mut set = AtmosSet::from_packs([&rich()]);
    set.resolve_biomes(registry);
    assert_eq!(set.profiles.len(), 2);
    let mist = set.profile_for_biome(6).expect("swamp");
    assert_eq!(set.profile_for_biome(130), Some(mist), "a custom biome by pack:name");
    assert!(set.profile_for_biome(1).is_none(), "plains has none: no built-in atmosphere");
    // vertical (band) biomes attach by name too
    let deep = set.profile_for_biome(200).expect("the deep");
    assert_ne!(deep, mist);
    assert!(set.replaces_void_dust(200) && !set.replaces_void_dust(6) && !set.replaces_void_dust(1));
    assert!(set.problems.is_empty(), "{:?}", set.problems);
    // an unknown name is a warning, not an error
    let mut extra = BTreeMap::new();
    extra.insert("particles/a.json".to_string(), b"{}".to_vec());
    extra.insert("atmosphere/a.json".to_string(), br#"{"biomes": ["swamp", "atlantis"], "emitters": ["a"]}"#.to_vec());
    let p = build(extra).unwrap();
    let mut set = AtmosSet::from_packs([&p]);
    set.resolve_biomes(registry);
    assert_eq!(set.profile_for_biome(6), Some(0));
    assert!(set.problems.iter().any(|m| m.contains("\"atlantis\" is not in this world")), "{:?}", set.problems);
}

#[test]
fn a_later_pack_wins_a_shared_biome() {
    let mk = |name: &str, emitter: &str| {
        let mut extra = BTreeMap::new();
        extra.insert(format!("particles/{emitter}.json"), b"{}".to_vec());
        extra.insert("atmosphere/mood.json".to_string(), format!("{{\"biomes\": [\"swamp\"], \"emitters\": [\"{emitter}\"]}}").into_bytes());
        ContentPack::build(&Meta { id: name.into(), name: name.into(), ..Meta::default() }, "t", None, extra).unwrap()
    };
    let (a, b) = (mk("first", "dust"), mk("second", "rain"));
    let mut set = AtmosSet::from_packs([&a, &b]);
    set.resolve_biomes(registry);
    assert_eq!(set.profile_for_biome(6), Some(1));
    assert_eq!(set.profiles[1].key, "second:mood");
    assert!(set.problems.iter().any(|m| m.contains("first:mood and second:mood")), "{:?}", set.problems);
}

/// A flat world: ground at y 63, biome 6 for x < 0 and biome 1 from x 0.
struct Flat;

impl AtmosWorld for Flat {
    fn cell(&self, _x: i32, y: i32, _z: i32) -> Option<Cell> {
        Some(if y < 64 { Cell::Solid } else if y == 80 { Cell::Leaves } else { Cell::Air })
    }
    fn biome(&self, x: i32, _y: i32, _z: i32) -> u32 {
        if x < 0 {
            6
        } else {
            1
        }
    }
    fn light(&self, _x: i32, _y: i32, _z: i32) -> (u8, u8) {
        (15, 0)
    }
    fn height(&self, _x: i32, _z: i32) -> Option<i32> {
        Some(64)
    }
    fn cold(&self, _x: i32, _y: i32, _z: i32) -> bool {
        true
    }
}

#[test]
fn every_preset_runs_within_the_budget_and_deterministically() {
    for preset in presets::all() {
        let mut extra = preset.pack_entries(&["swamp".into(), "plains".into()]).unwrap();
        extra.insert("filler.json".into(), b"{}".to_vec());
        let p = build(extra).unwrap();
        assert!(p.warnings.iter().all(|w| w.contains("filler")), "{}: {:?}", preset.id, p.warnings);
        let mut set = AtmosSet::from_packs([&p]);
        set.resolve_biomes(|n| match n {
            "swamp" => Some(6),
            "plains" => Some(1),
            _ => None,
        });
        assert!(set.problems.is_empty(), "{:?}", set.problems);
        let env = Env { time: 18000, weather: mc_content::atmos::def::Weather::Rain, cold: true, wind: [0.01, 0.0], ..Env::default() };
        let run = |seed: u64| {
            let mut sim = AtmosSim::new(seed, Quality::Medium);
            let mut blend = BlendState::default();
            let mut fog = FogBlender::default();
            let mut last_fog = None;
            for tick in 0..300 {
                let t = target_weights(&set, &Flat, [0.0, 70.0, 0.0]);
                if tick == 0 {
                    blend.snap(&t);
                } else {
                    blend.step(&t);
                }
                sim.tick(&set, blend.weights(), &env, &Flat, [0.0, 70.0, 0.0]);
                assert!(sim.particles.len() <= 1024 && sim.stats.spawned_last <= 32, "{}", preset.id);
                last_fog = fog.update(&set, blend.weights(), &env, 0.05);
            }
            (sim.particles.clone(), last_fog)
        };
        let (a, fa) = run(7);
        let (b, fb) = run(7);
        assert_eq!(a, b, "{}", preset.id);
        assert_eq!(fa, fb);
        assert!(!a.is_empty(), "{}: nothing spawned over 15 s of night rain", preset.id);
        assert_eq!(fa.is_some(), preset.profile.fog.is_some(), "{}", preset.id);
    }
}
