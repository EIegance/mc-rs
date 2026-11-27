//! `villagers.properties` (VOX, the `villager-overhaul` extension): the parameter file next to `server.properties` (the dedicated server) or in the
//! game directory (single player). Read only when the extension is on, so an off server never creates it. Same rules as
//! [`crate::ench_config_file`]: a missing file is written with every default; an existing file keeps its text, with each missing key appended at
//! the end with its default; an unknown key is reported and ignored; an invalid value refuses to start, with the line number.

use mc_core::vox_ext::VoxConfig;
use mc_settings::ext::{self, ExtDoc};
use mc_settings::ext_vox;
use std::path::Path;

pub use mc_settings::ext_vox::FILE_NAME;

/// What loading the file produced: the config (the part switches at their defaults: the caller sets `parts`) and the console lines to print.
#[derive(Debug)]
pub struct Loaded {
    pub config: VoxConfig,
    pub notes: Vec<String>,
}

/// The file's text for a first start: the header, then every key under its section with its comment (the schema in `mc_settings::ext_vox`).
pub fn default_file_text() -> String {
    ext::default_text(&format!("{}{}", ext_vox::HEADER, ext::defaults_version_line(ext_vox::DEFAULTS_VERSION)), &ext_vox::keys())
}

fn with_missing_keys(text: &str, missing: &[String]) -> String {
    let schema = ext_vox::keys();
    let mut doc = ExtDoc::parse(text);
    for key in missing {
        let k = schema.iter().find(|k| k.key == *key).expect("a documented key");
        doc.append_key(k, &k.default);
    }
    doc.to_text()
}

/// Loads `path`, creating it or adding its missing keys. `Err` carries one line per problem (`<file>: line N: key: reason`).
pub fn load_or_create(path: &Path) -> Result<Loaded, Vec<String>> {
    let shown = path.display().to_string();
    let mut notes = Vec::new();
    if !path.exists() {
        mc_core::atomic_io::write_atomic_text(path, default_file_text()).map_err(|e| vec![format!("{shown}: cannot write: {e}")])?;
        notes.push(format!("{shown} did not exist: wrote it with the default parameters"));
        return Ok(Loaded { config: VoxConfig::default(), notes });
    }
    let bytes = std::fs::read(path).map_err(|e| vec![format!("{shown}: cannot read: {e}")])?;
    let mut text = String::from_utf8(bytes).map_err(|_| vec![format!("{shown}: not UTF-8 text")])?;
    let mut parsed = VoxConfig::parse_report(&text).map_err(|errs| errs.iter().map(|e| format!("{shown}: {e}")).collect::<Vec<_>>())?;
    // a value that still equals an old default moves to the new one (a user-changed value stays); checked after the parse above, so an
    // invalid file is refused with its own line numbers and left alone
    if let Some((new_text, changed)) = ext::migrate_defaults(&text, ext_vox::DEFAULTS_VERSION, ext_vox::OLD_DEFAULTS, &ext_vox::default_of) {
        mc_core::atomic_io::write_atomic_text(path, &new_text).map_err(|e| vec![format!("{shown}: cannot write: {e}")])?;
        notes.extend(changed.iter().map(|c| format!("{shown}: {c} (defaults version {})", ext_vox::DEFAULTS_VERSION)));
        text = new_text;
        parsed = VoxConfig::parse_report(&text).map_err(|errs| errs.iter().map(|e| format!("{shown}: {e}")).collect::<Vec<_>>())?;
    }
    for (line, key) in &parsed.unknown {
        notes.push(format!("{shown}: line {line}: unknown key '{key}' ignored"));
    }
    if !parsed.missing.is_empty() {
        mc_core::atomic_io::write_atomic_text(path, with_missing_keys(&text, &parsed.missing)).map_err(|e| vec![format!("{shown}: cannot write: {e}")])?;
        notes.push(format!("{shown}: added {} missing key(s) with their defaults", parsed.missing.len()));
    }
    Ok(Loaded { config: parsed.config, notes })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mc-vox-cfg-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_missing_file_is_written_with_the_defaults_and_reads_back() {
        let d = dir("create");
        let f = d.join(FILE_NAME);
        let l = load_or_create(&f).unwrap();
        assert_eq!(l.config, VoxConfig::default());
        assert_eq!(l.notes.len(), 1);
        let text = std::fs::read_to_string(&f).unwrap();
        assert_eq!(VoxConfig::parse(&text).unwrap(), VoxConfig::default());
        let again = load_or_create(&f).unwrap();
        assert!(again.notes.is_empty(), "{:?}", again.notes);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), text);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_old_file_gets_the_new_defaults_but_keeps_user_values() {
        let d = dir("migrate");
        let f = d.join(FILE_NAME);
        // a file of the first alpha: no defaults-version line, the old defaults written out, one value changed by the user
        let old = default_file_text()
            .replace(&ext::defaults_version_line(ext_vox::DEFAULTS_VERSION), "")
            .replace("guard.go-home-health=0.25", "guard.go-home-health=0.4")
            .replace("rank.aura-retreat=0.15", "rank.aura-retreat=0.5")
            .replace("growth.baby-ticks=54000", "growth.baby-ticks=48000");
        assert!(old.contains("guard.go-home-health=0.4\n") && old.contains("growth.baby-ticks=48000\n"));
        std::fs::write(&f, &old).unwrap();
        let l = load_or_create(&f).unwrap();
        assert_eq!(l.config.guard_go_home_health, 0.25);
        assert_eq!(l.config.rank_aura_retreat, 0.5, "a user value stays");
        assert_eq!(l.config.growth_baby_ticks, 54000);
        assert_eq!(l.notes.len(), 2, "{:?}", l.notes);
        let text = std::fs::read_to_string(&f).unwrap();
        assert_eq!(ext::defaults_version(&text), ext_vox::DEFAULTS_VERSION);
        assert!(text.contains("\nrank.aura-retreat=0.5\n"));
        // the second load changes nothing
        let again = load_or_create(&f).unwrap();
        assert!(again.notes.is_empty(), "{:?}", again.notes);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), text);
        // a new file records the version
        let g = d.join("second.properties");
        load_or_create(&g).unwrap();
        assert_eq!(ext::defaults_version(&std::fs::read_to_string(&g).unwrap()), ext_vox::DEFAULTS_VERSION);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn missing_keys_are_appended_and_an_invalid_value_refuses() {
        let d = dir("missing");
        let f = d.join(FILE_NAME);
        std::fs::write(&f, "# mine\nlevels.bad-days = 4\nbogus=1").unwrap();
        let l = load_or_create(&f).unwrap();
        assert_eq!(l.config.levels_bad_days, 4);
        assert!(l.notes.iter().any(|n| n.contains("line 3: unknown key 'bogus' ignored")), "{:?}", l.notes);
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.starts_with("# mine\nlevels.bad-days = 4\nbogus=1\n"), "{text}");
        assert!(text.contains("\njobs.claim-interval=100\n"));
        std::fs::write(&f, "levels.bad-days=0\n").unwrap();
        let errs = load_or_create(&f).unwrap_err();
        assert!(errs[0].ends_with("line 1: levels.bad-days: 0 is outside 1..=60"), "{}", errs[0]);
        let _ = std::fs::remove_dir_all(&d);
    }
}
