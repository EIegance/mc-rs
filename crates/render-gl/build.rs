//! Generates OpenGL 2.1 compatibility-profile bindings (the fixed-function API 1.6.4 uses through LWJGL's GL11).
//!
//! Besides the bindings (`gl_bindings.rs`, included as `render_gl::gl`) this script
//! - scans the sources of the client and of this crate for the GL commands they call (`gl::Name(`) and writes the list to
//!   `OUT_DIR/gl_used.txt` (always: the Vulkan dispatch of the performance track reads it too);
//! - with cargo feature `gl-trace` writes the generated bindings into `mod raw` (`gl_raw.rs`) and `gl_bindings.rs` becomes
//!   `raw` plus one wrapper per command the sources use, with the same name and signature. The wrapper calls `raw`, then
//!   records the call (`src/trace.rs`, docs/decisions/pending/s0-gl-trace.md).
//!
//! The registry walk, the used-command scan and the per-command signature are plain functions (`Cmd` -> `Sig`), so a second
//! wrapper mode (the `vulkan` dispatch layer, docs/CLIENT_PERF_VULKAN.md D1) only adds another emitter.
use gl_generator::{Api, Cmd, Fallbacks, GlobalGenerator, Profile, Registry};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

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

    if std::env::var_os("CARGO_FEATURE_GL_TRACE").is_none() {
        let mut file = File::create(out.join("gl_bindings.rs")).unwrap();
        registry.write_bindings(GlobalGenerator, &mut file).unwrap();
        return;
    }
    let mut raw = File::create(out.join("gl_raw.rs")).unwrap();
    registry.write_bindings(GlobalGenerator, &mut raw).unwrap();
    let cmds: Vec<&Cmd> = registry.cmds.iter().filter(|c| used.contains(&c.proto.ident)).collect();
    let (wrappers, table) = emit_trace(&cmds);
    fs::write(out.join("gl_bindings.rs"), wrappers).unwrap();
    fs::write(out.join("gl_trace_table.rs"), table).unwrap();
}

// ---------------------------------------------------------------- the used-command scan
fn scan_dir(dir: &Path, names: &BTreeSet<String>, used: &mut BTreeSet<String>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            scan_dir(&p, names, used);
        } else if p.extension().is_some_and(|e| e == "rs") && p.file_name().is_some_and(|n| n != "trace.rs") {
            if let Ok(text) = fs::read_to_string(&p) {
                scan_text(&text, names, used);
            }
        }
    }
}

/// Every `gl::Ident` (not preceded by an identifier character, so `render_gl::X` does not count; line comments skipped)
/// whose `Ident` is a command of the registry.
fn scan_text(text: &str, names: &BTreeSet<String>, used: &mut BTreeSet<String>) {
    for line in text.lines() {
        let code = line.split("//").next().unwrap_or("");
        let b = code.as_bytes();
        let mut i = 0;
        while i + 4 <= b.len() {
            if &b[i..i + 4] == b"gl::" && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) {
                let s = i + 4;
                let mut e = s;
                while e < b.len() && (b[e].is_ascii_alphanumeric() || b[e] == b'_') {
                    e += 1;
                }
                let id = &code[s..e];
                if names.contains(id) {
                    used.insert(id.to_string());
                }
                i = e.max(i + 4);
            } else {
                i += 1;
            }
        }
    }
}

// ---------------------------------------------------------------- one command's signature (shared by every wrapper mode)
struct Sig {
    name: String,
    /// `(identifier, type text)`; the type text is valid in a module that glob-imports the bindings.
    params: Vec<(String, String)>,
    ret: String,
    /// One character per parameter (see `kind`), `>`, the return kind.
    kinds: String,
}

fn sig(cmd: &Cmd) -> Sig {
    let fix = |t: &str| t.replace("__gl_imports::raw::", "std::os::raw::");
    let params: Vec<(String, String)> = cmd.params.iter().map(|p| (p.ident.clone(), fix(&p.ty))).collect();
    let mut kinds: String = cmd.params.iter().map(|p| kind(&p.ty)).collect();
    kinds.push('>');
    kinds.push(kind(&cmd.proto.ty));
    Sig { name: cmd.proto.ident.clone(), params, ret: fix(&cmd.proto.ty), kinds }
}

/// The decoder's view of a type: e enum, i int, u uint, f float, d double, b ubyte / boolean, B byte, s short, S ushort,
/// l 64-bit int, L 64-bit uint, p pointer, v void.
fn kind(ty: &str) -> char {
    if ty.starts_with('*') {
        return 'p';
    }
    match ty.trim_start_matches("types::") {
        "()" => 'v',
        "GLenum" => 'e',
        "GLint" | "GLsizei" => 'i',
        "GLuint" | "GLbitfield" => 'u',
        "GLfloat" | "GLclampf" => 'f',
        "GLdouble" | "GLclampd" => 'd',
        "GLboolean" | "GLubyte" => 'b',
        "GLbyte" => 'B',
        "GLshort" => 's',
        "GLushort" => 'S',
        "GLint64" | "GLint64EXT" | "GLintptr" | "GLsizeiptr" | "GLintptrARB" | "GLsizeiptrARB" => 'l',
        "GLuint64" | "GLuint64EXT" => 'L',
        other => panic!("gl-trace: no kind for the GL type `{other}`"),
    }
}

// ---------------------------------------------------------------- the trace wrappers
/// What the tracer records for a command that takes or returns a pointer: `(parameter, expression)` pairs (the expression gives
/// the word for that pointer parameter: a content hash, or 0) and statements run after the arguments (out-values, name
/// lists, the client-array state). Every pointer command the sources use must be here, else the build fails.
type PtrEntry = (&'static [(&'static str, &'static str)], &'static str);

fn ptr_entry(name: &str) -> Option<PtrEntry> {
    Some(match name {
        "GetFloatv" => (&[("data", "0")], "__t.out_f32(data, trace::get_len(pname));"),
        "GetIntegerv" => (&[("data", "0")], "__t.out_i32(data, trace::get_len(pname));"),
        "GetBooleanv" => (&[("data", "0")], "__t.out_u8(data, trace::get_len(pname));"),
        "GetMaterialfv" => (&[("params", "0")], "__t.out_f32(params, trace::material_len(pname));"),
        "GetLightfv" => (&[("params", "0")], "__t.out_f32(params, trace::light_len(pname));"),
        "GetTexEnviv" => (&[("params", "0")], "__t.out_i32(params, trace::texenv_len(pname));"),
        // GPU timer results are times: not reproducible, only the call is recorded
        "GetQueryObjectiv" | "GetQueryObjectui64v" => (&[("params", "0")], ""),
        // the debug dump of a texture (MC_DUMP_ATLAS): the call only
        "GetTexImage" => (&[("pixels", "0")], ""),
        "TexSubImage2D" | "TexImage2D" => (&[("pixels", "__t.hash_pixels(pixels, width, height, format, type_)")], ""),
        "ReadPixels" => (&[("pixels", "0")], "__t.out_pixels(pixels, width, height, format, type_);"),
        "TexGenfv" => (&[("params", "__t.hash_f32(params, trace::texgen_len(pname))")], ""),
        "Lightfv" => (&[("params", "__t.hash_f32(params, trace::light_len(pname))")], ""),
        "LightModelfv" => (&[("params", "__t.hash_f32(params, trace::light_model_len(pname))")], ""),
        "Fogfv" => (&[("params", "__t.hash_f32(params, trace::fog_len(pname))")], ""),
        "MultMatrixf" => (&[("m", "__t.hash_f32(m, 16)")], ""),
        // names: recorded as words after the arguments, the decoder renumbers them
        "DeleteTextures" => (&[("textures", "0")], "__t.out_u32(textures, n as usize);"),
        "GenTextures" => (&[("textures", "0")], "__t.out_u32(textures, n as usize);"),
        "GenQueries" => (&[("ids", "0")], "__t.out_u32(ids, n as usize);"),
        "GenFramebuffersEXT" => (&[("framebuffers", "0")], "__t.out_u32(framebuffers, n as usize);"),
        "GenRenderbuffersEXT" => (&[("renderbuffers", "0")], "__t.out_u32(renderbuffers, n as usize);"),
        "CallLists" => (&[("lists", "0")], "__t.out_lists(lists, n as usize, type_);"),
        // client arrays: the pointer is state, the bytes are hashed at DrawArrays
        "VertexPointer" => (&[("pointer", "0")], "__t.set_array(trace::ARR_VERTEX, size, type_, stride, pointer);"),
        "ColorPointer" => (&[("pointer", "0")], "__t.set_array(trace::ARR_COLOR, size, type_, stride, pointer);"),
        "NormalPointer" => (&[("pointer", "0")], "__t.set_array(trace::ARR_NORMAL, 3, type_, stride, pointer);"),
        "TexCoordPointer" => (&[("pointer", "0")], "__t.set_array(trace::ARR_TEXCOORD, size, type_, stride, pointer);"),
        "GetString" => (&[], "__t.out_cstr(__r);"),
        _ => return None,
    })
}

/// Commands without a pointer that still change what a later call records.
fn hook_entry(name: &str) -> &'static str {
    match name {
        "PixelStorei" => "__t.pixel_store(pname, param);",
        "EnableClientState" => "__t.client_state(array, true);",
        "DisableClientState" => "__t.client_state(array, false);",
        "ClientActiveTexture" => "__t.client_unit(texture);",
        "DrawArrays" => "__t.draw_arrays(first, count);",
        _ => "",
    }
}

fn emit_trace(cmds: &[&Cmd]) -> (String, String) {
    let mut w = String::new();
    w.push_str("pub mod raw { include!(concat!(env!(\"OUT_DIR\"), \"/gl_raw.rs\")); }\npub use self::raw::*;\nuse crate::trace;\n\n");
    let mut table = String::from("pub const FUNCS: &[(&str, &str)] = &[\n");
    for (idx, cmd) in cmds.iter().enumerate() {
        let id = idx + 1;
        let s = sig(cmd);
        let entry = ptr_entry(&s.name);
        let has_ptr = s.kinds.contains('p');
        if has_ptr && entry.is_none() {
            panic!("gl-trace: `gl::{}` takes or returns a pointer and has no entry in build.rs `ptr_entry` (hand-written length table)", s.name);
        }
        let decl: Vec<String> = s.params.iter().map(|(n, t)| format!("{n}: {t}")).collect();
        let call: Vec<&str> = s.params.iter().map(|(n, _)| n.as_str()).collect();
        let _ = writeln!(w, "#[allow(non_snake_case, unused_variables, dead_code)] #[inline]");
        let _ = writeln!(w, "pub unsafe fn {}({}) -> {} {{", s.name, decl.join(", "), s.ret);
        let _ = writeln!(w, "    let __r = raw::{}({});", s.name, call.join(", "));
        let _ = writeln!(w, "    if trace::on() {{");
        let _ = writeln!(w, "        let mut __t = trace::begin({id});");
        let (ptrs, post) = entry.unwrap_or((&[], ""));
        for (pn, pt) in &s.params {
            if pt.starts_with('*') {
                let Some((_, expr)) = ptrs.iter().find(|(p, _)| p == pn) else {
                    panic!("gl-trace: `gl::{}` parameter `{pn}` has no entry in build.rs `ptr_entry`", s.name);
                };
                let _ = writeln!(w, "        let __h: u64 = {expr}; __t.word(__h);");
            } else {
                let _ = writeln!(w, "        __t.arg({pn});");
            }
        }
        for (p, _) in ptrs {
            if !s.params.iter().any(|(n, _)| n == p) {
                panic!("gl-trace: `ptr_entry` for `{}` names a missing parameter `{p}`", s.name);
            }
        }
        match kind_of_ret(&s) {
            'v' | 'p' => {}
            _ => {
                let _ = writeln!(w, "        __t.ret(__r);");
            }
        }
        if !post.is_empty() {
            let _ = writeln!(w, "        {post}");
        }
        let hook = hook_entry(&s.name);
        if !hook.is_empty() {
            let _ = writeln!(w, "        {hook}");
        }
        let _ = writeln!(w, "    }}");
        let _ = writeln!(w, "    __r\n}}\n");
        let _ = writeln!(table, "    ({:?}, {:?}),", s.name, s.kinds);
    }
    table.push_str("];\n");
    (w, table)
}

fn kind_of_ret(s: &Sig) -> char {
    s.kinds.chars().last().unwrap()
}
