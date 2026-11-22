//! `mob-difficulty.properties` (DMD-1, the Dynamic Mob Difficulty extension): the parameter file next to `server.properties` (the dedicated
//! server) or in the game directory (single player). Read only when the extension is on, so an off server never creates it. A missing file is
//! written with every default, each key preceded by its comment lines; an existing file keeps its text, with each missing key appended at the
//! end together with its comment; an unknown key is reported and ignored; an invalid value refuses to start, with the line number
//! (design section 1.2). [`set_key_line`] rewrites one `key=` line in place (the exemption commands of DMD-3).

use mc_core::dmd_ext::config::render_key;
use mc_core::dmd_ext::{DmdConfig, KEYS};
use mc_settings::ext;
use std::path::Path;

pub const FILE_NAME: &str = "mob-difficulty.properties";

const HEADER: &str = "# Dynamic Mob Difficulty parameters (an extension; read when mob-difficulty is on in server.properties). Flat key=value, one per line.\n\
# Hostile mobs scale with the experience level of the player they chase. Every key is listed with its default and a comment;\n\
# a missing key is added with its default on start, and /mobdifficulty reload re-reads this file while the server runs.\n";

/// The defaults version a new file is written with (`# defaults-version=N`); raise it with each entry added to [`OLD_DEFAULTS`].
pub const DEFAULTS_VERSION: u32 = 2;

/// Keys whose default changed: `(key, old default, defaults version that introduced the new one)`; none yet (see `ext_vox::OLD_DEFAULTS`).
pub const OLD_DEFAULTS: &[(&str, &str, u32)] = &[];

fn default_of(key: &str) -> Option<String> {
    KEYS.iter().find(|d| d.key == key).map(|d| d.default.to_string())
}

/// What loading the file produced: the config and the console lines to print (unknown keys ignored, keys written back).
#[derive(Debug)]
pub struct Loaded {
    pub config: DmdConfig,
    pub notes: Vec<String>,
}

/// The file's text for a first start.
pub fn default_file_text() -> String {
    format!("{HEADER}{}{}", ext::defaults_version_line(DEFAULTS_VERSION), DmdConfig::default().to_text())
}

/// Appends `missing` keys (with their comments and defaults) to `text`.
fn with_missing_keys(text: &str, missing: &[String]) -> String {
    let mut out = text.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    for key in missing {
        let doc = KEYS.iter().find(|d| d.key == key).expect("a documented key");
        out.push('\n');
        out.push_str(&render_key(doc, doc.default));
    }
    out
}

/// Loads `path`, creating it or adding its missing keys. `Err` carries one line per problem (`<file>: line N: key: reason`).
pub fn load_or_create(path: &Path) -> Result<Loaded, Vec<String>> {
    let shown = path.display().to_string();
    let mut notes = Vec::new();
    if !path.exists() {
        std::fs::write(path, default_file_text()).map_err(|e| vec![format!("{shown}: cannot write: {e}")])?;
        notes.push(format!("{shown} did not exist: wrote it with the default parameters"));
        return Ok(Loaded { config: DmdConfig::default(), notes });
    }
    let mut text = read_text(path)?;
    let mut parsed = DmdConfig::parse_report(&text).map_err(|errs| errs.iter().map(|e| format!("{shown}: {e}")).collect::<Vec<_>>())?;
    // a value that still equals an old default moves to the new one (a user-changed value stays); checked after the parse above, so an
    // invalid file is refused with its own line numbers and left alone
    if let Some((new_text, changed)) = ext::migrate_defaults(&text, DEFAULTS_VERSION, OLD_DEFAULTS, &default_of) {
        std::fs::write(path, &new_text).map_err(|e| vec![format!("{shown}: cannot write: {e}")])?;
        notes.extend(changed.iter().map(|c| format!("{shown}: {c} (defaults version {DEFAULTS_VERSION})")));
        text = new_text;
        parsed = DmdConfig::parse_report(&text).map_err(|errs| errs.iter().map(|e| format!("{shown}: {e}")).collect::<Vec<_>>())?;
    }
    for (line, key) in &parsed.unknown {
        notes.push(format!("{shown}: line {line}: unknown key '{key}' ignored"));
    }
    if !parsed.missing.is_empty() {
        std::fs::write(path, with_missing_keys(&text, &parsed.missing)).map_err(|e| vec![format!("{shown}: cannot write: {e}")])?;
        notes.push(format!("{shown}: added {} missing key(s) with their defaults", parsed.missing.len()));
    }
    Ok(Loaded { config: parsed.config, notes })
}

/// Reads and parses `path` without creating or changing it (`/mobdifficulty reload`): the config, or one line per problem.
pub fn read_only(path: &Path) -> Result<DmdConfig, Vec<String>> {
    let shown = path.display().to_string();
    let text = read_text(path)?;
    DmdConfig::parse(&text).map_err(|errs| errs.iter().map(|e| format!("{shown}: {e}")).collect())
}

fn read_text(path: &Path) -> Result<String, Vec<String>> {
    let shown = path.display().to_string();
    let bytes = std::fs::read(path).map_err(|e| vec![format!("{shown}: cannot read: {e}")])?;
    String::from_utf8(bytes).map_err(|_| vec![format!("{shown}: not UTF-8 text")])
}

/// Rewrites the line of `key` (the last one, which is the one that counts) to `key=value`, keeping every other byte of the file, its
/// comments and its order; the line keeps its own line ending. A key the file does not have is appended with its comment lines. The new text
/// is written to `<file>.tmp` and renamed over the file, so a crash never leaves half a file.
pub fn set_key_line(path: &Path, key: &str, value: &str) -> Result<(), String> {
    let shown = path.display().to_string();
    let text = read_text(path).map_err(|e| e.join("; "))?;
    let new_text = replace_key_line(&text, key, value);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    std::fs::write(&tmp, new_text).map_err(|e| format!("{shown}: cannot write: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{shown}: cannot replace: {e}")
    })
}

/// The text with the line of `key` set to `value` (see [`set_key_line`]).
fn replace_key_line(text: &str, key: &str, value: &str) -> String {
    let line_key = |raw: &str| -> Option<String> {
        let line = raw.trim_start_matches('\u{feff}').trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            return None;
        }
        Some(match line.find(['=', ':']) {
            Some(p) => line[..p].trim().to_string(),
            None => line.to_string(),
        })
    };
    let pieces: Vec<&str> = text.split_inclusive('\n').collect();
    let Some(at) = pieces.iter().rposition(|p| line_key(p).as_deref() == Some(key)) else {
        let doc = KEYS.iter().find(|d| d.key == key);
        let mut out = with_missing_keys(text, &[]);
        out.push('\n');
        match doc {
            Some(d) => out.push_str(&render_key(d, value)),
            None => out.push_str(&format!("{key}={value}\n")),
        }
        return out;
    };
    let ending = if pieces[at].ends_with("\r\n") {
        "\r\n"
    } else if pieces[at].ends_with('\n') {
        "\n"
    } else {
        ""
    };
    let mut out = String::with_capacity(text.len() + value.len());
    for (i, p) in pieces.iter().enumerate() {
        if i == at {
            out.push_str(&format!("{key}={value}{ending}"));
        } else {
            out.push_str(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mc-dmd-cfg-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_missing_file_is_written_with_the_defaults_and_every_key_commented() {
        let d = dir("create");
        let f = d.join(FILE_NAME);
        let l = load_or_create(&f).unwrap();
        assert_eq!(l.config, DmdConfig::default());
        assert_eq!(l.notes.len(), 1);
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.starts_with('#'));
        assert_eq!(DmdConfig::parse(&text).unwrap(), DmdConfig::default());
        let lines: Vec<&str> = text.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            if !l.starts_with('#') && !l.is_empty() {
                assert!(lines[i - 1].starts_with("# "), "no comment above {l}");
            }
        }
        // the second start changes nothing
        let again = load_or_create(&f).unwrap();
        assert!(again.notes.is_empty(), "{:?}", again.notes);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), text);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn missing_keys_are_appended_with_their_comments_and_the_rest_of_the_file_is_kept() {
        let d = dir("missing");
        let f = d.join(FILE_NAME);
        std::fs::write(&f, "# mine\nspeed.max = 0.3\nbogus=1").unwrap();
        let l = load_or_create(&f).unwrap();
        assert_eq!(l.config.speed_max, 0.3);
        assert!(l.notes.iter().any(|n| n.contains("line 4: unknown key 'bogus' ignored")), "{:?}", l.notes);
        assert!(l.notes.iter().any(|n| n.contains(&format!("added {} missing key(s)", KEYS.len() - 1))), "{:?}", l.notes);
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.starts_with("# mine\n# defaults-version=2\nspeed.max = 0.3\nbogus=1\n"), "{text}");
        assert!(text.contains("\n# Players (usernames, comma-separated) whose mobs always behave as vanilla;"), "{text}");
        assert!(text.contains("\nlevel.cap=0\n") && text.contains("\nburst.damage-scale=1.0\n"));
        // each appended key has its comment directly above
        let lines: Vec<&str> = text.lines().collect();
        let at = lines.iter().position(|l| *l == "level.cap=0").unwrap();
        assert!(lines[at - 1].starts_with("# ") && lines[at - 2].starts_with("# Levels above this count"), "{text}");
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
        std::fs::write(&f, "speed.max=0.3\nburst.shots=40\n").unwrap();
        let errs = load_or_create(&f).unwrap_err();
        assert_eq!(errs.len(), 1);
        assert!(errs[0].ends_with("line 2: burst.shots: 40 is outside 1..=10"), "{}", errs[0]);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "speed.max=0.3\nburst.shots=40\n");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn read_only_never_creates_or_changes_the_file() {
        let d = dir("readonly");
        let f = d.join(FILE_NAME);
        assert!(read_only(&f).unwrap_err()[0].contains("cannot read"));
        assert!(!f.exists());
        std::fs::write(&f, "level.cap=5\n").unwrap();
        assert_eq!(read_only(&f).unwrap().level_cap, 5);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "level.cap=5\n");
        std::fs::write(&f, "level.cap=x\n").unwrap();
        assert!(read_only(&f).unwrap_err()[0].ends_with("line 1: level.cap: 'x' is not an integer"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn set_key_line_keeps_every_other_byte() {
        let d = dir("setline");
        let f = d.join(FILE_NAME);
        let original = "# mine \u{e9}\r\nspeed.max = 0.3\r\n\r\n# who\r\nexempt.players=\r\n!odd comment\nlevel.cap: 7\nlast=1";
        std::fs::write(&f, original).unwrap();
        set_key_line(&f, "exempt.players", "alice,bob").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), original.replace("exempt.players=\r\n", "exempt.players=alice,bob\r\n"));
        // a line without an ending, and a `:` separator
        set_key_line(&f, "last", "2").unwrap();
        set_key_line(&f, "level.cap", "9").unwrap();
        assert_eq!(
            std::fs::read_to_string(&f).unwrap(),
            "# mine \u{e9}\r\nspeed.max = 0.3\r\n\r\n# who\r\nexempt.players=alice,bob\r\n!odd comment\nlevel.cap=9\nlast=2"
        );
        // the temporary file is gone
        assert!(!d.join(format!("{FILE_NAME}.tmp")).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn set_key_line_changes_the_last_of_a_repeated_key_and_appends_a_missing_one_with_its_comment() {
        assert_eq!(replace_key_line("level.cap=1\nlevel.cap=2\n", "level.cap", "3"), "level.cap=1\nlevel.cap=3\n");
        // a key only named in a comment is not the key
        assert_eq!(replace_key_line("# level.cap=1\nhints=true\n", "hints", "false"), "# level.cap=1\nhints=false\n");
        let out = replace_key_line("hints=true\n", "exempt.players", "carol");
        assert!(out.starts_with("hints=true\n\n# Players (usernames"), "{out}");
        assert!(out.ends_with("\nexempt.players=carol\n"), "{out}");
        assert_eq!(DmdConfig::parse(&out).unwrap().exempt_players, ["carol"]);
    }

    #[test]
    fn the_defaults_file_text_reads_back_with_the_exemption_edit() {
        let d = dir("exempt-roundtrip");
        let f = d.join(FILE_NAME);
        load_or_create(&f).unwrap();
        set_key_line(&f, "exempt.players", "zed,amy").unwrap();
        let l = load_or_create(&f).unwrap();
        assert_eq!(l.config.exempt_players, ["amy", "zed"].map(String::from));
        assert!(l.notes.is_empty(), "{:?}", l.notes);
        let _ = std::fs::remove_dir_all(&d);
    }
}
