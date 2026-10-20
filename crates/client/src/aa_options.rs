//! The anti-aliasing option of the Vulkan renderer (slice F2; **not vanilla**, an extension): `antialiasing`.
//!
//! 1.6.4's picture has none (jagged polygon edges, hard cut-out edges), so the key defaults to `off` and the Vulkan frames are then exactly
//! those of before the option existed. `msaa2` / `msaa4` / `msaa8` draw the world into multisampled targets (the count the graphics card
//! cannot do is lowered to the largest it can) and use alpha-to-coverage for cut-out blocks; `fxaa` filters the finished world image. The GUI is
//! never anti-aliased. The key is read at the start (a restart applies a change) and only the Vulkan renderer reads it. The set of values is an
//! open list: SMAA (F3) and TAA (F4) add theirs.

/// The key.
pub const KEY: &str = "antialiasing";

/// The values, in the order the in-game row and the launcher cycle through them: the file's text and the label.
pub const CHOICES: [(&str, &str); 5] = [("off", "Off"), ("msaa2", "MSAA 2x"), ("msaa4", "MSAA 4x"), ("msaa8", "MSAA 8x"), ("fxaa", "FXAA")];

/// Whether `key` is the anti-aliasing key (so the options file does not warn about it).
pub fn is_aa_key(key: &str) -> bool {
    key == KEY
}

/// The anti-aliasing the options file asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AaOption {
    /// Vanilla's picture.
    #[default]
    Off,
    Msaa2,
    Msaa4,
    Msaa8,
    Fxaa,
}

impl AaOption {
    pub fn parse(v: &str) -> Option<AaOption> {
        match v.trim().to_ascii_lowercase().as_str() {
            "off" => Some(AaOption::Off),
            "msaa2" => Some(AaOption::Msaa2),
            "msaa4" => Some(AaOption::Msaa4),
            "msaa8" => Some(AaOption::Msaa8),
            "fxaa" => Some(AaOption::Fxaa),
            _ => None,
        }
    }

    /// The file's text.
    pub fn key(self) -> &'static str {
        match self {
            AaOption::Off => "off",
            AaOption::Msaa2 => "msaa2",
            AaOption::Msaa4 => "msaa4",
            AaOption::Msaa8 => "msaa8",
            AaOption::Fxaa => "fxaa",
        }
    }

    // (read by the Vulkan backend only)
    #[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
    pub fn is_on(self) -> bool {
        self != AaOption::Off
    }

    /// The renderer's mode (the Vulkan build only).
    #[cfg(feature = "vulkan")]
    pub fn mode(self) -> render_vk::post::AaMode {
        use render_vk::post::AaMode;
        match self {
            AaOption::Off => AaMode::Off,
            AaOption::Msaa2 => AaMode::Msaa(2),
            AaOption::Msaa4 => AaMode::Msaa(4),
            AaOption::Msaa8 => AaMode::Msaa(8),
            AaOption::Fxaa => AaMode::Fxaa,
        }
    }
}

/// The option from the file / environment value: a bad value warns once and keeps the default (off).
pub fn resolve(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> AaOption {
    let Some(v) = value(KEY) else { return AaOption::default() };
    match AaOption::parse(&v) {
        Some(a) => a,
        None => {
            warnings.push(format!("antialiasing '{v}' is not off, msaa2, msaa4, msaa8 or fxaa, using off"));
            AaOption::Off
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_defaults_to_off() {
        assert_eq!(AaOption::default(), AaOption::Off);
        let mut w = Vec::new();
        assert_eq!(resolve(&|_| None, &mut w), AaOption::Off);
        assert!(w.is_empty() && !AaOption::default().is_on());
    }

    #[test]
    fn the_choices_parse_and_print_back() {
        for (text, _) in CHOICES {
            let a = AaOption::parse(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(a.key(), text);
            assert_eq!(a.is_on(), text != "off");
        }
        assert_eq!(CHOICES[0].0, "off", "the first choice is the default");
        assert_eq!(AaOption::parse(" FXAA "), Some(AaOption::Fxaa));
        for bad in ["", "msaa", "msaa16", "smaa", "taa", "on", "2"] {
            assert_eq!(AaOption::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_bad_value_warns_and_keeps_off() {
        let mut w = Vec::new();
        assert_eq!(resolve(&|_| Some("msaa3".to_string()), &mut w), AaOption::Off);
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("antialiasing") && w[0].contains("msaa3"));
        let mut w = Vec::new();
        assert_eq!(resolve(&|_| Some("msaa4".to_string()), &mut w), AaOption::Msaa4);
        assert!(w.is_empty());
    }

    #[test]
    fn only_the_key_is_recognised() {
        assert!(is_aa_key("antialiasing"));
        assert!(!is_aa_key("aa") && !is_aa_key("fxaa"));
    }

    #[cfg(feature = "vulkan")]
    #[test]
    fn the_renderers_modes_use_the_same_texts() {
        for (text, _) in CHOICES {
            assert_eq!(AaOption::parse(text).unwrap().mode(), render_vk::post::AaMode::parse(text).unwrap(), "{text}");
            assert_eq!(AaOption::parse(text).unwrap().mode().key(), text);
        }
    }
}
