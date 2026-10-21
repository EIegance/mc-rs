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
        // (the terrain shader replays the original's matrix chain with separate rounding steps: no fused multiply-adds, see `no_contraction`)
        compile(&path.display().to_string(), &src, &Path::new(&out).join(format!("{name}.spv")), name == "terrain");
    }
    assert!(found > 0, "no shaders found in {}", dir.display());
    // the modern tier's module: the uber shader plus its bindless entry points
    let part = dir.join("parts").join("emu_bindless.wgsl");
    println!("cargo:rerun-if-changed={}", part.display());
    let emu = std::fs::read_to_string(dir.join("emu.wgsl")).expect("read emu.wgsl");
    let tail = std::fs::read_to_string(&part).expect("read the bindless part");
    // (naga wants binding arrays announced: an `enable` directive comes before every item)
    compile("emu_bindless", &format!("enable wgpu_binding_array;\n{emu}\n{tail}"),&Path::new(&out).join("emu_bindless.spv"), false);
}

/// WGSL source -> SPIR-V file.
fn compile(what: &str, src: &str, to: &Path, strict_float: bool) {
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
    let mut words = spv::write_vec(&module, &info, &options, None).unwrap_or_else(|e| panic!("{what}: spv: {e:?}"));
    if strict_float {
        words = no_contraction(&words);
    }
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    std::fs::write(to, bytes).expect("write spv");
}

/// Decorates the result of every `OpFAdd`, `OpFSub` and `OpFMul` with `NoContraction`: the driver may not fuse a product into the sum that follows it,
/// so the shader rounds each step as the CPU (or the fixed function) does. (naga writes the operations in the order of the source and has no way to ask for
/// this; the decorations go to the annotation section, before the first type.)
fn no_contraction(words: &[u32]) -> Vec<u32> {
    const OP_FADD: u32 = 129;
    const OP_FSUB: u32 = 131;
    const OP_FMUL: u32 = 133;
    const OP_DECORATE: u32 = 71;
    const NO_CONTRACTION: u32 = 42;
    let mut ids = Vec::new();
    // the first type declaration (OpTypeVoid is 19; the type instructions run up to OpTypeForwardPointer, 39)
    let mut first_type = None;
    let mut at = 5;
    while at < words.len() {
        let (count, op) = ((words[at] >> 16) as usize, words[at] & 0xffff);
        assert!(count > 0, "a broken SPIR-V instruction");
        if first_type.is_none() && (19..=39).contains(&op) {
            first_type = Some(at);
        }
        if matches!(op, OP_FADD | OP_FSUB | OP_FMUL) {
            // (result type, result id, operands)
            ids.push(words[at + 2]);
        }
        at += count;
    }
    let first_type = first_type.expect("a SPIR-V module without types");
    let mut out = Vec::with_capacity(words.len() + ids.len() * 3);
    out.extend_from_slice(&words[..first_type]);
    for id in ids {
        out.extend_from_slice(&[3 << 16 | OP_DECORATE, id, NO_CONTRACTION]);
    }
    out.extend_from_slice(&words[first_type..]);
    out
}
