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
}
