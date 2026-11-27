//! `enchanting-rework.properties` (ENCH-1, the enchanting rework extension): the parameter file next to `server.properties` (the dedicated
//! server) or in the game directory (single player). Read only when the extension is on, so an off server never creates it. A missing file is
//! written with every default; an existing file keeps its text, with each missing key appended at the end with its default; an unknown key is
//! reported and ignored; an invalid value refuses to start, with the line number (design section 1.2).

use mc_core::ench_ext::EnchConfig;
use std::path::Path;

pub use mc_settings::ext_ench::FILE_NAME;
use mc_settings::ext::{self, ExtDoc};
use mc_settings::ext_ench;

/// What loading the file produced: the config and the console lines to print (unknown keys ignored, keys written back).
#[derive(Debug)]
pub struct Loaded {
    pub config: EnchConfig,
    pub notes: Vec<String>,
}

/// The file's text for a first start: the header, then every key under its section with its comment (the schema in `mc_settings::ext_ench`,
/// which the Server Manager shows as tooltips; `tests/ext_schema.rs` pins it to this loader).
pub fn default_file_text() -> String {
    ext::default_text(&format!("{}{}", ext_ench::HEADER, ext::defaults_version_line(ext_ench::DEFAULTS_VERSION)), &ext_ench::keys())
}

/// Appends `missing` keys (with their comments and defaults) to `text`; everything already in the text stays as it is.
fn with_missing_keys(text: &str, missing: &[String]) -> String {
    let schema = ext_ench::keys();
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
        return Ok(Loaded { config: EnchConfig::default(), notes });
    }
    let bytes = std::fs::read(path).map_err(|e| vec![format!("{shown}: cannot read: {e}")])?;
    let mut text = String::from_utf8(bytes).map_err(|_| vec![format!("{shown}: not UTF-8 text")])?;
    let mut parsed = EnchConfig::parse_report(&text).map_err(|errs| errs.iter().map(|e| format!("{shown}: {e}")).collect::<Vec<_>>())?;
    // a value that still equals an old default moves to the new one (a user-changed value stays); checked after the parse above, so an
    // invalid file is refused with its own line numbers and left alone
    if let Some((new_text, changed)) = ext::migrate_defaults(&text, ext_ench::DEFAULTS_VERSION, ext_ench::OLD_DEFAULTS, &ext_ench::default_of) {
        mc_core::atomic_io::write_atomic_text(path, &new_text).map_err(|e| vec![format!("{shown}: cannot write: {e}")])?;
        notes.extend(changed.iter().map(|c| format!("{shown}: {c} (defaults version {})", ext_ench::DEFAULTS_VERSION)));
        text = new_text;
        parsed = EnchConfig::parse_report(&text).map_err(|errs| errs.iter().map(|e| format!("{shown}: {e}")).collect::<Vec<_>>())?;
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
        let d = std::env::temp_dir().join(format!("mc-ench-cfg-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_missing_file_is_written_with_the_defaults_and_reads_back() {
        let d = dir("create");
        let f = d.join(FILE_NAME);
        let l = load_or_create(&f).unwrap();
        assert_eq!(l.config, EnchConfig::default());
        assert_eq!(l.notes.len(), 1);
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.starts_with('#'));
        assert_eq!(EnchConfig::parse(&text).unwrap(), EnchConfig::default());
        // the second start changes nothing
        let again = load_or_create(&f).unwrap();
        assert!(again.notes.is_empty(), "{:?}", again.notes);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), text);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn missing_keys_are_appended_and_the_rest_of_the_file_is_kept() {
        let d = dir("missing");
        let f = d.join(FILE_NAME);
        std::fs::write(&f, "# mine\ntable.cost.max = 12\nbogus=1").unwrap();
        let l = load_or_create(&f).unwrap();
        assert_eq!(l.config.table_cost_max, 12);
        assert!(l.notes.iter().any(|n| n.contains("line 3: unknown key 'bogus' ignored")), "{:?}", l.notes);
        assert!(l.notes.iter().any(|n| n.contains("added 112 missing key(s)")), "{:?}", l.notes);
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.starts_with("# mine\ntable.cost.max = 12\nbogus=1\n"), "{text}");
        assert!(text.contains("\ntable.cost.min=1\n") && text.contains("\nbias.candidates=3\n"));
        // now complete: parsing it gives the same config, nothing more to add
        let again = load_or_create(&f).unwrap();
        assert_eq!(again.config, l.config);
        assert!(!again.notes.iter().any(|n| n.contains("added")));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_invalid_value_refuses_with_the_line_and_leaves_the_file_alone() {
        let d = dir("invalid");
        let f = d.join(FILE_NAME);
        std::fs::write(&f, "table.cost.max=12\nbias.candidates=40\n").unwrap();
        let errs = load_or_create(&f).unwrap_err();
        assert_eq!(errs.len(), 1);
        assert!(errs[0].ends_with("line 2: bias.candidates: 40 is outside 1..=16"), "{}", errs[0]);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "table.cost.max=12\nbias.candidates=40\n");
        let _ = std::fs::remove_dir_all(&d);
    }
}
