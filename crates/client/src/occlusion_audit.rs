//! `MC_OCC_AUDIT=1` (a debug tool of the occlusion culling, `occlusion`): the fixed-function state before and after a draw call.
//!
//! Skipping the draw of a hidden object changes no pixel only if drawing it would have left the GL state as it found it. This
//! snapshots the state that the entity and block entity renderers can touch (capabilities, blend / depth / alpha / cull state, the
//! current colour, normal and texture coordinates of both units, bound textures, the matrices and stack depths, the lights and
//! the material, the texture environment, the client arrays) and prints every difference as `[occ-audit] <what>: <name> a -> b`.

use render_gl::gl;
use std::sync::OnceLock;

pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MC_OCC_AUDIT").is_some())
}

/// One state value per line: `name=value`.
pub fn snapshot() -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut int = |name: &str, pname: u32, n: usize| {
            let mut v = [0i32; 16];
            gl::GetIntegerv(pname, v.as_mut_ptr());
            out.push(format!("{name}={:?}", &v[..n]));
        };
        for (name, p, n) in [
            ("blend_src", gl::BLEND_SRC, 1),
            ("blend_dst", gl::BLEND_DST, 1),
            ("blend_src_alpha", gl::BLEND_SRC_ALPHA, 1),
            ("blend_dst_alpha", gl::BLEND_DST_ALPHA, 1),
            ("depth_func", gl::DEPTH_FUNC, 1),
            ("alpha_func", gl::ALPHA_TEST_FUNC, 1),
            ("cull_mode", gl::CULL_FACE_MODE, 1),
            ("front_face", gl::FRONT_FACE, 1),
            ("shade_model", gl::SHADE_MODEL, 1),
            ("matrix_mode", gl::MATRIX_MODE, 1),
            ("active_texture", gl::ACTIVE_TEXTURE, 1),
            ("client_active_texture", gl::CLIENT_ACTIVE_TEXTURE, 1),
            ("mv_depth", gl::MODELVIEW_STACK_DEPTH, 1),
            ("proj_depth", gl::PROJECTION_STACK_DEPTH, 1),
            ("tex_depth", gl::TEXTURE_STACK_DEPTH, 1),
            ("polygon_mode", gl::POLYGON_MODE, 2),
            ("color_material_face", gl::COLOR_MATERIAL_FACE, 1),
            ("color_material_param", gl::COLOR_MATERIAL_PARAMETER, 1),
            ("fog_mode", gl::FOG_MODE, 1),
            ("front_face", gl::FRONT_FACE, 1),
            ("list_base", gl::LIST_BASE, 1),
            ("light_model_two_side", gl::LIGHT_MODEL_TWO_SIDE, 1),
            ("light_model_local", gl::LIGHT_MODEL_LOCAL_VIEWER, 1),
            ("unpack_align", gl::UNPACK_ALIGNMENT, 1),
        ] {
            int(name, p, n);
        }
        // booleans
        let mut b = [0u8; 4];
        gl::GetBooleanv(gl::DEPTH_WRITEMASK, b.as_mut_ptr());
        out.push(format!("depth_mask={:?}", &b[..1]));
        gl::GetBooleanv(gl::COLOR_WRITEMASK, b.as_mut_ptr());
        out.push(format!("color_mask={b:?}"));
        // capabilities
        for (name, cap) in [
            ("TEXTURE_2D", gl::TEXTURE_2D),
            ("ALPHA_TEST", gl::ALPHA_TEST),
            ("BLEND", gl::BLEND),
            ("CULL_FACE", gl::CULL_FACE),
            ("DEPTH_TEST", gl::DEPTH_TEST),
            ("LIGHTING", gl::LIGHTING),
            ("LIGHT0", gl::LIGHT0),
            ("LIGHT1", gl::LIGHT1),
            ("LIGHT2", gl::LIGHT2),
            ("COLOR_MATERIAL", gl::COLOR_MATERIAL),
            ("NORMALIZE", gl::NORMALIZE),
            ("RESCALE_NORMAL", 0x803A),
            ("FOG", gl::FOG),
            ("POLYGON_OFFSET_FILL", gl::POLYGON_OFFSET_FILL),
            ("STENCIL_TEST", gl::STENCIL_TEST),
            ("SCISSOR_TEST", gl::SCISSOR_TEST),
            ("TEXTURE_GEN_S", gl::TEXTURE_GEN_S),
            ("TEXTURE_GEN_T", gl::TEXTURE_GEN_T),
            ("TEXTURE_GEN_R", gl::TEXTURE_GEN_R),
            ("TEXTURE_GEN_Q", gl::TEXTURE_GEN_Q),
            ("LINE_SMOOTH", gl::LINE_SMOOTH),
            ("COLOR_LOGIC_OP", gl::COLOR_LOGIC_OP),
            ("VERTEX_ARRAY", gl::VERTEX_ARRAY),
            ("COLOR_ARRAY", gl::COLOR_ARRAY),
            ("NORMAL_ARRAY", gl::NORMAL_ARRAY),
            ("TEXTURE_COORD_ARRAY", gl::TEXTURE_COORD_ARRAY),
        ] {
            out.push(format!("{name}={}", gl::IsEnabled(cap)));
        }
        // floats
        let mut f = [0f32; 16];
        for (name, p, n) in [
            ("alpha_ref", gl::ALPHA_TEST_REF, 1),
            ("current_color", gl::CURRENT_COLOR, 4),
            ("current_normal", gl::CURRENT_NORMAL, 3),
            ("line_width", gl::LINE_WIDTH, 1),
            ("light_model_ambient", gl::LIGHT_MODEL_AMBIENT, 4),
            ("fog_density", gl::FOG_DENSITY, 1),
            ("fog_start", gl::FOG_START, 1),
            ("fog_end", gl::FOG_END, 1),
            ("fog_color", gl::FOG_COLOR, 4),
            ("modelview", gl::MODELVIEW_MATRIX, 16),
            ("projection", gl::PROJECTION_MATRIX, 16),
            ("tex_matrix", gl::TEXTURE_MATRIX, 16),
        ] {
            gl::GetFloatv(p, f.as_mut_ptr());
            out.push(format!("{name}={:?}", &f[..n]));
        }
        // per texture unit
        let mut active = 0;
        gl::GetIntegerv(gl::ACTIVE_TEXTURE, &mut active);
        let mut client = 0;
        gl::GetIntegerv(gl::CLIENT_ACTIVE_TEXTURE, &mut client);
        for unit in [gl::TEXTURE0, gl::TEXTURE1] {
            gl::ActiveTexture(unit);
            gl::ClientActiveTexture(unit);
            let mut v = 0;
            gl::GetIntegerv(gl::TEXTURE_BINDING_2D, &mut v);
            out.push(format!("unit{}_binding={v}", unit - gl::TEXTURE0));
            out.push(format!("unit{}_2d={}", unit - gl::TEXTURE0, gl::IsEnabled(gl::TEXTURE_2D)));
            out.push(format!("unit{}_coord_array={}", unit - gl::TEXTURE0, gl::IsEnabled(gl::TEXTURE_COORD_ARRAY)));
            gl::GetFloatv(gl::CURRENT_TEXTURE_COORDS, f.as_mut_ptr());
            out.push(format!("unit{}_coords={:?}", unit - gl::TEXTURE0, &f[..4]));
            gl::GetFloatv(gl::TEXTURE_MATRIX, f.as_mut_ptr());
            out.push(format!("unit{}_matrix={:?}", unit - gl::TEXTURE0, &f[..16]));
            let mut m = 0;
            gl::GetTexEnviv(gl::TEXTURE_ENV, gl::TEXTURE_ENV_MODE, &mut m);
            out.push(format!("unit{}_env={m}", unit - gl::TEXTURE0));
        }
        gl::ActiveTexture(active as u32);
        gl::ClientActiveTexture(client as u32);
        // lights and the material
        for (name, light) in [("light0", gl::LIGHT0), ("light1", gl::LIGHT1)] {
            for (what, p) in [("pos", gl::POSITION), ("diffuse", gl::DIFFUSE), ("ambient", gl::AMBIENT), ("specular", gl::SPECULAR)] {
                gl::GetLightfv(light, p, f.as_mut_ptr());
                out.push(format!("{name}_{what}={:?}", &f[..4]));
            }
        }
        for (what, p) in [("ambient", gl::AMBIENT), ("diffuse", gl::DIFFUSE), ("specular", gl::SPECULAR), ("emission", gl::EMISSION)] {
            gl::GetMaterialfv(gl::FRONT, p, f.as_mut_ptr());
            out.push(format!("material_{what}={:?}", &f[..4]));
        }
        gl::GetMaterialfv(gl::FRONT, gl::SHININESS, f.as_mut_ptr());
        out.push(format!("material_shininess={:?}", &f[..1]));
    }
    out
}

/// Prints the differences of two snapshots under a label, once per distinct (label, difference) pair.
pub fn report(what: &str, before: &[String], after: &[String]) {
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;
    // (how many draws were compared, so that a silent audit can be told from an idle one)
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let n = COUNT.fetch_add(1, Ordering::Relaxed) + 1;
    if n.is_power_of_two() {
        eprintln!("[occ-audit-count] {n} draws compared ({what} ...)");
    }
    static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    // (the texture bound, the unit 0 texture coordinate and the current normal differ after every draw: each renderer sets them before it
    // draws; `MC_OCC_AUDIT=all` lists them too)
    let all = std::env::var("MC_OCC_AUDIT").is_ok_and(|v| v == "all");
    for (a, b) in before.iter().zip(after) {
        let noise = ["unit0_binding", "unit0_coords", "current_normal"].iter().any(|n| a.starts_with(n));
        if a != b && (all || !noise) {
            let line = format!("[occ-audit] {what}: {a} -> {b}");
            let mut seen = SEEN.lock().unwrap();
            if seen.get_or_insert_with(HashSet::new).insert(line.clone()) {
                eprintln!("{line}");
            }
        }
    }
}

/// `MC_LEAK_AUDIT=1` (P7-12): the GL state at the start of every entity draw against the state the batch started from (`entity_render::begin`),
/// printed as `[leak-audit] <entity> after <previous entity>: <name> a -> b` once per distinct line: what one entity's renderer leaves for
/// the next, and `[leak-audit] batch start: ...` for what the frame's code before the entities leaves differently from the last frame.
/// (The lightmap coordinate and the colour are set for every entity, as `EntityRenderDispatcher.render` does: not listed.) The original
/// leaks some state too (`renderStuckArrows`' lights, `SlimeRenderer`'s `GL_NORMALIZE`, the glint's blend function, the lead knot's face
/// culling): a line is a lead to compare with it, not a fault. `MC_LEAK_AUDIT=<file>` also appends the lines to that file.
pub mod leak {
    use std::cell::RefCell;
    use std::sync::OnceLock;

    pub fn enabled() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| std::env::var_os("MC_LEAK_AUDIT").is_some())
    }

    thread_local! {
        static STATE: RefCell<(Vec<String>, String)> = const { RefCell::new((Vec::new(), String::new())) };
    }

    /// The batch starts: its state is the reference.
    pub fn begin() {
        let s = super::snapshot();
        STATE.with(|c| {
            let mut c = c.borrow_mut();
            // (the state the batch starts from against the last frame's: what the frame's code before the entities leaves)
            for (a, b) in c.0.iter().zip(&s) {
                let noise = ["modelview", "projection", "light0_pos", "light1_pos", "fog_color", "unit0_coords", "unit1_coords", "current_normal", "unit0_binding"].iter().any(|n| a.starts_with(n));
                if a != b && !noise {
                    super::report_line(format!("[leak-audit] batch start: {a} -> {b}"));
                }
            }
            *c = (s, "begin".into());
        });
    }

    /// An entity is about to be drawn.
    pub fn entity(what: String) {
        let now = super::snapshot();
        STATE.with(|c| {
            let mut c = c.borrow_mut();
            if c.0.is_empty() {
                return;
            }
            let label = format!("{what} after {}", c.1);
            for (a, b) in c.0.iter().zip(&now) {
                let noise = ["unit0_binding", "unit0_coords", "unit1_coords", "current_color", "current_normal"].iter().any(|n| a.starts_with(n));
                if a != b && !noise {
                    super::report_line(format!("[leak-audit] {label}: {a} -> {b}"));
                }
            }
            c.1 = what;
        });
    }
}

fn report_line(line: String) {
    use std::collections::HashSet;
    use std::sync::Mutex;
    static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap();
    if seen.get_or_insert_with(HashSet::new).insert(line.clone()) {
        // (`MC_LEAK_AUDIT=<file>`: appended to that file as well)
        if let Some(path) = std::env::var_os("MC_LEAK_AUDIT").filter(|v| v.len() > 1) {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                let _ = writeln!(f, "{line}");
            }
        }
        eprintln!("{line}");
    }
}
