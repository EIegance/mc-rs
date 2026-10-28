use super::*;
use serde_json::Map;
use crate::presets::preset;
use crate::types::{BandBiome, BiomePlacement, Climate, RareVariant, SubBiomeRule};

fn meta() -> PackMeta {
    PackMeta { name: "Tall peaks".into(), author: "Alex".into(), description: "Frozen peaks and deep caverns.\nNeeds a tall world.".into() }
}

fn tall() -> WorldgenConfig {
    preset("tall-mountains").unwrap()
}

fn png_header(w: u32, h: u32) -> Vec<u8> {
    let mut v = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
    v.extend_from_slice(b"IHDR");
    v.extend_from_slice(&w.to_be_bytes());
    v.extend_from_slice(&h.to_be_bytes());
    v.extend_from_slice(&[8, 6, 0, 0, 0]);
    v.extend_from_slice(&[0; 16]);
    v
}

/// A zip made by hand (the writer of the pack module only makes good ones).
fn raw_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        zip.start_file(*name, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The entries of a good pack, to be changed by a test.
fn parts(cfg: &WorldgenConfig) -> Vec<(String, Vec<u8>)> {
    let bytes = write_pack(cfg, &meta(), "test 1", None).unwrap();
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            (f.name().unwrap().to_string(), data)
        })
        .collect()
}

fn rebuild(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let refs: Vec<(&str, &[u8])> = entries.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    raw_zip(&refs)
}

fn replace(entries: &mut [(String, Vec<u8>)], name: &str, data: Vec<u8>) {
    entries.iter_mut().find(|(n, _)| n == name).unwrap().1 = data;
}

#[test]
fn a_pack_round_trips_to_the_same_config_and_hash() {
    let cfg = tall();
    let png = png_header(64, 48);
    let bytes = write_pack(&cfg, &meta(), "World Studio 0.6.0", Some(&png)).unwrap();
    let pack = read_pack(&bytes).unwrap();
    assert_eq!(pack.config, cfg);
    assert_eq!(pack.config.content_hash(), cfg.content_hash());
    assert_eq!(pack.manifest.config_hash, cfg.content_hash_full());
    assert_eq!(pack.manifest.name, "Tall peaks");
    assert_eq!(pack.manifest.author, "Alex");
    assert!(pack.manifest.description.contains('\n'));
    assert_eq!((pack.manifest.pack_format, pack.manifest.config_format, pack.manifest.engine), (PACK_FORMAT, FORMAT_VERSION, ENGINE_VERSION));
    assert_eq!(pack.manifest.created_by, "World Studio 0.6.0");
    assert_eq!(pack.preview.as_deref(), Some(png.as_slice()));
    assert_eq!(pack.biomes.iter().map(|b| (b.name.as_str(), b.id)).collect::<Vec<_>>(), [("deep_caverns", 40), ("frozen_peaks", 41)]);
    assert!(pack.warnings.is_empty(), "{:?}", pack.warnings);
    assert!(!pack.migrated);
    // into a world with no custom biomes the ids stay and the hash is the same
    let plan = plan_import(&pack, &BiomeRegistry::vanilla()).unwrap();
    assert_eq!(plan.config.content_hash(), cfg.content_hash());
    assert!(plan.biomes.iter().all(|b| !b.remapped() && !b.existing));
}

#[test]
fn a_pack_without_custom_biomes_round_trips() {
    for id in ["vanilla", "more-mountains", "wild-caves"] {
        let cfg = preset(id).unwrap();
        let pack = read_pack(&write_pack(&cfg, &PackMeta { name: id.into(), ..PackMeta::default() }, "", None).unwrap()).unwrap();
        assert_eq!(pack.config.content_hash(), cfg.content_hash(), "{id}");
        assert!(pack.biomes.is_empty() && pack.preview.is_none());
        assert_eq!(pack.manifest.author, "");
    }
}

#[test]
fn the_zip_bytes_are_deterministic_and_sorted() {
    let cfg = tall();
    let png = png_header(8, 8);
    let a = write_pack(&cfg, &meta(), "x", Some(&png)).unwrap();
    let b = write_pack(&cfg.clone(), &meta(), "x", Some(&png)).unwrap();
    assert_eq!(a, b);
    let mut z = zip::ZipArchive::new(Cursor::new(a)).unwrap();
    let names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().to_string()).collect();
    assert_eq!(names, ["biomes.json", "config.json", "manifest.json", "preview.png"]);
    for i in 0..z.len() {
        let f = z.by_index(i).unwrap();
        let t = f.last_modified().unwrap();
        assert_eq!((t.year(), t.month(), t.day(), t.hour(), t.minute(), t.second()), (1980, 1, 1, 0, 0, 0), "{:?}", f.name());
    }
    // another config or another text gives other bytes
    let mut m = meta();
    m.author = "Sam".into();
    assert_ne!(write_pack(&cfg, &m, "x", Some(&png)).unwrap(), b);
    assert_ne!(write_pack(&preset("vanilla").unwrap(), &meta(), "x", Some(&png)).unwrap(), b);
}

#[test]
fn a_config_with_problems_is_not_exported() {
    let mut cfg = tall();
    cfg.gen.terrain.sea_level = 9999;
    let e = write_pack(&cfg, &meta(), "x", None).unwrap_err();
    assert!(matches!(e, PackError::Config(ConfigError::Invalid(_))), "{e}");
    for bad in [PackMeta { name: " ".into(), ..meta() }, PackMeta { author: "a\u{7}b".into(), ..meta() }, PackMeta { name: "x".repeat(65), ..meta() }] {
        assert!(matches!(write_pack(&tall(), &bad, "x", None), Err(PackError::Manifest(_))));
    }
    assert!(matches!(write_pack(&tall(), &meta(), "x", Some(b"not a png at all, but long enough to pass a length check")), Err(PackError::Preview(_))));
    assert!(matches!(write_pack(&tall(), &meta(), "x", Some(&png_header(5000, 5))), Err(PackError::Preview(_))));
}

#[test]
fn an_older_config_format_is_upgraded_on_import() {
    // a fake format 0 where the sea level lived in a top-level "sea" key
    fn step(map: &mut Map<String, Value>) -> Result<(), String> {
        let sea = map.remove("sea").ok_or("no sea")?;
        map.get_mut("terrain").and_then(Value::as_object_mut).ok_or("no terrain")?.insert("sea_level".into(), sea);
        Ok(())
    }
    let cfg = preset("vanilla").unwrap();
    let mut entries = parts(&cfg);
    let mut v = cfg.to_value();
    v.as_object_mut().unwrap().get_mut("terrain").unwrap().as_object_mut().unwrap().remove("sea_level");
    v.as_object_mut().unwrap().insert("sea".into(), Value::from(70));
    v.as_object_mut().unwrap().insert("format".into(), Value::from(0));
    replace(&mut entries, CONFIG, canonical::pretty(&v).into_bytes());
    let mut m: Value = serde_json::from_slice(&entries.iter().find(|(n, _)| n == MANIFEST).unwrap().1).unwrap();
    m["config_format"] = Value::from(0);
    replace(&mut entries, MANIFEST, canonical::pretty(&m).into_bytes());
    let bytes = rebuild(&entries);

    let pack = read_pack_with(&bytes, 0, &[step]).unwrap();
    assert!(pack.migrated);
    assert_eq!(pack.config.gen.terrain.sea_level, 70);
    assert!(pack.warnings.iter().any(|w| w.contains("format 0") && w.contains("upgraded")), "{:?}", pack.warnings);
    assert!(!pack.warnings.iter().any(|w| w.contains("hash")), "an old pack's hash is not comparable: {:?}", pack.warnings);
    // the upgraded config then goes through the usual plan
    let plan = plan_import(&pack, &BiomeRegistry::vanilla()).unwrap();
    assert_eq!(plan.config.gen.terrain.sea_level, 70);
    // the real table has no step from format 0: a clear error
    let e = read_pack(&bytes).unwrap_err();
    assert!(e.to_string().contains("too old"), "{e}");
    // a failing step is reported
    fn bad(_: &mut Map<String, Value>) -> Result<(), String> {
        Err("boom".into())
    }
    assert!(read_pack_with(&bytes, 0, &[bad]).unwrap_err().to_string().contains("boom"));
}

#[test]
fn newer_formats_and_a_wrong_manifest_are_clear_errors() {
    let cfg = tall();
    let good = parts(&cfg);
    let edit = |f: &dyn Fn(&mut Value)| {
        let mut e = good.clone();
        let mut m: Value = serde_json::from_slice(&e.iter().find(|(n, _)| n == MANIFEST).unwrap().1).unwrap();
        f(&mut m);
        replace(&mut e, MANIFEST, canonical::pretty(&m).into_bytes());
        read_pack(&rebuild(&e)).unwrap_err()
    };
    assert!(matches!(edit(&|m| m["pack_format"] = 2.into()), PackError::Format(m) if m.contains("newer")));
    assert!(matches!(edit(&|m| m["engine"] = 99.into()), PackError::Format(m) if m.contains("engine")));
    assert!(matches!(edit(&|m| m["config_format"] = 7.into()), PackError::Manifest(m) if m.contains("config_format")));
    assert!(matches!(edit(&|m| drop(m.as_object_mut().unwrap().remove("name"))), PackError::Manifest(m) if m.contains("name")));
    assert!(matches!(edit(&|m| m["config_hash"] = "abc".into()), PackError::Manifest(m) if m.contains("hash")));
    assert!(matches!(edit(&|m| m["author"] = 5.into()), PackError::Manifest(_)));
    assert!(matches!(edit(&|m| m["name"] = "a\u{1b}b".into()), PackError::Manifest(_)));
    // a config from a newer game
    let mut e = good.clone();
    let mut c: Value = serde_json::from_slice(&e.iter().find(|(n, _)| n == CONFIG).unwrap().1).unwrap();
    c["format"] = 9.into();
    replace(&mut e, CONFIG, canonical::pretty(&c).into_bytes());
    let mut m: Value = serde_json::from_slice(&e.iter().find(|(n, _)| n == MANIFEST).unwrap().1).unwrap();
    m["config_format"] = 9.into();
    replace(&mut e, MANIFEST, canonical::pretty(&m).into_bytes());
    let err = read_pack(&rebuild(&e)).unwrap_err();
    assert!(err.to_string().contains("newer version"), "{err}");
}

#[test]
fn a_config_with_out_of_range_numbers_is_refused_with_the_path() {
    let mut e = parts(&tall());
    let mut c: Value = serde_json::from_slice(&e.iter().find(|(n, _)| n == CONFIG).unwrap().1).unwrap();
    c["terrain"]["sea_level"] = 9999.into();
    replace(&mut e, CONFIG, canonical::pretty(&c).into_bytes());
    let err = read_pack(&rebuild(&e)).unwrap_err();
    let PackError::Config(ConfigError::Invalid(issues)) = &err else { panic!("{err}") };
    assert!(issues.iter().any(|i| i.path == "terrain.sea_level"), "{err}");
    assert!(err.to_string().contains("terrain.sea_level"));
    // an unknown key, and not JSON at all
    let mut c: Value = serde_json::from_slice(&parts(&tall()).iter().find(|(n, _)| n == CONFIG).unwrap().1).unwrap();
    c["terain"] = 1.into();
    let mut e = parts(&tall());
    replace(&mut e, CONFIG, canonical::pretty(&c).into_bytes());
    assert!(matches!(read_pack(&rebuild(&e)).unwrap_err(), PackError::Config(ConfigError::Structure(_))));
    replace(&mut e, CONFIG, b"{ nope".to_vec());
    assert!(matches!(read_pack(&rebuild(&e)).unwrap_err(), PackError::Config(ConfigError::Json(_))));
}

#[test]
fn a_changed_config_warns_and_biomes_json_must_agree() {
    let mut e = parts(&tall());
    let mut c: Value = serde_json::from_slice(&e.iter().find(|(n, _)| n == CONFIG).unwrap().1).unwrap();
    c["terrain"]["sea_level"] = 64.into();
    replace(&mut e, CONFIG, canonical::pretty(&c).into_bytes());
    let pack = read_pack(&rebuild(&e)).unwrap();
    assert_eq!(pack.config.gen.terrain.sea_level, 64);
    assert!(pack.warnings.iter().any(|w| w.contains("changed after")), "{:?}", pack.warnings);

    let mut e = parts(&tall());
    replace(&mut e, BIOMES, br#"{"format":1,"biomes":[{"name":"deep_caverns","id":40,"title":"Deep Caverns"}]}"#.to_vec());
    let err = read_pack(&rebuild(&e)).unwrap_err();
    assert!(matches!(&err, PackError::Biomes(m) if m.contains("frozen_peaks")), "{err}");
    replace(&mut e, BIOMES, br#"{"format":2,"biomes":[]}"#.to_vec());
    assert!(matches!(read_pack(&rebuild(&e)).unwrap_err(), PackError::Format(_)));
    replace(&mut e, BIOMES, b"[]".to_vec());
    assert!(matches!(read_pack(&rebuild(&e)).unwrap_err(), PackError::Biomes(_)));
}

#[test]
fn a_custom_biome_named_like_a_vanilla_one_is_refused() {
    let mut cfg = tall();
    cfg.gen.band_biomes[1].name = "plains".into();
    cfg.gen.bands[1].biome = "plains".into();
    let bytes = write_pack(&cfg, &meta(), "x", None).unwrap();
    assert!(matches!(read_pack(&bytes).unwrap_err(), PackError::Biomes(m) if m.contains("vanilla")));
}

#[test]
fn zip_slip_names_refuse_the_whole_pack() {
    for bad in ["../evil.json", "a/../../evil", "/etc/passwd", "C:evil.json", "a\\b.json", "x/./y", "dir//file", "nul\0name"] {
        let mut e = parts(&tall());
        e.push((bad.to_string(), b"x".to_vec()));
        let err = read_pack(&rebuild(&e)).unwrap_err();
        assert!(matches!(err, PackError::UnsafePath(_)), "{bad:?}: {err}");
    }
    assert!(safe_entry_name("config.json") && safe_entry_name("img/map.png") && safe_entry_name("dir/"));
    assert!(!safe_entry_name("") && !safe_entry_name("/") && !safe_entry_name("..") && !safe_entry_name("a/.."));
    // a known name in a folder is just an unknown file
    let mut e = parts(&tall());
    e.push(("sub/config.json".into(), b"{}".to_vec()));
    assert!(read_pack(&rebuild(&e)).is_ok());
}

#[test]
fn oversized_packs_entries_and_counts_are_refused() {
    // the pack file
    let huge = vec![0u8; MAX_PACK_BYTES as usize + 1];
    assert!(matches!(read_pack(&huge), Err(PackError::TooBig(_))));
    // an entry that inflates past its limit (a tiny file in the zip, 9 MB out)
    let mut e = parts(&tall());
    replace(&mut e, CONFIG, vec![b' '; 9 << 20]);
    let bytes = rebuild(&e);
    assert!(bytes.len() < 100_000, "the zip bomb is small: {}", bytes.len());
    let err = read_pack(&bytes).unwrap_err();
    assert!(matches!(&err, PackError::TooBig(m) if m.contains(CONFIG)), "{err}");
    // an oversized unknown file is ignored (never read)
    let mut e = parts(&tall());
    e.push(("big.bin".into(), vec![0u8; 20 << 20]));
    let pack = read_pack(&rebuild(&e)).unwrap();
    assert!(pack.warnings.iter().any(|w| w.contains("big.bin")));
    // the preview
    let mut e = parts(&tall());
    e.push((PREVIEW.into(), vec![0u8; 5 << 20]));
    assert!(matches!(read_pack(&rebuild(&e)), Err(PackError::TooBig(_))));
    // too many entries
    let mut e = parts(&tall());
    for i in 0..MAX_ENTRIES {
        e.push((format!("extra{i}.txt"), b"x".to_vec()));
    }
    assert!(matches!(read_pack(&rebuild(&e)), Err(PackError::TooBig(m)) if m.contains("entries")));
}

#[test]
fn unknown_files_are_ignored_with_a_warning_and_missing_ones_are_named() {
    let mut e = parts(&tall());
    e.push(("readme.txt".into(), b"hello".to_vec()));
    e.push(("scripts/run.sh".into(), b"rm -rf".to_vec()));
    let pack = read_pack(&rebuild(&e)).unwrap();
    assert_eq!(pack.warnings.len(), 2, "{:?}", pack.warnings);
    assert!(pack.warnings.iter().all(|w| w.starts_with("ignored the file")));
    for missing in [MANIFEST, CONFIG, BIOMES] {
        let e: Vec<_> = parts(&tall()).into_iter().filter(|(n, _)| n != missing).collect();
        assert!(matches!(read_pack(&rebuild(&e)), Err(PackError::Missing(m)) if m == missing), "{missing}");
    }
    assert!(matches!(read_pack(b"this is not a zip"), Err(PackError::Zip(_))));
    assert!(matches!(read_pack(b""), Err(PackError::Zip(_))));
    let mut e = parts(&tall());
    e.push((PREVIEW.into(), b"GIF89a not a png, and long enough for the header check".to_vec()));
    assert!(matches!(read_pack(&rebuild(&e)), Err(PackError::Preview(_))));
}

fn registry(entries: &[(&str, u8)]) -> BiomeRegistry {
    let mut r = BiomeRegistry::vanilla();
    for (n, id) in entries {
        r.ensure(n, *id).unwrap();
    }
    r
}

#[test]
fn ids_that_clash_are_remapped_by_name() {
    let pack = read_pack(&write_pack(&tall(), &meta(), "x", None).unwrap()).unwrap();
    // the world has frozen_peaks at 40 (the pack says 41) and another biome at 41
    let world = registry(&[("frozen_peaks", 40), ("something", 41)]);
    let plan = plan_import(&pack, &world).unwrap();
    let by = |n: &str| plan.biomes.iter().find(|b| b.name == n).unwrap().clone();
    let fp = by("frozen_peaks");
    assert_eq!((fp.pack_id, fp.id, fp.existing, fp.remapped()), (41, 40, true, true));
    // deep_caverns' own id 40 is taken, 41 too: the lowest free id is 42
    let dc = by("deep_caverns");
    assert_eq!((dc.pack_id, dc.id, dc.existing, dc.remapped()), (40, 42, false, true));
    assert_eq!(plan.new_biomes().count(), 1);
    assert_eq!(plan.remapped_biomes().count(), 2);
    // the config follows
    let g = &plan.config.gen;
    assert_eq!(g.band_biome_named("frozen_peaks").unwrap().id, 40);
    assert_eq!(g.band_biome_named("frozen_peaks").unwrap().decorator.biome, 40);
    assert_eq!(g.band_biome_named("deep_caverns").unwrap().id, 42);
    assert_eq!(g.band_biome_named("deep_caverns").unwrap().decorator.biome, 42);
    assert!(plan.config.validate().is_empty());
    // the pack itself is untouched
    assert_eq!(pack.config.gen.band_biome_named("frozen_peaks").unwrap().id, 41);
    // and the world's registry accepts the result
    let mut check = world.clone();
    for b in &g.band_biomes {
        check.ensure(&b.name, b.id as u8).unwrap();
    }
}

#[test]
fn free_ids_are_kept_and_a_swap_works() {
    let pack = read_pack(&write_pack(&tall(), &meta(), "x", None).unwrap()).unwrap();
    // both names exist with the ids swapped
    let plan = plan_import(&pack, &registry(&[("frozen_peaks", 40), ("deep_caverns", 41)])).unwrap();
    assert_eq!(plan.config.gen.band_biome_named("deep_caverns").unwrap().id, 41);
    assert_eq!(plan.config.gen.band_biome_named("frozen_peaks").unwrap().id, 40);
    assert_eq!(plan.new_biomes().count(), 0);
    // the world uses 40 only: deep_caverns (pack 40) moves up, frozen_peaks keeps 41
    let plan = plan_import(&pack, &registry(&[("other", 40)])).unwrap();
    let ids: Vec<_> = plan.biomes.iter().map(|b| (b.name.as_str(), b.id)).collect();
    assert_eq!(ids, [("deep_caverns", 42), ("frozen_peaks", 41)]);
    // a world that has all of the pack's biomes already with the same ids: nothing is remapped, the hash is the pack's
    let plan = plan_import(&pack, &registry(&[("deep_caverns", 40), ("frozen_peaks", 41)])).unwrap();
    assert_eq!(plan.remapped_biomes().count(), 0);
    assert_eq!(plan.config.content_hash(), pack.config.content_hash());
    assert!(plan.biomes.iter().all(|b| b.existing));
}

#[test]
fn a_full_registry_is_an_error_not_a_panic() {
    let pack = read_pack(&write_pack(&tall(), &meta(), "x", None).unwrap()).unwrap();
    let mut r = BiomeRegistry::vanilla();
    for i in 0..(LAST_CUSTOM_BIOME - FIRST_CUSTOM_BIOME + 1) {
        r.register(&format!("filler{i}")).unwrap();
    }
    let e = plan_import(&pack, &r).unwrap_err();
    assert!(matches!(&e, PackError::Biomes(m) if m.contains("no free")), "{e}");
    // one free id: the first biome fits, the second does not
    let mut r2 = BiomeRegistry::vanilla();
    for i in 0..(LAST_CUSTOM_BIOME - FIRST_CUSTOM_BIOME) {
        r2.register(&format!("filler{i}")).unwrap();
    }
    assert!(plan_import(&pack, &r2).is_err());
}

#[test]
fn a_world_biome_with_a_pack_name_must_not_be_a_vanilla_one() {
    let mut pack = read_pack(&write_pack(&tall(), &meta(), "x", None).unwrap()).unwrap();
    pack.biomes[0].name = "plains".into();
    assert!(matches!(plan_import(&pack, &BiomeRegistry::vanilla()), Err(PackError::Biomes(_))));
}

#[test]
fn every_biome_reference_of_the_config_is_rewritten() {
    // every place that holds a biome id, with 187 / 188 (not valid as a whole config; the remap itself is what is tested)
    let mut g = GenConfig::vanilla(crate::types::BaseKind::VanillaDefault);
    let mut b = BandBiome::frozen_peaks();
    b.name = "meadow".into();
    b.id = 187;
    b.decorator.biome = 187;
    let mut c = b.clone();
    c.name = "bog".into();
    c.id = 188;
    c.decorator.biome = 188;
    g.band_biomes = vec![b, c];
    g.decorators.push(g.band_biomes[0].decorator.clone());
    g.layers.biome_table.push((187, 2.0));
    g.layers.cold_keep = 187;
    g.layers.cold_fallback = 188;
    g.layers.placements.push(BiomePlacement { biome: 187, climate: Climate::Any, weight: 1.0 });
    g.layers.rare_variants.push(RareVariant { biome: 188, odds: 50.0, parents: vec![187, 0], neighbours: vec![188], min_size: 1, shore: Some(187) });
    g.layers.sub_biomes.push(SubBiomeRule { parent: 187, biome: 188, odds: 3.0 });
    g.bands.push(crate::types::BandRule { biome: "bog".into(), below: Some(10), above: None, where_surface_above: None, parents: vec![187, 4] });
    let before = serde_json::to_string(&g).unwrap();
    assert!(before.matches("187").count() >= 9 && before.matches("188").count() >= 5, "{before}");

    let map = BTreeMap::from([(187, 77), (188, 187)]);
    remap_biome_ids(&mut g, &map);
    let after = serde_json::to_string(&g).unwrap();
    // 188 -> 187 and 187 -> 77 at once: no 188 is left, no id was moved twice
    assert!(!after.contains("188"), "{after}");
    assert_eq!(g.band_biomes[0].id, 77);
    assert_eq!(g.band_biomes[1].id, 187);
    assert_eq!(g.band_biomes[1].decorator.biome, 187);
    assert_eq!(g.layers.biome_table.last(), Some(&(77, 2.0)));
    assert_eq!((g.layers.cold_keep, g.layers.cold_fallback), (77, 187));
    assert_eq!(g.layers.placements[0].biome, 77);
    let r = &g.layers.rare_variants[0];
    assert_eq!((r.biome, r.parents.clone(), r.neighbours.clone(), r.shore), (187, vec![77, 0], vec![187], Some(77)));
    assert_eq!((g.layers.sub_biomes[0].parent, g.layers.sub_biomes[0].biome), (77, 187));
    assert_eq!(g.bands[0].parents, vec![77, 4]);
    assert_eq!(g.decorators.last().unwrap().biome, 77);
    // vanilla ids stay
    assert!(g.decorators.iter().any(|d| d.biome == 1));
}

#[test]
fn the_summary_names_new_and_remapped_biomes_and_the_changes() {
    let cur = preset("vanilla").unwrap();
    let pack = read_pack(&write_pack(&tall(), &meta(), "World Studio 0.6.0", None).unwrap()).unwrap();
    let plan = plan_import(&pack, &registry(&[("frozen_peaks", 40)])).unwrap();
    let text = summary_lines(&pack, &plan, Some(&cur)).join("\n");
    assert!(text.contains("Pack \"Tall peaks\" by Alex"), "{text}");
    assert!(text.contains("2 custom biomes: 1 new, 1 already in the world, 2 with another id"), "{text}");
    assert!(text.contains("Deep Caverns (deep_caverns), id 41: new, id 40 -> 41 (taken in this world)"), "{text}");
    assert!(text.contains("Frozen Peaks (frozen_peaks), id 40: already in the world as id 40 (the pack says 41)"), "{text}");
    assert!(text.contains("terrain.max_height: 128 -> 512"), "{text}");
    assert!(text.contains("band_biomes: 0 -> 2 entries"), "{text}");
    // no current config: no change list; the same config: said so
    assert!(!summary_lines(&pack, &plan, None).join("\n").contains("Changes to"));
    let same = read_pack(&write_pack(&cur, &meta(), "x", None).unwrap()).unwrap();
    let plan = plan_import(&same, &BiomeRegistry::vanilla()).unwrap();
    let text = summary_lines(&same, &plan, Some(&cur)).join("\n");
    assert!(text.contains("No custom biomes") && text.contains("same as the current"), "{text}");
}

#[test]
fn describe_changes_is_short_and_capped() {
    let a = preset("vanilla").unwrap();
    let mut b = a.clone();
    assert!(describe_changes(&a, &b).is_empty());
    b.gen.terrain.sea_level = 70;
    b.name = "other".into();
    assert_eq!(describe_changes(&a, &b), ["name: \"vanilla\" -> \"other\"", "terrain.sea_level: 63 -> 70"]);
    for o in &mut b.gen.ores {
        o.size += 1;
    }
    b.gen.terrain.max_height = 300;
    b.gen.terrain.height_scale = 2.0;
    for d in &mut b.gen.decorators {
        d.tree_attempts += 1.0;
    }
    let lines = describe_changes(&a, &b);
    assert!(lines.iter().any(|l| l.starts_with("ores: ") && l.contains("changed")), "{lines:?}");
    assert!(lines.len() <= MAX_CHANGE_LINES + 1);
}

#[test]
fn packs_in_a_folder_are_listed_and_bad_ones_skipped() {
    let dir = tempfile::tempdir().unwrap();
    write_pack_file(&dir.path().join("b.mcwg"), &tall(), &meta(), "x", None).unwrap();
    write_pack_file(&dir.path().join("a.MCWG"), &preset("wild-caves").unwrap(), &PackMeta { name: "Caves".into(), ..PackMeta::default() }, "x", None).unwrap();
    std::fs::write(dir.path().join("broken.mcwg"), b"nope").unwrap();
    std::fs::write(dir.path().join("notes.txt"), b"hi").unwrap();
    let list = list_packs(dir.path(), 10);
    assert_eq!(list.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Caves", "Tall peaks"]);
    assert_eq!(list_packs(dir.path(), 1).len(), 1);
    assert!(list_packs(&dir.path().join("missing"), 10).is_empty());
    assert!(!dir.path().join("a.MCWG.tmp").exists() && !dir.path().join("b.mcwg.tmp").exists());
    // the new-world path
    let cfg = config_from_pack_file(&dir.path().join("b.mcwg")).unwrap();
    assert_eq!(cfg.content_hash(), tall().content_hash());
    assert!(config_from_pack_file(&dir.path().join("broken.mcwg")).is_err());
    assert!(matches!(config_from_pack_file(&dir.path().join("nothing.mcwg")), Err(PackError::Io(_))));
}
