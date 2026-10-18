//! The build version: VERSION at the repo root, baked in by build.rs (docs/BUILDS.md has the build log).

/// The version of this build, e.g. "0.6.1".
pub const VERSION: &str = env!("MC_VERSION");

/// "mc164 Rust port v0.6.1" - the launcher's window title.
pub fn label() -> String {
    format!("mc164 Rust port v{VERSION}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_three_numbers() {
        let parts: Vec<&str> = VERSION.split('.').collect();
        assert_eq!(parts.len(), 3, "{VERSION}");
        for p in parts {
            assert!(!p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()), "{VERSION}");
        }
    }

    #[test]
    fn label_names_the_port_and_the_version() {
        assert_eq!(label(), format!("mc164 Rust port v{VERSION}"));
    }
}
