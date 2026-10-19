"""Mutants of the VK-UI slice (in-game Rust graphics screens, the fog curve editor, the options file store, the launcher read-back): the production lines the
unit tests (client `fog_curve_edit`, `gfx_rows`, `gfx_options` store tests, `gfx_screens` page tests; launcher `game_graphics_tests`) are meant to pin.
Run: python -I tools/scripts/remote.py mutate tests/mutants/vk-ui.py --testpar "-p client -p launcher --profile release --no-doc" --vm oracle -n 1
Not covered by any test (they need a window / the renderer): the screens' drawing and mouse code (`gfx_screens.rs`, `fog_curve_screen.rs`), `Global::set_current`,
`apply_live` and `fall_back_to_gl` (process-wide state shared by the other tests), `vk_backend::apply_fog_curve`; the GUI scenes and the live check
(`tools/scripts/check_vk_ui_live.py`) cover them."""
MUTS = [
    # --- client: fog_curve_edit.rs
    ('crates/client/src/fog_curve_edit.rs', 'pub const MIN_GAP: i32 = 10;', 'pub const MIN_GAP: i32 = 9;'),
    ('crates/client/src/fog_curve_edit.rs', '        if i == 0 || i + 1 >= self.points.len() || self.points.len() <= 2 {', '        if i == 0 || i + 1 > self.points.len() || self.points.len() <= 2 {'),
    ('crates/client/src/fog_curve_edit.rs', '            let lo = self.points[i - 1].0 + MIN_GAP;', '            let lo = self.points[i - 1].0 - MIN_GAP;'),
    ('crates/client/src/fog_curve_edit.rs', '        let x = if i == 0 || i == last {', '        let x = if i == 0 {'),
    ('crates/client/src/fog_curve_edit.rs', '        if at > 0 && x - self.points[at - 1].0 < MIN_GAP {', '        if at > 0 && x - self.points[at - 1].0 <= MIN_GAP {'),
    ('crates/client/src/fog_curve_edit.rs', 'best.is_none_or(|(_, bd)| d < bd)', 'best.is_none_or(|(_, bd)| d > bd)'),
    ('crates/client/src/fog_curve_edit.rs', 'if points.len() < MAX_CURVE_POINTS && points[0].0 >= MIN_GAP {', 'if points.len() <= MAX_CURVE_POINTS && points[0].0 >= MIN_GAP {'),
    ('crates/client/src/fog_curve_edit.rs', 'self.y as f32 + (1.0 - y) * self.h as f32', 'self.y as f32 + y * self.h as f32'),
    ('crates/client/src/fog_curve_edit.rs', '        mx >= self.x && my >= self.y && mx <= self.x + self.w && my <= self.y + self.h', '        mx >= self.x && my >= self.y && mx < self.x + self.w && my <= self.y + self.h'),
    # --- client: gfx_options.rs (the store)
    ('crates/client/src/gfx_options.rs', '        changed || first', '        changed'),
    ('crates/client/src/gfx_options.rs', '        if !self.dirty {\n            return Ok(false);', '        if false {\n            return Ok(false);'),
    ('crates/client/src/gfx_options.rs', '        self.dirty = false;\n        Ok(true)', '        Ok(true)'),
    ('crates/client/src/gfx_options.rs', '.filter(|k| !order.contains(k)).collect();', '.filter(|k| order.contains(k)).collect();'),
    ('crates/client/src/gfx_options.rs', '            Some(k) if self.edited.contains(&k.to_ascii_lowercase()) => None,', '            Some(k) if !self.edited.contains(&k.to_ascii_lowercase()) => None,'),
    ('crates/client/src/gfx_options.rs', '    note(start.gpu_culling != now.gpu_culling, "gpu_culling");', '    note(start.gpu_culling == now.gpu_culling, "gpu_culling");'),
    ('crates/client/src/gfx_options.rs', '        ("rod_fix".into(), onoff(o.rod_fix)),', '        ("rod_fix".into(), onoff(!o.rod_fix)),'),
    ('crates/client/src/gfx_options.rs', 'percent / 100, percent % 100)', 'percent / 100, percent % 10)'),
    ('crates/client/src/gfx_options.rs', '"terrain_path", "particle_path", "entity_path"]', '"terrain_path", "particle_path"]'),
    # --- client: gfx_rows.rs
    ('crates/client/src/gfx_rows.rs', '        !self.vulkan_only || vulkan_running', '        !self.vulkan_only && vulkan_running'),
    ('crates/client/src/gfx_rows.rs', 'pub const FPS_NOTCHES: i32 = 27;', 'pub const FPS_NOTCHES: i32 = 28;'),
    ('crates/client/src/gfx_rows.rs', 'pub const FOG_SCALE_PERCENT: (i32, i32, i32) = (25, 400, 5);', 'pub const FOG_SCALE_PERCENT: (i32, i32, i32) = (25, 400, 10);'),
    ('crates/client/src/gfx_rows.rs', 'if value.as_deref().is_some_and(on) { "off" } else { "on" }.to_string())),', 'if value.as_deref().is_some_and(on) { "on" } else { "off" }.to_string())),'),
    # --- launcher: game.rs (the read-back)
    ('crates/launcher/src/game.rs', '        if !text.starts_with(GAME_MARKER) {', '        if false {'),
    ('crates/launcher/src/game.rs', '        let changed = adopted != settings.graphics;', '        let changed = adopted == settings.graphics;'),
    ('crates/launcher/src/game.rs', '        v.push(("entity_path", self.entity_path.key().to_string()));', '        // (mutant: deleted)'),
    ('crates/launcher/src/game.rs', 'g.rod_fix = flag("rod_fix").unwrap_or_else(|| rod_fix_default(&g.renderer));', 'g.rod_fix = flag("rod_fix").unwrap_or(false);'),
    ('crates/launcher/src/game.rs', 'pub const GAME_MARKER: &str = "# written by the game";', 'pub const GAME_MARKER: &str = "# written by the gamer";'),
    # --- VK-UI part 2: the render distance slider and the Video Settings layout
    ('crates/client/src/gfx_options.rs', '    (0..=3).min_by_key(|&p| ((preset_chunks(p) - chunks).abs(), p)).unwrap_or(0)', '    (0..=3).min_by_key(|&p| ((preset_chunks(p) - chunks).abs(), -p)).unwrap_or(0)'),
    ('crates/client/src/gfx_options.rs', '    } else if is_preset_chunks(c) {\n        (c, "render_distance_gl", None)', '    } else if !is_preset_chunks(c) {\n        (c, "render_distance_gl", None)'),
    ('crates/client/src/gfx_options.rs', 'pub const GL_RENDER_DISTANCE_RANGE: (i32, i32) = (2, 16);', 'pub const GL_RENDER_DISTANCE_RANGE: (i32, i32) = (2, 17);'),
    ('crates/client/src/gfx_options.rs', '    preset_chunks(nearest_preset(chunks)) == chunks', '    preset_chunks(nearest_preset(chunks)) <= chunks'),
    ('crates/client/src/options_screens.rs', '        Slot::Opt(Opt::EnableVsync),\n        Slot::Opt(Opt::ViewBobbing),', '        Slot::Rust,\n        Slot::Opt(Opt::ViewBobbing),'),
    ('crates/client/src/options.rs', '        self.info().1 || self == Opt::RenderDistance', '        self.info().1'),
    ('crates/launcher/src/game.rs', '        if let Some(gl) = self.render_distance_gl {', '        if let Some(gl) = self.render_distance_gl.filter(|_| false) {'),
]
