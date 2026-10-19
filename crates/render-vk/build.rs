//! Compiles `shaders/*.wgsl` to SPIR-V with naga (pure Rust, no Vulkan SDK needed). One `.spv` per source file, all entry
//! points in one module, written to `OUT_DIR` and pulled in by `src/shaders.rs`. A shader error fails the build with
//! naga's message. `emu_bindless.spv` is `emu.wgsl` followed by `shaders/parts/emu_bindless.wgsl`: the modern tier's module, kept apart
//! because it declares descriptor-indexing capabilities that the baseline pipelines must not need.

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
        let name = path.file_stem().expect("stem").to_string_lossy().into_owned();
        compile(&path.display().to_string(), &src, &Path::new(&out).join(format!("{name}.spv")));
    }
    assert!(found > 0, "no shaders found in {}", dir.display());
    // the modern tier's module: the uber shader plus its bindless entry points
    let part = dir.join("parts").join("emu_bindless.wgsl");
    println!("cargo:rerun-if-changed={}", part.display());
    let emu = std::fs::read_to_string(dir.join("emu.wgsl")).expect("read emu.wgsl");
    let tail = std::fs::read_to_string(&part).expect("read the bindless part");
    // (naga wants binding arrays announced: an `enable` directive comes before every item)
    compile("emu_bindless", &format!("enable wgpu_binding_array;\n{emu}\n{tail}"),&Path::new(&out).join("emu_bindless.spv"));
}

/// WGSL source -> SPIR-V file.
fn compile(what: &str, src: &str, to: &Path) {
    let module = naga::front::wgsl::parse_str(src).unwrap_or_else(|e| panic!("{what}: {}", e.emit_to_string(src)));
    let info = Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{what}: validation: {e:?}"));
    // No ADJUST_COORDINATE_SPACE: the WGSL positions are already Vulkan clip space.
    let options = spv::Options {
        lang_version: (1, 3),
        flags: spv::WriterFlags::empty(),
        ..spv::Options::default()
    };
    let words = spv::write_vec(&module, &info, &options, None).unwrap_or_else(|e| panic!("{what}: spv: {e:?}"));
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    std::fs::write(to, bytes).expect("write spv");
}
