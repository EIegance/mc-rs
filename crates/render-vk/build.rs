//! Compiles `shaders/*.wgsl` to SPIR-V with naga (pure Rust, no Vulkan SDK needed). One `.spv` per source file, all entry
//! points in one module, written to `OUT_DIR` and pulled in by `src/shaders.rs`. A shader error fails the build with
//! naga's message. `emu_bindless.spv` is `emu.wgsl` followed by `shaders/parts/emu_bindless.wgsl`: the modern tier's module, kept apart
//! because it declares descriptor-indexing capabilities that the baseline pipelines must not need.

use std::path::Path;

use naga::back::spv;
use naga::valid::{Capabilities, ValidationFlags, Validator};

/// The shaders that turn a GL clip position into the reverse-Z depth (`shaders/parts/depth.wgsl` goes in front of them).
const DEPTH_USERS: [&str; 4] = ["emu", "terrain", "lod", "particle"];

fn main() {
    let dir = Path::new("shaders");
    let out = std::env::var_os("OUT_DIR").expect("OUT_DIR");
    println!("cargo:rerun-if-changed=shaders");
    println!("cargo:rerun-if-changed=build.rs");
    let mut found = 0;
    let depth_part_path = dir.join("parts").join("depth.wgsl");
    println!("cargo:rerun-if-changed={}", depth_part_path.display());
    let depth_part = std::fs::read_to_string(&depth_part_path).expect("read the depth part");
    for entry in std::fs::read_dir(dir).expect("shaders dir") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("wgsl") {
            continue;
        }
        found += 1;
        println!("cargo:rerun-if-changed={}", path.display());
        let mut src = std::fs::read_to_string(&path).expect("read shader");
        // (a line `//#include "parts/NAME.wgsl"` is replaced by the file, one level: the fog of the distant terrain is shared this way)
        src = include_parts(dir, &src);
        let name = path.file_stem().expect("stem").to_string_lossy().into_owned();
        // (the reverse-Z depth helper, see the part's header)
        if DEPTH_USERS.contains(&name.as_str()) {
            src = format!("{depth_part}\n{src}");
        }
        // (the terrain shader replays the original's matrix chain with separate rounding steps: no fused multiply-adds, see `no_contraction`)
        if name == "terrain" {
            // GPUCOST2: the full module and the lean one (no fade-in / seam ramp / glow / mip levels: fewer varyings), see the header of terrain.wgsl
            compile(&path.display().to_string(), &split_variant(&src, false), &Path::new(&out).join("terrain.spv"), true);
            compile(&path.display().to_string(), &split_variant(&src, true), &Path::new(&out).join("terrain_lean.spv"), true);
            continue;
        }
        compile(&path.display().to_string(), &src, &Path::new(&out).join(format!("{name}.spv")), name == "terrain" || name == "entity_pose");
    }
    assert!(found > 0, "no shaders found in {}", dir.display());
    // the modern tier's module: the uber shader plus its bindless entry points
    let part = dir.join("parts").join("emu_bindless.wgsl");
    println!("cargo:rerun-if-changed={}", part.display());
    // (the same text the baseline module is made of, with its `//#include` lines expanded: emu.wgsl includes `parts/atmos.wgsl`)
    let emu = format!("{depth_part}\n{}", include_parts(dir, &std::fs::read_to_string(dir.join("emu.wgsl")).expect("read emu.wgsl")));
    let tail = std::fs::read_to_string(&part).expect("read the bindless part");
    // (naga wants binding arrays announced: an `enable` directive comes before every item)
    compile("emu_bindless", &format!("enable wgpu_binding_array;\n{emu}\n{tail}"),&Path::new(&out).join("emu_bindless.spv"), false);
    // a fingerprint of every compiled module (FNV-1a over the sorted file names and bytes): the pipeline cache file of the run-time (`pipeline_cache.rs`) is dropped when a shader changes
    let mut spvs: Vec<_> = std::fs::read_dir(&out).expect("out dir").filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().and_then(|e| e.to_str()) == Some("spv")).collect();
    spvs.sort();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in spvs {
        for b in p.file_name().expect("name").to_string_lossy().bytes().chain(std::fs::read(&p).expect("read spv")) {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    std::fs::write(Path::new(&out).join("shader_hash.txt"), format!("{h:016x}")).expect("write shader hash");
}

/// Replaces every line `//#include "parts/NAME.wgsl"` by the part file (not nested); `cargo:rerun-if-changed=shaders` covers the parts.
fn include_parts(dir: &Path, src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    for line in src.lines() {
        if let Some(rest) = line.trim().strip_prefix("//#include \"") {
            let name = rest.trim_end_matches('"');
            let part = dir.join(name);
            println!("cargo:rerun-if-changed={}", part.display());
            out.push_str(&std::fs::read_to_string(&part).unwrap_or_else(|e| panic!("include {}: {e}", part.display())));
            out.push('\n');
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// The `//@full` / `//@lean` markers of `terrain.wgsl`: a line ending in `//@full` (or `//@lean`) is kept only by that module, the lines from `//@full-begin` to `//@full-end`
/// (`//@lean-begin` .. `//@lean-end`) likewise; the marker lines themselves are dropped.
fn split_variant(src: &str, lean: bool) -> String {
    let (drop_tag, drop_begin, drop_end) = if lean { ("//@full", "//@full-begin", "//@full-end") } else { ("//@lean", "//@lean-begin", "//@lean-end") };
    let mut out = String::with_capacity(src.len());
    let mut skipping = false;
    for line in src.lines() {
        let t = line.trim();
        if t == drop_begin {
            skipping = true;
            continue;
        }
        if t == drop_end {
            skipping = false;
            continue;
        }
        if skipping || t.starts_with("//@") || line.trim_end().ends_with(drop_tag) {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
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
    words = fix_sample_mask(&words);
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

/// naga writes a `@builtin(sample_mask)` output as a scalar, but Vulkan wants `SampleMask` to be an array of 32-bit integers (VUID-SampleMask-SampleMask-04359).
/// Rewrites the module: the output variable becomes `uint[1]`, and every store to it goes through an `OpAccessChain` to element 0. A module without a
/// `SampleMask` output is returned as it is.
fn fix_sample_mask(words: &[u32]) -> Vec<u32> {
    const OP_TYPE_ARRAY: u32 = 28;
    const OP_TYPE_POINTER: u32 = 32;
    const OP_CONSTANT: u32 = 43;
    const OP_VARIABLE: u32 = 59;
    const OP_STORE: u32 = 62;
    const OP_ACCESS_CHAIN: u32 = 65;
    const OP_DECORATE: u32 = 71;
    const BUILT_IN: u32 = 11;
    const SAMPLE_MASK: u32 = 20;
    let inst = |at: usize| ((words[at] >> 16) as usize, words[at] & 0xffff);
    // the variables decorated SampleMask (one per entry point that outputs a mask)
    let mut vars: Vec<u32> = Vec::new();
    let mut at = 5;
    while at < words.len() {
        let (count, op) = inst(at);
        assert!(count > 0, "a broken SPIR-V instruction");
        if op == OP_DECORATE && count == 4 && words[at + 2] == BUILT_IN && words[at + 3] == SAMPLE_MASK {
            vars.push(words[at + 1]);
        }
        at += count;
    }
    if vars.is_empty() {
        return words.to_vec();
    }
    // the id of its pointer type
    let mut ptr_ty = 0;
    let mut at = 5;
    while at < words.len() {
        let (count, op) = inst(at);
        if op == OP_VARIABLE && vars.contains(&words[at + 2]) {
            // (naga gives every mask output the same pointer type)
            assert!(ptr_ty == 0 || ptr_ty == words[at + 1], "SampleMask variables of different types");
            ptr_ty = words[at + 1];
        }
        at += count;
    }
    assert!(ptr_ty != 0, "the SampleMask variable is not declared");
    let bound = words[3];
    let (c0, c1, arr, parr) = (bound, bound + 1, bound + 2, bound + 3);
    let mut next = bound + 4;
    let mut out = Vec::with_capacity(words.len() + 32);
    out.extend_from_slice(&words[..5]);
    let mut at = 5;
    while at < words.len() {
        let (count, op) = inst(at);
        let ins = &words[at..at + count];
        if op == OP_TYPE_POINTER && ins[1] == ptr_ty {
            // (the pointer to the scalar stays: it is the access chain's result type; the array types follow it)
            out.extend_from_slice(ins);
            let uint = ins[3];
            out.extend_from_slice(&[4 << 16 | OP_CONSTANT, uint, c0, 0]);
            out.extend_from_slice(&[4 << 16 | OP_CONSTANT, uint, c1, 1]);
            out.extend_from_slice(&[4 << 16 | OP_TYPE_ARRAY, arr, uint, c1]);
            out.extend_from_slice(&[4 << 16 | OP_TYPE_POINTER, parr, ins[2], arr]);
        } else if op == OP_VARIABLE && vars.contains(&ins[2]) {
            let mut v = ins.to_vec();
            v[1] = parr;
            out.extend_from_slice(&v);
        } else if op == OP_STORE && vars.contains(&ins[1]) {
            let chain = next;
            next += 1;
            out.extend_from_slice(&[5 << 16 | OP_ACCESS_CHAIN, ptr_ty, chain, ins[1], c0]);
            let mut store = ins.to_vec();
            store[1] = chain;
            out.extend_from_slice(&store);
        } else {
            out.extend_from_slice(ins);
        }
        at += count;
    }
    out[3] = next;
    out
}
