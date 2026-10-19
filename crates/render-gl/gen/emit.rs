//! The pure part of the binding generator: the used-command scan, one command's signature (`Sig`) and the emitters of the
//! wrapper modes (the GL call trace, the `vulkan` dispatch layer). `build.rs` includes it; `lib.rs` includes it in test builds
//! only, so the emitters have unit tests (the registry walk, which needs `gl_generator`, stays in `build.rs`).
#![allow(dead_code)]
use std::collections::BTreeSet;
use std::fmt::Write as _;

// ---------------------------------------------------------------- the used-command scan
/// Every `gl::Ident` (not preceded by an identifier character, so `render_gl::X` does not count; line comments skipped)
/// whose `Ident` is a command of the registry.
pub fn scan_text(text: &str, names: &BTreeSet<String>, used: &mut BTreeSet<String>) {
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
pub struct Sig {
    pub name: String,
    /// `(identifier, type text)`; the type text is valid in a module that glob-imports the bindings.
    pub params: Vec<(String, String)>,
    pub ret: String,
    /// One character per parameter (see `kind`), `>`, the return kind.
    pub kinds: String,
}

impl Sig {
    /// `params`: `(identifier, type text as the registry gives it)`.
    pub fn new(name: &str, params: &[(&str, &str)], ret: &str) -> Sig {
        let mut kinds: String = params.iter().map(|(_, t)| kind(t)).collect();
        kinds.push('>');
        kinds.push(kind(ret));
        Sig {
            name: name.to_string(),
            params: params.iter().map(|(n, t)| (n.to_string(), fix_ty(t))).collect(),
            ret: fix_ty(ret),
            kinds,
        }
    }
}

/// The registry's `__gl_imports::raw::c_void` is `std::os::raw::c_void` in the generated module.
pub fn fix_ty(t: &str) -> String {
    t.replace("__gl_imports::raw::", "std::os::raw::")
}

/// The decoder's view of a type: e enum, i int, u uint, f float, d double, b ubyte / boolean, B byte, s short, S ushort,
/// l 64-bit int, L 64-bit uint, p pointer, v void.
pub fn kind(ty: &str) -> char {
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

pub fn kind_of_ret(s: &Sig) -> char {
    s.kinds.chars().last().unwrap()
}

// ---------------------------------------------------------------- the pointer commands (shared: the trace and the dispatch layer)
/// What the tracer records for a command that takes or returns a pointer: `(parameter, expression)` pairs (the expression gives
/// the word for that pointer parameter: a content hash, or 0) and statements run after the arguments (out-values, name
/// lists, the client-array state). Every pointer command the sources use must be here, else the build fails (in the `vulkan`
/// mode too: the entry names the pointer parameters and their lengths, which a backend has to know).
pub type PtrEntry = (&'static [(&'static str, &'static str)], &'static str);

pub fn ptr_entry(name: &str) -> Option<PtrEntry> {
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
pub fn hook_entry(name: &str) -> &'static str {
    match name {
        "PixelStorei" => "__t.pixel_store(pname, param);",
        "EnableClientState" => "__t.client_state(array, true);",
        "DisableClientState" => "__t.client_state(array, false);",
        "ClientActiveTexture" => "__t.client_unit(texture);",
        "DrawArrays" => "__t.draw_arrays(first, count);",
        _ => "",
    }
}

/// The parameters (and `"<return>"`) of a command that are pointers, checked against the `ptr_entry` table: a pointer command
/// without an entry fails the build (`mode` names the feature in the message).
fn checked_pointers(s: &Sig, mode: &str) -> Option<PtrEntry> {
    let entry = ptr_entry(&s.name);
    if s.kinds.contains('p') && entry.is_none() {
        panic!(
            "{mode}: `gl::{}` takes or returns a pointer and has no entry in build.rs `ptr_entry` (hand-written length table)",
            s.name
        );
    }
    if let Some((ptrs, _)) = entry {
        for (p, _) in ptrs {
            if !s.params.iter().any(|(n, _)| n == p) {
                panic!("{mode}: `ptr_entry` for `{}` names a missing parameter `{p}`", s.name);
            }
        }
    }
    entry
}

// ---------------------------------------------------------------- the trace wrappers
/// The trace wrappers (`gl-trace`) and the function table. `callee` is the module the wrapper calls: `raw`, or `disp` when the
/// `vulkan` dispatch layer sits below the trace.
pub fn emit_trace(sigs: &[Sig], callee: &str) -> (String, String) {
    let mut w = String::new();
    let mut table = String::from("pub const FUNCS: &[(&str, &str)] = &[\n");
    for (idx, s) in sigs.iter().enumerate() {
        let id = idx + 1;
        let entry = checked_pointers(s, "gl-trace");
        let decl: Vec<String> = s.params.iter().map(|(n, t)| format!("{n}: {t}")).collect();
        let call: Vec<&str> = s.params.iter().map(|(n, _)| n.as_str()).collect();
        let _ = writeln!(w, "#[allow(non_snake_case, unused_variables, dead_code)] #[inline]");
        let _ = writeln!(w, "pub unsafe fn {}({}) -> {} {{", s.name, decl.join(", "), s.ret);
        let _ = writeln!(w, "    let __r = {callee}::{}({});", s.name, call.join(", "));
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
        match kind_of_ret(s) {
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

// ---------------------------------------------------------------- the dispatch layer (feature `vulkan`, docs/CLIENT_PERF_VULKAN.md D1)
/// The `GlApi` trait (one method per command, raw GL signatures, `&self` first), the registration (`register_api`, `vk_active`,
/// `api`) and the `ForwardApi` test backend (calls raw GL, counts the calls in `FORWARDED`). A pointer command's method carries
/// a doc line naming its pointer parameters: their lengths are the ones of `ptr_entry` (the trace's table), and the command
/// must have an entry there.
pub fn emit_api(sigs: &[Sig]) -> String {
    let mut w = String::new();
    w.push_str("/// The GL calls the client makes, with the signatures of the raw bindings (generated: one method per command the sources use).\n");
    w.push_str("/// A backend registers itself once with [`register_api`]; from then on every `gl::X` call goes to it.\n");
    w.push_str("pub trait GlApi: Send + Sync {\n");
    for s in sigs {
        let entry = checked_pointers(s, "vulkan");
        let decl: Vec<String> = std::iter::once("&self".to_string()).chain(s.params.iter().map(|(n, t)| format!("{n}: {t}"))).collect();
        if entry.is_some() {
            let ptrs: Vec<&str> = s.params.iter().filter(|(_, t)| t.starts_with('*')).map(|(n, _)| n.as_str()).collect();
            if ptrs.is_empty() {
                let _ = writeln!(w, "    /// Returns a pointer (see `ptr_entry` of build.rs).");
            } else {
                let _ = writeln!(w, "    /// Pointer parameters: {} (lengths: `ptr_entry` of build.rs).", ptrs.join(", "));
            }
        }
        let _ = writeln!(w, "    #[allow(non_snake_case, clippy::too_many_arguments)]");
        let _ = writeln!(w, "    unsafe fn {}({}) -> {};", s.name, decl.join(", "), s.ret);
    }
    w.push_str("}\n\n");
    w.push_str(
        "static __API: std::sync::OnceLock<&'static dyn GlApi> = std::sync::OnceLock::new();\n\n\
         /// Registers the backend (once, at start). False when one is registered already.\n\
         pub fn register_api(api: &'static dyn GlApi) -> bool {\n    __API.set(api).is_ok()\n}\n\n\
         /// True when a backend is registered: every wrapper then dispatches to it instead of raw GL.\n\
         #[inline(always)]\npub fn vk_active() -> bool {\n    __API.get().is_some()\n}\n\n\
         /// The registered backend (panics when none is: callers check [`vk_active`]).\n\
         #[inline(always)]\npub fn api() -> &'static dyn GlApi {\n    match __API.get() {\n        Some(a) => *a,\n        None => panic!(\"no GlApi backend is registered\"),\n    }\n}\n\n",
    );
    w.push_str(
        "/// Calls made through [`ForwardApi`] (a test counter).\n\
         pub static FORWARDED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);\n\n\
         /// The test backend: forwards every call to raw GL. A trace through it must equal the trace of raw GL (`gltrace.py diff`).\n\
         pub struct ForwardApi;\n\n",
    );
    w.push_str("impl GlApi for ForwardApi {\n");
    for s in sigs {
        let decl: Vec<String> = std::iter::once("&self".to_string()).chain(s.params.iter().map(|(n, t)| format!("{n}: {t}"))).collect();
        let call: Vec<&str> = s.params.iter().map(|(n, _)| n.as_str()).collect();
        let _ = writeln!(w, "    #[allow(non_snake_case, clippy::too_many_arguments)] #[inline]");
        let _ = writeln!(w, "    unsafe fn {}({}) -> {} {{", s.name, decl.join(", "), s.ret);
        let _ = writeln!(w, "        FORWARDED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);");
        let _ = writeln!(w, "        raw::{}({})", s.name, call.join(", "));
        let _ = writeln!(w, "    }}");
    }
    w.push_str("}\n\n");
    w
}

/// One wrapper per command: `if vk_active() { api().X(..) } else { raw::X(..) }`.
pub fn emit_dispatch(sigs: &[Sig]) -> String {
    let mut w = String::new();
    for s in sigs {
        let decl: Vec<String> = s.params.iter().map(|(n, t)| format!("{n}: {t}")).collect();
        let call: Vec<&str> = s.params.iter().map(|(n, _)| n.as_str()).collect();
        let call = call.join(", ");
        let _ = writeln!(w, "#[allow(non_snake_case, unused_variables, dead_code, clippy::too_many_arguments)] #[inline]");
        let _ = writeln!(w, "pub unsafe fn {}({}) -> {} {{", s.name, decl.join(", "), s.ret);
        let _ = writeln!(w, "    if vk_active() {{ api().{}({call}) }} else {{ raw::{}({call}) }}", s.name, s.name);
        let _ = writeln!(w, "}}\n");
    }
    w
}

/// The whole `gl_bindings.rs` of a build with a wrapper layer (`trace` and/or `vulkan`); `cmds` are the used commands.
/// Returns it and the trace's function table (empty without `trace`).
pub fn emit_bindings(sigs: &[Sig], trace: bool, vulkan: bool) -> (String, String) {
    let mut w = String::new();
    w.push_str("pub mod raw { include!(concat!(env!(\"OUT_DIR\"), \"/gl_raw.rs\")); }\npub use self::raw::*;\n");
    if trace {
        w.push_str("use crate::trace;\n");
    }
    w.push('\n');
    let mut table = String::new();
    if vulkan {
        w.push_str(&emit_api(sigs));
    }
    match (trace, vulkan) {
        (true, true) => {
            // the trace is outermost: its wrappers call the dispatch layer, which calls the backend or raw GL
            w.push_str("pub mod disp {\n    use super::*;\n\n");
            w.push_str(&emit_dispatch(sigs));
            w.push_str("}\n\n");
            let (t, tb) = emit_trace(sigs, "disp");
            w.push_str(&t);
            table = tb;
        }
        (true, false) => {
            let (t, tb) = emit_trace(sigs, "raw");
            w.push_str(&t);
            table = tb;
        }
        (false, true) => w.push_str(&emit_dispatch(sigs)),
        (false, false) => panic!("emit_bindings: no wrapper layer requested"),
    }
    (w, table)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    fn enable() -> Sig {
        Sig::new("Enable", &[("cap", "types::GLenum")], "()")
    }
    fn gen_textures() -> Sig {
        Sig::new("GenTextures", &[("n", "types::GLsizei"), ("textures", "*mut types::GLuint")], "()")
    }
    fn get_string() -> Sig {
        Sig::new("GetString", &[("name", "types::GLenum")], "*const types::GLubyte")
    }
    fn light() -> Sig {
        Sig::new("Lightfv", &[("light", "types::GLenum"), ("pname", "types::GLenum"), ("params", "*const types::GLfloat")], "()")
    }

    #[test]
    fn scan_finds_only_registry_commands_with_the_gl_prefix() {
        let names = set(&["Enable", "Disable"]);
        let mut used = BTreeSet::new();
        scan_text("gl::Enable(x); render_gl::Disable(y); // gl::Disable\n let a = gl::TEXTURE_2D; xgl::Disable();", &names, &mut used);
        assert_eq!(used, set(&["Enable"]));
        scan_text("gl::Disable(1)", &names, &mut used);
        assert_eq!(used, set(&["Enable", "Disable"]));
    }

    #[test]
    fn kinds_follow_the_parameters_and_the_return() {
        assert_eq!(gen_textures().kinds, "ip>v");
        assert_eq!(get_string().kinds, "e>p");
        assert_eq!(light().kinds, "eep>v");
        assert_eq!(Sig::new("Color4f", &[("r", "types::GLfloat"); 4], "()").kinds, "ffff>v");
        assert_eq!(fix_ty("*const __gl_imports::raw::c_void"), "*const std::os::raw::c_void");
    }

    #[test]
    fn the_trait_has_one_method_per_command_with_the_raw_signature() {
        let api = emit_api(&[enable(), gen_textures(), light()]);
        assert!(api.contains("pub trait GlApi: Send + Sync {"));
        assert!(api.contains("unsafe fn Enable(&self, cap: types::GLenum) -> ();"));
        assert!(api.contains("unsafe fn GenTextures(&self, n: types::GLsizei, textures: *mut types::GLuint) -> ();"));
        assert!(api.contains("unsafe fn Lightfv(&self, light: types::GLenum, pname: types::GLenum, params: *const types::GLfloat) -> ();"));
        // trait + ForwardApi: two methods each
        assert_eq!(api.matches("unsafe fn Enable(").count(), 2);
        assert_eq!(api.matches("unsafe fn GenTextures(").count(), 2);
        assert!(api.contains("raw::Enable(cap)"));
        assert!(api.contains("raw::GenTextures(n, textures)"));
        assert!(api.contains("pub struct ForwardApi;"));
        assert!(api.contains("impl GlApi for ForwardApi {"));
        assert!(api.contains("FORWARDED.fetch_add(1"));
        assert!(api.contains("pub fn register_api(api: &'static dyn GlApi) -> bool"));
        assert!(api.contains("pub fn vk_active() -> bool"));
        assert!(api.contains("pub fn api() -> &'static dyn GlApi"));
    }

    #[test]
    fn a_pointer_command_keeps_its_length_table_entry() {
        let api = emit_api(&[enable(), gen_textures(), get_string(), light()]);
        // the pointer parameters are named for the backend, plain commands carry no such line
        assert!(api.contains("/// Pointer parameters: textures (lengths: `ptr_entry` of build.rs).\n"));
        assert!(api.contains("/// Pointer parameters: params (lengths: `ptr_entry` of build.rs).\n"));
        assert!(api.contains("/// Returns a pointer (see `ptr_entry` of build.rs).\n"), "GetString returns a pointer and takes none");
        assert_eq!(api.matches("/// Pointer parameters:").count(), 2);
        assert_eq!(api.matches("/// Returns a pointer").count(), 1);
        // every pointer entry names a parameter of its command
        for name in ["GetFloatv", "TexImage2D", "CallLists", "ReadPixels"] {
            assert!(ptr_entry(name).is_some(), "{name}");
        }
        assert!(ptr_entry("Enable").is_none());
    }

    #[test]
    #[should_panic(expected = "has no entry in build.rs `ptr_entry`")]
    fn a_pointer_command_without_an_entry_fails_the_api() {
        emit_api(&[Sig::new("Mystery", &[("p", "*const types::GLfloat")], "()")]);
    }

    #[test]
    #[should_panic(expected = "has no entry in build.rs `ptr_entry`")]
    fn a_pointer_command_without_an_entry_fails_the_trace() {
        emit_trace(&[Sig::new("Mystery", &[("p", "*const types::GLfloat")], "()")], "raw");
    }

    #[test]
    #[should_panic(expected = "names a missing parameter")]
    fn an_entry_naming_a_missing_parameter_fails() {
        // Lightfv's entry names `params`
        emit_api(&[Sig::new("Lightfv", &[("light", "types::GLenum"), ("pname", "types::GLenum"), ("other", "*const types::GLfloat")], "()")]);
    }

    #[test]
    fn the_wrapper_dispatches_when_active_and_calls_raw_otherwise() {
        let d = emit_dispatch(&[enable(), gen_textures()]);
        assert!(d.contains("pub unsafe fn Enable(cap: types::GLenum) -> () {"));
        assert!(d.contains("if vk_active() { api().Enable(cap) } else { raw::Enable(cap) }"));
        assert!(d.contains("if vk_active() { api().GenTextures(n, textures) } else { raw::GenTextures(n, textures) }"));
        assert_eq!(d.matches("pub unsafe fn").count(), 2);
    }

    #[test]
    fn the_layers_compose_with_the_trace_outermost() {
        let sigs = [enable(), gen_textures()];
        let (both, table) = emit_bindings(&sigs, true, true);
        assert!(both.contains("pub mod disp {"));
        // the trace wrapper calls disp, disp's wrapper calls the backend / raw
        assert!(both.contains("let __r = disp::Enable(cap);"));
        assert!(both.contains("raw::Enable(cap) }"));
        assert!(both.find("pub mod disp {").unwrap() < both.find("let __r = disp::Enable").unwrap());
        assert!(table.contains("(\"Enable\", \"e>v\")"));
        assert!(table.contains("(\"GenTextures\", \"ip>v\")"));
        // trace alone: no dispatch layer, no trait
        let (t, _) = emit_bindings(&sigs, true, false);
        assert!(t.contains("let __r = raw::Enable(cap);"));
        assert!(!t.contains("GlApi") && !t.contains("vk_active"));
        // vulkan alone: no trace
        let (v, table) = emit_bindings(&sigs, false, true);
        assert!(v.contains("pub trait GlApi"));
        assert!(!v.contains("trace::"));
        assert!(!v.contains("pub mod disp"));
        assert!(v.contains("if vk_active() { api().Enable(cap) } else { raw::Enable(cap) }"));
        assert!(table.is_empty());
    }

    #[test]
    fn the_trace_ids_follow_the_command_order() {
        let (w, table) = emit_trace(&[enable(), gen_textures()], "raw");
        assert!(w.contains("trace::begin(1)") && w.contains("trace::begin(2)"));
        assert!(table.starts_with("pub const FUNCS: &[(&str, &str)] = &[\n    (\"Enable\", \"e>v\"),\n"));
        assert!(table.ends_with("];\n"));
    }

    #[test]
    fn the_trace_records_the_post_statement_and_the_hook_of_a_command() {
        let (w, _) = emit_trace(&[gen_textures()], "raw");
        assert!(w.contains("        __t.out_u32(textures, n as usize);\n"));
        let (w, _) = emit_trace(&[Sig::new("DisableClientState", &[("array", "types::GLenum")], "()")], "raw");
        assert!(w.contains("        __t.client_state(array, false);\n"));
        let (w, _) = emit_trace(&[Sig::new("EnableClientState", &[("array", "types::GLenum")], "()")], "raw");
        assert!(w.contains("        __t.client_state(array, true);\n"));
        // a command without either has no stray statement line
        let (w, _) = emit_trace(&[enable()], "raw");
        assert!(!w.lines().any(|l| l.trim().is_empty() && l.starts_with(' ')), "{w}");
        assert_eq!(hook_entry("Enable"), "");
        assert_eq!(hook_entry("DrawArrays"), "__t.draw_arrays(first, count);");
    }

    #[test]
    fn the_scan_ends_cleanly_at_the_end_of_the_text() {
        let names = set(&["Enable"]);
        let mut used = BTreeSet::new();
        scan_text("let f = gl::Enable", &names, &mut used);
        assert_eq!(used, set(&["Enable"]));
        scan_text("gl::", &names, &mut BTreeSet::new());
        scan_text("gl", &names, &mut BTreeSet::new());
    }

    #[test]
    fn the_bindings_start_with_the_raw_module_and_its_reexport() {
        let (v, _) = emit_bindings(&[enable()], false, true);
        assert!(v.starts_with("pub mod raw { include!(concat!(env!(\"OUT_DIR\"), \"/gl_raw.rs\")); }\npub use self::raw::*;\n\n"));
        let (t, _) = emit_bindings(&[enable()], true, false);
        assert!(t.starts_with("pub mod raw { include!(concat!(env!(\"OUT_DIR\"), \"/gl_raw.rs\")); }\npub use self::raw::*;\nuse crate::trace;\n\n"));
    }
}
