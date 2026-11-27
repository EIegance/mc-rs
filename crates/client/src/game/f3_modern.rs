//! The game's side of the modern debug screen (`bp_modern_f3`, see [`crate::modern_f3`] for the lines): gathers what the HUD shows, draws the two
//! columns with the grey line backgrounds, and the chunk borders of F3 + G. All of it is 2D text and immediate-mode lines, so both renderers
//! draw it (the Vulkan one through its GL emulation, like the vanilla F3 text).

use super::*;
use crate::modern_f3 as m;

impl Game {
    /// The left column of the modern F3 (empty strings are blank lines).
    fn modern_f3_left(&self, ctx: &Ctx) -> Vec<String> {
        let counts = self.render_counts;
        let particles: usize = self.particles.counts()[..3].iter().sum();
        let chunks_loaded = match self.world.as_ref() {
            Some(w) => w.chunk_map().len(),
            None => self.view_chunks.len(),
        };
        let radius = crate::gfx_options::render_distance().unwrap_or_else(|| (crate::render_world::chunk_count(ctx.options.view_distance) - 1) / 2);
        let (px, py, pz) = self.pos;
        let feet = self.body.as_ref().map_or(py - 1.62, |b| b.base.shape.min_y);
        let (fx, fy, fz) = (px.floor() as i32, feet.floor() as i32, pz.floor() as i32);
        let dimension = self.world.as_ref().map_or(self.sky.dimension, |w| w.dimension);
        let mut v = vec![
            m::header(),
            m::fps_line(&ctx.perf.counter_text(), ctx.options.vsync, ctx.options.fancy_graphics, ctx.options.render_clouds),
            m::tick_line(ctx.perf.tps),
            m::chunk_stats_line(counts.compiled, counts.chunks, radius),
            m::entity_line(counts.rendered_entities, counts.entities),
            m::particle_line(particles),
            m::cache_line(chunks_loaded),
            m::dimension_name(dimension).to_string(),
            String::new(),
            m::xyz_line(px, feet, pz),
            m::block_line(fx, fy, fz),
            m::chunk_line(fx, fy, fz),
            m::facing_line(self.yaw, self.pitch),
        ];
        // the light and the biome of the cell the feet are in, when its chunk is there
        if let Some(c) = self.chunk_at(fx >> 4, fz >> 4) {
            let (lx, lz) = (fx & 15, fz & 15);
            let b = c.bounds();
            let y = fy.clamp(b.min_y, b.max_y - 1);
            let has_sky = self.has_sky_light();
            v.push(m::light_line(chunk_light(c, true, lx, y, lz, has_sky), chunk_light(c, false, lx, y, lz, has_sky)));
            let mut biome = mc_core::client_bands::biome_of(c.biomes[(lz << 4 | lx) as usize]).name;
            // (WG-E2: the band biome of the cell, if the server defined one)
            if let Some(band) = mc_core::client_bands::of_cell(c, lx, y, lz) {
                biome = band.biome.name;
            }
            v.push(m::biome_line(biome));
        }
        if let Some(w) = self.world.as_ref() {
            v.push(m::difficulty_line(w.difficulty, m::day_ticks(crate::settings_store::f3_day_counter(), w.played_net.unwrap_or(w.time), w.day_time)));
        }
        // WG-D6 (not vanilla): a world with bands names the rows it has
        let b = self.bounds();
        if !b.is_vanilla() {
            v.push(format!("Rows: {} to {}", b.min_y, b.max_y - 1));
        }
        // the native Vulkan terrain's draw list (VK10; Rust-only, no lines while the GL renderer runs)
        let vk = crate::vk_backend::terrain_f3_lines();
        if !vk.is_empty() {
            v.push(String::new());
            v.extend(vk);
        }
        // ATM-2 (not vanilla): the biome atmosphere's line, only while it runs
        if let Some(l) = crate::atmos_client::f3_line() {
            v.push(l);
        }
        v
    }

    /// The right column of the modern F3.
    fn modern_f3_right(&self, ctx: &Ctx) -> Vec<String> {
        let mem = crate::debug_info::memory();
        let mut v = vec![m::runtime_line()];
        v.extend(m::memory_lines(mem.used, mem.allocated, mem.max));
        v.push(String::new());
        v.push(m::cpu_line(std::thread::available_parallelism().map_or(1, |n| n.get()), &m::cpu_name()));
        v.push(String::new());
        let (vendor, renderer, version) = crate::debug_info::gpu();
        v.extend(m::display_lines(ctx.display_width, ctx.display_height, &vendor, &renderer, &version));
        // the graphics card test's class (GPU-MICROBENCH), where a Vulkan start measured or loaded one
        v.extend(crate::gpu_bench::f3_line());
        // the device memory in use / the OS budget (PKG-E; a Vulkan device that lists `VK_EXT_memory_budget`)
        v.extend(crate::vk_backend::vram_line());
        // the targeted block or fluid
        if let Some(h) = self.target {
            let lx = h.x & 15;
            let lz = h.z & 15;
            if let Some(c) = self.chunk_at(h.x >> 4, h.z >> 4) {
                let (id, meta) = (c.get_block(lx, h.y, lz), c.get_metadata(lx, h.y, lz));
                let props = mc_core::block::by_id(id);
                v.push(String::new());
                v.extend(m::targeted_block_lines(h.x, h.y, h.z, props.and_then(|p| p.key), meta, props.is_some_and(|p| p.material.props().liquid)));
            }
        }
        // the targeted entity (a server game: the one the crosshair is on)
        if let Some(Some(e)) = self.crosshair_entity() {
            v.push(String::new());
            v.extend(m::targeted_entity_lines(&m::entity_name(&e)));
        }
        v
    }

    /// Draws the modern F3: the left column at the top left and the right column at the top right, every non-empty line on a grey bar.
    pub(super) fn render_f3_modern(&self, ctx: &mut Ctx, width: i32) {
        let left = self.modern_f3_left(ctx);
        let right = self.modern_f3_right(ctx);
        for (i, line) in left.iter().enumerate().filter(|(_, l)| !l.is_empty()) {
            let (x, y) = (2, 2 + m::LINE_HEIGHT * i as i32);
            let w = ctx.font.width(line);
            gui::fill(&mut ctx.tess, x - 1, y - 1, x + w + 1, y + m::LINE_HEIGHT - 1, m::BACKGROUND);
            ctx.font.draw(&mut ctx.res, &mut ctx.tess, line, x, y, m::TEXT, false);
        }
        for (i, line) in right.iter().enumerate().filter(|(_, l)| !l.is_empty()) {
            let w = ctx.font.width(line);
            let (x, y) = (width - 2 - w, 2 + m::LINE_HEIGHT * i as i32);
            gui::fill(&mut ctx.tess, x - 1, y - 1, x + w + 1, y + m::LINE_HEIGHT - 1, m::BACKGROUND);
            ctx.font.draw(&mut ctx.res, &mut ctx.tess, line, x, y, m::TEXT, false);
        }
    }

    /// F3 + G: the chunk borders on or off. Returns the new state.
    pub fn toggle_chunk_borders(&mut self) -> bool {
        self.chunk_borders = !self.chunk_borders;
        self.chunk_borders
    }

    /// F3 + A: every section is meshed again (`WorldRenderer.reload`).
    pub fn reload_chunks(&mut self, ctx: &Ctx) {
        self.rebuild_chunks(ctx);
    }

    /// Draws the chunk borders around the player (only while the modern screen is on).
    pub(super) fn render_chunk_borders(&self, cam: (f64, f64, f64)) {
        if !crate::backport::modern_f3() {
            return;
        }
        let b = self.bounds();
        let (cx, cz) = ((self.pos.0.floor() as i32) >> 4, (self.pos.2.floor() as i32) >> 4);
        let segments = m::border_segments(cx, cz, self.pos.1 - 1.62, b.min_y, b.max_y);
        unsafe {
            gl::PushMatrix();
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::Disable(gl::TEXTURE_2D);
            gl::Disable(gl::CULL_FACE);
            gl::Disable(gl::ALPHA_TEST);
            gl::DepthMask(gl::FALSE);
            gl::LineWidth(2.0);
            gl::Begin(gl::LINES);
            for s in &segments {
                gl::Color4f(s.color[0], s.color[1], s.color[2], s.color[3]);
                gl::Vertex3f((s.a[0] - cam.0) as f32, (s.a[1] - cam.1) as f32, (s.a[2] - cam.2) as f32);
                gl::Vertex3f((s.b[0] - cam.0) as f32, (s.b[1] - cam.1) as f32, (s.b[2] - cam.2) as f32);
            }
            gl::End();
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Enable(gl::ALPHA_TEST);
            gl::DepthMask(gl::TRUE);
            gl::Enable(gl::CULL_FACE);
            gl::Enable(gl::TEXTURE_2D);
            gl::Disable(gl::BLEND);
            gl::PopMatrix();
        }
    }
}
