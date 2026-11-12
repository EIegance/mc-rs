//! SET-6b: the schema of `enchanting-rework.properties` in `mc-settings` (what the Server Manager shows: the controls, the ranges, the tooltips,
//! the comments written into the file) is pinned to the loader `EnchConfig` (what the server accepts). A key, a default, a range or a rule that
//! changes in one place and not the other fails here.

use mc_core::ench_ext::EnchConfig;
use mc_settings::ext::{self, ExtKind};
use mc_settings::ext_ench;
use mc_server::ench_config_file;

/// The default file with `key=value` lines added at the end (the last of a repeated key wins).
fn with(over: &[(&str, &str)]) -> String {
    let mut t = ench_config_file::default_file_text();
    for (k, v) in over {
        t.push_str(&format!("{k}={v}\n"));
    }
    t
}

/// Did the loader refuse `key`'s value itself (an error with a line number: a range or a type), as opposed to a cross-field rule (line 0)?
fn refused(key: &str, value: &str) -> bool {
    match EnchConfig::parse(&with(&[(key, value)])) {
        Ok(_) => false,
        Err(errs) => errs.iter().any(|e| e.line > 0 && e.key == key),
    }
}

#[test]
fn the_schema_lists_exactly_the_loaders_keys_with_the_loaders_defaults() {
    let schema = ext_ench::keys();
    let entries = EnchConfig::default().entries();
    let mut a: Vec<(&str, &str)> = schema.iter().map(|k| (k.key.as_str(), k.default.as_str())).collect();
    a.sort();
    let b: Vec<(&str, &str)> = entries.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(a, b);
}

#[test]
fn every_range_is_the_loaders_range() {
    for k in ext_ench::keys() {
        let key = k.key.as_str();
        match &k.kind {
            ExtKind::Bool => {
                assert!(!refused(key, "true") && !refused(key, "false"), "{key}");
                assert!(refused(key, "maybe") && refused(key, "1"), "{key}");
            }
            ExtKind::Int { min, max } => {
                assert!(!refused(key, &min.to_string()) && !refused(key, &max.to_string()), "{key}: the edges {min} and {max} are accepted");
                assert!(refused(key, &(min - 1).to_string()) && refused(key, &(max + 1).to_string()), "{key}: {} and {} are refused", min - 1, max + 1);
                assert!(refused(key, "1.5") && refused(key, "x"), "{key}");
            }
            ExtKind::Float { min, max, min_exclusive } => {
                let (lo_ok, lo_bad) = if *min_exclusive { (min + 0.001, *min) } else { (*min, min - 0.001) };
                let lo_ok = ext::num(lo_ok);
                assert!(!refused(key, &lo_ok), "{key}: {lo_ok} is accepted");
                assert!(!refused(key, &ext::num(*max)), "{key}: the maximum is accepted");
                assert!(refused(key, &format!("{lo_bad:?}")), "{key}: {lo_bad} is refused");
                assert!(refused(key, &format!("{:?}", max + 0.001)), "{key}: above the maximum is refused");
                assert!(refused(key, "x") && refused(key, "NaN") && refused(key, "inf"), "{key}");
            }
            ExtKind::Choice(list) => {
                for w in list {
                    assert!(!refused(key, w), "{key}: {w}");
                }
                assert!(refused(key, "bogus"), "{key}");
            }
            ExtKind::Set(list) => {
                for w in list {
                    assert!(!refused(key, w), "{key}: {w}");
                }
                assert!(!refused(key, "") && refused(key, "bogus"), "{key}");
            }
            ExtKind::Text => panic!("{key}: the enchanting file has no free text keys"),
        }
    }
}

#[test]
fn the_cross_field_rules_agree_with_the_loader() {
    let schema = ext_ench::keys();
    let cases: &[&[(&str, &str)]] = &[
        &[],
        &[("table.cost.min", "11")],
        &[("table.cost.min", "10"), ("table.cost.max", "10")],
        &[("bias.full-level", "8")],
        &[("bias.full-level", "9")],
        &[("bonus.plus1", "9991")],
        &[("bonus.plus1", "9990")],
        &[("weight.protection", "0"), ("weight.fire_protection", "0"), ("weight.blast_protection", "0"), ("weight.projectile_protection", "0")],
        &[("weight.efficiency", "0"), ("weight.silk_touch", "0"), ("weight.unbreaking", "0"), ("weight.fortune", "0")],
        &[("weight.power", "0"), ("weight.punch", "0"), ("weight.flame", "0"), ("weight.infinity", "0")],
        &[("weight.sharpness", "0"), ("weight.smite", "0"), ("weight.bane_of_arthropods", "0"), ("weight.knockback", "0"), ("weight.fire_aspect", "0"), ("weight.looting", "0")],
        &[("weight.thorns", "0")],
        &[("weight.aqua_affinity", "0"), ("weight.respiration", "0")],
    ];
    for case in cases {
        let loader: Vec<String> = match EnchConfig::parse(&with(case)) {
            Ok(_) => vec![],
            Err(errs) => {
                assert!(errs.iter().all(|e| e.line == 0), "{case:?}: only rules expected: {errs:?}");
                let mut keys: Vec<String> = errs.iter().map(|e| e.key.clone()).collect();
                keys.sort();
                keys
            }
        };
        let get = |k: &str| case.iter().rev().find(|(n, _)| *n == k).map(|(_, v)| v.to_string()).or_else(|| schema.iter().find(|e| e.key == k).map(|e| e.default.clone())).unwrap_or_default();
        let mut ours: Vec<String> = ext_ench::cross_check(&get).into_iter().map(|(k, _)| if k.starts_with("weight.") { "weight".to_string() } else { k }).collect();
        ours.sort();
        assert_eq!(ours, loader, "{case:?}");
    }
}

#[test]
fn the_written_file_has_a_comment_above_every_key_and_loads_as_the_defaults() {
    let text = ench_config_file::default_file_text();
    assert_eq!(EnchConfig::parse(&text).unwrap(), EnchConfig::default());
    let lines: Vec<&str> = text.lines().collect();
    let schema = ext_ench::keys();
    for k in &schema {
        let at = lines.iter().position(|l| l.starts_with(&format!("{}=", k.key))).unwrap_or_else(|| panic!("{} is in the file", k.key));
        assert!(lines[at - 1].starts_with("# "), "{}: a comment above it", k.key);
        assert_eq!(lines[at - 1], format!("# {}", k.comment.last().unwrap()), "{}", k.key);
    }
    assert!(text.contains("# ---- Table cost and lapis ----") && text.contains("# ---- Merge debt ----"));
}
/// VOX: the schema of `villagers.properties` (`mc_settings::ext_vox`) lists exactly the loader's keys with the loader's defaults, and the loader
/// accepts a range's edges and refuses the values just outside them.
#[test]
fn the_villager_schema_is_the_villager_loaders() {
    use mc_core::vox_ext::VoxConfig;
    use mc_settings::ext_vox;
    use mc_server::vox_config_file;
    let schema = ext_vox::keys();
    let entries = VoxConfig::default().entries();
    let a: Vec<(&str, &str)> = schema.iter().map(|k| (k.key.as_str(), k.default.as_str())).collect();
    let b: Vec<(&str, &str)> = entries.iter().map(|(k, v)| (*k, v.as_str())).collect();
    assert_eq!(a, b);
    let refused = |key: &str, value: &str| {
        let mut t = vox_config_file::default_file_text();
        t.push_str(&format!("{key}={value}\n"));
        VoxConfig::parse(&t).is_err_and(|errs| errs.iter().any(|e| e.line > 0 && e.key == key))
    };
    for k in &schema {
        let key = k.key.as_str();
        match &k.kind {
            ExtKind::Bool => assert!(!refused(key, "true") && !refused(key, "false") && refused(key, "maybe"), "{key}"),
            ExtKind::Int { min, max } => {
                assert!(!refused(key, &min.to_string()) && !refused(key, &max.to_string()), "{key}: the edges are accepted");
                assert!(refused(key, &(min - 1).to_string()) && refused(key, &(max + 1).to_string()), "{key}: just outside is refused");
            }
            ExtKind::Float { min, max, .. } => {
                assert!(!refused(key, &ext::num(*min)) && !refused(key, &ext::num(*max)), "{key}: the edges are accepted");
                assert!(refused(key, &format!("{:?}", max + 0.001)) && refused(key, "x"), "{key}");
            }
            other => panic!("{key}: unexpected kind {other:?}"),
        }
    }
    assert_eq!(VoxConfig::parse(&vox_config_file::default_file_text()).unwrap(), VoxConfig::default());
}
