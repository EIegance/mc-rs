//! `I18n` with the default language: `lang/en_US.lang` (`key=value` lines; unknown keys translate to themselves).

use std::collections::HashMap;

pub struct Lang {
    map: HashMap<String, String>,
}

impl Lang {
    pub fn load(bytes: &[u8]) -> Self {
        let mut map = HashMap::new();
        for line in String::from_utf8_lossy(bytes).lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                map.insert(k.to_string(), mc_server::commands::text::replace_illegal_format(v));
            }
        }
        Self { map }
    }

    /// `Locale.loadFromResources(resourceManager.getResources(...))`: the copies of one language file, the default pack's first; a
    /// later copy's line replaces an earlier one's (`translations.put`).
    pub fn load_many(files: &[Vec<u8>]) -> Self {
        let mut lang = Self { map: HashMap::new() };
        for f in files {
            lang.overlay(f);
        }
        lang
    }

    /// `I18n.translate(key)`.
    pub fn translate(&self, key: &str) -> String {
        self.map.get(key).cloned().unwrap_or_else(|| key.to_string())
    }

    /// `I18n.translate(key, args)`: `String.format` with `%s`, `%d` and `%n$s` (as the .lang files use them).
    pub fn translate_format(&self, key: &str, args: &[&str]) -> String {
        let fmt = self.translate(key);
        let chars: Vec<char> = fmt.chars().collect();
        let mut out = String::new();
        let mut next = 0;
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '%' && i + 1 < chars.len() {
                let mut j = i + 1;
                let mut index = None;
                let start = j;
                while j < chars.len() && chars[j].is_ascii_digit() {
                    j += 1;
                }
                if j < chars.len() && chars[j] == '$' && j > start {
                    index = chars[start..j].iter().collect::<String>().parse::<usize>().ok();
                    j += 1;
                } else {
                    j = start;
                }
                match chars.get(j) {
                    Some('s') | Some('d') => {
                        let n = index.map(|n| n - 1).unwrap_or_else(|| {
                            next += 1;
                            next - 1
                        });
                        out.push_str(args.get(n).copied().unwrap_or(""));
                        i = j + 1;
                        continue;
                    }
                    Some('%') => {
                        out.push('%');
                        i = j + 1;
                        continue;
                    }
                    _ => {}
                }
            }
            out.push(chars[i]);
            i += 1;
        }
        out
    }

    /// Overlays another language's entries (`LanguageManager` loads en_US first, then the selected language).
    pub fn overlay(&mut self, bytes: &[u8]) {
        let other = Self::load(bytes);
        self.map.extend(other.map);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1.6.4 en_US: `commands.tp.success.coordinates=Teleported %s to %.2f,%.2f,%.2f`; `Locale.loadFrom` turns the `%.2f` into `%s`
    /// and the chat's arguments are `Double.toString` texts, so the line reads `Teleported Player to 100000.0,64.0,-1.0E7`.
    #[test]
    fn tp_coordinates_line() {
        let l = Lang::load(b"commands.tp.success.coordinates=Teleported %s to %.2f,%.2f,%.2f\nattribute.modifier.plus.1=+%d%% %s\n");
        assert_eq!(l.translate_format("commands.tp.success.coordinates", &["Player", "100000.0", "64.0", "-1.0E7"]), "Teleported Player to 100000.0,64.0,-1.0E7");
        assert_eq!(l.translate_format("attribute.modifier.plus.1", &["10", "Speed"]), "+10% Speed");
    }
}
