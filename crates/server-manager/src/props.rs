//! `server.properties`: a line-preserving editor (comments, blank lines, unknown keys and untouched lines stay byte for byte)
//! and the table of the keys the server knows (vanilla 1.6.4 and this port's extensions).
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

pub struct KeyDef {
    pub key: &'static str,
    pub kind: Kind,
    pub default: &'static str,
    /// Not in vanilla 1.6.4: a key of this port's server (it ignores nothing, but vanilla servers do not know it).
    pub extension: bool,
    pub help: &'static str,
}

const fn k(key: &'static str, kind: Kind, default: &'static str, help: &'static str) -> KeyDef {
    KeyDef { key, kind, default, extension: false, help }
}

const fn ext(key: &'static str, kind: Kind, default: &'static str, help: &'static str) -> KeyDef {
    KeyDef { key, kind, default, extension: true, help }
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
    k("view-distance", Kind::Int(3, 32), "10", "Chunks sent around a player. Vanilla stops at 15; above that needs extended-view-distance=true."),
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
    ext("extended-view-distance", Kind::Bool, "false", "Extension: lets view-distance go up to 32 (vanilla: 15). Costs memory, chunk generation and bandwidth per player."),
    ext("max-lod-render-distance", Kind::Int(0, 80), "0", "Extension: groundwork for a level-of-detail renderer; stored, nothing uses it yet (0 = off)."),
    ext("simulation-distance", Kind::Int(1, 15), "7", "Extension: chunks around a player that tick and spawn mobs (vanilla: 7)."),
    ext("monster-spawn-max-light", Kind::Int(0, 15), "7", "Extension: hostile mobs spawn only where the block light (torches, lava; not the sky) is at most this (vanilla: no such limit; 7 = vanilla, 0 = no block light at all, the night surface still works)."),
    ext("mob-cap-monsters", Kind::Int(0, 1000), "70", "Extension: hostile mobs per 17x17-chunk player area before natural spawning stops (vanilla: 70). Replaced by the two pools below when the split is on."),
    ext("mob-cap-split-monsters", Kind::Bool, "false", "Extension: count hostile mobs in two pools, those that can see the sky and those under blocks, each with its own cap (off: vanilla's single cap)."),
    ext("mob-cap-monsters-surface", Kind::Int(0, 1000), "70", "Extension: with the split on, the cap of hostile mobs that can see the sky."),
    ext("mob-cap-monsters-underground", Kind::Int(0, 1000), "70", "Extension: with the split on, the cap of hostile mobs under blocks (caves, dungeons)."),
    ext("mob-cap-animals", Kind::Int(0, 1000), "10", "Extension: passive animals per 17x17-chunk player area before natural spawning stops (vanilla: 10)."),
    ext("mob-cap-ambient", Kind::Int(0, 1000), "15", "Extension: ambient mobs (bats) per 17x17-chunk player area before natural spawning stops (vanilla: 15)."),
    ext("mob-cap-water", Kind::Int(0, 1000), "5", "Extension: water creatures (squid) per 17x17-chunk player area before natural spawning stops (vanilla: 5)."),
    ext("server-relight", Kind::Bool, "false", "Extension: the server repairs the stale light vanilla leaves (dark caves, seams at chunk edges) and resends it, so vanilla clients see it too. Changes mob spawning / grass / snow where light was wrong."),
    ext("share-skins", Kind::Bool, "true", "Extension: Rust-client players see each other's skins (vanilla clients never do)."),
    ext("enchanting-rework", Kind::Bool, "false", "Extension: reworks the enchanting table, the anvil and repair costs (parameters in enchanting-rework.properties next to server.properties, written on first start). Off: vanilla."),
    ext("announce-achievements", Kind::Bool, "false", "Extension: when a player earns an achievement for the first time, the chat tells everyone (\"<player> has just earned the achievement [X]\"). Off: vanilla, no line."),
];

pub fn find(key: &str) -> Option<&'static KeyDef> {
    KEYS.iter().find(|d| d.key == key)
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
        std::fs::write(path, self.to_bytes())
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

    const SAMPLE: &str = "#Minecraft server properties\r\n#Mon Oct 19 10:00:00 UTC 2026\r\nspawn-protection=16\r\nmotd=Hello\\: world\r\n\r\n# my note\r\ncustom-key = kept as it is\r\ngenerator-settings=3;minecraft\\:bedrock\r\nlevel-name=world";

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

    /// SET-1: every extension key of this table is a row of the `mc-settings` registry (a dedicated-only setting or the server key of an integrated
    /// one), with the same default; and the registry names no server key this table lacks.
    #[test]
    fn the_extension_keys_are_the_registrys_server_keys() {
        let registry = mc_settings::server_keys();
        for d in KEYS.iter().filter(|d| d.extension) {
            assert!(registry.contains(&d.key), "{} is an extension key here but not in mc-settings (add a row to crates/mc-settings/src/registry.rs)", d.key);
            // (the dedicated-only rows carry the server's default; an integrated row's default is the single-player one, the same number)
            let row = mc_settings::SETTINGS.iter().find(|s| s.key == d.key || matches!(s.side, mc_settings::Side::Integrated { server_key } if server_key == d.key)).unwrap();
            let default = row.default_value(false, true).unwrap();
            let same = match d.kind {
                Kind::Bool => (default == "on" || default == "true") == (d.default == "true"),
                _ => default == d.default,
            };
            assert!(same, "default of {}: the table says {:?}, mc-settings {default:?}", d.key, d.default);
        }
        for k in &registry {
            // (view-distance is a vanilla key; the integrated server's view distance maps to it)
            assert!(find(k).is_some_and(|d| d.extension || *k == "view-distance"), "{k} is in mc-settings but is no extension key here");
        }
    }

    #[test]
    fn the_key_table_has_the_extension_keys_and_no_duplicates() {
        for key in ["extended-view-distance", "max-lod-render-distance", "enable-rcon", "enable-query", "simulation-distance", "monster-spawn-max-light", "mob-cap-monsters", "mob-cap-split-monsters", "mob-cap-monsters-surface", "mob-cap-monsters-underground", "mob-cap-animals", "mob-cap-ambient", "mob-cap-water", "server-relight", "announce-achievements", "enchanting-rework"] {
            assert!(find(key).is_some(), "{key}");
        }
        assert!(find("extended-view-distance").unwrap().extension && !find("pvp").unwrap().extension);
        for (i, a) in KEYS.iter().enumerate() {
            assert!(KEYS[i + 1..].iter().all(|b| b.key != a.key), "{}", a.key);
            assert!(check(a, a.default).is_none() || a.kind == Kind::Secret, "default of {} fails its own check", a.key);
        }
        assert!(check(find("view-distance").unwrap(), "x").is_some());
        assert!(check(find("pvp").unwrap(), "maybe").is_some());
    }
}
