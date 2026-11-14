//! `server.properties`: `net.minecraft.server.dedicated.ServerProperties` over `java.util.Properties` (JDK 8), bug-for-bug.
//!
//! - The file is read as ISO-8859-1 with `Properties.load`'s rules (comment lines, `=` / `:` / white space between key and
//!   value, backslash escapes and continuation lines).
//! - `getString` / `getInt` / `getBoolean` write a missing key back with its default and save the file at once, so the file
//!   a server leaves behind lists every property the server read, with the value it used.
//! - `Properties.store` writes `#Minecraft server properties`, `#<date>`, then the entries in `Hashtable` order (the JDK 8
//!   `Properties` is a `Hashtable` of 11 buckets that grows to `2n + 1` at 75 %): [`JavaTable`] has the same buckets, so the
//!   file's line order is the original's. The date line is in UTC (the original's is in the local time zone).
//!
//! One deliberate difference: a file `Properties.load` cannot read (a malformed `\u` escape) makes the original print
//! "Failed to load" and then overwrite the file with what it had read so far; this refuses to start instead of
//! destroying the owner's settings ([`ServerProperties::load`] returns the error).

use mc_jvm::JString;
use std::path::{Path, PathBuf};

/// The buckets of a JDK 8 `java.util.Hashtable<String, String>`, to enumerate the entries in its order.
#[derive(Clone, Debug)]
pub struct JavaTable {
    /// Each bucket's chain, head first.
    buckets: Vec<Vec<(String, String)>>,
    count: usize,
    threshold: usize,
}

impl Default for JavaTable {
    fn default() -> Self {
        Self::new()
    }
}

fn hash_of(key: &str) -> i32 {
    JString::from(key).hash_code()
}

fn index_of(hash: i32, len: usize) -> usize {
    ((hash & 0x7FFF_FFFF) as usize) % len
}

impl JavaTable {
    /// `new Hashtable()`: 11 buckets, load factor 0.75 (threshold 8).
    pub fn new() -> Self {
        Self { buckets: vec![Vec::new(); 11], count: 0, threshold: 8 }
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        let i = index_of(hash_of(key), self.buckets.len());
        self.buckets[i].iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// `Hashtable.put`: an existing key keeps its place; a new one goes to the head of its bucket (after a `rehash` when the
    /// table is at its threshold).
    pub fn put(&mut self, key: &str, value: &str) {
        let hash = hash_of(key);
        let i = index_of(hash, self.buckets.len());
        if let Some(e) = self.buckets[i].iter_mut().find(|(k, _)| k == key) {
            e.1 = value.to_string();
            return;
        }
        if self.count >= self.threshold {
            self.rehash();
        }
        let i = index_of(hash, self.buckets.len());
        self.buckets[i].insert(0, (key.to_string(), value.to_string()));
        self.count += 1;
    }

    /// `Hashtable.rehash`: `2n + 1` buckets; the old buckets from the last to the first, each chain from its head, every entry
    /// pushed on the head of its new bucket.
    fn rehash(&mut self) {
        let old_cap = self.buckets.len();
        let new_cap = old_cap * 2 + 1;
        self.threshold = (new_cap as f32 * 0.75) as usize;
        let mut new: Vec<Vec<(String, String)>> = vec![Vec::new(); new_cap];
        for i in (0..old_cap).rev() {
            for (k, v) in std::mem::take(&mut self.buckets[i]) {
                let j = index_of(hash_of(&k), new_cap);
                new[j].insert(0, (k, v));
            }
        }
        self.buckets = new;
    }

    /// `Hashtable.keys()` order: the last bucket first, each chain from its head.
    pub fn entries(&self) -> impl Iterator<Item = &(String, String)> {
        self.buckets.iter().rev().flat_map(|b| b.iter())
    }
}

/// `Properties.load(InputStream)`: the bytes as ISO-8859-1. `Err` for the one input the JDK rejects (`\u` followed by fewer
/// than four hex digits: `IllegalArgumentException`).
pub fn parse_properties(bytes: &[u8]) -> Result<Vec<(String, String)>, String> {
    // logical lines: comment lines and blank lines dropped, continuation lines joined
    let chars: Vec<char> = bytes.iter().map(|&b| b as char).collect();
    let mut lines: Vec<Vec<char>> = Vec::new();
    let mut i = 0;
    let n = chars.len();
    let is_ws = |c: char| c == ' ' || c == '\t' || c == '\u{c}';
    while i < n {
        // skip the white space before a line; an empty line is skipped
        while i < n && is_ws(chars[i]) {
            i += 1;
        }
        if i >= n {
            break;
        }
        if chars[i] == '\n' || chars[i] == '\r' {
            i += 1;
            continue;
        }
        // a comment line runs to the line end
        if chars[i] == '#' || chars[i] == '!' {
            while i < n && chars[i] != '\n' && chars[i] != '\r' {
                i += 1;
            }
            continue;
        }
        // a logical line: ends at a line terminator not preceded by an odd number of backslashes
        let mut line = Vec::new();
        loop {
            let mut backslashes = 0;
            let start = line.len();
            while i < n && chars[i] != '\n' && chars[i] != '\r' {
                if chars[i] == '\\' {
                    backslashes += 1;
                } else {
                    backslashes = 0;
                }
                line.push(chars[i]);
                i += 1;
            }
            let continued = backslashes % 2 == 1 && i < n;
            if !continued {
                let _ = start;
                break;
            }
            // drop the backslash, skip the terminator (\r\n is one) and the next line's leading white space
            line.pop();
            if chars[i] == '\r' && i + 1 < n && chars[i + 1] == '\n' {
                i += 1;
            }
            i += 1;
            while i < n && is_ws(chars[i]) {
                i += 1;
            }
        }
        lines.push(line);
    }
    let mut out = Vec::new();
    for line in lines {
        // key: up to an unescaped '=', ':' or white space
        let len = line.len();
        let mut key_len = 0;
        let mut value_start = len;
        let mut has_sep = false;
        let mut preceding_backslash = false;
        while key_len < len {
            let c = line[key_len];
            if (c == '=' || c == ':') && !preceding_backslash {
                value_start = key_len + 1;
                has_sep = true;
                break;
            } else if is_ws(c) && !preceding_backslash {
                value_start = key_len + 1;
                break;
            }
            preceding_backslash = if c == '\\' { !preceding_backslash } else { false };
            key_len += 1;
        }
        while value_start < len {
            let c = line[value_start];
            if !is_ws(c) {
                if !has_sep && (c == '=' || c == ':') {
                    has_sep = true;
                } else {
                    break;
                }
            }
            value_start += 1;
        }
        let key = load_convert(&line[..key_len])?;
        let value = load_convert(&line[value_start.min(len)..])?;
        out.push((key, value));
    }
    Ok(out)
}

/// `Properties.loadConvert`: `\uXXXX`, `\t`, `\r`, `\n`, `\f`; any other `\c` is `c`; a lone trailing backslash is dropped.
fn load_convert(s: &[char]) -> Result<String, String> {
    let mut units: Vec<u16> = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        i += 1;
        if c != '\\' {
            units.push(c as u16);
            continue;
        }
        if i >= s.len() {
            break;
        }
        let c = s[i];
        i += 1;
        if c == 'u' {
            let mut value: u32 = 0;
            for _ in 0..4 {
                let d = s.get(i).and_then(|h| h.to_digit(16)).ok_or_else(|| "Malformed \\uxxxx encoding.".to_string())?;
                i += 1;
                value = (value << 4) + d;
            }
            units.push(value as u16);
        } else {
            units.push(match c {
                't' => '\t',
                'r' => '\r',
                'n' => '\n',
                'f' => '\u{c}',
                other => other,
            } as u16);
        }
    }
    Ok(String::from_utf16_lossy(&units))
}

/// `Properties.saveConvert(s, escapeSpace, escUnicode = true)`.
fn save_convert(s: &str, escape_space: bool) -> String {
    let mut out = String::new();
    for (idx, u) in s.encode_utf16().enumerate() {
        let c = u as u32;
        if c > 61 && c < 127 {
            if u == b'\\' as u16 {
                out.push_str("\\\\");
            } else {
                out.push(u as u8 as char);
            }
            continue;
        }
        match u {
            0x20 => {
                if idx == 0 || escape_space {
                    out.push('\\');
                }
                out.push(' ');
            }
            0x09 => out.push_str("\\t"),
            0x0A => out.push_str("\\n"),
            0x0D => out.push_str("\\r"),
            0x0C => out.push_str("\\f"),
            0x3D | 0x3A | 0x23 | 0x21 => {
                out.push('\\');
                out.push(u as u8 as char);
            }
            _ => {
                if !(0x20..=0x7e).contains(&c) {
                    out.push_str(&format!("\\u{c:04X}"));
                } else {
                    out.push(u as u8 as char);
                }
            }
        }
    }
    out
}

/// `Integer.parseInt(s)` (radix 10; ASCII digits - the JDK also takes the digits of other scripts).
pub fn java_parse_int(s: &str) -> Option<i32> {
    java_parse_long(s).and_then(|v| i32::try_from(v).ok())
}

/// `Long.parseLong(s)`: an optional `+` / `-`, then at least one digit; no white space; the range of `long`.
pub fn java_parse_long(s: &str) -> Option<i64> {
    let (neg, digits) = match s.as_bytes().first()? {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, s),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // accumulate negatively, as the JDK does, so that Long.MIN_VALUE parses
    let mut acc: i64 = 0;
    for b in digits.bytes() {
        acc = acc.checked_mul(10)?.checked_sub((b - b'0') as i64)?;
    }
    if neg {
        Some(acc)
    } else {
        acc.checked_neg()
    }
}

/// The date line of `Properties.store`: `Date.toString()` (`EEE MMM dd HH:mm:ss zzz yyyy`), here in UTC.
fn date_line(unix_secs: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let days = unix_secs.div_euclid(86_400);
    let secs = unix_secs.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{} {} {:02} {:02}:{:02}:{:02} UTC {}",
        DAYS[days.rem_euclid(7) as usize],
        MONTHS[(m - 1) as usize],
        d,
        secs / 3600,
        secs % 3600 / 60,
        secs % 60,
        y
    )
}

/// `net.minecraft.server.dedicated.ServerProperties`.
pub struct ServerProperties {
    table: JavaTable,
    file: Option<PathBuf>,
}

impl ServerProperties {
    /// No file: the properties of a test or of a server without `server.properties` (nothing is saved).
    pub fn in_memory() -> Self {
        Self { table: JavaTable::new(), file: None }
    }

    /// `new ServerProperties(file, logger)`: loads the file if it exists; else says so and writes the (empty) file.
    pub fn load(file: &Path) -> Result<Self, String> {
        let mut p = Self { table: JavaTable::new(), file: Some(file.to_path_buf()) };
        if file.exists() {
            let bytes = std::fs::read(file).map_err(|e| format!("Failed to load {}: {e}", file.display()))?;
            for (k, v) in parse_properties(&bytes).map_err(|e| format!("Failed to load {}: {e}", file.display()))? {
                p.table.put(&k, &v);
            }
        } else {
            crate::slog!("{} does not exist", file.display());
            crate::slog!("Generating new properties file");
            p.save();
        }
        Ok(p)
    }

    pub fn from_text(bytes: &[u8]) -> Result<Self, String> {
        let mut p = Self::in_memory();
        for (k, v) in parse_properties(bytes)? {
            p.table.put(&k, &v);
        }
        Ok(p)
    }

    pub fn path(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// `Properties.store(out, "Minecraft server properties")` as text (`\r\n` line ends on Windows, as `BufferedWriter.newLine`).
    pub fn store_text(&self, unix_secs: i64) -> String {
        let nl = if cfg!(windows) { "\r\n" } else { "\n" };
        let mut out = format!("#Minecraft server properties{nl}#{}{nl}", date_line(unix_secs));
        for (k, v) in self.table.entries() {
            out.push_str(&save_convert(k, true));
            out.push('=');
            out.push_str(&save_convert(v, false));
            out.push_str(nl);
        }
        out
    }

    /// `save()`: writes the file (a failure is printed, as the original's warning).
    pub fn save(&self) {
        let Some(file) = &self.file else { return };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        // (store() writes every character as ISO-8859-1 or a \u escape: the text is ASCII)
        if let Err(e) = mc_core::atomic_io::write_atomic(file.as_ref(), self.store_text(now).as_bytes()) {
            crate::slog!("Failed to save {}: {e}", file.display());
        }
    }

    /// Whether the key is in the table (nothing is added).
    pub fn contains(&self, key: &str) -> bool {
        self.table.contains_key(key)
    }

    /// `getString`: a missing key is added with the default and the file saved.
    pub fn get_string(&mut self, key: &str, default: &str) -> String {
        if !self.table.contains_key(key) {
            self.table.put(key, default);
            self.save();
        }
        self.table.get(key).unwrap_or(default).to_string()
    }

    /// `getInt`: a value `Integer.parseInt` rejects is replaced by the default (in memory; the file is saved by the next
    /// `getString` of a missing key or `save`).
    pub fn get_int(&mut self, key: &str, default: i32) -> i32 {
        let s = self.get_string(key, &default.to_string());
        match java_parse_int(&s) {
            Some(v) => v,
            None => {
                self.table.put(key, &default.to_string());
                default
            }
        }
    }

    /// `getBoolean`: `Boolean.parseBoolean` (case-insensitive "true"; anything else is false).
    pub fn get_bool(&mut self, key: &str, default: bool) -> bool {
        self.get_string(key, &default.to_string()).eq_ignore_ascii_case("true")
    }

    /// `set(key, value)`: in the table; the file is saved by `save`.
    pub fn set(&mut self, key: &str, value: impl std::fmt::Display) {
        self.table.put(key, &value.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(p: &ServerProperties) -> Vec<String> {
        p.table.entries().map(|(k, _)| k.clone()).collect()
    }

    #[test]
    fn load_follows_properties_load() {
        let text = b"# a comment\n! another\n\n  key1 = value one \nkey2:v2\nkey3 v3\nlong=a\\\n    b\\\nc\nesc=\\u0041\\t\\x\nempty=\nspaced\\ key=1\n";
        let e = parse_properties(text).unwrap();
        let get = |k: &str| e.iter().find(|(kk, _)| kk == k).map(|(_, v)| v.as_str());
        assert_eq!(get("key1"), Some("value one "));
        assert_eq!(get("key2"), Some("v2"));
        assert_eq!(get("key3"), Some("v3"));
        assert_eq!(get("long"), Some("abc"));
        assert_eq!(get("esc"), Some("A\tx"));
        assert_eq!(get("empty"), Some(""));
        assert_eq!(get("spaced key"), Some("1"));
        assert!(parse_properties(b"bad=\\u12\n").is_err());
        // CR LF and CR line ends
        let e = parse_properties(b"a=1\r\nb=2\rc=3").unwrap();
        assert_eq!(e.len(), 3);
        assert_eq!(e[1], ("b".to_string(), "2".to_string()));
    }

    #[test]
    fn numbers_and_booleans_parse_like_java() {
        assert_eq!(java_parse_int("25565"), Some(25565));
        assert_eq!(java_parse_int("+7"), Some(7));
        assert_eq!(java_parse_int("-7"), Some(-7));
        assert_eq!(java_parse_int(" 7"), None);
        assert_eq!(java_parse_int("7 "), None);
        assert_eq!(java_parse_int(""), None);
        assert_eq!(java_parse_int("-"), None);
        assert_eq!(java_parse_int("2147483648"), None);
        assert_eq!(java_parse_int("-2147483648"), Some(i32::MIN));
        assert_eq!(java_parse_long("-9223372036854775808"), Some(i64::MIN));
        assert_eq!(java_parse_long("9223372036854775807"), Some(i64::MAX));
        assert_eq!(java_parse_long("9223372036854775808"), None);
        assert_eq!(java_parse_long("glacier"), None);
        assert_eq!(java_parse_long("1e5"), None);
        let mut p = ServerProperties::in_memory();
        p.set("a", "TrUe");
        p.set("b", "yes");
        p.set("c", "12x");
        assert!(p.get_bool("a", false));
        assert!(!p.get_bool("b", true));
        // a bad number is replaced by the default
        assert_eq!(p.get_int("c", 5), 5);
        assert_eq!(p.table.get("c"), Some("5"));
    }

    #[test]
    fn a_missing_key_is_added_with_its_default() {
        let mut p = ServerProperties::in_memory();
        assert!(!p.contains("pvp"));
        assert!(p.get_bool("pvp", true));
        assert_eq!(p.table.get("pvp"), Some("true"));
        p.set("pvp", false);
        assert!(!p.get_bool("pvp", true));
        assert_eq!(p.get_string("motd", "A Minecraft Server"), "A Minecraft Server");
        assert_eq!(p.get_int("max-players", 20), 20);
    }

    /// The keys vanilla's server reads, in the order it reads them (the 8th, `motd`, is the one with special characters).
    const KEYS: [&str; 31] = [
        "online-mode", "server-ip", "spawn-animals", "spawn-npcs", "pvp", "allow-flight", "texture-pack", "motd", "force-gamemode",
        "player-idle-timeout", "difficulty", "generate-structures", "gamemode", "server-port", "level-name", "level-seed",
        "level-type", "generator-settings", "max-build-height", "enable-query", "enable-rcon", "hardcore", "allow-nether",
        "spawn-monsters", "snooper-enabled", "enable-command-block", "spawn-protection", "op-permission-level", "view-distance",
        "max-players", "white-list",
    ];

    fn filled(n: usize) -> ServerProperties {
        let mut p = ServerProperties::in_memory();
        for (i, k) in KEYS.iter().take(n).enumerate() {
            p.set(k, if i == 7 { " A=B: caf\u{e9} #1\\".to_string() } else { format!("v{}", i + 1) });
        }
        p
    }

    /// `Properties.keys()` as zulu8 (JDK 8) lists it after the first n `setProperty` calls: the table has 11 buckets for 8
    /// entries, 23 from the 9th, 47 from the 18th (the lists were made by `tools/java/PropOrder.java`, run under
    /// `tools/jdk/zulu8`).
    #[test]
    fn keys_come_out_in_hashtable_order() {
        let cases: [(usize, &str); 5] = [
            (8, "online-mode spawn-npcs pvp allow-flight spawn-animals server-ip motd texture-pack"),
            (9, "online-mode spawn-animals server-ip pvp texture-pack allow-flight force-gamemode spawn-npcs motd"),
            (17, "player-idle-timeout level-name online-mode gamemode difficulty spawn-animals server-ip pvp level-seed texture-pack server-port allow-flight level-type force-gamemode spawn-npcs generate-structures motd"),
            (21, "generator-settings level-name enable-query allow-flight server-port level-type enable-rcon force-gamemode level-seed server-ip max-build-height spawn-npcs spawn-animals texture-pack online-mode pvp difficulty gamemode player-idle-timeout generate-structures motd"),
            (31, "generator-settings op-permission-level allow-nether level-name enable-query allow-flight server-port level-type enable-rcon force-gamemode level-seed server-ip max-build-height spawn-npcs white-list spawn-animals snooper-enabled hardcore texture-pack online-mode pvp difficulty enable-command-block gamemode player-idle-timeout max-players spawn-monsters view-distance generate-structures spawn-protection motd"),
        ];
        for (n, want) in cases {
            assert_eq!(keys(&filled(n)).join(" "), want, "after {n} keys");
        }
    }

    /// `Properties.store` of the 31 keys under zulu8, after its two comment lines.
    #[test]
    fn the_stored_file_is_what_zulu8_stores() {
        let want = "generator-settings=v18\nop-permission-level=v28\nallow-nether=v23\nlevel-name=v15\nenable-query=v20\nallow-flight=v6\nserver-port=v14\nlevel-type=v17\nenable-rcon=v21\nforce-gamemode=v9\nlevel-seed=v16\nserver-ip=v2\nmax-build-height=v19\nspawn-npcs=v4\nwhite-list=v31\nspawn-animals=v3\nsnooper-enabled=v25\nhardcore=v22\ntexture-pack=v7\nonline-mode=v1\npvp=v5\ndifficulty=v11\nenable-command-block=v26\ngamemode=v13\nplayer-idle-timeout=v10\nmax-players=v30\nspawn-monsters=v24\nview-distance=v29\ngenerate-structures=v12\nspawn-protection=v27\nmotd=\\ A\\=B\\: caf\\u00E9 \\#1\\\\\n";
        let text = filled(31).store_text(0).replace("\r\n", "\n");
        let mut lines = text.splitn(3, '\n');
        assert_eq!(lines.next(), Some("#Minecraft server properties"));
        assert!(lines.next().unwrap().starts_with("#Thu Jan 01 00:00:00 "));
        assert_eq!(lines.next(), Some(want));
    }

    #[test]
    fn store_writes_comments_date_and_escaped_entries() {
        let mut p = ServerProperties::in_memory();
        p.set("motd", " A=B: caf\u{e9} #1\\");
        let text = p.store_text(0).replace("\r\n", "\n");
        assert_eq!(text, "#Minecraft server properties\n#Thu Jan 01 00:00:00 UTC 1970\nmotd=\\ A\\=B\\: caf\\u00E9 \\#1\\\\\n");
        // what is stored is loaded again unchanged
        let again = ServerProperties::from_text(text.as_bytes()).unwrap();
        assert_eq!(again.table.get("motd"), Some(" A=B: caf\u{e9} #1\\"));
    }

    #[test]
    fn the_date_line_is_date_to_string() {
        assert_eq!(date_line(0), "Thu Jan 01 00:00:00 UTC 1970");
        // 2026-10-15 12:34:56 UTC was a Thursday
        assert_eq!(date_line(1_792_067_696), "Thu Oct 15 12:34:56 UTC 2026");
    }
}
