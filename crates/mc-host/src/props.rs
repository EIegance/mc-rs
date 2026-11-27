//! `server.properties`: a line-preserving editor (comments, blank lines, unknown keys and untouched lines stay byte for byte)
//! and the table of the keys the server knows: vanilla 1.6.4 (`KEYS`, written here) and this port's extensions (`extension_rows`,
//! built from the `mc-settings` registry: its `Dedicated` and `Integrated` rows, so the labels, the defaults and the hints are the game's).
//!
//! The file is a Java `Properties` file read as ISO-8859-1: each byte is one character; what is not Latin-1 is written as `\uXXXX`.

/// What kind of value a key holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Bool,
    /// An integer within the (inclusive) range.
    Int(i32, i32),
    Text,
    /// A text that is not shown (a password).
    Secret,
    /// One of `(value, label)`.
    Choice(&'static [(&'static str, &'static str)]),
}

/// One key of `server.properties`: its kind, its default in the file's words, and a one-line help.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct KeyDef {
    pub key: &'static str,
    pub kind: Kind,
    pub default: &'static str,
    pub help: &'static str,
}

const fn k(key: &'static str, kind: Kind, default: &'static str, help: &'static str) -> KeyDef {
    KeyDef { key, kind, default, help }
}

/// An extension key of this port's server, as the Extensions tab shows it: the registry's label and its `KeyDef`.
#[derive(Clone, Copy, Debug)]
pub struct ExtensionRow {
    pub def: KeyDef,
    pub label: &'static str,
    /// The server key of the switch this row is a sub-option of (VOX one switch): the lists show it only inside that switch.
    pub parent: Option<&'static str>,
}

const DIFFICULTY: &[(&str, &str)] = &[("0", "Peaceful"), ("1", "Easy"), ("2", "Normal"), ("3", "Hard")];
const GAMEMODE: &[(&str, &str)] = &[("0", "Survival"), ("1", "Creative"), ("2", "Adventure")];
const LEVEL_TYPE: &[(&str, &str)] =
    &[("DEFAULT", "Default"), ("FLAT", "Superflat"), ("LARGEBIOMES", "Large biomes"), ("DEFAULT_1_1", "Default 1.1")];

/// Every key `mc_serve` reads (`crates/mc-server/src/settings.rs`, `rcon.rs`, `query.rs`), in the order the editor shows them.
pub const KEYS: &[KeyDef] = &[
    k("motd", Kind::Text, "A Minecraft Server", "The message in the server list."),
    k("server-port", Kind::Int(1, 65535), "25565", "TCP port the server listens on."),
    k("server-ip", Kind::Text, "", "Address to bind. Empty: the manager's \"listen address\" (profile settings) decides; mc_serve itself would use loopback only."),
    k("max-players", Kind::Int(0, 1000), "20", "Maximum number of players."),
    k("white-list", Kind::Bool, "false", "Only the names in white-list.txt (and operators) may join."),
    k("online-mode", Kind::Bool, "false", "mc_serve has offline accounts only: true stops the start."),
    k("level-name", Kind::Text, "world", "Name of the world folder inside the profile folder."),
    k("level-seed", Kind::Text, "", "Seed of a new world: empty or 0 = random, a number, else the text's hash."),
    k("level-type", Kind::Choice(LEVEL_TYPE), "DEFAULT", "World type of a new world."),
    k("generator-settings", Kind::Text, "", "Superflat preset of a new FLAT world."),
    k("generate-structures", Kind::Bool, "true", "Villages, strongholds, mineshafts, temples in new chunks."),
    k("gamemode", Kind::Choice(GAMEMODE), "0", "Default game mode of a new player."),
    k("force-gamemode", Kind::Bool, "false", "A returning player is put into the default game mode."),
    k("difficulty", Kind::Choice(DIFFICULTY), "1", "Difficulty."),
    k("hardcore", Kind::Bool, "false", "Hardcore (only for a new world)."),
    k("pvp", Kind::Bool, "true", "Players can hurt each other."),
    k("allow-flight", Kind::Bool, "false", "Players may fly in survival (otherwise kicked for flying)."),
    k("allow-nether", Kind::Bool, "true", "The Nether can be entered."),
    k("spawn-animals", Kind::Bool, "true", "Animals spawn."),
    k("spawn-monsters", Kind::Bool, "true", "Monsters spawn."),
    k("spawn-npcs", Kind::Bool, "true", "Villagers spawn."),
    k("spawn-protection", Kind::Int(0, 1000), "16", "Radius around the world spawn in which only operators build."),
    k("view-distance", Kind::Int(3, 80), "10", "Chunks sent around a player, up to 80 (vanilla stops at 15)."),
    k("max-build-height", Kind::Int(64, 256), "256", "Build height."),
    k("op-permission-level", Kind::Int(1, 4), "4", "Permission level of operators."),
    k("player-idle-timeout", Kind::Int(0, 100000), "0", "Minutes of idling before a player is kicked (0 = never)."),
    k("enable-command-block", Kind::Bool, "false", "Command blocks run."),
    k("texture-pack", Kind::Text, "", "Texture pack URL offered at login."),
    k("snooper-enabled", Kind::Bool, "true", "Vanilla's snooper switch (this server sends nothing)."),
    k("enable-rcon", Kind::Bool, "false", "Remote console (needs rcon.password)."),
    k("rcon.port", Kind::Int(1, 65535), "25575", "RCON TCP port (default server-port + 10 when unset)."),
    k("rcon.password", Kind::Secret, "", "RCON password; empty keeps RCON off."),
    k("enable-query", Kind::Bool, "false", "GameSpy 4 query listener."),
    k("query.port", Kind::Int(1, 65535), "25565", "Query UDP port (default server-port)."),
];

/// The extension keys: the registry's server rows (`Side::Dedicated`, and the server key of each `Side::Integrated` row), in registry
/// order, except the vanilla keys (`view-distance` is the integrated server's view distance and lives in `KEYS`). The default is in the
/// server's words: a registry toggle says `on` / `off`, `server.properties` says `true` / `false`.
pub fn extension_rows() -> Vec<ExtensionRow> {
    mc_settings::SETTINGS
        .iter()
        .filter_map(|s| {
            // a hidden row (Sonar Block until it is built) stays out of the Manager; the server still reads its key
            if s.shown == mc_settings::Shown::FileOnly {
                return None;
            }
            let key = match s.side {
                mc_settings::Side::Dedicated => s.key,
                mc_settings::Side::Integrated { server_key } => server_key,
                mc_settings::Side::Client => return None,
            };
            if KEYS.iter().any(|k| k.key == key) {
                return None;
            }
            let kind = match s.control {
                mc_settings::Control::Toggle => Kind::Bool,
                // (a low notch whose file value is 0, such as Auto, widens the range down to 0)
                mc_settings::Control::Slider { min, max, low, .. } => Kind::Int(if low.and_then(|e| e.file_value()) == Some("0") { 0 } else { min }, max),
                mc_settings::Control::Choice(list) => Kind::Choice(list),
                other => panic!("{key}: a server row is a toggle, a slider or a choice, not {other:?}"),
            };
            let default = server_default(s);
            let default = match kind {
                Kind::Bool => {
                    if default == "on" || default == "true" {
                        "true"
                    } else {
                        "false"
                    }
                }
                _ => default,
            };
            let parent = s.parent.and_then(mc_settings::setting).map(|p| match p.side {
                mc_settings::Side::Integrated { server_key } => server_key,
                _ => p.key,
            });
            Some(ExtensionRow { def: KeyDef { key, kind, default, help: s.hint }, label: s.label, parent })
        })
        .collect()
}

/// The default a dedicated server row shows and writes for a new profile, in the registry's words: the registry's own, or the server's
/// (`mc_settings::SERVER_DIFFERENCES`).
pub fn server_default(s: &mc_settings::Setting) -> &'static str {
    let registry = s.default_value(false, true).unwrap_or_else(|| panic!("{}: a server row has a default", s.key));
    mc_settings::SERVER_DIFFERENCES.iter().find(|d| d.0 == s.key).map_or(registry, |d| d.1)
}

/// A key of the table or an extension row, by its file key.
pub fn find(key: &str) -> Option<KeyDef> {
    KEYS.iter().copied().find(|d| d.key == key).or_else(|| extension_rows().into_iter().map(|r| r.def).find(|d| d.key == key))
}

/// Does `value` suit the key's kind? (`None` = yes, else what is wrong.)
pub fn check(def: &KeyDef, value: &str) -> Option<String> {
    match def.kind {
        Kind::Bool => (!value.eq_ignore_ascii_case("true") && !value.eq_ignore_ascii_case("false")).then(|| "Not true or false: the server reads it as false.".to_string()),
        Kind::Int(lo, hi) => match value.parse::<i32>() {
            Ok(v) if (lo..=hi).contains(&v) => None,
            Ok(_) => Some(format!("Outside {lo}..{hi}.")),
            Err(_) => Some("Not a number: the server uses its default.".to_string()),
        },
        Kind::Choice(list) => (!list.iter().any(|(v, _)| *v == value)).then(|| "Not one of the usual values.".to_string()),
        Kind::Text | Kind::Secret => None,
    }
}

// ------------------------------------------------------------------------------------------------ the file

#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    /// A comment or blank line (one physical line).
    Other(String),
    /// A key with its value; `raw` are the physical lines it came from (a continued line has several).
    Entry { key: String, value: String, raw: Vec<String> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PropsFile {
    lines: Vec<Line>,
    eol: &'static str,
    final_eol: bool,
}

impl Default for PropsFile {
    fn default() -> Self {
        Self { lines: Vec::new(), eol: if cfg!(windows) { "\r\n" } else { "\n" }, final_eol: true }
    }
}

impl PropsFile {
    /// Parses the bytes of a file (each byte one character, as `Properties.load(InputStream)` reads them).
    pub fn parse(bytes: &[u8]) -> Self {
        let text: String = bytes.iter().map(|&b| b as char).collect();
        let eol = if text.contains("\r\n") { "\r\n" } else if text.contains('\n') || !cfg!(windows) { "\n" } else { "\r\n" };
        let final_eol = text.is_empty() || text.ends_with('\n') || text.ends_with('\r');
        let physical: Vec<&str> = {
            let mut v: Vec<&str> = text.split(['\n']).map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
            if text.is_empty() || final_eol {
                v.pop(); // the empty piece after the last line end
            }
            v
        };
        let mut lines = Vec::new();
        let mut i = 0;
        while i < physical.len() {
            let first = physical[i];
            i += 1;
            let trimmed = first.trim_start_matches([' ', '\t', '\x0c']);
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
                lines.push(Line::Other(first.to_string()));
                continue;
            }
            let mut raw = vec![first.to_string()];
            let mut logical = trimmed.to_string();
            while ends_with_odd_backslashes(&logical) && i < physical.len() {
                logical.pop();
                let next = physical[i];
                i += 1;
                raw.push(next.to_string());
                logical.push_str(next.trim_start_matches([' ', '\t', '\x0c']));
            }
            if ends_with_odd_backslashes(&logical) {
                logical.pop();
            }
            let (key, value) = split_entry(&logical);
            lines.push(Line::Entry { key, value, raw });
        }
        Self { lines, eol, final_eol }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = String::new();
        let n = self.lines.len();
        for (i, l) in self.lines.iter().enumerate() {
            let phys: Vec<&str> = match l {
                Line::Other(s) => vec![s.as_str()],
                Line::Entry { raw, .. } => raw.iter().map(|s| s.as_str()).collect(),
            };
            for (j, p) in phys.iter().enumerate() {
                out.push_str(p);
                if i + 1 < n || j + 1 < phys.len() || self.final_eol {
                    out.push_str(self.eol);
                }
            }
        }
        out.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect()
    }

    pub fn load(path: &std::path::Path) -> std::io::Result<Self> {
        Ok(Self::parse(&std::fs::read(path)?))
    }

    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        mc_settings::file::write_atomic_bytes(path, &self.to_bytes())
    }

    /// The value of a key (the last one when it is repeated, as `Properties` keeps the last).
    pub fn get(&self, key: &str) -> Option<&str> {
        self.lines.iter().rev().find_map(|l| match l {
            Line::Entry { key: k, value, .. } if k == key => Some(value.as_str()),
            _ => None,
        })
    }

    pub fn contains(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Sets a key: the line of the last occurrence is rewritten (nothing changes when the value is the same), else a line is appended.
    pub fn set(&mut self, key: &str, value: &str) {
        let line = Line::Entry { key: key.to_string(), value: value.to_string(), raw: vec![format!("{}={}", escape(key, true), escape(value, false))] };
        if let Some(slot) = self.lines.iter_mut().rev().find(|l| matches!(l, Line::Entry { key: k, .. } if k == key)) {
            if matches!(slot, Line::Entry { value: v, .. } if v == value) {
                return;
            }
            *slot = line;
        } else {
            self.lines.push(line);
            self.final_eol = true;
        }
    }

    /// Removes every line of the key.
    pub fn remove(&mut self, key: &str) {
        self.lines.retain(|l| !matches!(l, Line::Entry { key: k, .. } if k == key));
    }

    /// The `(key, value)` pairs in file order.
    pub fn entries(&self) -> Vec<(&str, &str)> {
        self.lines
            .iter()
            .filter_map(|l| match l {
                Line::Entry { key, value, .. } => Some((key.as_str(), value.as_str())),
                _ => None,
            })
            .collect()
    }

    /// The keys that are not in [`KEYS`] (a key of a newer extension, a plugin-style key), each once, in file order.
    pub fn unknown_keys(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for (k, _) in self.entries() {
            if find(k).is_none() && !v.iter().any(|x| x == k) {
                v.push(k.to_string());
            }
        }
        v
    }
}

fn ends_with_odd_backslashes(s: &str) -> bool {
    s.chars().rev().take_while(|&c| c == '\\').count() % 2 == 1
}

/// Splits a logical line into the unescaped key and value (`Properties.load`).
fn split_entry(line: &str) -> (String, String) {
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    let mut escaped = false;
    while i < chars.len() {
        let c = chars[i];
        if !escaped && (c == '=' || c == ':' || c == ' ' || c == '\t' || c == '\x0c') {
            break;
        }
        escaped = !escaped && c == '\\';
        i += 1;
    }
    let key: String = chars[..i].iter().collect();
    // skip the separator: whitespace, one `=` or `:`, whitespace
    while i < chars.len() && matches!(chars[i], ' ' | '\t' | '\x0c') {
        i += 1;
    }
    if i < chars.len() && matches!(chars[i], '=' | ':') {
        i += 1;
    }
    while i < chars.len() && matches!(chars[i], ' ' | '\t' | '\x0c') {
        i += 1;
    }
    let value: String = chars[i..].iter().collect();
    (unescape(&key), unescape(&value))
}

fn unescape(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out: Vec<u16> = Vec::new();
    let mut i = 0;
    let push = |out: &mut Vec<u16>, c: char| {
        let mut b = [0u16; 2];
        out.extend_from_slice(c.encode_utf16(&mut b));
    };
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        if c != '\\' || i >= chars.len() {
            push(&mut out, c);
            continue;
        }
        let e = chars[i];
        i += 1;
        match e {
            'u' => {
                let hex: String = chars[i..chars.len().min(i + 4)].iter().collect();
                match u16::from_str_radix(&hex, 16) {
                    Ok(u) if hex.len() == 4 => {
                        out.push(u);
                        i += 4;
                    }
                    _ => push(&mut out, 'u'),
                }
            }
            't' => push(&mut out, '\t'),
            'n' => push(&mut out, '\n'),
            'r' => push(&mut out, '\r'),
            'f' => push(&mut out, '\x0c'),
            other => push(&mut out, other),
        }
    }
    String::from_utf16_lossy(&out)
}

/// `Properties.saveConvert`.
fn escape(s: &str, escape_space: bool) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        match c {
            ' ' if escape_space || i == 0 => out.push_str("\\ "),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\x0c' => out.push_str("\\f"),
            '=' | ':' | '#' | '!' => {
                out.push('\\');
                out.push(c);
            }
            c if (' '..='~').contains(&c) => out.push(c),
            c => {
                let mut b = [0u16; 2];
                for u in c.encode_utf16(&mut b) {
                    out.push_str(&format!("\\u{u:04X}"));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SAVE-FIX-D F12: a write that fails (the temporary file cannot be made) leaves the old properties whole.
    #[test]
    fn a_failing_save_leaves_the_old_properties_whole() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("server.properties");
        std::fs::write(&path, b"level-name=mine\nmotd=keep\n").unwrap();
        std::fs::create_dir(d.path().join("server.properties.tmp")).unwrap();
        let mut p = PropsFile::load(&path).unwrap();
        p.set("level-name", "other");
        assert!(p.save(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"level-name=mine\nmotd=keep\n");
        std::fs::remove_dir(d.path().join("server.properties.tmp")).unwrap();
        p.save(&path).unwrap();
        assert_eq!(PropsFile::load(&path).unwrap().get("level-name"), Some("other"));
        assert!(!d.path().join("server.properties.tmp").exists());
    }

    const SAMPLE: &str = "#Minecraft server properties\r\n#Mon Oct 19 10:00:00 UTC 2026\r\nspawn-protection=16\r\nmotd=Hello\\: world\r\n\r\n# my note\r\ncustom-key = kept as it is\r\ngenerator-settings=3;minecraft\\:bedrock\r\nlevel-name=world";

    #[test]
    fn hidden_rows_stay_out_of_the_extension_list() {
        let rows = extension_rows();
        assert!(!rows.iter().any(|r| r.def.key == "sonar-block"), "Sonar Block is hidden");
        for r in &rows {
            let s = mc_settings::SETTINGS.iter().find(|s| match s.side {
                mc_settings::Side::Dedicated => s.key == r.def.key,
                mc_settings::Side::Integrated { server_key } => server_key == r.def.key,
                mc_settings::Side::Client => false,
            });
            assert!(s.is_some_and(|s| s.shown != mc_settings::Shown::FileOnly), "{} is listed but hidden", r.def.key);
        }
    }

    #[test]
    fn an_untouched_file_round_trips_byte_for_byte() {
        let f = PropsFile::parse(SAMPLE.as_bytes());
        assert_eq!(f.to_bytes(), SAMPLE.as_bytes());
        let with_end = format!("{SAMPLE}\r\n");
        assert_eq!(PropsFile::parse(with_end.as_bytes()).to_bytes(), with_end.as_bytes());
        let latin1 = b"motd=caf\xe9\nx=1\n";
        assert_eq!(PropsFile::parse(latin1).to_bytes(), latin1);
        assert_eq!(PropsFile::parse(b"").to_bytes(), b"");
    }

    #[test]
    fn values_are_unescaped_and_unknown_keys_and_comments_survive_an_edit() {
        let mut f = PropsFile::parse(SAMPLE.as_bytes());
        assert_eq!(f.get("motd"), Some("Hello: world"));
        assert_eq!(f.get("generator-settings"), Some("3;minecraft:bedrock"));
        assert_eq!(f.get("custom-key"), Some("kept as it is"));
        assert_eq!(f.unknown_keys(), vec!["custom-key".to_string()]);
        f.set("spawn-protection", "0");
        f.set("motd", "Hello: world"); // same value: the line is untouched
        f.set("pvp", "false"); // new key: appended
        let text = String::from_utf8(f.to_bytes()).unwrap();
        assert!(text.contains("\r\nspawn-protection=0\r\n"), "{text:?}");
        assert!(text.contains("motd=Hello\\: world\r\n"), "{text:?}");
        assert!(text.contains("# my note\r\ncustom-key = kept as it is\r\n"), "{text:?}");
        assert!(text.ends_with("level-name=world\r\npvp=false\r\n"), "{text:?}");
        assert!(text.starts_with("#Minecraft server properties\r\n#Mon Oct 19"));
        // the new text parses back to the same values
        let g = PropsFile::parse(text.as_bytes());
        assert_eq!(g.get("spawn-protection"), Some("0"));
        assert_eq!(g.get("pvp"), Some("false"));
    }

    #[test]
    fn special_characters_are_written_like_java() {
        let mut f = PropsFile::default();
        f.set("motd", " A=B: #c \u{e9}\u{4e16}");
        let text = String::from_utf8(f.to_bytes()).unwrap();
        assert_eq!(text.trim_end(), "motd=\\ A\\=B\\: \\#c \\u00E9\\u4E16");
        assert_eq!(PropsFile::parse(text.as_bytes()).get("motd"), Some(" A=B: #c \u{e9}\u{4e16}"));
    }

    #[test]
    fn remove_and_repeated_keys_and_continued_lines() {
        let f0 = PropsFile::parse(b"a=1\na=2\nlong=ab\\\n   cd\nb:3\nc 4\n");
        assert_eq!(f0.get("a"), Some("2"), "the last one wins");
        assert_eq!(f0.get("long"), Some("abcd"));
        assert_eq!(f0.get("b"), Some("3"));
        assert_eq!(f0.get("c"), Some("4"));
        assert_eq!(f0.to_bytes(), b"a=1\na=2\nlong=ab\\\n   cd\nb:3\nc 4\n");
        let mut f = f0.clone();
        f.remove("a");
        assert_eq!(f.get("a"), None);
        assert_eq!(f.to_bytes(), b"long=ab\\\n   cd\nb:3\nc 4\n");
    }

    /// The registry key a server row edits: its own key (`Dedicated`) or its server key (`Integrated`).
    fn server_key_of(s: &mc_settings::Setting) -> &'static str {
        match s.side {
            mc_settings::Side::Dedicated => s.key,
            mc_settings::Side::Integrated { server_key } => server_key,
            mc_settings::Side::Client => panic!("{} is not a server row", s.key),
        }
    }

    /// SET-6: the extension rows are the registry's server rows (`Dedicated`, and the server key of each `Integrated` row) minus the vanilla
    /// keys, in registry order: same key, the registry's label and hint, the same default in the file's words (on / off -> true / false).
    #[test]
    fn the_extension_rows_are_the_registrys_server_rows() {
        let rows = extension_rows();
        let server: Vec<&mc_settings::Setting> =
            mc_settings::SETTINGS.iter().filter(|s| s.side != mc_settings::Side::Client && s.shown != mc_settings::Shown::FileOnly && !KEYS.iter().any(|k| k.key == server_key_of(s))).collect();
        let keys: Vec<&str> = rows.iter().map(|r| r.def.key).collect();
        assert_eq!(keys, server.iter().map(|s| server_key_of(s)).collect::<Vec<_>>());
        // 8 extension rows before the mob caps; the 7 mob-cap rows (SPAWN-FIX), the DMD row (DMD-1), modern-trapdoors the three world gen rows (WG-A4, WG-D2) and content-packs (ST-3) make 21; the Backports master switch and its 28 server rows (BP-0) make 50; `bp_baby_zombies` (its server row, BP-BABY) makes 51; the mob rules (ENDER-GRIEF, SNOWGOLEM-DMG) make 53; `serve-client-updates` (SRV-UPDATE) makes 54; `stats-survival-only` (STATS-SURVIVAL) makes 55; `breakable-bedrock` (BEDROCK-TNT) makes 56; `chunk-send-rate` (chunk-load-speed) makes 57; `bp-dust-dots` (BP-DUST) makes 58; `bp-air-refill` (BP-AIR) makes 59; `spectator-mode` (SPECTATOR) makes 60; `illumination-enchant` (LIGHT-HELMET) makes 61; the five `voice-*` rows (VOICE V2) make 67 with the one before them; `ca-enabled` (CUSTOM-ART A1) makes one more; `ca-uploads`, `ca-quota-mb` and `ca-rate-kbps` (CUSTOM-ART A2) make 71; `voice-groups` and `voice-group-cross-dimension` (VOICE V4) make 73; `bp-dispenser-jukebox` makes 74; `ca-max-disc-secs` (CUSTOM-ART A5) makes 75; the Deep cap (`deep-mob-cap` and its four caps, DEEP-CAP) makes 80; `dormant-mobs` and `crowd-push-cap` (DORMANT-MOBS) make 82; ART-MANAGE M1 replaces `ca-quota-mb` with seven rows (+6); ART-MANAGE M2 adds `ca-fetch-timeout`, `ca-fallback-painting` and `ca-fallback-disc` (+3) (83 and 85 with the rows of other slices); `lod-server-cache` (LOD-SERVER-CACHE) makes one more
        for (row, s) in rows.iter().zip(&server) {
            assert_eq!(row.label, s.label, "{}", row.def.key);
            assert_eq!(row.def.help, s.hint, "{}", row.def.key);
            // the tooltip of every row: the registry's one-sentence hint, never empty (the manager shows it always, no Option Hints switch)
            assert!(!row.def.help.trim().is_empty(), "{} has no hint for its tooltip", row.def.key);
            let registry_default = server_default(s);
            let want = match s.control {
                mc_settings::Control::Toggle => {
                    if registry_default == "on" || registry_default == "true" {
                        "true"
                    } else {
                        "false"
                    }
                }
                _ => registry_default,
            };
            assert_eq!(row.def.default, want, "default of {}", row.def.key);
            assert!(check(&row.def, row.def.default).is_none(), "default of {} fails its own check", row.def.key);
        }
        // the defaults the server has always had (no behaviour change)
        let default = |k: &str| find(k).unwrap().default;
        assert_eq!(default("max-lod-render-distance"), "0");
        assert_eq!(default("simulation-distance"), "7");
        assert_eq!(default("monster-spawn-max-light"), "7");
        assert_eq!(default("mob-cap-monsters"), "70");
        assert_eq!(default("mob-cap-split-monsters"), "false");
        assert_eq!(default("mob-cap-animals"), "10");
        assert_eq!(default("mob-cap-water"), "5");
        assert_eq!(default("server-relight"), "true");
        assert_eq!(default("share-skins"), "true");
        assert_eq!(default("enchanting-rework"), "false");
        assert_eq!(default("announce-achievements"), "false");
        assert_eq!(default("worldgen"), "false");
        assert_eq!(default("worldgen-preset"), "vanilla");
        assert_eq!(default("worldgen-height"), "vanilla");
        // the dedicated default is the registry's: on (a new profile says true)
        assert_eq!(default("stats-survival-only"), "true");
        assert_eq!(default("fix-traveller-position"), "true");
        assert_eq!(default("spectator-mode"), "true");
        assert_eq!(mc_settings::setting("stats_survival_only").unwrap().default_value(false, true), Some("on"));
        // BEDROCK-TNT: the dedicated default is on (the registry's own, so no SERVER_DIFFERENCES row), the core's bedrock_tnt stays None
        assert_eq!(default("breakable-bedrock"), "true");
        assert_eq!(find("share-skins").unwrap().kind, Kind::Bool);
        assert_eq!(find("simulation-distance").unwrap().kind, Kind::Int(1, 15));
        // every server key the registry names is a row here or a vanilla key
        let hidden: Vec<&str> = mc_settings::SETTINGS
            .iter()
            .filter(|s| s.shown == mc_settings::Shown::FileOnly)
            .filter_map(|s| match s.side {
                mc_settings::Side::Dedicated => Some(s.key),
                mc_settings::Side::Integrated { server_key } => Some(server_key),
                mc_settings::Side::Client => None,
            })
            .collect();
        for k in mc_settings::server_keys().into_iter().filter(|k| !hidden.contains(k)) {
            assert!(find(k).is_some(), "{k} is in mc-settings but is neither a vanilla key nor a row here");
        }
    }

    #[test]
    fn the_key_table_and_the_extension_rows_have_no_duplicates() {
        let keys: Vec<&str> = KEYS.iter().map(|d| d.key).chain(extension_rows().iter().map(|r| r.def.key)).collect();
        for (i, a) in keys.iter().enumerate() {
            assert!(!keys[i + 1..].contains(a), "{a}");
        }
        for key in ["max-lod-render-distance", "enable-rcon", "enable-query", "simulation-distance", "monster-spawn-max-light", "mob-cap-monsters", "mob-cap-split-monsters", "mob-cap-monsters-surface", "mob-cap-monsters-underground", "mob-cap-animals", "mob-cap-ambient", "mob-cap-water", "server-relight", "announce-achievements", "stats-survival-only", "enchanting-rework", "modern-trapdoors", "enderman-griefing", "snow-golem-damage"] {
            assert!(find(key).is_some(), "{key}");
        }
        for a in KEYS.iter() {
            assert!(check(a, a.default).is_none() || a.kind == Kind::Secret, "default of {} fails its own check", a.key);
        }
        assert!(check(&find("view-distance").unwrap(), "x").is_some());
        assert!(check(&find("pvp").unwrap(), "maybe").is_some());
    }
}
