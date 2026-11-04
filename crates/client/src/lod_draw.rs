//! LOD slice L3, the Vulkan side of the client (`docs/extensions/lod/PLAN.md` section 5; **not vanilla**, an extension; needs `lod` and the Vulkan
//! renderer): glue between the cache (`lod_client`), the view that picks and meshes sections (`lod_render`) and the renderer's pass
//! (`render_vk::lod`). It owns the view, builds the block tables on a worker when the atlas changes, keeps the cover mask (the chunk columns the exact
//! renderer draws, so the distant terrain is not drawn over them) and answers the two questions the rest of the game asks: where the terrain
//! passes draw the distant terrain ([`pass_hook`]) and how far the fog moves out ([`fog_extent`]).
//!
//! Everything that changes what the pass draws goes through the emulator's command stream (`render_vk::emu`), like the native terrain's uploads:
//! the game thread never waits for the render worker.

#[cfg(feature = "vulkan")]
mod real {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc::{channel, Receiver};
    use std::sync::Arc;
    use std::time::Instant;

    use mc_core::lod_ingest::StoreHandle;
    use mc_lod::mesh::SectionMesh;
    use mc_lod::SectionKey;
    use render_vk::lod::{self, LodRenderer};

    use crate::lod_render::{LodTarget, LodView, PlanInfo, ViewParams};
    use mc_lod::select::Node;
    use crate::lod_tables::LodTables;

    /// The distance (blocks) the distant terrain is drawn to while it has something to show; 0 = not drawing.
    static ACTIVE: AtomicU32 = AtomicU32::new(0);
    /// The distance (blocks) the fog moves out to (the last non-zero `ACTIVE`: it stays while the fog eases out) and how far it has moved (an `f32` 0..1).
    static FOG_TARGET: AtomicU32 = AtomicU32::new(0);
    static FOG_EASE: AtomicU32 = AtomicU32::new(0);
    /// Seconds the fog takes to move out or back (not vanilla: the real chunks' fog used to jump when the distant terrain appeared).
    pub const FOG_EASE_SECONDS: f32 = 1.5;

    /// One step of the fog's ease: towards 1 while the distant terrain is drawn, towards 0 otherwise, `dt` seconds long; smooth at both ends.
    pub fn ease_step(ease: f32, active: bool, dt: f32) -> f32 {
        let step = dt.clamp(0.0, 0.25) / FOG_EASE_SECONDS;
        if active {
            (ease + step).min(1.0)
        } else {
            (ease - step).max(0.0)
        }
    }

    /// The ease as the fog uses it (smoothstep of the linear progress).
    pub fn eased(progress: f32) -> f32 {
        let t = progress.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
    /// Sections resident before the fog moves out (a world with no cache yet keeps vanilla's fog).
    const MIN_RESIDENT: usize = 4;
    /// The cover mask is made again this often (ticks).
    const MASK_EVERY: u32 = 5;

    /// Runs `f` at this point of the emulator's command stream, or now without an emulator.
    fn in_stream(f: impl FnOnce() + Send + 'static) {
        match render_vk::emu::active() {
            Some(emu) => emu.in_stream(move |_| f()),
            None => f(),
        }
    }

    struct VkTarget(Arc<LodRenderer>);

    impl LodTarget for VkTarget {
        fn upload(&mut self, key: SectionKey, mesh: Arc<SectionMesh>) {
            let l = self.0.clone();
            in_stream(move || {
                l.upload(key.raw(), key.origin(), key.level(), &mesh.solid, &mesh.water);
            });
        }
        fn remove(&mut self, key: SectionKey) {
            let l = self.0.clone();
            in_stream(move || l.remove(key.raw()));
        }
        fn plan(&mut self, p: &PlanInfo) {
            let (l, sel) = (self.0.clone(), selection_of(p));
            in_stream(move || l.set_selection(sel));
        }
        fn ready(&mut self, n: Node, ready: bool) {
            let l = self.0.clone();
            in_stream(move || l.set_node_ready(n.level, n.x, n.z, ready));
        }
    }

    /// What the GPU walk reads of a plan.
    pub fn selection_of(p: &PlanInfo) -> lod::cull::Selection {
        lod::cull::Selection {
            enabled: true,
            quality_px: p.quality_px as f32,
            focal_px: p.focal_px as f32,
            top_level: p.top_level as u32,
            cover: p.cover.map(|c| [c.0 as i32, c.1 as i32, c.2 as i32, c.3 as i32]),
            max_distance: p.max_distance as f32,
        }
    }

    /// What the terrain passes need to draw the distant terrain: the renderer and how far to draw. None while nothing is shown.
    pub fn pass_hook(terrain: &render_vk::terrain::Terrain) -> Option<(Arc<LodRenderer>, f64)> {
        let blocks = ACTIVE.load(Ordering::Relaxed);
        if blocks == 0 {
            return None;
        }
        Some((terrain.lod()?, blocks as f64))
    }

    /// The distance (blocks) the real chunks' fog moves out to while the distant terrain is drawn (the fog then ends where the LOD does).
    pub fn fog_extent() -> Option<f32> {
        match (f32::from_bits(FOG_EASE.load(Ordering::Relaxed)), FOG_TARGET.load(Ordering::Relaxed)) {
            (e, b) if e > 0.0 && b > 0 => Some(b as f32),
            _ => None,
        }
    }

    /// How far the fog has moved out to [`fog_extent`], 0..1 (eased).
    pub fn fog_ease() -> f32 {
        eased(f32::from_bits(FOG_EASE.load(Ordering::Relaxed)))
    }

    pub struct LodDraw {
        renderer: Arc<LodRenderer>,
        view: LodView,
        target: VkTarget,
        tables_for: usize,
        tables_rx: Option<Receiver<LodTables>>,
        age: u32,
        mask: Vec<u32>,
        last_tick: Option<Instant>,
        pub meshed_columns: usize,
    }

    /// What one tick gives the view.
    pub struct DrawArgs<'a> {
        pub now: Instant,
        pub dim: i8,
        pub pos: (f64, f64, f64),
        pub distance_chunks: u32,
        pub quality_px: f64,
        /// How far the server was seen to send, chunks.
        pub served_radius: i32,
        /// The columns the renderer's window holds, `(x0, x1, z0, z1)` inclusive.
        pub window: Option<(i32, i32, i32, i32)>,
        pub meshed: &'a dyn Fn(i32, i32) -> bool,
        pub atlas: &'a Arc<crate::atlas::Atlas>,
        pub colors: &'a Arc<crate::render_world::Colormaps>,
    }

    /// The square the real chunks cover, blocks (end exclusive): the window, no farther than the server sends.
    pub fn cover_rect(window: Option<(i32, i32, i32, i32)>, player: (i32, i32), served: i32) -> Option<(i64, i64, i64, i64)> {
        let (x0, x1, z0, z1) = window?;
        if served <= 0 {
            return None;
        }
        let (x0, x1) = (x0.max(player.0 - served), x1.min(player.0 + served));
        let (z0, z1) = (z0.max(player.1 - served), z1.min(player.1 + served));
        (x0 <= x1 && z0 <= z1).then(|| (x0 as i64 * 16, z0 as i64 * 16, (x1 as i64 + 1) * 16, (z1 as i64 + 1) * 16))
    }

    impl LodDraw {
        /// None without a running Vulkan terrain.
        pub fn start(store: StoreHandle) -> Option<LodDraw> {
            let renderer = crate::vk_backend::terrain_handle()?.lod()?;
            Some(LodDraw {
                target: VkTarget(renderer.clone()),
                renderer,
                view: LodView::new(store),
                tables_for: 0,
                tables_rx: None,
                age: 0,
                mask: lod::new_mask(),
                last_tick: None,
                meshed_columns: 0,
            })
        }

        pub fn stats(&self) -> crate::lod_render::ViewStats {
            self.view.stats()
        }

        pub fn renderer_stats(&self) -> render_vk::lod::LodStats {
            self.renderer.stats()
        }

        /// Once a tick.
        pub fn tick(&mut self, a: &DrawArgs<'_>, changed: &[SectionKey]) {
            self.age = self.age.wrapping_add(1);
            self.tables(a);
            let player = ((a.pos.0.floor() as i32) >> 4, (a.pos.2.floor() as i32) >> 4);
            let p = ViewParams { dim: a.dim, max_distance: a.distance_chunks as f64 * 16.0, quality_px: a.quality_px, cover: cover_rect(a.window, player, a.served_radius) };
            self.view.update(a.now, (a.pos.0, a.pos.2), &p, changed, &mut self.target);
            if self.age % MASK_EVERY == 1 {
                self.cover(a, player);
            }
            let shown = self.view.stats().resident >= MIN_RESIDENT;
            let blocks = if shown { (p.max_distance as u32).max(16) } else { 0 };
            ACTIVE.store(blocks, Ordering::Relaxed);
            if blocks > 0 {
                FOG_TARGET.store(blocks, Ordering::Relaxed);
            }
            let dt = self.last_tick.map_or(0.0, |t| a.now.saturating_duration_since(t).as_secs_f32());
            self.last_tick = Some(a.now);
            let ease = ease_step(f32::from_bits(FOG_EASE.load(Ordering::Relaxed)), blocks > 0, dt);
            FOG_EASE.store(ease.to_bits(), Ordering::Relaxed);
        }

        /// The tables follow the atlas: built on a thread of their own when it is a new one, handed to the pass when ready.
        fn tables(&mut self, a: &DrawArgs<'_>) {
            if let Some(rx) = &self.tables_rx {
                if let Ok(t) = rx.try_recv() {
                    self.tables_rx = None;
                    let l = self.renderer.clone();
                    let tables = lod::Tables { faces: t.faces, tiles: t.tiles, tints: t.tints };
                    in_stream(move || {
                        if let Err(e) = l.set_tables(&tables) {
                            eprintln!("[lod] the block tables could not be uploaded: {e}");
                        }
                    });
                }
            }
            let id = Arc::as_ptr(a.atlas) as usize ^ (Arc::as_ptr(a.colors) as usize).rotate_left(7);
            if self.tables_for != id && self.tables_rx.is_none() {
                self.tables_for = id;
                let (atlas, colors) = (a.atlas.clone(), a.colors.clone());
                let (tx, rx) = channel();
                self.tables_rx = Some(rx);
                let _ = std::thread::Builder::new().name("lod-tables".into()).spawn(move || {
                    let _ = tx.send(crate::lod_tables::build(&atlas, &colors, lod::MAX_TILES));
                });
            }
        }

        /// The chunk columns the exact renderer has meshed, as the mask the pass discards LOD fragments by.
        fn cover(&mut self, a: &DrawArgs<'_>, player: (i32, i32)) {
            let window = [player.0 - lod::MASK_EDGE as i32 / 2, player.1 - lod::MASK_EDGE as i32 / 2];
            self.mask.iter_mut().for_each(|w| *w = 0);
            let mut n = 0;
            if let Some((x0, x1, z0, z1)) = a.window {
                for cz in z0.max(window[1])..=z1.min(window[1] + lod::MASK_EDGE as i32 - 1) {
                    for cx in x0.max(window[0])..=x1.min(window[0] + lod::MASK_EDGE as i32 - 1) {
                        if (a.meshed)(cx, cz) {
                            lod::mask_set(&mut self.mask, window, cx, cz);
                            n += 1;
                        }
                    }
                }
            }
            self.meshed_columns = n;
            let (l, mask) = (self.renderer.clone(), self.mask.clone());
            in_stream(move || l.set_cover(window, &mask));
        }
    }

    impl Drop for LodDraw {
        fn drop(&mut self) {
            ACTIVE.store(0, Ordering::Relaxed);
            FOG_EASE.store(0, Ordering::Relaxed);
            let l = self.renderer.clone();
            in_stream(move || {
                l.clear();
                l.set_selection(lod::cull::Selection::default());
            });
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_fog_eases_in_and_out_instead_of_jumping() {
            let mut e = 0.0;
            let mut seen = Vec::new();
            for _ in 0..40 {
                e = ease_step(e, true, 0.05);
                seen.push(eased(e));
            }
            assert!(seen.windows(2).all(|w| w[1] >= w[0]), "monotone");
            assert!(seen[0] < 0.01, "the first tick barely moves it: {}", seen[0]);
            assert!(seen.iter().any(|&v| v > 0.4 && v < 0.6), "it passes through the middle");
            assert_eq!(*seen.last().unwrap(), 1.0, "2 s later it is all the way out");
            for _ in 0..40 {
                e = ease_step(e, false, 0.05);
            }
            assert_eq!(e, 0.0, "and back");
            assert_eq!(ease_step(0.0, true, 5.0), 0.25 / FOG_EASE_SECONDS, "a long hitch moves it by one capped step only");
        }

        #[test]
        fn the_cover_is_the_window_cut_to_what_the_server_sends() {
            let w = Some((-10, 10, -10, 10));
            assert_eq!(cover_rect(w, (0, 0), 10), Some((-160, -160, 176, 176)));
            assert_eq!(cover_rect(w, (0, 0), 4), Some((-64, -64, 80, 80)), "the server sends 4 chunks: only they are covered");
            assert_eq!(cover_rect(w, (3, -2), 4), Some((-16, -96, 128, 48)));
            assert_eq!(cover_rect(w, (0, 0), 0), None, "nothing arrived yet");
            assert_eq!(cover_rect(None, (0, 0), 10), None, "no window yet");
            assert_eq!(cover_rect(Some((50, 60, 50, 60)), (0, 0), 4), None, "a window the player is not near");
        }
    }
}

#[cfg(feature = "vulkan")]
pub use real::{fog_ease, fog_extent, pass_hook, DrawArgs, LodDraw};
#[cfg(all(test, feature = "vulkan"))]
pub use real::selection_of;

#[cfg(not(feature = "vulkan"))]
mod none {
    /// Without the Vulkan renderer nothing is drawn: the fog stays vanilla's.
    pub fn fog_extent() -> Option<f32> {
        None
    }
    pub fn fog_ease() -> f32 {
        0.0
    }
}

#[cfg(not(feature = "vulkan"))]
pub use none::{fog_ease, fog_extent};
