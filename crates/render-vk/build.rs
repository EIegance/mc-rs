//! Compiles `shaders/*.wgsl` to SPIR-V with naga (pure Rust, no Vulkan SDK needed). One `.spv` per source file, all entry
//! points in one module, written to `OUT_DIR` and pulled in by `src/shaders.rs`. A shader error fails the build with
//! naga's message.

use std::path::Path;

use naga::back::spv;
use naga::valid::{Capabilities, ValidationFlags, Validator};

fn main() {
    let dir = Path::new("shaders");
    let out = std::env::var_os("OUT_DIR").expect("OUT_DIR");
    println!("cargo:rerun-if-changed=shaders");
    println!("cargo:rerun-if-changed=build.rs");
    let mut found = 0;
    for entry in std::fs::read_dir(dir).expect("shaders dir") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("wgsl") {
            continue;
        }
        found += 1;
        println!("cargo:rerun-if-changed={}", path.display());
        let src = std::fs::read_to_string(&path).expect("read shader");
        let module = naga::front::wgsl::parse_str(&src)
            .unwrap_or_else(|e| panic!("{}: {}", path.display(), e.emit_to_string(&src)));
        let info = Validator::new(ValidationFlags::all(), Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{}: validation: {e:?}", path.display()));
        // No ADJUST_COORDINATE_SPACE: the WGSL positions are already Vulkan clip space.
        let options = spv::Options {
            lang_version: (1, 3),
            flags: spv::WriterFlags::empty(),
            ..spv::Options::default()
        };
        let words = spv::write_vec(&module, &info, &options, None)
            .unwrap_or_else(|e| panic!("{}: spv: {e:?}", path.display()));
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let name = path.file_stem().expect("stem").to_string_lossy().into_owned();
        std::fs::write(Path::new(&out).join(format!("{name}.spv")), bytes).expect("write spv");
    }
    assert!(found > 0, "no shaders found in {}", dir.display());
}
