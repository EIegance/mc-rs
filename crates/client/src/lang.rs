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
                map.insert(k.to_string(), v.to_string());
            }
        }
        Self { map }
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
