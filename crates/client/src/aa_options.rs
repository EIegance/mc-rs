//! Anti-aliasing of the Vulkan renderer's world (slices F2, F3; **not vanilla**, an extension, off by default): the key `antialiasing` =
//! `off` / `fxaa` / `smaa` / `msaa2` / `msaa4` / `msaa8` (`MC_GFX_ANTIALIASING`; Video page of the settings, applies at once).
//!
//! The world (`Game::render_world`: sky, terrain, entities, particles, weather, the hand) is anti-aliased and the GUI never is: the client brackets
//! the world with `vk_backend::world_begin` / `world_end` (the bracket of Render Scale, `render_vk::emu::world_target`), so the modes compose with it.
//! The OpenGL renderer ignores the key. Off draws the frames of before the option existed, byte for byte.

/// The accepted values, in the order of the screen's cycle.
pub const VALUES: [&str; 6] = ["off", "fxaa", "smaa", "msaa2", "msaa4", "msaa8"];

/// The option's value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AaOption {
    #[default]
    Off,
    Fxaa,
    Smaa,
    Msaa2,
    Msaa4,
    Msaa8,
}

impl AaOption {
    /// The mode from a file / environment value (case does not matter).
    pub fn parse(v: &str) -> Option<AaOption> {
        match v.trim().to_ascii_lowercase().as_str() {
            "off" => Some(AaOption::Off),
            "fxaa" => Some(AaOption::Fxaa),
            "smaa" => Some(AaOption::Smaa),
            "msaa2" => Some(AaOption::Msaa2),
            "msaa4" => Some(AaOption::Msaa4),
            "msaa8" => Some(AaOption::Msaa8),
            _ => None,
        }
    }

    /// The file's word.
    pub fn key(self) -> &'static str {
        VALUES[self as usize]
    }

    /// Anything but off.
    pub fn is_on(self) -> bool {
        self != AaOption::Off
    }

    /// Multisampling (its depth is not in the world target: the light shafts, ATM-7, are not drawn with it).
    pub fn is_msaa(self) -> bool {
        matches!(self, AaOption::Msaa2 | AaOption::Msaa4 | AaOption::Msaa8)
    }

    /// The renderer's mode (the device clamps the sample count).
    #[cfg(feature = "vulkan")]
    pub fn mode(self) -> render_vk::post::AaMode {
        use render_vk::post::AaMode;
        match self {
            AaOption::Off => AaMode::Off,
            AaOption::Fxaa => AaMode::Fxaa,
            AaOption::Smaa => AaMode::Smaa,
            AaOption::Msaa2 => AaMode::Msaa(2),
            AaOption::Msaa4 => AaMode::Msaa(4),
            AaOption::Msaa8 => AaMode::Msaa(8),
        }
    }
}

/// The mode in use now (the option; `MC_GFX_DIFF` and the screenshot tools force it through the environment variable like every key).
pub fn current() -> AaOption {
    crate::gfx_options::current().aa
}

/// The option from the file / environment value: a bad value warns once and keeps off.
pub fn resolve(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> AaOption {
    let Some(v) = value("antialiasing") else { return AaOption::default() };
    AaOption::parse(&v).unwrap_or_else(|| {
        warnings.push(format!("antialiasing '{v}' is not one of {}, using off", VALUES.join(", ")));
        AaOption::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_parse_and_print_the_same() {
        for (i, w) in VALUES.iter().enumerate() {
            let m = AaOption::parse(w).unwrap();
            assert_eq!(m as usize, i);
            assert_eq!(m.key(), *w);
        }
        assert_eq!(AaOption::parse(" MSAA4 "), Some(AaOption::Msaa4));
        for bad in ["", "msaa", "msaa3", "on", "taa", "4"] {
            assert_eq!(AaOption::parse(bad), None, "{bad}");
        }
        assert_eq!(AaOption::default(), AaOption::Off);
        assert!(!AaOption::Off.is_on() && AaOption::Smaa.is_on());
    }

    #[test]
    fn a_bad_value_warns_and_means_off() {
        let mut w = Vec::new();
        assert_eq!(resolve(&|_| Some("msaa3".to_string()), &mut w), AaOption::Off);
        assert_eq!(w.len(), 1);
        assert_eq!(resolve(&|_| None, &mut w), AaOption::Off);
        assert_eq!(resolve(&|_| Some("fxaa".to_string()), &mut w), AaOption::Fxaa);
        assert_eq!(w.len(), 1);
    }
}
