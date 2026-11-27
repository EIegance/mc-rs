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

    use crate::lod_render::{LodTarget, LodView, OffThread, PlanInfo, ViewParams};
    use mc_lod::select::Node;
    use crate::lod_tables::LodTables;
    use crate::lod_tint::{TintShared, TintWorker};
    use super::{mask_due, MaskKey};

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

    /// Runs `f` at this point of the emulator's command stream, or now without an emulator.
    fn in_stream(f: impl FnOnce() + Send + 'static) {
        match render_vk::emu::active() {
            Some(emu) => emu.in_stream(move |_| f()),
            None => f(),
        }
    }

    /// The renderer, and (LK-4) the tint clipmap's queue the surface maps of the uploaded sections go to (the worker applies them).
    struct VkTarget(Arc<LodRenderer>, Arc<TintShared>);

    impl VkTarget {
        fn surface(&self, key: SectionKey, s: Option<Box<mc_lod::mesh::Surface>>) {
            self.1.surface(key.level(), key.x(), key.y(), key.z(), s);
        }
    }

    impl LodTarget for VkTarget {
        fn upload(&mut self, key: SectionKey, mesh: Arc<SectionMesh>) {
            self.surface(key, mesh.surface.clone());
            let l = self.0.clone();
            in_stream(move || {
                l.upload_with_side(key.raw(), key.origin(), key.level(), &mesh.solid, &mesh.water, mesh.occupancy.as_deref(), mesh.light.as_deref());
            });
        }
        /// LOD-ATOMIC: one closure, one lock in the renderer: the sections of a batch (new, changed, re-meshed neighbours) become drawable in the same frame.
        fn upload_batch(&mut self, items: crate::lod_render::MeshBatch) {
            for (key, mesh) in &items {
                self.surface(*key, mesh.as_ref().and_then(|m| m.surface.clone()));
            }
            let l = self.0.clone();
            in_stream(move || {
                let list: Vec<lod::BatchItem<'_>> = items.iter().map(|(k, m)| lod::BatchItem { key: k.raw(), origin: k.origin(), level: k.level(), mesh: m.as_deref().filter(|m| !m.is_empty()) }).collect();
                l.upload_batch(&list);
            });
        }
        fn take_failed(&mut self) -> Vec<SectionKey> {
            self.0.take_failed_uploads().into_iter().map(SectionKey::from_raw).collect()
        }
        fn take_no_plane(&mut self) -> Vec<SectionKey> {
            self.0.take_no_plane_uploads().into_iter().map(SectionKey::from_raw).collect()
        }
        fn remove(&mut self, key: SectionKey) {
            self.surface(key, None);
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
    /// V2-6 (user answer 6: the level crossfade always): the level hand-over is a dithered complementary crossfade, sized by the Level Blend slider alone (Terrain Fade-In is the birth fade only).
    /// `MC_LOD_DITHER=0` (the hard switch, no birth fade either) or `MC_LOD_BAND=0` (the band alone off) are the A/B of the look rig.
    fn dither_wanted() -> bool {
        static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *V.get_or_init(|| band_wanted(std::env::var("MC_LOD_DITHER").ok().as_deref(), std::env::var("MC_LOD_BAND").ok().as_deref()))
    }

    /// [`dither_wanted`] from the two variables' values: on unless one of them is `0`.
    pub fn band_wanted(dither: Option<&str>, band: Option<&str>) -> bool {
        dither.is_none_or(|v| v.trim() != "0") && band.is_none_or(|v| v.trim() != "0")
    }

    /// LOD-FIX-D: the length of the birth fade in ms (0 = off): unset = `cull::BIRTH_MS`; the A/B of the look rig on one build.
    fn birth_fade_ms() -> u32 {
        static V: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *V.get_or_init(|| match std::env::var("MC_LOD_BIRTH") {
            Ok(v) => v.trim().parse::<u32>().unwrap_or(lod::cull::BIRTH_MS).min(5000),
            Err(_) => lod::cull::BIRTH_MS,
        })
    }

    /// The reach of the near stand-in cap in blocks. PT22 (L3, user "never a gap"): off by default (the cap drew nothing over a near node whose children were not ready,
    /// a hole of sky at the real/LOD border while new land loads); `MC_LOD_NEAR_CAP=<blocks>` brings it back for the A/B (`cull::NEAR_STANDIN_BLOCKS` is the old reach).
    fn near_cap_blocks() -> f32 {
        static V: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
        *V.get_or_init(|| near_cap_from(std::env::var("MC_LOD_NEAR_CAP").ok().as_deref()))
    }

    /// [`near_cap_blocks`] from the variable's value: unset or `0` is off, a number is the reach, anything else the old reach.
    pub fn near_cap_from(v: Option<&str>) -> f32 {
        v.map_or(0.0, |v| v.trim().parse::<f32>().unwrap_or(lod::cull::NEAR_STANDIN_BLOCKS).clamp(0.0, 4096.0))
    }

    pub fn selection_of(p: &PlanInfo) -> lod::cull::Selection {
        lod::cull::Selection {
            enabled: true,
            quality_px: p.quality_px as f32,
            focal_px: p.focal_px as f32,
            top_level: p.top_level as u32,
            cover: p.cover.map(|c| [c.0 as i32, c.1 as i32, c.2 as i32, c.3 as i32]),
            max_distance: p.max_distance as f32,
            // (V2-6: the level crossfade, on unless `MC_LOD_DITHER=0` / `MC_LOD_BAND=0`; the renderer reads `MC_LOD_DITHER` for the cell size and sets the band's start
            // from the Level Blend slider)
            dither: dither_wanted(),
            band_start: lod::cull::DITHER_START,
            plan_factor: p.zoom_factor as f32,
            too_coarse_focal_px: 0.0,
            // (user 2026-11-25, "never a gap": a node with unready children stands in at any level; `MC_LOD_HIDE_COARSE=1` brings back the 2026-11-19 rule for an A/B)
            hide_coarse: std::env::var("MC_LOD_HIDE_COARSE").ok().as_deref() == Some("1"),
            // (2026-11-25 cap, off by default since PT22: `MC_LOD_NEAR_CAP=<blocks>` sets its reach for an A/B)
            near_cap_blocks: near_cap_blocks(),
            // (LOD-FIX-D: a node group that has just become ready fades in; `MC_LOD_BIRTH=0` switches it off, `MC_LOD_BIRTH=<ms>` sets the length)
            birth_ms: birth_fade_ms(),
            now_ms: 0,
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
        view: OffThread<LodView>,
        target: VkTarget,
        tables_for: usize,
        tables_rx: Option<Receiver<(LodTables, Arc<crate::atlas::Atlas>)>>,
        age: u32,
        mask: Vec<u32>,
        last_tick: Option<Instant>,
        pub meshed_columns: usize,
        /// GP-1 R1: the full detail ring as last published, and what it was made from (made again only when one of them changes).
        ring: Option<Arc<crate::lod_ring::Ring>>,
        ring_key: Option<RingKey>,
        /// The cover mask last sent (the ring changes it every tick it moves; an equal one is not sent again).
        sent_mask: Option<([i32; 2], Vec<u32>)>,
        /// RD80-1: what the last `cover` (made without the ring) was made from: (`DrawArgs::meshed_gen`, the window, the player's column). The same again: the mask is the same.
        cover_key: Option<CoverKey>,
        /// LOD-SEAM-HOLD: the plan cover last made without the ring, and what it was made from.
        hold: Option<HoldCover>,
        /// The tick the mask was last made.
        cover_age: u32,
        /// P19-2: the camera of the last tick (x, z) and the handover tolerance it gives (`lod_ring::move_tolerance`).
        prev_xz: Option<(f64, f64)>,
        tol: f64,
        /// P19-9: whether the columns a lower render distance is about to drop are all drawn by the distant terrain (true when the window does not shrink).
        drop_covered: bool,
        /// What the mask was last made from (see `mask_key`): a change makes it again at once.
        mask_key: Option<MaskKey>,
        /// LK-2: the animated tiles of the tables last sent (layer, sprite index), the layers' edge and the animation of the atlas' sprites as the LOD's own
        /// counter runs it (its phase is its own, not the terrain's: water has no seam to match).
        animator: Option<crate::lod_tables::TableAnim>,
        /// LK-5: the ambient occlusion flag last sent to the renderer (the Smooth Lighting option; sent when it changes).
        ao_sent: Option<bool>,
        plants_sent: Option<bool>,
        fade_in_sent: Option<bool>,
        haze_sent: Option<bool>,
        band_sent: Option<u32>,
        /// LK-4: the tint clipmap's worker thread (the target queues the surface maps to it), the dimension it was made for.
        tint: OffThread<TintWorker>,
        tint_dim: Option<i8>,
    }

    /// What a published ring was made from.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    struct RingKey {
        n: i32,
        player: (i32, i32),
        window: (i32, i32, i32, i32),
        ready_gen: u64,
    }

    /// RD80-1: (the renderer's meshed generation, its window, the player's column) a cover mask was made from.
    type CoverKey = (u64, u64, Option<(i32, i32, i32, i32)>, (i32, i32));

    /// (the mask window, the player's column, the served radius)
    type HoldShape = (Option<(i32, i32, i32, i32)>, (i32, i32), i32, i32);

    /// LOD-SEAM-HOLD: a plan cover made without the ring (`lod_ring::hold_cover`) and what it was made from.
    struct HoldCover {
        shape: HoldShape,
        compile_gen: u64,
        age: u32,
        rect: Option<(i64, i64, i64, i64)>,
    }

    /// A window of more columns than this is scanned at most every [`BIG_WINDOW_EVERY`] ticks when only a compile moved (RD 80: 26 000 columns).
    const BIG_WINDOW: i64 = 4500;
    const BIG_WINDOW_EVERY: u32 = 4;

    /// What one tick gives the view.
    pub struct DrawArgs<'a> {
        pub now: Instant,
        pub dim: i8,
        pub pos: (f64, f64, f64),
        /// The camera's yaw (degrees): what is in front of the eye is refined first.
        pub yaw: f32,
        pub distance_chunks: u32,
        pub quality_px: f64,
        /// How far the server was seen to send, chunks.
        pub served_radius: i32,
        /// The columns the renderer's window holds, `(x0, x1, z0, z1)` inclusive.
        pub window: Option<(i32, i32, i32, i32)>,
        /// P19-9: the columns of the window the renderer's next frame holds (`render_world::chunk_count` of the window key it is given): the frame reloads the window when this
        /// is not the size of `window`, so the cover mask is made for the new size at once.
        pub window_count: i32,
        /// P19-9: the columns of the window the game is going to have (the render distance the player has set, once it has held for a moment): the plan's cover follows it, so the
        /// distant terrain of the columns a lower render distance gives up is loading before the real window shrinks.
        pub target_count: i32,
        /// GP-1 R1: N (chunks) of the full detail ring; None with the ring off (the exact path of before).
        pub ring_chunks: Option<i32>,
        pub meshed: &'a dyn Fn(i32, i32) -> bool,
        /// RD80-1: `WorldRenderer::meshed_generation`: `meshed` answers the same while it is the same number.
        pub meshed_gen: u64,
        /// LOD-SEAM-HOLD: whether the real mesh of a column is complete (its chunk is there and every section up to the terrain's top is compiled).
        pub complete: &'a dyn Fn(i32, i32) -> bool,
        /// LOD-SEAM-HOLD: `MeshQueue::compile_generation`: `complete` answers the same while it is the same number.
        pub compile_gen: u64,
        /// LOD seam: moves whenever the exact renderer's meshes change (`WorldRenderer::mesh_epoch`): the cover mask follows at once.
        pub mesh_epoch: u64,
        /// LK-4: the biomes (`z << 4 | x`, 255 = unknown) of a loaded real chunk.
        pub chunk_biomes: &'a dyn Fn(i32, i32) -> Option<Vec<u8>>,
        pub atlas: &'a Arc<crate::atlas::Atlas>,
        pub colors: &'a Arc<crate::render_world::Colormaps>,
        /// The game's graphics setting (LK-3: fast graphics has opaque leaves; the tables follow it).
        pub fancy: bool,
        /// LK-5: Smooth Lighting is on (the option's Minimum or Maximum): the distant terrain gets vanilla's corner ambient occlusion.
        pub smooth_lighting: bool,
        /// LK-6: draw the plants of the finest level as cards (`lod_plants`).
        pub plants: bool,
        /// LOD-FIX-D: new nodes fade in (`chunk_fade_in`; the LOD's alone, real chunks never fade).
        pub fade_in: bool,
        /// LOD-HAZE: the aerial-perspective haze beyond the real chunks (`lod_haze`).
        pub haze: bool,
        /// V2-6: the level crossfade's strength, percent (`lod_fade_band`, 0 = the hard switch).
        pub fade_band: u32,
    }

    pub fn mask_key(a: &DrawArgs<'_>, player: (i32, i32), tol: f64) -> MaskKey {
        (a.mesh_epoch, compile_gen(a), player, mask_window(a, tol), a.served_radius, a.ring_chunks)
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

    /// LOD-SEAM-HOLD: on unless `MC_LOD_HOLD=0` (the A/B of the picture metrics: the cover of before, the mask made again only when a column flips).
    fn hold_on() -> bool {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| std::env::var("MC_LOD_HOLD").ok().as_deref() != Some("0"))
    }

    /// What the cover mask and the plan cover follow of the mesh queue (0 with the hold rule off: the key of before).
    fn compile_gen(a: &DrawArgs<'_>) -> u64 {
        if hold_on() {
            a.compile_gen
        } else {
            0
        }
    }

    /// LOD-SEAM-HOLD: the columns the cover mask may hide the distant terrain over: those the renderer's window holds now AND will hold once the frame has placed it round the
    /// camera (`lod_ring::shared_window`, `tol` blocks of camera move, and the size the frame is given: P19-9). The window of the last frame when the hold rule is off.
    fn mask_window(a: &DrawArgs<'_>, tol: f64) -> Option<(i32, i32, i32, i32)> {
        a.window.map(|w| if hold_on() { crate::lod_ring::shared_window(w, (a.pos.0, a.pos.2), tol, Some(a.window_count).filter(|&n| n > 0)) } else { w })
    }

    /// P19-9: the columns the plan's cover is made from: the mask's window cut to the window the player's render distance gives (a lower one: the columns it gives up are
    /// not covered, so their distant terrain loads while the real meshes are still drawn).
    fn plan_window(a: &DrawArgs<'_>, tol: f64) -> Option<(i32, i32, i32, i32)> {
        let w = mask_window(a, tol)?;
        Some(if hold_on() && a.target_count > 0 { crate::lod_ring::shared_window(w, (a.pos.0, a.pos.2), tol, Some(a.target_count)) } else { w })
    }

    fn window_columns(w: Option<(i32, i32, i32, i32)>) -> i64 {
        w.map_or(0, |(x0, x1, z0, z1)| (x1 - x0 + 1).max(0) as i64 * (z1 - z0 + 1).max(0) as i64)
    }

    impl LodDraw {
        /// None without a running Vulkan terrain.
        pub fn start(store: StoreHandle) -> Option<LodDraw> {
            let renderer = crate::vk_backend::terrain_handle()?.lod()?;
            crate::lod_render::set_retain_tier(crate::vk_backend::lod_retain_tier());
            let tint = TintWorker::spawn();
            Some(LodDraw {
                target: VkTarget(renderer.clone(), tint.shared().clone()),
                tint: OffThread::new(tint),
                tint_dim: None,
                renderer,
                view: OffThread::new(LodView::new(store)),
                tables_for: 0,
                tables_rx: None,
                age: 0,
                mask: lod::new_mask(),
                last_tick: None,
                meshed_columns: 0,
                ring: None,
                ring_key: None,
                sent_mask: None,
                cover_key: None,
                hold: None,
                cover_age: 0,
                prev_xz: None,
                tol: 1.0,
                drop_covered: true,
                mask_key: None,
                animator: None,
                ao_sent: None,
                plants_sent: None,
                fade_in_sent: None,
                haze_sent: None,
                band_sent: None,
            })
        }

        pub fn stats(&self) -> crate::lod_render::ViewStats {
            self.view.stats()
        }

        /// LOD-SERVER-CACHE: a server fills the cache (a node is ready only after its answer landed).
        pub fn gate(&mut self, on: bool) {
            self.view.set_gated(on);
        }

        pub fn node_landed(&mut self, n: (u8, i32, i32)) {
            self.view.node_landed(Node { level: n.0, x: n.1, z: n.2 });
        }

        pub fn node_stale(&mut self, n: (u8, i32, i32)) {
            self.view.node_stale(Node { level: n.0, x: n.1, z: n.2 });
        }

        /// V2-7: the answered nodes of levels 0 and 1 are asked again (the near seed land changed its making).
        pub fn restale_near(&mut self) {
            self.view.restale_up_to(1);
        }

        /// V2-2 (T7): the horizon field follows the seed source (`gen`: which seed info it was made from).
        pub fn sync_horizon_seed(&mut self, gen: Option<u64>, seed: &Option<mc_core::lod_seed::SeedInfo>) {
            self.view.sync_horizon_seed(gen, seed);
        }

        /// V2-2: the seed source's queue in the order the horizon gives.
        pub fn order_seed_asks(&self, nodes: &mut [(u8, i32, i32)], center: (i32, i32)) {
            self.view.order_seed_asks(nodes, center);
        }

        /// LOD-ORDER: what the seed source makes next, ring by ring (see `LodView::seed_asks`), each with the "quick land" flag.
        pub fn seed_asks(&self, center: (i32, i32), max: usize, quick_done: Option<&std::collections::HashSet<(u8, i32, i32)>>) -> Vec<((u8, i32, i32), bool)> {
            self.view.seed_asks(center, max, quick_done)
        }

        /// LOD-ORDER: per ring (the base first), the nodes seeded and the nodes of the ring (`MC_LOD_LOG`'s fill line).
        pub fn ring_fill(&self) -> Vec<(usize, usize)> {
            self.view.ring_fill()
        }

        /// V2-2: the player is under the ground.
        pub fn underground(&self) -> bool {
            self.view.underground()
        }

        /// The nodes of the plan to ask the server for (up to `max`), with the version the cache holds.
        pub fn asks(&self, skip: &dyn Fn((u8, i32, i32)) -> bool, max: usize) -> Vec<((u8, i32, i32), u32)> {
            self.view.asks(&|n| skip((n.level, n.x, n.z)), max).into_iter().map(|(n, v)| ((n.level, n.x, n.z), v)).collect()
        }

        pub fn renderer_stats(&self) -> render_vk::lod::LodStats {
            self.renderer.stats()
        }

        /// The neighbours the changed keys of the coming [`LodDraw::tick`] can reach (see `LodView::note_reach`).
        pub fn note_reach(&mut self, notes: &[(SectionKey, u8)]) {
            self.view.note_reach(notes);
        }

        /// Once a tick.
        pub fn tick(&mut self, a: &DrawArgs<'_>, changed: &[SectionKey]) {
            self.age = self.age.wrapping_add(1);
            self.tables(a);
            self.animate();
            if self.ao_sent != Some(a.smooth_lighting) {
                let first = self.ao_sent.is_none();
                self.ao_sent = Some(a.smooth_lighting);
                // (V2-5b: the near levels merge by the plane's light only while the option is on: a change meshes them again)
                if crate::lod_render::set_plane_merge(a.smooth_lighting) && !first {
                    self.view.remesh_near((a.pos.0, a.pos.2));
                }
                let (l, on) = (self.renderer.clone(), a.smooth_lighting);
                in_stream(move || l.set_ambient_occlusion(on));
            }
            if self.plants_sent != Some(a.plants) {
                self.plants_sent = Some(a.plants);
                let (l, on) = (self.renderer.clone(), a.plants);
                in_stream(move || l.set_distant_plants(on));
            }
            if self.fade_in_sent != Some(a.fade_in) {
                self.fade_in_sent = Some(a.fade_in);
                let (l, on) = (self.renderer.clone(), a.fade_in);
                in_stream(move || l.set_birth_fade(on));
            }
            if self.haze_sent != Some(a.haze) {
                self.haze_sent = Some(a.haze);
                let (l, on) = (self.renderer.clone(), a.haze);
                in_stream(move || l.set_haze(on));
            }
            if self.band_sent != Some(a.fade_band) {
                self.band_sent = Some(a.fade_band);
                let (l, pct) = (self.renderer.clone(), a.fade_band);
                in_stream(move || l.set_level_blend(pct));
            }
            let player = ((a.pos.0.floor() as i32) >> 4, (a.pos.2.floor() as i32) >> 4);
            self.tol = crate::lod_ring::move_tolerance(self.prev_xz, (a.pos.0, a.pos.2));
            self.prev_xz = Some((a.pos.0, a.pos.2));
            let cover = match a.ring_chunks {
                Some(n) => crate::lod_ring::plan_cover(a.window, player, a.served_radius, n),
                None if hold_on() => self.hold_cover(a, player),
                None => cover_rect(a.window, player, a.served_radius),
            };
            let p = ViewParams { dim: a.dim, max_distance: a.distance_chunks as f64 * 16.0, quality_px: a.quality_px, cover };
            self.view.set_look(a.pos, a.yaw);
            // (L5: the view cone of a zoom, from the frame's field of view and look direction; None at every normal FOV and with `MC_LOD_ZOOM=0`)
            self.view.set_zoom(crate::lod_render::zoom_for_plan());
            self.view.update(a.now, (a.pos.0, a.pos.2), &p, changed, &mut self.target);
            self.tint_tick(a);
            let shown = self.view.resident_count() >= MIN_RESIDENT;
            let ring_changed = self.ring_tick(a, player, shown);
            self.drop_covered = !shown || self.drop_is_covered(a, player);
            // (events first: a chunk meshed or dropped, the player in another chunk, the window or the served radius moved; the 5th tick stays as the fallback)
            let key = mask_key(a, player, self.tol);
            if mask_due(self.mask_key, key, self.age, ring_changed, a.ring_chunks.is_some() && self.ring.is_some()) {
                self.mask_key = Some(key);
                crate::frame_log::span("lod_cover", || self.cover(a, player));
            }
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
                    // (the animation follows the atlas the tables were built from, not the game's current one: see `TableAnim`)
                    let (t, built_from) = t;
                    self.animator = crate::lod_tables::TableAnim::new(built_from, &t);
                    self.tint.shared().table(t.tints.clone());
                    let tables = lod::Tables { faces: t.faces, tiles: t.tiles, tints: t.tints, images: t.images, tile_edge: t.tile_edge };
                    in_stream(move || {
                        if let Err(e) = l.set_tables(&tables) {
                            eprintln!("[lod] the block tables could not be uploaded: {e}");
                        }
                    });
                }
            }
            let id = Arc::as_ptr(a.atlas) as usize ^ (Arc::as_ptr(a.colors) as usize).rotate_left(7) ^ usize::from(a.fancy) ^ (mc_core::client_bands::generation() as usize).rotate_left(21);
            if self.tables_for != id && self.tables_rx.is_none() {
                self.tables_for = id;
                let (atlas, colors, fancy) = (a.atlas.clone(), a.colors.clone(), a.fancy);
                let (tx, rx) = channel();
                self.tables_rx = Some(rx);
                let _ = std::thread::Builder::new().name("lod-tables".into()).spawn(move || {
                    let t = crate::lod_tables::build(&atlas, &colors, lod::MAX_TILES, fancy);
                    let _ = tx.send((t, atlas));
                });
            }
        }

        /// LK-4: the tint clipmap follows the camera, the loaded real chunks' biomes and the `biome_blend` radius. The clipmap lives on its worker thread: this
        /// only queues what the game knows (the camera, the chunks' biomes) and sends on the rows the worker has made.
        fn tint_tick(&mut self, a: &DrawArgs<'_>) {
            let t = self.tint.shared();
            if self.tint_dim != Some(a.dim) {
                self.tint_dim = Some(a.dim);
                t.reset();
            }
            t.camera(a.pos.0.floor() as i32, a.pos.2.floor() as i32, crate::biome_blend::radius());
            // (`None`: the worker holds the clipmap, asked again next tick)
            if let Some((wants, Some((ox, oz)))) = t.feed_state() {
                if wants || self.age.is_multiple_of(crate::lod_tint::FEED_EVERY) {
                    let mut chunks = Vec::new();
                    for cz in (oz >> 4)..=((oz + crate::lod_tint::EDGE - 1) >> 4) {
                        for cx in (ox >> 4)..=((ox + crate::lod_tint::EDGE - 1) >> 4) {
                            if let Some(b) = (a.chunk_biomes)(cx, cz) {
                                chunks.push((cx, cz, b));
                            }
                        }
                    }
                    t.feed(chunks, (ox, oz));
                }
            }
            let batch = t.take_batch();
            if !batch.is_empty() {
                let l = self.renderer.clone();
                in_stream(move || l.set_tint_clip(batch.header, &batch.rows));
            }
        }

        /// LK-2: the water, lava, fire and portal layers follow their sprites' animation (nothing moves with `animated_textures` off): a layer whose frame
        /// changed gets its whole chain again (16 x 16 texels: microseconds), copied into the tile array by the renderer's next frame.
        fn animate(&mut self) {
            if !crate::gfx_options::animated_textures() {
                return;
            }
            let Some(an) = self.animator.as_mut() else { return };
            for (layer, chain) in an.advance() {
                let l = self.renderer.clone();
                in_stream(move || l.set_tile_layer(layer, chain));
            }
        }

        /// GP-1 R1: makes the full detail ring's snapshot again when what it depends on changed (N, the player's column, the window, a node that became
        /// ready or stopped being so) and publishes it (`lod_ring::publish`; None with the ring off or nothing drawn yet). Returns whether the published
        /// ring changed.
        fn ring_tick(&mut self, a: &DrawArgs<'_>, player: (i32, i32), shown: bool) -> bool {
            let want = match (a.ring_chunks, a.window) {
                (Some(n), Some(window)) if shown => Some(RingKey { n, player, window, ready_gen: self.view.ready_generation() }),
                _ => None,
            };
            if want == self.ring_key {
                return false;
            }
            self.ring_key = want;
            let ring = want.map(|k| {
                let mut r = crate::lod_ring::Ring::new(k.n, k.player, k.window);
                let (x0, x1, z0, z1) = k.window;
                // (CLI-CPU-SMALL: one walk over the plan's leaves answers `column_ready` for every column of the window)
                let ready = self.view.ready_columns(k.window);
                let w = (x1 - x0 + 1).max(0) as usize;
                for cz in z0..=z1 {
                    for cx in x0..=x1 {
                        // (inside N the real terrain draws whatever the distant terrain has)
                        if r.distance(cx, cz) > k.n && ready[(cz - z0) as usize * w + (cx - x0) as usize] {
                            r.set_ready(cx, cz);
                        }
                    }
                }
                Arc::new(r)
            });
            if ring == self.ring {
                return false;
            }
            if std::env::var_os("MC_LOD_LOG").is_some() {
                if let Some(r) = ring.as_deref() {
                    let (x0, x1, z0, z1) = want.map_or((0, -1, 0, -1), |k| k.window);
                    let n = (z0..=z1).flat_map(|z| (x0..=x1).map(move |x| (x, z))).filter(|&(x, z)| r.lod_only(x, z)).count();
                    eprintln!("[lod-ring] n {} player {:?}: {} columns left to the distant terrain", r.n, r.player, n);
                } else {
                    eprintln!("[lod-ring] off");
                }
            }
            let (was, now) = (self.ring.is_some(), ring.is_some());
            self.ring = ring.clone();
            crate::lod_ring::publish(ring);
            if was != now {
                let l = self.renderer.clone();
                in_stream(move || l.set_ring(now));
            }
            true
        }

        /// LOD-SEAM-HOLD: the plan cover without the ring: the part of the window whose real meshes are complete (see `lod_ring::hold_cover`). Made again when the window, the
        /// player's column or the served radius moved, or a section was compiled or dropped (a window of more than [`BIG_WINDOW`] columns: at most every 4th tick for the latter;
        /// a cover that grows late only keeps the distant terrain longer, one that shrinks always comes with a window move).
        fn hold_cover(&mut self, a: &DrawArgs<'_>, player: (i32, i32)) -> Option<(i64, i64, i64, i64)> {
            let window = plan_window(a, self.tol);
            let count = if a.target_count > 0 { a.target_count } else { window.map_or(0, |w| w.1 - w.0 + 1) };
            let shape = (window, player, a.served_radius, count);
            if let Some(h) = &self.hold {
                if h.shape == shape && (h.compile_gen == a.compile_gen || (window_columns(window) > BIG_WINDOW && self.age.wrapping_sub(h.age) < BIG_WINDOW_EVERY)) {
                    return h.rect;
                }
            }
            let rect = crate::lod_ring::plan_hold_cover(window, player, a.served_radius, count, a.complete);
            if std::env::var_os("MC_LOD_LOG").is_some() && self.hold.as_ref().is_none_or(|h| h.rect != rect) {
                eprintln!("[lod-hold] player {player:?} window {window:?} count {count} cover {rect:?}");
            }
            self.hold = Some(HoldCover { shape, compile_gen: a.compile_gen, age: self.age, rect });
            rect
        }

        /// P19-9: whether the columns a lower render distance gives up are all drawn by the distant terrain (the game waits with making its window smaller until they are).
        /// True when the window does not shrink.
        fn drop_is_covered(&self, a: &DrawArgs<'_>, player: (i32, i32)) -> bool {
            let Some(w) = a.window else { return true };
            if a.target_count <= 0 || a.target_count > w.1 - w.0 {
                return true;
            }
            let reach = (a.distance_chunks as i32).max(1);
            crate::lod_ring::drop_is_covered(
                w,
                (a.pos.0, a.pos.2),
                a.target_count,
                // (a column with a real mesh, within the distance the distant terrain is drawn to, and (on a server) one the server sends)
                &|cx, cz| {
                    let d = (cx - player.0).abs().max((cz - player.1).abs());
                    d < reach && (a.served_radius <= 0 || d <= a.served_radius) && (a.meshed)(cx, cz)
                },
                &|cx, cz| self.view.column_ready(cx, cz),
            )
        }

        /// P19-9: the columns a lower render distance gives up are drawn by the distant terrain already (or there is nothing to wait for).
        pub fn drop_covered(&self) -> bool {
            self.drop_covered
        }

        /// The chunk columns the exact renderer draws, as the mask the pass discards LOD fragments by (with the ring: the meshed columns it does not leave
        /// to the distant terrain).
        fn cover(&mut self, a: &DrawArgs<'_>, player: (i32, i32)) {
            // (RD80-1: without the ring the mask is a function of the meshed columns, the window and the player's column: not made again for the same ones; 26 000 columns every 5 ticks)
            // (LOD-SEAM-HOLD: a section that compiles later does not flip `column_meshed` but does flip `meshed` (`column_compiled_to`): the compile generation is in the key)
            let key = (a.meshed_gen, compile_gen(a), mask_window(a, self.tol), player);
            if self.ring.is_none() {
                if self.cover_key == Some(key) {
                    return;
                }
                if window_columns(a.window) > BIG_WINDOW && self.cover_key.is_some_and(|k| k.2 == mask_window(a, self.tol) && k.3 == player) && self.age.wrapping_sub(self.cover_age) < BIG_WINDOW_EVERY {
                    return;
                }
                self.cover_key = Some(key);
                self.cover_age = self.age;
            } else {
                self.cover_key = None;
            }
            let window = [player.0 - lod::MASK_EDGE as i32 / 2, player.1 - lod::MASK_EDGE as i32 / 2];
            self.mask.iter_mut().for_each(|w| *w = 0);
            let mut n = 0;
            if let Some((x0, x1, z0, z1)) = mask_window(a, self.tol) {
                let clipped = (x0.max(window[0]), x1.min(window[0] + lod::MASK_EDGE as i32 - 1), z0.max(window[1]), z1.min(window[1] + lod::MASK_EDGE as i32 - 1));
                let mask = &mut self.mask;
                crate::lod_ring::cover_columns(self.ring.as_deref(), clipped, a.meshed, |cx, cz| {
                    lod::mask_set(mask, window, cx, cz);
                    n += 1;
                });
            }
            self.meshed_columns = n;
            // (the ring moves the mask every tick: an equal one is not sent again; without it the mask goes out as it always did)
            if self.sent_mask.as_ref().is_some_and(|(w, m)| *w == window && *m == self.mask) {
                return;
            }
            self.sent_mask = Some((window, self.mask.clone()));
            let (l, mask) = (self.renderer.clone(), self.mask.clone());
            in_stream(move || l.set_cover(window, &mask));
        }
    }

    impl Drop for LodDraw {
        fn drop(&mut self) {
            crate::lod_ring::publish(None);
            let r = self.renderer.clone();
            in_stream(move || r.set_ring(false));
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

        /// V2-6: the level crossfade is on by default; `MC_LOD_DITHER=0` or `MC_LOD_BAND=0` switch it off.
        #[test]
        fn the_crossfade_is_on_unless_a_variable_says_0() {
            assert!(band_wanted(None, None));
            assert!(band_wanted(Some("1"), Some("1.4")));
            assert!(!band_wanted(Some("0"), None));
            assert!(!band_wanted(None, Some(" 0 ")));
        }

        /// PT22 (L3): the near stand-in cap is off unless `MC_LOD_NEAR_CAP` names a reach; the default selection has none.
        #[test]
        fn the_near_cap_is_off_by_default() {
            assert_eq!(near_cap_from(None), 0.0);
            assert_eq!(near_cap_from(Some("0")), 0.0);
            assert_eq!(near_cap_from(Some(" 192 ")), 192.0);
            assert_eq!(near_cap_from(Some("on")), lod::cull::NEAR_STANDIN_BLOCKS);
        }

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

/// The cover mask is made again this often (ticks).
const MASK_EVERY: u32 = 5;

/// What the cover mask is made from: the exact renderer's mesh epoch, the player's chunk, the window, the served radius and the ring.
pub type MaskKey = (u64, u64, (i32, i32), Option<(i32, i32, i32, i32)>, i32, Option<i32>);

/// Whether the cover mask is made again this tick: the ring moved or is on, what it is made from changed (an event), or it is the 5th tick (the fallback).
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub fn mask_due(prev: Option<MaskKey>, now: MaskKey, age: u32, ring_moved: bool, ring_on: bool) -> bool {
    ring_moved || ring_on || prev != Some(now) || age % MASK_EVERY == 1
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

#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod mask_tests {
    use super::*;

    #[test]
    fn the_cover_mask_is_made_again_on_an_event_not_only_every_fifth_tick() {
        let k: MaskKey = (7, 1, (3, 4), Some((-10, 10, -10, 10)), 10, None);
        assert!(mask_due(None, k, 2, false, false), "the first time");
        // a quiet tick that is not the 5th: nothing to do
        assert!(!mask_due(Some(k), k, 2, false, false));
        assert!(!mask_due(Some(k), k, 3, false, false));
        assert!(mask_due(Some(k), k, 6, false, false), "the fallback tick");
        // a chunk meshed (the epoch moved), the player in another chunk, a new window or served radius, another ring: at once
        assert!(mask_due(Some(k), (8, k.1, k.2, k.3, k.4, k.5), 2, false, false));
        assert!(mask_due(Some(k), (7, 2, k.2, k.3, k.4, k.5), 2, false, false), "a section compiled (LOD-SEAM-HOLD)");
        assert!(mask_due(Some(k), (7, k.1, (4, 4), k.3, k.4, k.5), 2, false, false));
        assert!(mask_due(Some(k), (7, k.1, k.2, Some((-9, 11, -10, 10)), k.4, k.5), 2, false, false));
        assert!(mask_due(Some(k), (7, k.1, k.2, k.3, 11, k.5), 2, false, false));
        assert!(mask_due(Some(k), (7, k.1, k.2, k.3, k.4, Some(4)), 2, false, false));
        // the ring: every tick as before
        assert!(mask_due(Some(k), k, 2, false, true));
        assert!(mask_due(Some(k), k, 2, true, false));
    }
}
