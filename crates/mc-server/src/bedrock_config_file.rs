//! `bedrock-tnt.properties` (BEDROCK-TNT, the `breakable-bedrock` extension): the parameter file next to `server.properties` (the dedicated server)
//! or in the game directory (single player). Read only when the extension is on, so an off server never creates it. A missing file is written
//! with every default and a comment per key; an existing file keeps its text, with each missing key appended together with its comment; an unknown
//! key is reported and ignored; an invalid value refuses to start, with the line number.

use mc_core::bedrock_ext::{render_key, BedrockConfig, KEYS};
use std::path::Path;

pub const FILE_NAME: &str = "bedrock-tnt.properties";

const HEADER: &str = "# Breakable bedrock parameters (an extension; read when breakable-bedrock is on). Flat key=value, one per line.\n\
# TNT and TNT minecarts damage the bedrock near their blast (every dimension, the End too); creepers and fireballs do not.\n\
# Damage runs from 0 to 1 and 1 breaks the block (it drops nothing). Every key is listed with its default and a comment.\n";

/// What loading the file produced: the config and the console lines to print.
#[derive(Debug)]
pub struct Loaded {
    pub config: BedrockConfig,
    pub notes: Vec<String>,
}

/// The file's text for a first start.
pub fn default_file_text() -> String {
    format!("{HEADER}{}", BedrockConfig::default().to_text())
}

/// Loads `path`, creating it or adding its missing keys. `Err` carries one line per problem (`<file>: line N: key: reason`).
pub fn load_or_create(path: &Path) -> Result<Loaded, Vec<String>> {
    let shown = path.display().to_string();
    let mut notes = Vec::new();
    if !path.exists() {
        mc_core::atomic_io::write_atomic_text(path, default_file_text()).map_err(|e| vec![format!("{shown}: cannot write: {e}")])?;
        notes.push(format!("{shown} did not exist: wrote it with the default parameters"));
        return Ok(Loaded { config: BedrockConfig::default(), notes });
    }
    let bytes = std::fs::read(path).map_err(|e| vec![format!("{shown}: cannot read: {e}")])?;
    let text = String::from_utf8(bytes).map_err(|_| vec![format!("{shown}: not UTF-8 text")])?;
    let parsed = BedrockConfig::parse_report(&text).map_err(|errs| errs.iter().map(|e| format!("{shown}: {e}")).collect::<Vec<_>>())?;
    for (line, key) in &parsed.unknown {
        notes.push(format!("{shown}: line {line}: unknown key '{key}' ignored"));
    }
    if !parsed.missing.is_empty() {
        let mut out = text.clone();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        for key in &parsed.missing {
            let doc = KEYS.iter().find(|d| d.key == key).expect("a documented key");
            out.push('\n');
            out.push_str(&render_key(doc, doc.default));
        }
        mc_core::atomic_io::write_atomic_text(path, out).map_err(|e| vec![format!("{shown}: cannot write: {e}")])?;
        notes.push(format!("{shown}: added {} missing key(s) with their defaults", parsed.missing.len()));
    }
    Ok(Loaded { config: parsed.config, notes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_written_with_the_defaults_and_a_partial_one_is_completed() {
        let dir = std::env::temp_dir().join(format!("bedrock_cfg_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE_NAME);
        let _ = std::fs::remove_file(&path);
        let l = load_or_create(&path).unwrap();
        assert_eq!(l.config, BedrockConfig::default());
        let text = std::fs::read_to_string(&path).unwrap();
        for d in KEYS {
            assert!(text.contains(&format!("{}={}", d.key, BedrockConfig::default().to_text().lines().find_map(|l| l.strip_prefix(&format!("{}=", d.key))).unwrap())), "{}", d.key);
        }
        std::fs::write(&path, "base.damage=0.25\n").unwrap();
        let l = load_or_create(&path).unwrap();
        assert_eq!(l.config.base_damage, 0.25);
        assert!(std::fs::read_to_string(&path).unwrap().contains("decay.ticks="));
        std::fs::write(&path, "base.damage=oops\n").unwrap();
        assert!(load_or_create(&path).unwrap_err()[0].contains("line 1"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
