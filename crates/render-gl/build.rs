//! Generates OpenGL 2.1 compatibility-profile bindings (the fixed-function API 1.6.4 uses through LWJGL's GL11).
use gl_generator::{Api, Fallbacks, GlobalGenerator, Profile, Registry};
use std::fs::File;
use std::path::Path;

fn main() {
    let out = std::env::var("OUT_DIR").unwrap();
    let mut file = File::create(Path::new(&out).join("gl_bindings.rs")).unwrap();
    Registry::new(Api::Gl, (2, 1), Profile::Compatibility, Fallbacks::All, ["GL_EXT_framebuffer_object", "GL_ARB_timer_query"])
        .write_bindings(GlobalGenerator, &mut file)
        .unwrap();
}
