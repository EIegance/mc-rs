//! Generates OpenGL 2.1 compatibility-profile bindings (the fixed-function API 1.6.4 uses through LWJGL's GL11).
//!
//! Besides the bindings (`gl_bindings.rs`, included as `render_gl::gl`) this script
//! - scans the sources of the client and of this crate for the GL commands they call (`gl::Name(`) and writes the list to
//!   `OUT_DIR/gl_used.txt` (always: the Vulkan dispatch of the performance track reads it too);
//! - with cargo feature `gl-trace` and/or `vulkan` writes the generated bindings into `mod raw` (`gl_raw.rs`) and
//!   `gl_bindings.rs` becomes `raw` plus one wrapper per command the sources use, with the same name and signature:
//!   - `gl-trace`: the wrapper calls the command, then records the call (`src/trace.rs`, docs/decisions/pending/s0-gl-trace.md);
//!   - `vulkan`: the wrapper is `if vk_active() { api().X(..) } else { raw::X(..) }` and `GlApi` is the trait of the used
//!     commands (docs/CLIENT_PERF_VULKAN.md D1, docs/decisions/pending/vk4-gl-dispatch.md);
//!   - both: the trace wraps the dispatch layer.
//!
//!   Without either feature `gl_bindings.rs` is the registry's bindings unchanged.
//!
//! The registry walk and the scan are here; the signature (`Sig`) and the emitters are in `gen/emit.rs` (no `gl_generator`
//! there, so `lib.rs` unit-tests them).
use gl_generator::{Api, Cmd, Fallbacks, GlobalGenerator, Profile, Registry};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

#[path = "gen/emit.rs"]
mod emit;
use emit::Sig;

fn main() {
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let registry = Registry::new(Api::Gl, (2, 1), Profile::Compatibility, Fallbacks::All, ["GL_EXT_framebuffer_object", "GL_ARB_timer_query"]);

    let names: BTreeSet<String> = registry.cmds.iter().map(|c| c.proto.ident.clone()).collect();
    let src_dirs = [manifest.join("src"), manifest.join("..").join("client").join("src")];
    let mut used = BTreeSet::new();
    for d in &src_dirs {
        println!("cargo:rerun-if-changed={}", d.display());
        scan_dir(d, &names, &mut used);
    }
    let mut list = String::new();
    for n in &used {
        list.push_str(n);
        list.push('\n');
    }
    fs::write(out.join("gl_used.txt"), list).unwrap();

    let trace = std::env::var_os("CARGO_FEATURE_GL_TRACE").is_some();
    let vulkan = std::env::var_os("CARGO_FEATURE_VULKAN").is_some();
    if !trace && !vulkan {
        let mut file = File::create(out.join("gl_bindings.rs")).unwrap();
        registry.write_bindings(GlobalGenerator, &mut file).unwrap();
        return;
    }
    let mut raw = File::create(out.join("gl_raw.rs")).unwrap();
    registry.write_bindings(GlobalGenerator, &mut raw).unwrap();
    let sigs: Vec<Sig> = registry.cmds.iter().filter(|c| used.contains(&c.proto.ident)).map(sig).collect();
    let (bindings, table) = emit::emit_bindings(&sigs, trace, vulkan);
    fs::write(out.join("gl_bindings.rs"), bindings).unwrap();
    // the trace's function table (an empty file without the trace, which does not include it)
    fs::write(out.join("gl_trace_table.rs"), table).unwrap();
}

fn scan_dir(dir: &Path, names: &BTreeSet<String>, used: &mut BTreeSet<String>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            scan_dir(&p, names, used);
        } else if p.extension().is_some_and(|e| e == "rs") && p.file_name().is_some_and(|n| n != "trace.rs") {
            if let Ok(text) = fs::read_to_string(&p) {
                emit::scan_text(&text, names, used);
            }
        }
    }
}

/// One registry command as the emitters see it.
fn sig(cmd: &Cmd) -> Sig {
    let params: Vec<(&str, &str)> = cmd.params.iter().map(|p| (p.ident.as_str(), &*p.ty)).collect();
    Sig::new(&cmd.proto.ident, &params, &cmd.proto.ty)
}
