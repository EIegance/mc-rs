//! SOD-14: the OpenGL context's "no error" flag (`gl_no_error_context`, default off; **not vanilla**, a speed option only). With the flag the
//! driver skips its error checks: less CPU per draw call, the same picture. The flag is asked for only when the option is on and the display
//! advertises the extension: glutin's WGL path fails the whole context request otherwise, so the check is made here, and the normal context is
//! made instead (`main.rs` `create_gl` says so in one line).

use glutin::context::Robustness;

/// The robustness `create_gl` asks for: `NoError` only with the option on and the display supporting it, else glutin's default (`NotRobust`,
/// the vanilla attributes).
pub fn robustness(option: bool, supported: bool) -> Robustness {
    if option && supported {
        Robustness::NoError
    } else {
        Robustness::NotRobust
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx_options::{resolve, GfxOptions};
    use std::collections::HashMap;

    #[test]
    fn the_no_error_flag_is_requested_only_with_the_option_on() {
        assert_eq!(robustness(false, false), Robustness::NotRobust);
        assert_eq!(robustness(false, true), Robustness::NotRobust, "off: the vanilla context, whatever the driver has");
        assert_eq!(robustness(true, false), Robustness::NotRobust, "no extension: the normal context");
        assert_eq!(robustness(true, true), Robustness::NoError);
    }

    #[test]
    fn the_option_is_off_by_default_and_read_from_the_file() {
        let none = |_: &str| None;
        assert!(!GfxOptions::default().gl_no_error_context);
        let mut file = HashMap::new();
        assert!(!resolve(&file, &none, &mut Vec::new()).gl_no_error_context);
        file.insert("gl_no_error_context".to_string(), "on".to_string());
        assert!(resolve(&file, &none, &mut Vec::new()).gl_no_error_context);
        let env = |k: &str| (k == "MC_GFX_GL_NO_ERROR_CONTEXT").then(|| "off".to_string());
        assert!(!resolve(&file, &env, &mut Vec::new()).gl_no_error_context, "the environment wins over the file");
    }
}
