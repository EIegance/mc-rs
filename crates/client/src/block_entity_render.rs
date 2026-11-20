//! `BlockEntityRenderDispatcher` and its renderers (D155 step 6): chests (single, double, trapped, ender), signs with
//! their text, skulls. Immediate mode through the entity model parts, in the original's matrix order.
//!
//! The enchanting table's book animates (D202: `tick_tables` is the client's `EnchantingTableBlockEntity.tick`; a scene pins it
//! with `table=<ticks>:<seed>`). The mob spawner's spinning mob, the beacon's beam and the end portal's
//! layers (D169) are drawn too. Not ported, and silently absent: the moving piston.

use crate::block_renderer::{BlockView, ChunkMapView};
use crate::entity_model::{Part, PartDraw, DEG};
use crate::item_render::{lighting, RESCALE_NORMAL};
use crate::Ctx;
use std::cell::RefCell;
use mc_core::block_entity::BlockEntity;
use mc_core::chunk::Chunk;
use render_gl::gl;
use std::collections::HashMap;

const PI: f32 = std::f64::consts::PI as f32;

/// What the dispatcher knows each frame: the chunks (blocks, metadata, block entities), the camera.
pub struct View<'a> {
    pub chunks: &'a mc_core::pos_hash::ChunkMap<Chunk>,
    /// RD80-1: `World::chunk_set_generation` of the world `chunks` is the map of (None for a scene's bare map): with the block-entity generation it says the key sets did not
    /// change, so the cached lists need no walk over every chunk.
    pub world_gen: Option<u64>,
    pub cam: (f64, f64, f64),
    pub partial: f32,
    pub has_sky: bool,
    /// The camera's yaw and pitch, and `options.fancyGraphics` (the entities a spawner shows).
    pub yaw: f32,
    pub pitch: f32,
    pub fancy: bool,
    /// `World.getTime()` (the beacon's beam).
    pub time: i64,
    /// `Camera.x / y / z`: the unprojected centre of the near plane (the end portal's projection).
    pub unproject: (f32, f32, f32),
    /// The occlusion culling's query for this frame (`occlusion`); None: every block entity is drawn.
    pub occlusion: Option<&'a crate::occlusion::Query<'a>>,
    /// The block atlas, the colour maps, its GL texture and `options.ambientOcclusion` (the moving piston's blocks go through the
    /// block renderer).
    pub blocks: Option<BlockTextures<'a>>,
}

/// What `MovingBlockRenderer` needs of the client to build a `BlockRenderer`.
#[derive(Clone, Copy)]
pub struct BlockTextures<'a> {
    pub atlas: &'a crate::atlas::Atlas,
    pub colors: &'a crate::render_world::Colormaps,
    pub atlas_id: u32,
    pub ambient_occlusion: i32,
}

impl View<'_> {
    fn block(&self, x: i32, y: i32, z: i32) -> i32 {
        ChunkMapView::new(self.chunks, self.has_sky).get_block(x, y, z)
    }

    fn meta(&self, x: i32, y: i32, z: i32) -> i32 {
        ChunkMapView::new(self.chunks, self.has_sky).get_metadata(x, y, z)
    }

    fn entity(&self, x: i32, y: i32, z: i32) -> Option<&BlockEntity> {
        let c = self.chunks.get(&(x >> 4, z >> 4))?;
        c.block_entities.get(&mc_core::chunk::BlockPos { x: x & 15, y, z: z & 15 })
    }
}

/// The block entities the tile entity loop goes through, in its order (the chunks by position, then the entities by position):
/// those of a block that has one (`WorldRenderer.updateRenderer` lists `Block.isBlockContainer[id]` blocks' entities only).
#[cfg(test)]
pub fn drawn_entities(chunks: &mc_core::pos_hash::ChunkMap<Chunk>, has_sky: bool) -> Vec<(i32, i32, i32)> {
    let mut d = Drawn::default();
    d.fill(chunks, has_sky);
    d.out
}

/// The buffers of [`drawn_entities`], kept from frame to frame (slice VK-A: the lists were built, sorted and dropped twice a frame), and
/// (PERF-3, `draw_lists`) the list of the block entities of the chunk map and the spawners among them, kept until the chunk map's block-entity
/// key sets change (see [`Sig`]).
#[derive(Default)]
struct Drawn {
    keys: Vec<(i32, i32)>,
    list: Vec<(i32, i32, i32)>,
    /// The result of the last [`Drawn::fill`].
    out: Vec<(i32, i32, i32)>,
    /// The chests among them (`update_chest_shapes`).
    chests: Vec<(i32, i32, i32)>,
    /// PERF-3: every block entity of the chunk map in the loop's order (chunks by position, then by position), before the block test; made
    /// for `sig`.
    cands: Vec<(i32, i32, i32)>,
    /// C3: the block-entity columns of `cands` (the chunk, the range of `cands` it owns, whether a beacon is in it), in `cands` order.
    cols: Vec<Col>,
    /// C3: the chunk map (its address) `sig` was just made for by [`Drawn::fill_near`]: the spawner pass of the same frame does not walk the
    /// map again (`render_all` clears it, so it never outlives a frame).
    sig_fresh: Option<usize>,
    /// PERF-3: the spawners among them, sorted by position (what `spawners_to_display` goes through).
    spawners: Vec<Pos>,
    sig: Option<Sig>,
    /// The `sig` the displays of the spawners (`SPAWNERS`) were last cleaned of forgotten spawners for.
    spawner_sig: Option<Sig>,
    /// RD80-1: the chunk-set generation of the world the caller is working on (the callers set it after `Drawn::take`; None: ask the chunks).
    world_gen: Option<u64>,
    /// RD80-1: (chunk-set generation, block-entity generation) `sig` was made at: the same pair now means the same `sig`, and `refresh` does not look at a chunk.
    sig_gens: Option<(u64, u64)>,
}

/// C3: the block entities of one chunk column in `Drawn::cands`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Col {
    key: (i32, i32),
    start: usize,
    end: usize,
    /// A beacon (view distance 256 instead of 64) is among them.
    beacon: bool,
}

/// C3: the list `update_chest_shapes` made for this frame's camera, handed to `render_all` (the two ran the same scan twice a frame).
struct Prepared {
    map: usize,
    cam: (f64, f64, f64),
    factor: f64,
    has_sky: bool,
    out: Vec<(i32, i32, i32)>,
}

thread_local! {
    static PREPARED: RefCell<Option<Prepared>> = const { RefCell::new(None) };
    static DRAWN: std::cell::RefCell<Drawn> = std::cell::RefCell::new(Drawn::default());
}

/// PERF-3: what the cached list was made from: every chunk's block-entity key-set stamp (`BlockEntityMap::stamp`; chunks that never had
/// one are left out) folded into two order-independent 64-bit sums, so one pass over the chunk map (no sort, no per-chunk list) says
/// whether a chunk loaded, unloaded or got / lost a block entity since.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Sig {
    stamped: usize,
    sum: u64,
    xor: u64,
}

fn fmix(mut h: u64) -> u64 {
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    h = h.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    h ^ (h >> 33)
}

impl Sig {
    fn of(chunks: &mc_core::pos_hash::ChunkMap<Chunk>) -> Sig {
        let mut sig = Sig { stamped: 0, sum: 0, xor: 0 };
        for (&(cx, cz), c) in chunks.iter() {
            let stamp = c.block_entities.stamp();
            if stamp == 0 {
                continue;
            }
            let h = fmix(((cx as u32 as u64) << 32 | cz as u32 as u64) ^ stamp.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            sig.stamped += 1;
            sig.sum = sig.sum.wrapping_add(h);
            sig.xor ^= fmix(h ^ 0xA5A5_A5A5_5A5A_5A5A);
        }
        sig
    }
}

/// `MC_BE_LIST_CACHE=0`: the cached list off while `draw_lists` stays on (the A/B of PERF-3 alone).
fn cache_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::render_world::draw_lists() && *ON.get_or_init(|| std::env::var_os("MC_BE_LIST_CACHE").is_none_or(|v| v != "0"))
}

/// `MC_LIST_CHECK=1` (PERF-1's check): every call compares the cached lists with a fresh scan and panics on a difference.
fn list_check() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MC_LIST_CHECK").is_some_and(|v| v != "0"))
}

impl Drawn {
    /// The kept buffers (the thread's slot is left empty until [`Drawn::give_back`]; a nested user simply allocates its own).
    fn take() -> Drawn {
        DRAWN.with(|d| std::mem::take(&mut *d.borrow_mut()))
    }

    fn give_back(self) {
        DRAWN.with(|d| *d.borrow_mut() = self);
    }

    /// The block entities the tile entity loop goes through into `self.out` (the whole list: what the tests compare).
    #[cfg(test)]
    fn fill(&mut self, chunks: &mc_core::pos_hash::ChunkMap<Chunk>, has_sky: bool) {
        if !cache_enabled() {
            self.sig = None;
            self.fill_scan(chunks, has_sky);
            return;
        }
        self.refresh(chunks);
        let view = ChunkMapView::new(chunks, has_sky);
        self.out.clear();
        self.out.extend(self.cands.iter().copied().filter(|&(x, y, z)| mc_core::block::by_id(view.get_block(x, y, z)).is_some_and(|b| b.has_block_entity)));
        if list_check() {
            let mut fresh = Drawn::default();
            fresh.fill_scan(chunks, has_sky);
            assert_eq!(self.out, fresh.out, "PERF-3: the cached block-entity list differs from a fresh scan");
        }
    }

    /// PERF-3: makes `cands` and `spawners` current for `chunks` (when the stamps changed, or in the check, always compared with a scan).
    fn refresh(&mut self, chunks: &mc_core::pos_hash::ChunkMap<Chunk>) {
        // (C3: `fill_near` of this frame just made `sig` for this map)
        if self.sig_fresh.take() == Some(chunks as *const _ as usize) && self.sig.is_some() && !list_check() {
            return;
        }
        // (RD80-1: read before the walk, so a change during it shows next time)
        let gens = self.world_gen.map(|g| (g, mc_core::chunk::block_entity_generation()));
        if gens.is_some() && gens == self.sig_gens && self.sig.is_some() && !list_check() {
            return;
        }
        let sig = crate::frame_log::span("be_sig", || Sig::of(chunks));
        self.sig_gens = gens;
        if self.sig == Some(sig) {
            if list_check() {
                let mut fresh = Drawn::default();
                fresh.scan_candidates(chunks);
                assert_eq!(self.cands, fresh.cands, "PERF-3: the cached block-entity candidates are stale");
                assert_eq!(self.spawners, scan_spawners(chunks).iter().map(|f| f.0).collect::<Vec<_>>(), "PERF-3: the cached spawner list is stale");
            }
            return;
        }
        self.scan_candidates(chunks);
        self.spawners = scan_spawners(chunks).iter().map(|f| f.0).collect();
        self.sig = Some(sig);
    }

    /// `self.cands`: the block entities of every chunk, the chunks by position and the entities of a chunk by position.
    fn scan_candidates(&mut self, chunks: &mc_core::pos_hash::ChunkMap<Chunk>) {
        self.keys.clear();
        self.keys.extend(chunks.iter().filter(|(_, c)| !c.block_entities.is_empty()).map(|(&k, _)| k));
        self.keys.sort();
        self.cands.clear();
        self.cols.clear();
        for &k in &self.keys {
            let c = &chunks[&k];
            self.list.clear();
            self.list.extend(c.block_entities.iter().map(|(p, _)| (k.0 * 16 + p.x, p.y, k.1 * 16 + p.z)));
            self.list.sort();
            let start = self.cands.len();
            self.cands.extend(self.list.iter().copied());
            let beacon = c.block_entities.iter().any(|(_, e)| matches!(e, BlockEntity::Beacon { .. }));
            self.cols.push(Col { key: k, start, end: self.cands.len(), beacon });
        }
    }

    /// C3: the block entities the tile entity loop goes through that can be within the view distance of `cam` (`factor` scales it) into
    /// `self.out`: the loop's order, a column further than the farthest view distance of its block entities (64 blocks, a beacon 256) is not
    /// looked at, so the block test and the entity lookup run for the nearby ones only. A superset of what the loop draws: it still tests
    /// each one's distance itself.
    fn fill_near(&mut self, chunks: &mc_core::pos_hash::ChunkMap<Chunk>, has_sky: bool, cam: (f64, f64, f64), factor: f64) {
        self.sig_fresh = None;
        if !cache_enabled() {
            self.sig = None;
            self.fill_scan(chunks, has_sky);
            return;
        }
        self.refresh(chunks);
        self.sig_fresh = Some(chunks as *const _ as usize);
        let view = ChunkMapView::new(chunks, has_sky);
        self.out.clear();
        for col in &self.cols {
            if column_beyond(col, cam, factor) {
                continue;
            }
            self.out.extend(self.cands[col.start..col.end].iter().copied().filter(|&(x, y, z)| mc_core::block::by_id(view.get_block(x, y, z)).is_some_and(|b| b.has_block_entity)));
        }
        if list_check() {
            let mut fresh = Drawn::default();
            fresh.fill_scan(chunks, has_sky);
            let in_range = |&&(x, y, z): &&(i32, i32, i32)| {
                let e = chunks.get(&(x >> 4, z >> 4)).and_then(|c| c.block_entities.get(&mc_core::chunk::BlockPos { x: x & 15, y, z: z & 15 }));
                let d = (x as f64 + 0.5 - cam.0, y as f64 + 0.5 - cam.1, z as f64 + 0.5 - cam.2);
                e.is_some_and(|e| crate::entity_cull::block_entity_in_range(e, d.0 * d.0 + d.1 * d.1 + d.2 * d.2, factor))
            };
            let a: Vec<_> = self.out.iter().filter(in_range).collect();
            let b: Vec<_> = fresh.out.iter().filter(in_range).collect();
            assert_eq!(a, b, "C3: the nearby block-entity list lost one that is in range");
        }
    }

    /// C3: [`Drawn::fill_near`], or the list `update_chest_shapes` made a moment ago for the same map and camera.
    fn prepare(&mut self, chunks: &mc_core::pos_hash::ChunkMap<Chunk>, has_sky: bool, cam: (f64, f64, f64), factor: f64) {
        let map = chunks as *const _ as usize;
        let kept = PREPARED.with(|p| p.borrow_mut().take());
        if let Some(p) = kept {
            if p.map == map && p.cam == cam && p.factor == factor && p.has_sky == has_sky && cache_enabled() {
                self.out = p.out;
                if list_check() {
                    let mut fresh = Drawn::default();
                    fresh.fill_near(chunks, has_sky, cam, factor);
                    assert_eq!(self.out, fresh.out, "C3: the list handed from update_chest_shapes differs from a fresh one");
                }
                return;
            }
        }
        self.fill_near(chunks, has_sky, cam, factor);
    }

    /// The block entities the tile entity loop goes through into `self.out`, the whole scan (`draw_lists` off, and the check).
    fn fill_scan(&mut self, chunks: &mc_core::pos_hash::ChunkMap<Chunk>, has_sky: bool) {
        let view = ChunkMapView::new(chunks, has_sky);
        self.keys.clear();
        self.keys.extend(chunks.keys().copied());
        self.keys.sort();
        self.out.clear();
        for &k in &self.keys {
            let c = &chunks[&k];
            self.list.clear();
            self.list.extend(c.block_entities.iter().map(|(p, _)| (k.0 * 16 + p.x, p.y, k.1 * 16 + p.z)));
            self.list.sort();
            self.out.extend(self.list.iter().copied().filter(|&(x, y, z)| mc_core::block::by_id(view.get_block(x, y, z)).is_some_and(|b| b.has_block_entity)));
        }
    }
}

/// C3: whether no block entity of the column can be within the view distance of `cam` (the column's nearest point on the ground plane
/// against 64 blocks, 256 with a beacon in it; `factor` scales both).
fn column_beyond(col: &Col, cam: (f64, f64, f64), factor: f64) -> bool {
    let (x0, z0) = (col.key.0 as f64 * 16.0, col.key.1 as f64 * 16.0);
    let dx = (x0 - cam.0).max(cam.0 - (x0 + 16.0)).max(0.0);
    let dz = (z0 - cam.2).max(cam.2 - (z0 + 16.0)).max(0.0);
    let limit = if col.beacon { 65536.0 } else { 4096.0 } * factor * factor;
    dx * dx + dz * dz >= limit
}

/// `WorldRenderer.renderEntities`' tile entity loop: every block entity that has a renderer, within its view
/// distance (`getSquaredViewDistance` 4096), lit by `World.getLightColor(x, y, z, 0)`.
pub fn render_all(ctx: &mut Ctx, v: &View) {
    let _tag = render_gl::emu_tag::Scope::new(render_gl::emu_tag::Tag::BlockEntities);
    let mut drawn = Drawn::take();
    drawn.world_gen = v.world_gen;
    drawn.prepare(v.chunks, v.has_sky, v.cam, crate::entity_cull::factor());
    drawn.sig_fresh = None;
    // C3: the frame's counts: hidden ones skipped (not drawn at all), hidden ones drawn dry, the rest drawn whole
    let (mut n_skipped, mut n_dry, mut n_drawn, mut n_cand) = (0u64, 0u64, 0u64, 0u64);
    // the last block entity skipped after the last one drawn: the light state a drawn one would have left is set after the loop
    let mut owed: Option<(i32, i32, i32)> = None;
    for &(x, y, z) in &drawn.out {
        let Some(e) = v.entity(x, y, z) else { continue };
        let d = (x as f64 + 0.5 - v.cam.0, y as f64 + 0.5 - v.cam.1, z as f64 + 0.5 - v.cam.2);
        if !crate::entity_cull::block_entity_in_range(e, d.0 * d.0 + d.1 * d.1 + d.2 * d.2, crate::entity_cull::factor()) {
            continue;
        }
        if !has_renderer(e) || is_barrel_storage(e, v.block(x, y, z)) {
            continue;
        }
        n_cand += 1;
        // behind drawn terrain: skipped when its renderer leaves nothing behind, else drawn without its model parts (`entity_model::with_dry`)
        let verdict = v.occlusion.map_or(crate::occlusion::Verdict::Draw, |q| q.block_entity_verdict(e, (x, y, z)));
        if verdict == crate::occlusion::Verdict::Skip {
            n_skipped += 1;
            owed = Some((x, y, z));
            // (`SignRenderer` leaves the current normal)
            if matches!(e, BlockEntity::Sign { .. }) {
                unsafe { gl::Normal3f(0.0, 0.0, -sign_text_scale()) };
            }
            continue;
        }
        owed = None;
        set_light(v, (x, y, z));
        let (dx, dy, dz) = (x as f64 - v.cam.0, y as f64 - v.cam.1, z as f64 - v.cam.2);
        if verdict == crate::occlusion::Verdict::Dry {
            n_dry += 1;
            crate::entity_model::with_dry(|| render(ctx, v, e, (x, y, z), (dx, dy, dz)));
            continue;
        }
        n_drawn += 1;
        if crate::occlusion_audit::enabled() && crate::occlusion::block_entity_eligible(e) {
            let reset = || {
                crate::entity_render::audit_reset();
                set_light(v, (x, y, z));
            };
            reset();
            crate::entity_model::with_dry(|| render(ctx, v, e, (x, y, z), (dx, dy, dz)));
            let dry = crate::occlusion_audit::snapshot();
            reset();
            render(ctx, v, e, (x, y, z), (dx, dy, dz));
            crate::occlusion_audit::report(&format!("block entity {}", crate::occlusion::describe_block_entity(e)), &dry, &crate::occlusion_audit::snapshot());
            continue;
        }
        render(ctx, v, e, (x, y, z), (dx, dy, dz));
    }
    if let Some(pos) = owed {
        set_light(v, pos);
    }
    crate::frame_log::count("#be_drawn", n_drawn);
    crate::frame_log::count("#be_dry", n_dry);
    crate::frame_log::count("#be_skipped", n_skipped);
    crate::frame_log::count("#be_cand", n_cand);
    crate::flight::stage_add(crate::flight::Stage::BeCand, n_cand);
    if let Some(q) = v.occlusion {
        crate::frame_log::count("#be_proofs", q.proofs.get() as u64);
        crate::frame_log::count("#be_pending", q.asy_pending.get() as u64);
        crate::frame_log::count("#be_ready", q.asy_ready.get() as u64);
        for (name, ns) in crate::cull_async::PARTS.iter().zip(crate::cull_async::take_main_ns()) {
            crate::frame_log::count(name, ns / 1000);
        }
        crate::flight::stage_add(crate::flight::Stage::BeProofs, q.proofs.get() as u64);
    }
    drawn.give_back();
}

/// The lightmap coordinates and colour a block entity's renderer starts from: `World.getLightColor(x, y, z, 0)` at its block.
fn set_light(v: &View, (x, y, z): (i32, i32, i32)) {
    let light = ChunkMapView::new(v.chunks, v.has_sky).light_color(x, y, z, 0);
    // (GFXFIX-3: the dynamic lights at the block's centre; the identity while there are none)
    let light = crate::dyn_lights::raise(light, [x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5]);
    render_gl::set_lightmap_coords((light % 65536) as f32, (light / 65536) as f32);
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
}

/// A scene's `chestlid=<ticks>:<viewers>`: each chest and ender chest has `viewers` viewers and its lid after `ticks` ticks of
/// `ChestBlockEntity.tick` / `EnderChestBlockEntity.tick` from rest (the lid moves by a tenth per tick; the sounds are the world's).
#[allow(clippy::manual_clamp)] // (the vanilla `if` chain, kept as written)
pub fn pin_chest_lids(chunks: &mut mc_core::pos_hash::ChunkMap<Chunk>, ticks: i32, viewers: i32) {
    let lid = || {
        let (mut last, mut progress) = (0.0f32, 0.0f32);
        for _ in 0..ticks {
            last = progress;
            if viewers == 0 && progress > 0.0 || viewers > 0 && progress < 1.0 {
                if viewers > 0 {
                    progress += 0.1f32;
                } else {
                    progress -= 0.1f32;
                }
                if progress > 1.0 {
                    progress = 1.0;
                }
                if progress < 0.0 {
                    progress = 0.0;
                }
            }
        }
        (last, progress)
    };
    for c in chunks.values_mut() {
        for k in c.block_entities.key_list() {
            match c.block_entities.get_mut(&k) {
                Some(BlockEntity::Chest(b)) => {
                    b.viewers = viewers;
                    (b.last_progress, b.progress) = lid();
                }
                Some(BlockEntity::EnderChest(b)) => {
                    b.viewers = viewers;
                    (b.last_progress, b.progress) = lid();
                }
                _ => {}
            }
        }
    }
}

/// `ChestRenderer.render`'s `blockEntity.updateShape()`, for the chests the tile entity loop reaches (in its order: the chunks by
/// position, then the entities by position; within `getSquaredViewDistance` 4096): each chest looks at its neighbours if it has not
/// since the last time the block around it changed, and tells the neighbours it found (so those look again if they disagree).
/// `render_all` then draws what each found.
pub fn update_chest_shapes(w: &mut mc_core::world::World, cam: (f64, f64, f64)) {
    let chunks = w.chunk_map();
    let mut drawn = Drawn::take();
    let factor = crate::entity_cull::factor();
    let (map, has_sky) = (chunks as *const _ as usize, w.has_sky_light);
    drawn.world_gen = Some(w.chunk_set_generation());
    drawn.fill_near(chunks, has_sky, cam, factor);
    let Drawn { out, chests, .. } = &mut drawn;
    chests.clear();
    chests.extend(
        out.iter()
            .copied()
            .filter(|&(x, y, z)| chunks.get(&(x >> 4, z >> 4)).is_some_and(|c| matches!(c.block_entities.get(&mc_core::chunk::BlockPos { x: x & 15, y, z: z & 15 }), Some(e @ BlockEntity::Chest(_)) if !is_barrel_storage(e, c.get_block(x & 15, y, z & 15))))),
    );
    for &(x, y, z) in drawn.chests.iter() {
        let d = (x as f64 + 0.5 - cam.0, y as f64 + 0.5 - cam.1, z as f64 + 0.5 - cam.2);
        // (every one of them is a chest: the default 4096)
        if d.0 * d.0 + d.1 * d.1 + d.2 * d.2 >= 4096.0 * factor * factor {
            continue;
        }
        w.chest_update_shape(x, y, z);
    }
    // C3: `render_all` of this frame takes the list (a chest's shape change moves no block and no block entity)
    if cache_enabled() {
        let out = std::mem::take(&mut drawn.out);
        PREPARED.with(|p| *p.borrow_mut() = Some(Prepared { map, cam, factor, has_sky, out }));
    }
    drawn.give_back();
}

/// The VOX barrel (207) keeps its 27 slots in a chest's block entity, but it is a plain cube (its own mesh): no chest model, no lid, no shape to
/// look at (it never joins), so the tile entity loop passes it by.
fn is_barrel_storage(e: &BlockEntity, block: i32) -> bool {
    block == mc_core::bp_ext::vox_blocks::BARREL && matches!(e, BlockEntity::Chest(_))
}

fn has_renderer(e: &BlockEntity) -> bool {
    matches!(
        e,
        BlockEntity::Chest(_)
            | BlockEntity::EnderChest(_)
            | BlockEntity::Sign { .. }
            | BlockEntity::Skull { .. }
            | BlockEntity::EnchantTable(_)
            | BlockEntity::MobSpawner(_)
            | BlockEntity::Beacon { .. }
            | BlockEntity::EndPortal
            | BlockEntity::Piston(_)
    )
}

fn render(ctx: &mut Ctx, v: &View, e: &BlockEntity, pos: (i32, i32, i32), d: (f64, f64, f64)) {
    match e {
        BlockEntity::Chest(c) => render_chest(ctx, v, c, pos, d),
        BlockEntity::EnderChest(c) => render_ender_chest(ctx, v, c, pos, d),
        BlockEntity::Sign { lines, .. } => render_sign(ctx, v, lines, pos, d),
        BlockEntity::Skull { skull_type, rotation, extra_type } => {
            let meta = v.meta(pos.0, pos.1, pos.2) & 7;
            render_skull(ctx, d.0 as f32, d.1 as f32, d.2 as f32, meta, *rotation as f32 * 360.0 / 16.0, *skull_type, &extra_type.to_string_lossy());
        }
        BlockEntity::EnchantTable(_) => render_enchanting_table(ctx, v, pos, d),
        BlockEntity::MobSpawner(s) => render_spawner(ctx, v, s, pos, d),
        // (`beacon_beam`, VK-D: off, neither the beam nor its angle step is made)
        BlockEntity::Beacon { active, .. } => {
            if crate::gfx_options::beacon_beam() {
                render_beacon(ctx, v, pos, *active, d)
            }
        }
        BlockEntity::EndPortal => render_end_portal(ctx, v, d),
        BlockEntity::Piston(m) => render_moving_block(v, m, d),
        _ => {}
    }
}

const X_OFFSET: [i32; 6] = [0, 0, 0, 0, -1, 1];
const Y_OFFSET: [i32; 6] = [-1, 1, 0, 0, 0, 0];
const Z_OFFSET: [i32; 6] = [0, 0, -1, 1, 0, 0];

/// `((PistonBaseBlock)movedBlock).getTopSprite()` / `PistonBaseBlock.pistonTopSprite`: the sticky base (29) has the sticky top, the
/// plain base (33) the normal one. (The moving base's own sprite name, used as the head's forced sprite and its top face.)
pub(crate) fn piston_top_sprite_name(base: i32) -> &'static str {
    if base == 29 {
        "piston_top_sticky"
    } else {
        "piston_top_normal"
    }
}

/// `MovingBlockRenderer.render` (the piston's moving block): the block it moves through the block renderer, with every face, shifted
/// by the progress of the move; a retracting base is its head (short for the first half) and the extended base.
fn render_moving_block(v: &View, m: &mc_core::block_entity::MovingRef, d: (f64, f64, f64)) {
    use crate::block_renderer::BlockRenderer;
    let m = m.lock().unwrap().clone();
    let Some(t) = v.blocks else { return };
    if mc_core::block::by_id(m.moved_block).is_none() {
        return;
    }
    let progress = m.get_progress(v.partial);
    if progress >= 1.0 {
        return;
    }
    let (id, x, y, z) = (m.moved_block, m.x, m.y, m.z);
    // getRenderOffsetX / Y / Z (float arithmetic)
    let f = if m.extending { progress - 1.0f32 } else { 1.0f32 - progress };
    let f = f.to_owned();
    let (ox, oy, oz) = (f * X_OFFSET[m.facing as usize] as f32, f * Y_OFFSET[m.facing as usize] as f32, f * Z_OFFSET[m.facing as usize] as f32);
    // (SOD-8: the moving block may be any block)
    crate::anim_lazy::use_gl_all();
    unsafe {
        gl::BindTexture(gl::TEXTURE_2D, t.atlas_id);
    }
    lighting::turn_off();
    unsafe {
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        gl::Enable(gl::BLEND);
        gl::Disable(gl::CULL_FACE);
        gl::ShadeModel(if t.ambient_occlusion != 0 { gl::SMOOTH } else { gl::FLAT });
    }
    let view = ChunkMapView::new(v.chunks, v.has_sky);
    let mut r = BlockRenderer::new(&view, t.atlas, t.colors, v.fancy, t.ambient_occlusion);
    r.tess.begin();
    r.tess.offset(((d.0 as f32) - x as f32 + ox) as f64, ((d.1 as f32) - y as f32 + oy) as f64, ((d.2 as f32) - z as f32 + oz) as f64);
    r.tess.color_i(1, 1, 1, 255);
    if id == 34 && progress < 0.5 {
        r.render_piston_head(id, x, y, z, false);
    } else if m.source && !m.extending {
        // (the base's top sprite is on the head's front face)
        let top = t.atlas.sprite(piston_top_sprite_name(id));
        r.set_piston_head_forced_sprite(Some(top));
        r.render_piston_head(34, x, y, z, progress < 0.5);
        r.set_piston_head_forced_sprite(None);
        r.tess.offset((d.0 as f32 - x as f32) as f64, (d.1 as f32 - y as f32) as f64, (d.2 as f32 - z as f32) as f64);
        r.render_extended_piston_base(id, x, y, z);
    } else {
        r.render_moving_block(id, x, y, z);
    }
    r.tess.offset(0.0, 0.0, 0.0);
    r.tess.end();
    lighting::turn_on();
}

fn is_christmas() -> bool {
    crate::item_render::is_christmas()
}

thread_local! {
    /// The chest models (small, large), kept between draws: vanilla's renderer has one of each, and building the three parts again for every
    /// chest in every frame cost a dozen allocations a chest (slice VK-A). `render_chest` sets the lid's angle every time, the lock copies it.
    static CHEST_MODELS: std::cell::RefCell<[Option<ChestModel>; 2]> = const { std::cell::RefCell::new([None, None]) };
}

/// The kept model of a (large) chest, or a new one; to be given back with [`give_chest_model`].
fn take_chest_model(large: bool) -> ChestModel {
    CHEST_MODELS.with(|c| c.borrow_mut()[usize::from(large)].take()).unwrap_or_else(|| ChestModel::new(large))
}

fn give_chest_model(large: bool, model: ChestModel) {
    CHEST_MODELS.with(|c| c.borrow_mut()[usize::from(large)] = Some(model));
}

/// `ChestModel` / `LargeChestModel`: lid, lock, base.
pub(crate) struct ChestModel {
    pub(crate) lid: Part,
    lock: Part,
    base: Part,
}

impl ChestModel {
    pub(crate) fn new(large: bool) -> Self {
        let tex = if large { (128, 64) } else { (64, 64) };
        let w = if large { 30 } else { 14 };
        let mut lid = Part::new(tex, 0, 0);
        lid.add_box(0.0, -5.0, -14.0, w, 5, 14, 0.0);
        lid.x = 1.0;
        lid.y = 7.0;
        lid.z = 15.0;
        let mut lock = Part::new(tex, 0, 0);
        lock.add_box(-1.0, -2.0, -15.0, 2, 4, 1, 0.0);
        lock.x = if large { 16.0 } else { 8.0 };
        lock.y = 7.0;
        lock.z = 15.0;
        let mut base = Part::new(tex, 0, 19);
        base.add_box(0.0, 0.0, 0.0, w, 10, 14, 0.0);
        base.x = 1.0;
        base.y = 6.0;
        base.z = 1.0;
        ChestModel { lid, lock, base }
    }

    /// `renderParts`.
    pub(crate) fn render_parts(&mut self) {
        self.lock.rotation_x = self.lid.rotation_x;
        self.lid.render(0.0625);
        self.lock.render(0.0625);
        self.base.render(0.0625);
    }
}

fn lid_angle(progress: f32) -> f32 {
    let mut a = 1.0f32 - progress;
    a = 1.0 - a * a * a;
    -(a * PI / 2.0)
}

fn render_chest(ctx: &mut Ctx, v: &View, c: &mc_core::block_entity::ChestBlockEntity, pos: (i32, i32, i32), d: (f64, f64, f64)) {
    let (x, y, z) = pos;
    let id = v.block(x, y, z);
    let var9 = v.meta(x, y, z);
    // (`if (block instanceof ChestBlock && metadata == 0) updateState(world, ..)`: `ChestBlock.updateState` does nothing on a client world -
    // `world.isMultiplayer`, the integrated server's too - so a chest the world generator made keeps metadata 0 and faces 0 / south)
    // `getChestType()`: the kind the entity cached, else its block's (0 for anything but a chest)
    let kind = if c.chest_type != -1 { c.chest_type } else { (id == 146) as i32 };
    // `blockEntity.updateShape()` ran for the entity just before (`update_chest_shapes`): the neighbours it found, west, east, north, south.
    // A scene has no world to run it in: the entity is as new, and its first `updateShape` finds the chests of its kind around it.
    let [west, east, north, south] = if c.shape_checked {
        c.neighbors.map(|n| n.is_some())
    } else {
        let same = |dx: i32, dz: i32| {
            let b = v.block(x + dx, y, z + dz);
            (b == 54 || b == 146) && (b == 146) as i32 == kind
        };
        [same(-1, 0), same(1, 0), same(0, -1), same(0, 1)]
    };
    if north || west {
        return;
    }
    let trapped = kind == 1;
    let double = east || south;
    let tex = match (double, trapped) {
        (false, true) => "textures/entity/chest/trapped.png",
        (false, false) if is_christmas() => "textures/entity/chest/christmas.png",
        (false, false) => "textures/entity/chest/normal.png",
        (true, true) => "textures/entity/chest/trapped_double.png",
        (true, false) if is_christmas() => "textures/entity/chest/christmas_double.png",
        (true, false) => "textures/entity/chest/normal_double.png",
    };
    ctx.bind(tex);
    let mut model = take_chest_model(double);
    unsafe {
        gl::PushMatrix();
        gl::Enable(RESCALE_NORMAL);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Translatef(d.0 as f32, d.1 as f32 + 1.0, d.2 as f32 + 1.0);
        gl::Scalef(1.0, -1.0, -1.0);
        gl::Translatef(0.5, 0.5, 0.5);
    }
    let mut var11 = 0;
    if var9 == 2 {
        var11 = 180;
    }
    if var9 == 3 {
        var11 = 0;
    }
    if var9 == 4 {
        var11 = 90;
    }
    if var9 == 5 {
        var11 = -90;
    }
    unsafe {
        if var9 == 2 && east {
            gl::Translatef(1.0, 0.0, 0.0);
        }
        if var9 == 5 && south {
            gl::Translatef(0.0, 0.0, -1.0);
        }
        gl::Rotatef(var11 as f32, 0.0, 1.0, 0.0);
        gl::Translatef(-0.5, -0.5, -0.5);
    }
    let t = v.partial;
    let var12 = c.last_progress + (c.progress - c.last_progress) * t;
    // the neighbours north and west are none here (this chest was not skipped)
    model.lid.rotation_x = lid_angle(var12);
    model.render_parts();
    give_chest_model(double, model);
    unsafe {
        gl::Disable(RESCALE_NORMAL);
        gl::PopMatrix();
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
    }
}

fn render_ender_chest(ctx: &mut Ctx, v: &View, c: &mc_core::block_entity::EnderChestBlockEntity, pos: (i32, i32, i32), d: (f64, f64, f64)) {
    let var9 = v.meta(pos.0, pos.1, pos.2);
    ctx.bind("textures/entity/chest/ender.png");
    let mut model = take_chest_model(false);
    unsafe {
        gl::PushMatrix();
        gl::Enable(RESCALE_NORMAL);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Translatef(d.0 as f32, d.1 as f32 + 1.0, d.2 as f32 + 1.0);
        gl::Scalef(1.0, -1.0, -1.0);
        gl::Translatef(0.5, 0.5, 0.5);
    }
    let mut var10 = 0;
    if var9 == 2 {
        var10 = 180;
    }
    if var9 == 3 {
        var10 = 0;
    }
    if var9 == 4 {
        var10 = 90;
    }
    if var9 == 5 {
        var10 = -90;
    }
    unsafe {
        gl::Rotatef(var10 as f32, 0.0, 1.0, 0.0);
        gl::Translatef(-0.5, -0.5, -0.5);
    }
    let var11 = c.last_progress + (c.progress - c.last_progress) * v.partial;
    model.lid.rotation_x = lid_angle(var11);
    model.render_parts();
    give_chest_model(false, model);
    unsafe {
        gl::Disable(RESCALE_NORMAL);
        gl::PopMatrix();
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
    }
}

fn render_sign(ctx: &mut Ctx, v: &View, lines: &[mc_jvm::JString; 4], pos: (i32, i32, i32), d: (f64, f64, f64)) {
    let id = v.block(pos.0, pos.1, pos.2);
    let meta = v.meta(pos.0, pos.1, pos.2);
    // (`currentRow` is -1 on a sign that is not being edited: the world never draws the markers)
    render_sign_model(ctx, id, meta, lines, -1, d);
}

/// `SignRenderer`'s text scale `0.016666668F * (2 / 3)`; the current normal it leaves is `(0, 0, -scale)`.
fn sign_text_scale() -> f32 {
    0.016666668f32 * 0.6666667f32
}

/// `Block.STANDING_SIGN`.
pub(crate) const STANDING_SIGN: i32 = 63;

/// The turn (degrees about the vertical axis) the sign gets in `SignRenderer.render` and in `SignEditScreen.render`: the standing sign
/// `metadata * 360 / 16.0F`, a wall sign (any other block) 180 / 90 / -90 for the metadata 2 / 4 / 5, else 0.
pub(crate) fn sign_yaw(id: i32, meta: i32) -> f32 {
    if id == STANDING_SIGN {
        return (meta * 360) as f32 / 16.0;
    }
    let mut yaw = 0.0f32;
    if meta == 2 {
        yaw = 180.0;
    }
    if meta == 4 {
        yaw = 90.0;
    }
    if meta == 5 {
        yaw = -90.0;
    }
    yaw
}

/// `SignRenderer.render(sign, dx, dy, dz, tickDelta)` for a sign whose block is `id` (the standing sign, else a wall sign) with the
/// metadata `meta`; the line `current_row` (`SignBlockEntity.currentRow`, -1: none) is drawn as `> text <`.
pub(crate) fn render_sign_model(ctx: &mut Ctx, id: i32, meta: i32, lines: &[mc_jvm::JString; 4], current_row: i32, d: (f64, f64, f64)) {
    // SignModel: the board (0, 0) and the pole (0, 14) on the default 64 x 32 texture
    let mut board = Part::new((64, 32), 0, 0);
    board.add_box(-12.0, -14.0, -1.0, 24, 12, 2, 0.0);
    let mut pole = Part::new((64, 32), 0, 14);
    pole.add_box(-1.0, -2.0, -1.0, 2, 14, 2, 0.0);
    let var10 = 0.6666667f32;
    unsafe {
        gl::PushMatrix();
        if id == STANDING_SIGN {
            gl::Translatef(d.0 as f32 + 0.5, d.1 as f32 + 0.75 * var10, d.2 as f32 + 0.5);
            gl::Rotatef(-sign_yaw(id, meta), 0.0, 1.0, 0.0);
            pole.visible = true;
        } else {
            gl::Translatef(d.0 as f32 + 0.5, d.1 as f32 + 0.75 * var10, d.2 as f32 + 0.5);
            gl::Rotatef(-sign_yaw(id, meta), 0.0, 1.0, 0.0);
            gl::Translatef(0.0, -0.3125, -0.4375);
            pole.visible = false;
        }
    }
    ctx.bind("textures/entity/sign.png");
    unsafe {
        gl::PushMatrix();
        gl::Scalef(var10, -var10, -var10);
    }
    board.render(0.0625);
    pole.render(0.0625);
    let var18 = sign_text_scale();
    unsafe {
        gl::PopMatrix();
        gl::Translatef(0.0, 0.5 * var10, 0.07 * var10);
        gl::Scalef(var18, -var18, var18);
        gl::Normal3f(0.0, 0.0, -var18);
        gl::DepthMask(gl::FALSE);
    }
    let var13 = 0;
    for (var14, line) in lines.iter().enumerate() {
        let mut text = line.to_string_lossy();
        if var14 as i32 == current_row {
            text = format!("> {text} <");
        }
        let w = ctx.font.width(&text);
        let Ctx { font, res, tess, .. } = ctx;
        font.draw(res, tess, &text, -w / 2, var14 as i32 * 10 - lines.len() as i32 * 5, var13, false);
    }
    unsafe {
        gl::DepthMask(gl::TRUE);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::PopMatrix();
    }
}

/// The texture of `SkullRenderer.render`'s switch on the skull type and whether it takes the 64 x 64 `humanoidModel` (the zombie's):
/// 0 and any unknown type the skeleton, 1 the wither skeleton, 2 the zombie, 3 a player's head (`STEVE_LOCATION`, or the owner's skin
/// when a name is stored), 4 the creeper.
pub(crate) fn skull_texture(skull_type: i32, name: &str) -> (&'static str, bool) {
    match skull_type {
        1 => ("textures/entity/skeleton/wither_skeleton.png", false),
        2 => ("textures/entity/zombie/zombie.png", true),
        3 => {
            // (a named head: `getHeadTextureLocation(name)` + `loadSkinTexture` download the owner's skin; offline accounts have
            // no skin server, so the texture stays unloaded and the default skin shows - as for every remote player)
            let _ = name;
            ("textures/entity/steve.png", false)
        }
        4 => ("textures/entity/creeper/creeper.png", false),
        _ => ("textures/entity/skeleton/skeleton.png", false),
    }
}

/// `SkullRenderer.render(x, y, z, metadata, rotation, skullType, name)` with `SkullModel` (a single 8 x 8 x 8 head).
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_skull(ctx: &mut Ctx, x: f32, y: f32, z: f32, metadata: i32, mut rotation: f32, skull_type: i32, name: &str) {
    let (tex, humanoid) = skull_texture(skull_type, name);
    ctx.bind(tex);
    let mut skull = Part::new(if humanoid { (64, 64) } else { (64, 32) }, 0, 0);
    skull.add_box(-4.0, -8.0, -4.0, 8, 8, 8, 0.0);
    unsafe {
        gl::PushMatrix();
        gl::Disable(gl::CULL_FACE);
        if metadata != 1 {
            match metadata {
                2 => gl::Translatef(x + 0.5, y + 0.25, z + 0.74),
                3 => {
                    gl::Translatef(x + 0.5, y + 0.25, z + 0.26);
                    rotation = 180.0;
                }
                4 => {
                    gl::Translatef(x + 0.74, y + 0.25, z + 0.5);
                    rotation = 270.0;
                }
                _ => {
                    gl::Translatef(x + 0.26, y + 0.25, z + 0.5);
                    rotation = 90.0;
                }
            }
        } else {
            gl::Translatef(x + 0.5, y, z + 0.5);
        }
        let var10 = 0.0625f32;
        gl::Enable(RESCALE_NORMAL);
        gl::Scalef(-1.0, -1.0, 1.0);
        gl::Enable(gl::ALPHA_TEST);
        // SkullModel.setupAnimation: rotationY = yaw / (180 / PI), rotationX = pitch / (180 / PI) = 0
        skull.rotation_y = rotation / DEG;
        skull.render(var10);
        gl::PopMatrix();
    }
}

/// `EnchantingTableBookModel` with `setupAnimation(walk, speed, bob, yaw, pitch, scale)`.
pub(crate) struct BookModel {
    left_cover: Part,
    right_cover: Part,
    left_page: Part,
    right_page: Part,
    left_flipping: Part,
    right_flipping: Part,
    spine: Part,
}

impl BookModel {
    pub(crate) fn new() -> Self {
        let mk = |u: i32, v: i32, x: f32, y: f32, z: f32, w: i32, h: i32, d: i32| {
            let mut p = Part::new((64, 32), u, v);
            p.add_box(x, y, z, w, h, d, 0.0);
            p
        };
        let mut left_cover = mk(0, 0, -6.0, -5.0, 0.0, 6, 10, 0);
        let mut right_cover = mk(16, 0, 0.0, -5.0, 0.0, 6, 10, 0);
        let left_page = mk(0, 10, 0.0, -4.0, -0.99, 5, 8, 1);
        let right_page = mk(12, 10, 0.0, -4.0, -0.01, 5, 8, 1);
        let left_flipping = mk(24, 10, 0.0, -4.0, 0.0, 5, 8, 0);
        let right_flipping = mk(24, 10, 0.0, -4.0, 0.0, 5, 8, 0);
        let mut spine = mk(12, 0, -1.0, -5.0, 0.0, 2, 10, 0);
        left_cover.set_pos(0.0, 0.0, -1.0);
        right_cover.set_pos(0.0, 0.0, 1.0);
        spine.rotation_y = (std::f64::consts::PI / 2.0) as f32;
        BookModel { left_cover, right_cover, left_page, right_page, left_flipping, right_flipping, spine }
    }

    /// [`BookModel::render`] on the model the renderer keeps (vanilla has one; `new` built seven parts for every table in every frame, slice VK-A).
    /// `render` sets every field it changes each time, so a kept model draws what a new one does.
    pub(crate) fn render_kept(walk: f32, speed: f32, bob: f32, yaw: f32, scale: f32) {
        thread_local! {
            static BOOK: RefCell<Option<BookModel>> = const { RefCell::new(None) };
        }
        let mut m = BOOK.with(|b| b.borrow_mut().take()).unwrap_or_else(BookModel::new);
        m.render(walk, speed, bob, yaw, scale);
        BOOK.with(|b| *b.borrow_mut() = Some(m));
    }

    /// `render(entity, walkAnimationProgress, walkAnimationSpeed, bob, yaw, pitch, scale)`.
    pub(crate) fn render(&mut self, walk: f32, speed: f32, bob: f32, yaw: f32, scale: f32) {
        use mc_core::math_helper::sin;
        let var8 = (sin(walk * 0.02) * 0.1 + 1.25) * yaw;
        self.left_cover.rotation_y = PI + var8;
        self.right_cover.rotation_y = -var8;
        self.left_page.rotation_y = var8;
        self.right_page.rotation_y = -var8;
        self.left_flipping.rotation_y = var8 - var8 * 2.0 * speed;
        self.right_flipping.rotation_y = var8 - var8 * 2.0 * bob;
        self.left_page.x = sin(var8);
        self.right_page.x = sin(var8);
        self.left_flipping.x = sin(var8);
        self.right_flipping.x = sin(var8);
        self.left_cover.render(scale);
        self.right_cover.render(scale);
        self.spine.render(scale);
        self.left_page.render(scale);
        self.right_page.render(scale);
        self.left_flipping.render(scale);
        self.right_flipping.render(scale);
    }
}

/// The client's copy of an `EnchantingTableBlockEntity`'s animation fields (the server's block entity keeps only the name).
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct TableClient {
    pub ticks: i32,
    pub page_angle: f32,
    pub last_page_angle: f32,
    pub flip: f32,
    pub last_flip: f32,
    pub page_turning_speed: f32,
    pub last_page_turning_speed: f32,
    pub page_rotation: f32,
    pub last_page_rotation: f32,
    pub rotation: f32,
}

thread_local! {
    static TABLES: RefCell<HashMap<Pos, TableClient>> = RefCell::new(HashMap::new());
    /// `EnchantingTableBlockEntity.RANDOM`: one `Random` shared by all the tables (`new Random()`: an unreproducible seed).
    static TABLE_RANDOM: mc_jvm::JavaRandom = mc_jvm::JavaRandom::new(crate::clock_seed());
}

const FLOAT_PI: f32 = std::f64::consts::PI as f32;
const FLOAT_TWO_PI: f32 = (std::f64::consts::PI * 2.0) as f32;

#[allow(clippy::manual_clamp)] // (the vanilla `if` chain, kept as written)
impl TableClient {
    /// `EnchantingTableBlockEntity.tick` for the table at `pos`; `players` are the world's players' x, y, z.
    pub fn tick(&mut self, pos: Pos, players: &[(f64, f64, f64)], random: &mc_jvm::JavaRandom) {
        self.last_page_turning_speed = self.page_turning_speed;
        self.last_page_rotation = self.page_rotation;
        // `getNearestPlayer(this.x + 0.5F, this.y + 0.5F, this.z + 0.5F, 3.0)` (the sums are floats)
        let (cx, cy, cz) = ((pos.0 as f32 + 0.5f32) as f64, (pos.1 as f32 + 0.5f32) as f64, (pos.2 as f32 + 0.5f32) as f64);
        let mut best = -1.0f64;
        let mut near: Option<(f64, f64, f64)> = None;
        for &p in players {
            let (dx, dy, dz) = (p.0 - cx, p.1 - cy, p.2 - cz);
            let d = dx * dx + dy * dy + dz * dz;
            if d < 3.0 * 3.0 && (best == -1.0 || d < best) {
                best = d;
                near = Some(p);
            }
        }
        if let Some(p) = near {
            let var2 = p.0 - cx;
            let var4 = p.2 - cz;
            self.rotation = mc_jvm::strict_trig::atan2(var4, var2) as f32;
            self.page_turning_speed += 0.1f32;
            if self.page_turning_speed < 0.5f32 || random.next_int_bounded(40) == 0 {
                let var6 = self.flip;
                loop {
                    let a = random.next_int_bounded(4);
                    let b = random.next_int_bounded(4);
                    self.flip += (a - b) as f32;
                    if var6 != self.flip {
                        break;
                    }
                }
            }
        } else {
            self.rotation += 0.02f32;
            self.page_turning_speed -= 0.1f32;
        }
        while self.page_rotation >= FLOAT_PI {
            self.page_rotation -= FLOAT_TWO_PI;
        }
        while self.page_rotation < -FLOAT_PI {
            self.page_rotation += FLOAT_TWO_PI;
        }
        while self.rotation >= FLOAT_PI {
            self.rotation -= FLOAT_TWO_PI;
        }
        while self.rotation < -FLOAT_PI {
            self.rotation += FLOAT_TWO_PI;
        }
        let mut var7 = self.rotation - self.page_rotation;
        while var7 >= FLOAT_PI {
            var7 -= FLOAT_TWO_PI;
        }
        while var7 < -FLOAT_PI {
            var7 += FLOAT_TWO_PI;
        }
        self.page_rotation += var7 * 0.4f32;
        if self.page_turning_speed < 0.0f32 {
            self.page_turning_speed = 0.0f32;
        }
        if self.page_turning_speed > 1.0f32 {
            self.page_turning_speed = 1.0f32;
        }
        self.ticks += 1;
        self.last_page_angle = self.page_angle;
        let mut var3 = (self.flip - self.page_angle) * 0.4f32;
        let var8 = 0.2f32;
        if var3 < -var8 {
            var3 = -var8;
        }
        if var3 > var8 {
            var3 = var8;
        }
        self.last_flip += (var3 - self.last_flip) * 0.9f32;
        self.page_angle += self.last_flip;
    }
}

/// The enchanting tables of the loaded chunks, sorted by position.
fn tables_in(chunks: &mc_core::pos_hash::ChunkMap<Chunk>) -> Vec<Pos> {
    let mut found: Vec<Pos> = Vec::new();
    for (&(cx, cz), c) in chunks.iter() {
        for (p, e) in c.block_entities.iter() {
            if matches!(e, BlockEntity::EnchantTable(_)) {
                found.push((cx * 16 + p.x, p.y, cz * 16 + p.z));
            }
        }
    }
    found.sort();
    found
}

type TablesAt = ((usize, u64, u64), Vec<Pos>);

thread_local! {
    /// RD80-1: the enchanting tables of the map (its address), the chunk-set generation and the block-entity generation they were listed at.
    static TABLES_AT: RefCell<Option<TablesAt>> = const { RefCell::new(None) };
}

/// [`tables_in`], kept while no chunk came or went and no block-entity map changed its keys (a walk over 26 000 chunks every tick otherwise).
fn tables_found(chunks: &mc_core::pos_hash::ChunkMap<Chunk>, world_gen: Option<u64>) -> Vec<Pos> {
    let Some(g) = world_gen else { return tables_in(chunks) };
    let key = (chunks as *const _ as usize, g, mc_core::chunk::block_entity_generation());
    if let Some(found) = TABLES_AT.with(|t| t.borrow().as_ref().filter(|(k, _)| *k == key).map(|(_, v)| v.clone())) {
        return found;
    }
    let found = tables_in(chunks);
    TABLES_AT.with(|t| *t.borrow_mut() = Some((key, found.clone())));
    found
}

/// `World.updateEntities`' block entity loop on the client, once per game tick: every enchanting table ticks (its state is made
/// when the block entity first exists; one that is gone is forgotten).
pub fn tick_tables(chunks: &mc_core::pos_hash::ChunkMap<Chunk>, world_gen: Option<u64>, players: &[(f64, f64, f64)]) {
    let found = tables_found(chunks, world_gen);
    TABLES.with(|cell| {
        let mut map = cell.borrow_mut();
        let present: std::collections::HashSet<Pos> = found.iter().copied().collect();
        map.retain(|k, _| present.contains(k));
        TABLE_RANDOM.with(|random| {
            for pos in found {
                map.entry(pos).or_default().tick(pos, players, random);
            }
        });
    });
}

/// A scene's `table=<ticks>:<seed>`: every table starts from rest, the shared `Random` is `new Random(seed)`, and the tables tick
/// `ticks` times with the player at `player` (the capture does the same at the end of every client tick).
pub fn pin_tables(chunks: &mc_core::pos_hash::ChunkMap<Chunk>, player: (f64, f64, f64), ticks: i32, seed: i64) {
    let found = tables_in(chunks);
    let random = mc_jvm::JavaRandom::new(seed);
    TABLES.with(|cell| {
        let mut map = cell.borrow_mut();
        map.clear();
        for _ in 0..ticks {
            for &pos in &found {
                map.entry(pos).or_default().tick(pos, &[player], &random);
            }
        }
        for &pos in &found {
            map.entry(pos).or_default();
        }
    });
}

/// `EnchantingTableRenderer.render`: the book above the table, turning to the player, opening and flipping its pages.
fn render_enchanting_table(ctx: &mut Ctx, v: &View, pos: Pos, d: (f64, f64, f64)) {
    use mc_core::math_helper::sin;
    let st = TABLES.with(|cell| cell.borrow().get(&pos).copied()).unwrap_or_default();
    let ticks = st.ticks;
    let (page_angle, last_page_angle, page_turning, last_page_turning, page_rotation, last_page_rotation) =
        (st.page_angle, st.last_page_angle, st.page_turning_speed, st.last_page_turning_speed, st.page_rotation, st.last_page_rotation);
    unsafe {
        gl::PushMatrix();
        gl::Translatef(d.0 as f32 + 0.5, d.1 as f32 + 0.75, d.2 as f32 + 0.5);
    }
    let var9 = ticks as f32 + v.partial;
    unsafe { gl::Translatef(0.0, 0.1 + sin(var9 * 0.1) * 0.01, 0.0) };
    let mut var10 = page_rotation - last_page_rotation;
    while var10 >= PI {
        var10 -= (std::f64::consts::PI * 2.0) as f32;
    }
    while var10 < -PI {
        var10 += (std::f64::consts::PI * 2.0) as f32;
    }
    let var11 = last_page_rotation + var10 * v.partial;
    unsafe {
        gl::Rotatef(-var11 * 180.0 / PI, 0.0, 1.0, 0.0);
        gl::Rotatef(80.0, 0.0, 0.0, 1.0);
    }
    ctx.bind("textures/entity/enchanting_table_book.png");
    let fast_floor = |x: f32| ((x as f64 + 1024.0) as i32 - 1024) as f32;
    let var12 = last_page_angle + (page_angle - last_page_angle) * v.partial + 0.25;
    let var13 = last_page_angle + (page_angle - last_page_angle) * v.partial + 0.75;
    let mut var15 = (var12 - fast_floor(var12)) * 1.6 - 0.3;
    let mut var16 = (var13 - fast_floor(var13)) * 1.6 - 0.3;
    if var15 < 0.0 {
        var15 = 0.0;
    }
    if var16 < 0.0 {
        var16 = 0.0;
    }
    if var15 > 1.0 {
        var15 = 1.0;
    }
    if var16 > 1.0 {
        var16 = 1.0;
    }
    let var14 = last_page_turning + (page_turning - last_page_turning) * v.partial;
    unsafe { gl::Enable(gl::CULL_FACE) };
    BookModel::render_kept(var9, var15, var16, var14, 0.0625);
    unsafe { gl::PopMatrix() };
}

// ---------------------------------------------------------------------------------------------------------------
// The mob spawner's spinning mob, the beacon's beam, the end portal's layers

/// The display mob of one mob spawner (`MobSpawner.displayEntity`) with the `display_serial` of the spawner it was made for (a
/// `readNbt` drops the entity: the next draw makes it again).
struct SpawnerDisplay {
    serial: u32,
    entity: Option<mc_core::entity::Entity>,
}

/// A block position.
type Pos = (i32, i32, i32);

thread_local! {
    static SPAWNERS: RefCell<HashMap<Pos, SpawnerDisplay>> = RefCell::new(HashMap::new());
    /// RD80-MOVE: what the last call of `spawners_to_display_cached` that listed nothing was made from.
    static SPAWNERS_CLEAN: std::cell::Cell<Option<(u64, u64, u64, usize)>> = const { std::cell::Cell::new(None) };
    /// `BeaconBlockEntity.lastBeamRenderTime` and `beamAngle` (`getBeamAngle` is called by every frame's render).
    static BEACONS: RefCell<HashMap<Pos, (i64, f32)>> = RefCell::new(HashMap::new());
    /// The tinted segments of each beacon's beam, with the world time they were read at (`beam_segments`).
    static BEAM_SEGMENTS: RefCell<HashMap<Pos, (i64, BeamInfo)>> = RefCell::new(HashMap::new());
}

/// `MobSpawner.getDisplayEntity()`: `Entities.createSilently(getType(), null)` then `prepareEntityForSpawning` (no world: nothing is
/// added or initialised; the next entry's properties are merged into the entity's NBT and read back). The mob's constructor draws are
/// given back: the client's copy is not the world's. None: a type this port makes no entity of (reported once).
fn make_display_entity(w: &mut mc_core::world::World, s: &mut mc_core::block_entity::MobSpawner) -> Option<mc_core::entity::Entity> {
    use mc_core::entity::{Entity, MobKind};
    let name = s.get_type();
    let name = name.as_str();
    let saved = (w.entity_randoms, w.next_network_id, w.next_entity_id, w.math_random.clone());
    let kind = match name {
        "Pig" => MobKind::Pig,
        "Cow" => MobKind::Cow,
        "MushroomCow" => MobKind::MushroomCow,
        "Wolf" => MobKind::Wolf,
        "EntityHorse" => MobKind::Horse,
        "Sheep" => MobKind::Sheep,
        "Chicken" => MobKind::Chicken,
        "Squid" => MobKind::Squid,
        "Zombie" => MobKind::Zombie,
        "PigZombie" => MobKind::ZombiePigman,
        "Skeleton" => MobKind::Skeleton,
        "Creeper" => MobKind::Creeper,
        "Spider" => MobKind::Spider,
        "CaveSpider" => MobKind::CaveSpider,
        "Silverfish" => MobKind::Silverfish,
        "Witch" => MobKind::Witch,
        "Ozelot" => MobKind::Ocelot,
        "Ghast" => MobKind::Ghast,
        "Blaze" => MobKind::Blaze,
        "Villager" => MobKind::Villager,
        "VillagerGolem" => MobKind::IronGolem,
        "SnowMan" => MobKind::SnowGolem,
        "Slime" | "Enderman" | "LavaSlime" | "Bat" => MobKind::Pig,
        _ => {
            thread_local! {
                static REPORTED: RefCell<std::collections::HashSet<String>> = RefCell::new(std::collections::HashSet::new());
            }
            if REPORTED.with(|r| r.borrow_mut().insert(name.to_string())) {
                eprintln!("[client] the spawner display of {name} is not ported (nothing is drawn)");
            }
            return None;
        }
    };
    let mut e = match name {
        "Slime" => Entity::PathMob(Box::new(w.new_slime(0.0, 0.0, 0.0))),
        "Enderman" => Entity::PathMob(Box::new(w.new_enderman(0.0, 0.0, 0.0))),
        "Bat" => Entity::Bat(w.new_bat(0.0, 0.0, 0.0)),
        "LavaSlime" => {
            let mut m = w.new_animal(MobKind::MagmaCube, 0.0, 0.0, 0.0);
            m.slime.size = 1;
            Entity::PathMob(Box::new(m))
        }
        _ => Entity::PathMob(Box::new(w.new_animal(kind, 0.0, 0.0, 0.0))),
    };
    // prepareEntityForSpawning with a next entry: `entity.writeNbtIfNotMount(nbt)`, its properties put over it, `entity.readNbt(nbt)`
    if let Some(props) = s.next_entry.as_ref().and_then(|n| n.properties.as_ref()) {
        if props.contains("Riding") {
            eprintln!("[client] the spawner display of {name} with a mount is not ported (drawn without it)");
        }
        if let Some(mut nbt) = mc_core::entity_nbt::write_entity(&e) {
            for (k, v) in props.iter() {
                nbt.put(k.clone(), v.clone());
            }
            if let Some(read) = w.read_entity(&nbt) {
                e = read;
            }
        }
    }
    (w.entity_randoms, w.next_network_id, w.next_entity_id, w.math_random) = saved;
    Some(e)
}

/// The spawners among the loaded chunks' block entities that have no display entity yet (or one made before their last `readNbt`),
/// and forgets those whose block entity is gone: what [`make_spawner_displays`] is to make before the frame's block entities are drawn
/// (the original makes the entity at its first draw).
pub fn spawners_to_display(chunks: &mc_core::pos_hash::ChunkMap<Chunk>, world_gen: Option<u64>) -> Vec<(Pos, mc_core::block_entity::MobSpawner)> {
    if cache_enabled() {
        return spawners_to_display_cached(chunks, world_gen);
    }
    let found = scan_spawners(chunks);
    SPAWNERS.with(|cell| {
        let mut map = cell.borrow_mut();
        let present: std::collections::HashSet<Pos> = found.iter().map(|f| f.0).collect();
        map.retain(|k, _| present.contains(k));
        found.into_iter().filter(|(pos, s)| map.get(pos).is_none_or(|d| d.serial != s.display_serial)).map(|(pos, s)| (pos, s.clone())).collect()
    })
}

/// PERF-3: [`spawners_to_display`] from the kept spawner list (the scan of every chunk runs only when the block-entity key sets changed);
/// the displays are still compared with each spawner's `display_serial` every call.
fn spawners_to_display_cached(chunks: &mc_core::pos_hash::ChunkMap<Chunk>, world_gen: Option<u64>) -> Vec<(Pos, mc_core::block_entity::MobSpawner)> {
    // RD80-MOVE: a call that listed nothing is remembered with what it was made from (the chunk set, the block entities' key sets, the spawner tags read, the map): the same
    // numbers again list nothing again (the displays are only made from a non-empty list, and a spawner's serial moves only with a tag read). Not in the check mode.
    let clean_at = world_gen.map(|g| (g, mc_core::chunk::block_entity_generation(), mc_core::chunk::spawner_read_generation(), chunks as *const _ as usize));
    if clean_at.is_some() && SPAWNERS_CLEAN.with(|c| c.get()) == clean_at && !list_check() && !crate::cp3_switch::off("spawnclean") {
        crate::cp3_switch::hit();
        return Vec::new();
    }
    let mut drawn = Drawn::take();
    drawn.world_gen = world_gen;
    crate::frame_log::span("bs_refresh", || drawn.refresh(chunks));
    crate::frame_log::count("#spawners", drawn.spawners.len() as u64);
    let spawner_at = |&(x, y, z): &Pos| match chunks.get(&(x >> 4, z >> 4))?.block_entities.get(&mc_core::chunk::BlockPos { x: x & 15, y, z: z & 15 })? {
        BlockEntity::MobSpawner(s) => Some(s),
        _ => None,
    };
    let out = crate::frame_log::span("bs_out", || SPAWNERS.with(|cell| {
        let mut map = cell.borrow_mut();
        if drawn.spawner_sig != drawn.sig {
            let present: std::collections::HashSet<Pos> = drawn.spawners.iter().copied().collect();
            map.retain(|k, _| present.contains(k));
            drawn.spawner_sig = drawn.sig;
        }
        let out: Vec<_> = drawn.spawners.iter().filter_map(|pos| Some((*pos, spawner_at(pos)?))).filter(|(pos, s)| map.get(pos).is_none_or(|d| d.serial != s.display_serial)).map(|(pos, s)| (pos, s.clone())).collect();
        if list_check() {
            let fresh: Vec<Pos> = scan_spawners(chunks).iter().filter(|(pos, s)| map.get(pos).is_none_or(|d| d.serial != s.display_serial)).map(|f| f.0).collect();
            assert_eq!(out.iter().map(|o| o.0).collect::<Vec<_>>(), fresh, "PERF-3: the cached spawner displays differ from a fresh scan");
        }
        out
    }));
    crate::frame_log::count("#spawn_made", out.len() as u64);
    SPAWNERS_CLEAN.with(|c| c.set(clean_at.filter(|_| out.is_empty())));
    drawn.give_back();
    out
}

/// The spawners among the loaded chunks' block entities, sorted by position.
fn scan_spawners(chunks: &mc_core::pos_hash::ChunkMap<Chunk>) -> Vec<(Pos, &mc_core::block_entity::MobSpawner)> {
    let mut found: Vec<(Pos, &mc_core::block_entity::MobSpawner)> = Vec::new();
    for (&(cx, cz), c) in chunks.iter() {
        for (p, e) in c.block_entities.iter() {
            if let BlockEntity::MobSpawner(s) = e {
                found.push(((cx * 16 + p.x, p.y, cz * 16 + p.z), s));
            }
        }
    }
    found.sort_by_key(|f| f.0);
    found
}

/// `getDisplayEntity()` for the spawners [`spawners_to_display`] listed, in `w` (the client's world; a scene without one makes a scratch
/// world: the constructors' draws are given back anyway).
pub fn make_spawner_displays(w: Option<&mut mc_core::world::World>, spawners: Vec<(Pos, mc_core::block_entity::MobSpawner)>) {
    let mut scratch;
    let w = match w {
        Some(w) => w,
        None => {
            scratch = mc_core::world::World::new(true);
            &mut scratch
        }
    };
    for (pos, mut s) in spawners {
        let entity = make_display_entity(w, &mut s);
        SPAWNERS.with(|cell| cell.borrow_mut().insert(pos, SpawnerDisplay { serial: s.display_serial, entity }));
    }
}

/// `MobSpawnerRenderer.render`: the display entity above the block, turning and tilted, at 0.4375 scale.
fn render_spawner(ctx: &mut Ctx, v: &View, spawner: &mc_core::block_entity::MobSpawner, pos: (i32, i32, i32), d: (f64, f64, f64)) {
    SPAWNERS.with(|cell| {
        let mut map = cell.borrow_mut();
        let Some(st) = map.get_mut(&pos) else { return };
        let Some(entity) = st.entity.as_mut() else { return };
        unsafe {
            gl::PushMatrix();
            gl::Translatef(d.0 as f32 + 0.5, d.1 as f32, d.2 as f32 + 0.5);
        }
        // renderDisplayEntity
        let var9 = 0.4375f32;
        unsafe {
            gl::Translatef(0.0, 0.4, 0.0);
            gl::Rotatef((spawner.last_rotation + (spawner.rotation - spawner.last_rotation) * v.partial as f64) as f32 * 10.0, 0.0, 1.0, 0.0);
            gl::Rotatef(-30.0, 1.0, 0.0, 0.0);
            gl::Translatef(0.0, -0.4, 0.0);
            gl::Scalef(var9, var9, var9);
        }
        match entity {
            mc_core::entity::Entity::PathMob(m) => mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, d.0, d.1, d.2, 0.0, 0.0),
            mc_core::entity::Entity::Bat(m) => mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, d.0, d.1, d.2, 0.0, 0.0),
            _ => {}
        }
        let light = |_: &mc_core::entity::EntityBase| 0;
        let block = |_: i32, _: i32, _: i32| (0, 0);
        let brightness = |_: &mc_core::entity::EntityBase| 1.0f32;
        let crystal = |_: u64| None;
        let shadow_block = |_: i32, _: i32, _: i32| 0;
        let shadow_brightness = |_: i32, _: i32, _: i32| 0.0f32;
        let vehicle = |_: u64| None;
        let map = |_: i32| None;
        let falling = |_: i32, _: i32, _: i32, _: i32, _: i32| {};
        let ev = crate::entity_render::View {
            cam: v.cam,
            partial: v.partial,
            yaw: v.yaw,
            pitch: v.pitch,
            // (the display mob has no world under it: no shadow blocks, no atlas for fire)
            fancy: v.fancy,
            light: &light,
            light_at: &|_, _, _| 0,
            shadow_block: &shadow_block,
            raw_brightness: &shadow_block,
            shadow_brightness: &shadow_brightness,
            block: &block,
            brightness: &brightness,
            crystal: &crystal,
            holder: &|_| None,
            atlas: None,
            atlas_id: 0,
            display_gui: false,
            camera: v.cam,
            target: None,
            vehicle: &vehicle,
            map: &map,
            falling: &falling,
            perspective: 0,
            thrower: &|_| None,
            hooked: &|_| None,
        };
        crate::entity_render::render_entity_with(ctx, entity, &ev, Some((0.0, 0.0, 0.0)));
        unsafe { gl::PopMatrix() };
    });
}

/// `BeaconBlockEntity.getBeamAngle()`: 0 for an inactive beacon; else it grows by 0.025 per call (per rendered frame) up to 1,
/// and shrinks by `1/40` per tick the beam was not rendered for.
fn beam_angle(pos: (i32, i32, i32), active: bool, time: i64) -> f32 {
    if !active {
        return 0.0;
    }
    BEACONS.with(|cell| {
        let mut map = cell.borrow_mut();
        // (SESSION-AUDIT 1115: a beacon not drawn for 40 ticks has shrunk to 0 anyway, which is what a new entry starts at: the old ones go)
        if map.len() > 32 {
            map.retain(|_, st| time.wrapping_sub(st.0).abs() <= 40);
        }
        let st = map.entry(pos).or_insert((0, 0.0));
        let var1 = (time - st.0) as i32;
        st.0 = time;
        if var1 > 1 {
            st.1 -= var1 as f32 / 40.0;
            if st.1 < 0.0 {
                st.1 = 0.0;
            }
        }
        st.1 += 0.025;
        if st.1 > 1.0 {
            st.1 = 1.0;
        }
        st.1
    })
}

/// What a beacon's beam is made of: its coloured segments (`beam_tint::segments` from the blocks the client has above it; read again each
/// tick) and, for a beacon in the Deep, how far up the bedrock ceiling is (`deep_beacon`, DEEP-BEACON-2: the beam ends there).
struct BeamInfo {
    segs: Vec<crate::beam_tint::Segment>,
    /// Blocks from the beacon block's base up to the bottom of the bedrock ceiling.
    ceiling: Option<i32>,
}

fn beam_info(v: &View, pos: Pos) -> BeamInfo {
    BEAM_SEGMENTS.with(|cell| {
        let mut map = cell.borrow_mut();
        // (SESSION-AUDIT 1115: the segments are read again whenever the tick changed: only this tick's entries are of use)
        if map.len() > 32 {
            map.retain(|_, (t, _)| *t == v.time);
        }
        if let Some((time, info)) = map.get(&pos) {
            if *time == v.time {
                return BeamInfo { segs: info.segs.clone(), ceiling: info.ceiling };
            }
        }
        let view = ChunkMapView::new(v.chunks, v.has_sky);
        let ceiling = match mc_core::deep_beacon::deep_sky(pos.1, |y| view.get_block(pos.0, y, pos.2)) {
            mc_core::deep_beacon::DeepSky::Open { ceiling } => Some(ceiling - pos.1),
            _ => None,
        };
        let segs = if crate::backport::beacon_tint() {
            let top = view.y_span(pos.0, pos.2).1 + 1;
            let top = ceiling.map_or(top, |c| top.min(pos.1 + c));
            crate::beam_tint::segments(pos.1, top, true, &|y| (view.get_block(pos.0, y, pos.2), view.get_metadata(pos.0, y, pos.2)))
        } else {
            vec![crate::beam_tint::Segment { from: 0, rgb: crate::beam_tint::WHITE }]
        };
        map.insert(pos, (v.time, BeamInfo { segs: segs.clone(), ceiling }));
        BeamInfo { segs, ceiling }
    })
}

/// The beam's length above the beacon block's base, in blocks: vanilla's 256 times the growth `var9` (`bp_beacon_tall_beam`: 1024, the same
/// growth), cut at the bedrock ceiling in the Deep. The V of its ends runs `k` repeats a block (2.5 for the inner beam), so the top of a tall
/// beam is at V of about -1 + 2560: a double, well inside what the texture coordinate takes (the stripes of an `f32` at 5e7 are a different case).
fn beam_height(var9: f32, tall: bool, ceiling: Option<i32>) -> f64 {
    let reach = if tall { 1024.0f32 } else { 256.0f32 };
    ((reach * var9) as f64).min(ceiling.map_or(f64::MAX, f64::from))
}

/// `BeaconRenderer.render`: the opaque inner beam turning with the time, then the translucent outer one. Each stretch of beam between
/// stained glass has its own colour (`bp_beacon_tint`; one white stretch is vanilla's single beam, drawn with the same vertices), and the
/// texture runs on across them. The time is `beam_tint::phase`'s (vanilla's `f32` arithmetic, `f64` in an old world).
fn render_beacon(ctx: &mut Ctx, v: &View, pos: (i32, i32, i32), active: bool, d: (f64, f64, f64)) {
    use mc_jvm::strict_trig::{cos, sin};
    let var9 = beam_angle(pos, active, v.time);
    if var9 <= 0.0 {
        return;
    }
    let BeamInfo { segs, ceiling } = beam_info(v, pos);
    let (dx, dy, dz) = d;
    ctx.bind("textures/entity/beacon_beam.png");
    unsafe {
        gl::TexParameterf(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::REPEAT as f32);
        gl::TexParameterf(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::REPEAT as f32);
        gl::Disable(gl::LIGHTING);
        gl::Disable(gl::CULL_FACE);
        gl::Disable(gl::BLEND);
        gl::DepthMask(gl::TRUE);
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE);
    }
    let (var14, var40) = crate::beam_tint::phase(v.time, v.partial);
    let var16 = 0.2f64; // (`var13 * 0.2`, var13 = 1)
    let pi = std::f64::consts::PI;
    let var18 = 0.5 + cos(var14 + (pi * 3.0 / 4.0)) * var16;
    let var20 = 0.5 + sin(var14 + (pi * 3.0 / 4.0)) * var16;
    let var22 = 0.5 + cos(var14 + (pi / 4.0)) * var16;
    let var24 = 0.5 + sin(var14 + (pi / 4.0)) * var16;
    let var26 = 0.5 + cos(var14 + (pi * 5.0 / 4.0)) * var16;
    let var28 = 0.5 + sin(var14 + (pi * 5.0 / 4.0)) * var16;
    let var30 = 0.5 + cos(var14 + (pi * 7.0 / 4.0)) * var16;
    let var32 = 0.5 + sin(var14 + (pi * 7.0 / 4.0)) * var16;
    // the beam's height, and for a stretch from `y0` to `y1` the V of its ends: the texture runs `k` repeats a block up from `var40`
    // (the inner beam 0.5 / 0.2, the outer one 1), over the stretches' joins as over one beam
    // (the Deep's beam ends at the bedrock ceiling)
    let height = beam_height(var9, crate::backport::beacon_tall_beam(), ceiling);
    let (var36, var38) = (0.0f64, 1.0f64);
    let ends = |i: usize| {
        let y0 = segs[i].from as f64;
        let y1 = segs.get(i + 1).map_or(height, |n| (n.from as f64).min(height));
        (y0, y1)
    };
    let quad = |pts: [(f64, f64, f64, f64, f64); 4]| {
        for (x, y, z, u, w) in pts {
            unsafe {
                gl::TexCoord2d(u, w);
                gl::Vertex3d(x, y, z);
            }
        }
    };
    for (i, seg) in segs.iter().enumerate() {
        let (y0, y1) = ends(i);
        if y0 >= height || y1 <= y0 {
            continue;
        }
        let k = 0.5 / var16;
        let (var42, vb) = (y1 * k + var40, y0 * k + var40);
        let (b, t) = (dy + y0, dy + y1);
        unsafe {
            gl::Begin(gl::QUADS);
            gl::Color4ub(seg.rgb[0], seg.rgb[1], seg.rgb[2], 32);
        }
        quad([(dx + var18, t, dz + var20, var38, var42), (dx + var18, b, dz + var20, var38, vb), (dx + var22, b, dz + var24, var36, vb), (dx + var22, t, dz + var24, var36, var42)]);
        quad([(dx + var30, t, dz + var32, var38, var42), (dx + var30, b, dz + var32, var38, vb), (dx + var26, b, dz + var28, var36, vb), (dx + var26, t, dz + var28, var36, var42)]);
        quad([(dx + var22, t, dz + var24, var38, var42), (dx + var22, b, dz + var24, var38, vb), (dx + var30, b, dz + var32, var36, vb), (dx + var30, t, dz + var32, var36, var42)]);
        quad([(dx + var26, t, dz + var28, var38, var42), (dx + var26, b, dz + var28, var38, vb), (dx + var18, b, dz + var20, var36, vb), (dx + var18, t, dz + var20, var36, var42)]);
        unsafe { gl::End() };
    }
    unsafe {
        gl::Enable(gl::BLEND);
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        gl::DepthMask(gl::FALSE);
    }
    let (var44, var15, var17, var19, var21, var23, var25, var27) = (0.2f64, 0.2f64, 0.8f64, 0.2f64, 0.2f64, 0.8f64, 0.8f64, 0.8f64);
    let (var31, var33) = (0.0f64, 1.0f64);
    for (i, seg) in segs.iter().enumerate() {
        let (y0, y1) = ends(i);
        if y0 >= height || y1 <= y0 {
            continue;
        }
        let (var37, vb) = (y1 + var40, y0 + var40);
        let (b, t) = (dy + y0, dy + y1);
        unsafe {
            gl::Begin(gl::QUADS);
            gl::Color4ub(seg.rgb[0], seg.rgb[1], seg.rgb[2], 32);
        }
        quad([(dx + var44, t, dz + var15, var33, var37), (dx + var44, b, dz + var15, var33, vb), (dx + var17, b, dz + var19, var31, vb), (dx + var17, t, dz + var19, var31, var37)]);
        quad([(dx + var25, t, dz + var27, var33, var37), (dx + var25, b, dz + var27, var33, vb), (dx + var21, b, dz + var23, var31, vb), (dx + var21, t, dz + var23, var31, var37)]);
        quad([(dx + var17, t, dz + var19, var33, var37), (dx + var17, b, dz + var19, var33, vb), (dx + var25, b, dz + var27, var31, vb), (dx + var25, t, dz + var27, var31, var37)]);
        quad([(dx + var21, t, dz + var23, var33, var37), (dx + var21, b, dz + var23, var33, vb), (dx + var44, b, dz + var15, var31, vb), (dx + var44, t, dz + var15, var31, var37)]);
        unsafe { gl::End() };
    }
    unsafe {
        gl::Enable(gl::LIGHTING);
        gl::Enable(gl::TEXTURE_2D);
        gl::DepthMask(gl::TRUE);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
    }
}

/// `Minecraft.getTime()` in milliseconds (the portal's texture scrolls with the wall clock).
fn wall_clock_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// `EndPortalRenderer.render`: sixteen layers of the portal texture projected from the camera by texture generation, the first
/// the end sky, the second additive, each a different scale, turn and colour (`Random(31100)`).
fn render_end_portal(ctx: &mut Ctx, v: &View, d: (f64, f64, f64)) {
    let (var9, var10, var11) = (v.cam.0 as f32, v.cam.1 as f32, v.cam.2 as f32);
    let (cam_x, cam_y, cam_z) = v.unproject;
    let (dx, dy, dz) = d;
    unsafe { gl::Disable(gl::LIGHTING) };
    let random = mc_jvm::JavaRandom::new(31100);
    let var12 = 0.75f32;
    for var13 in 0..16i32 {
        unsafe { gl::PushMatrix() };
        let mut var14 = (16 - var13) as f32;
        let mut var15 = 0.0625f32;
        let mut var16 = 1.0f32 / (var14 + 1.0);
        if var13 == 0 {
            ctx.bind("textures/environment/end_sky.png");
            var16 = 0.1;
            var14 = 65.0;
            var15 = 0.125;
            unsafe {
                gl::Enable(gl::BLEND);
                gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            }
        }
        if var13 == 1 {
            ctx.bind("textures/entity/end_portal.png");
            unsafe {
                gl::Enable(gl::BLEND);
                gl::BlendFunc(gl::ONE, gl::ONE);
            }
            var15 = 0.5;
        }
        let var17 = (-(dy + var12 as f64)) as f32;
        let mut var18 = var17 + cam_y;
        let var19 = var17 + var14 + cam_y;
        let mut var20 = var18 / var19;
        var20 += (dy + var12 as f64) as f32;
        unsafe {
            gl::Translatef(var9, var20, var11);
            gl::TexGeni(gl::S, gl::TEXTURE_GEN_MODE, gl::OBJECT_LINEAR as i32);
            gl::TexGeni(gl::T, gl::TEXTURE_GEN_MODE, gl::OBJECT_LINEAR as i32);
            gl::TexGeni(gl::R, gl::TEXTURE_GEN_MODE, gl::OBJECT_LINEAR as i32);
            gl::TexGeni(gl::Q, gl::TEXTURE_GEN_MODE, gl::EYE_LINEAR as i32);
            gl::TexGenfv(gl::S, gl::OBJECT_PLANE, [1.0f32, 0.0, 0.0, 0.0].as_ptr());
            gl::TexGenfv(gl::T, gl::OBJECT_PLANE, [0.0f32, 0.0, 1.0, 0.0].as_ptr());
            gl::TexGenfv(gl::R, gl::OBJECT_PLANE, [0.0f32, 0.0, 0.0, 1.0].as_ptr());
            gl::TexGenfv(gl::Q, gl::EYE_PLANE, [0.0f32, 1.0, 0.0, 0.0].as_ptr());
            gl::Enable(gl::TEXTURE_GEN_S);
            gl::Enable(gl::TEXTURE_GEN_T);
            gl::Enable(gl::TEXTURE_GEN_R);
            gl::Enable(gl::TEXTURE_GEN_Q);
            gl::PopMatrix();
            gl::MatrixMode(gl::TEXTURE);
            gl::PushMatrix();
            gl::LoadIdentity();
            gl::Translatef(0.0, (wall_clock_ms() % 700000) as f32 / 700000.0, 0.0);
            gl::Scalef(var15, var15, var15);
            gl::Translatef(0.5, 0.5, 0.0);
            gl::Rotatef((var13 * var13 * 4321 + var13 * 9) as f32 * 2.0, 0.0, 0.0, 1.0);
            gl::Translatef(-0.5, -0.5, 0.0);
            gl::Translatef(-var9, -var11, -var10);
        }
        var18 = var17 + cam_y;
        unsafe { gl::Translatef(cam_x * var14 / var18, cam_z * var14 / var18, -var10) };
        let mut var26 = random.next_float() * 0.5 + 0.1;
        let mut var21 = random.next_float() * 0.5 + 0.4;
        let mut var22 = random.next_float() * 0.5 + 0.5;
        if var13 == 0 {
            var22 = 1.0;
            var21 = 1.0;
            var26 = 1.0;
        }
        unsafe {
            gl::Begin(gl::QUADS);
            gl::Color4f(var26 * var16, var21 * var16, var22 * var16, 1.0);
            gl::Vertex3d(dx, dy + var12 as f64, dz);
            gl::Vertex3d(dx, dy + var12 as f64, dz + 1.0);
            gl::Vertex3d(dx + 1.0, dy + var12 as f64, dz + 1.0);
            gl::Vertex3d(dx + 1.0, dy + var12 as f64, dz);
            gl::End();
            gl::PopMatrix();
            gl::MatrixMode(gl::MODELVIEW);
        }
    }
    unsafe {
        gl::Disable(gl::BLEND);
        gl::Disable(gl::TEXTURE_GEN_S);
        gl::Disable(gl::TEXTURE_GEN_T);
        gl::Disable(gl::TEXTURE_GEN_R);
        gl::Disable(gl::TEXTURE_GEN_Q);
        gl::Enable(gl::LIGHTING);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
    }
}

#[cfg(test)]
mod skull_tests {
    use super::skull_texture;

    #[test]
    fn the_skull_type_picks_the_texture_and_the_model() {
        // SkullRenderer.render: 0 (and any unknown type) skeleton, 1 wither skeleton, 2 zombie (the 64 x 64 model), 3 steve / owner, 4 creeper
        let skeleton = ("textures/entity/skeleton/skeleton.png", false);
        assert_eq!(skull_texture(0, ""), skeleton);
        assert_eq!(skull_texture(1, ""), ("textures/entity/skeleton/wither_skeleton.png", false));
        assert_eq!(skull_texture(2, ""), ("textures/entity/zombie/zombie.png", true));
        assert_eq!(skull_texture(3, ""), ("textures/entity/steve.png", false));
        assert_eq!(skull_texture(3, "Notch"), ("textures/entity/steve.png", false));
        assert_eq!(skull_texture(4, ""), ("textures/entity/creeper/creeper.png", false));
        for t in [5, 6, 127, -1, i32::MIN] {
            assert_eq!(skull_texture(t, ""), skeleton, "type {t}");
        }
    }
}

/// PERF-3: the cached block-entity list and spawner list against a fresh scan, through random chunk loads / unloads, block-entity
/// changes and block changes under a block entity.
#[cfg(test)]
mod beam_height_tests {
    use super::*;

    /// `bp_beacon_tall_beam` on: the full beam is 1024 blocks above the beacon, off: vanilla's 256; the growth scales both.
    #[test]
    fn the_tall_beam_reaches_1024_and_the_vanilla_one_256() {
        assert_eq!(beam_height(1.0, true, None), 1024.0);
        assert_eq!(beam_height(1.0, false, None), 256.0);
        assert_eq!(beam_height(0.5, true, None), 512.0);
        assert_eq!(beam_height(0.5, false, None), 128.0);
    }

    /// The Deep's bedrock ceiling still ends the beam, tall or not, and a ceiling above the reach does not lengthen it.
    #[test]
    fn the_deep_ceiling_wins_over_both_heights() {
        assert_eq!(beam_height(1.0, true, Some(40)), 40.0);
        assert_eq!(beam_height(1.0, false, Some(40)), 40.0);
        assert_eq!(beam_height(1.0, false, Some(300)), 256.0);
        assert_eq!(beam_height(1.0, true, Some(3000)), 1024.0);
    }

    /// The V of the top of the tall beam stays small: the inner beam's ends run 2.5 repeats a block, so the top is at V of about 2560, where an
    /// `f32` still has a step of 2.4e-4 repeats (a fraction of a texel) and the picture is the vanilla one's.
    #[test]
    fn the_tall_beams_top_keeps_its_texture_coordinate_small() {
        let k = 0.5 / 0.2;
        let var40 = -0.37f64;
        let top = beam_height(1.0, true, None);
        let v_inner = top * k + var40;
        let v_outer = top + var40;
        for v in [v_inner, v_outer] {
            assert!(v.abs() < 4096.0, "V {v}");
            assert!((v as f32 as f64 - v).abs() < 1.0 / 1024.0, "V {v} rounds to {}", v as f32);
        }
    }
}

#[cfg(test)]
mod list_cache_tests {
    use super::*;
    use mc_core::chunk::BlockPos;
    use mc_core::pos_hash::ChunkMap;

    fn fresh(chunks: &ChunkMap<Chunk>) -> Vec<(i32, i32, i32)> {
        let mut d = Drawn::default();
        d.fill_scan(chunks, true);
        d.out
    }

    /// `Chunk.setBlock` without the lighting: the section is made when missing.
    fn put(c: &mut Chunk, x: i32, y: i32, z: i32, id: i32) {
        c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(mc_core::chunk::Section::new((y >> 4) << 4, true))).set_block(x, y & 15, z, id);
    }

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self, n: u32) -> i32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) as u32 % n) as i32
        }
    }

    const IDS: [i32; 7] = [54, 130, 63, 52, 116, 138, 144];

    #[test]
    fn the_cached_list_equals_a_fresh_scan_through_random_changes() {
        let mut rng = Lcg(0x5EED);
        let mut chunks: ChunkMap<Chunk> = Default::default();
        let mut cached = Drawn::default();
        let mut hits = 0;
        for step in 0..3000 {
            let (cx, cz) = (rng.next(5) - 2, rng.next(5) - 2);
            match rng.next(7) {
                0 => {
                    chunks.entry((cx, cz)).or_insert_with(|| Chunk::empty(cx, cz));
                }
                1 => {
                    chunks.remove(&(cx, cz));
                }
                2 | 3 => {
                    if let Some(c) = chunks.get_mut(&(cx, cz)) {
                        let id = IDS[rng.next(IDS.len() as u32) as usize];
                        let (lx, y, lz) = (rng.next(16), 60 + rng.next(4), rng.next(16));
                        put(c, lx, y, lz, id);
                        let be = BlockEntity::create(id).unwrap_or(BlockEntity::EndPortal);
                        c.add_block_entity(be, cx * 16 + lx, y, cz * 16 + lz).unwrap();
                    }
                }
                4 => {
                    if let Some(c) = chunks.get_mut(&(cx, cz)) {
                        let keys = c.block_entities.key_list();
                        if !keys.is_empty() {
                            let k = keys[rng.next(keys.len() as u32) as usize];
                            c.block_entities.remove(&k);
                        }
                    }
                }
                5 => {
                    // a block changed under its block entity (the entity stays; the list drops it from the drawn ones)
                    if let Some(c) = chunks.get_mut(&(cx, cz)) {
                        let keys = c.block_entities.key_list();
                        if !keys.is_empty() {
                            let k = keys[rng.next(keys.len() as u32) as usize];
                            put(c, k.x, k.y, k.z, if rng.next(2) == 0 { 0 } else { 54 });
                        }
                    }
                }
                _ => {
                    if rng.next(8) == 0 {
                        if let Some(c) = chunks.get_mut(&(cx, cz)) {
                            c.block_entities.clear();
                        }
                    }
                }
            }
            let before = cached.sig;
            cached.refresh(&chunks);
            hits += (before == cached.sig) as usize;
            let view = ChunkMapView::new(&chunks, true);
            cached.out.clear();
            cached.out.extend(cached.cands.iter().copied().filter(|&(x, y, z)| mc_core::block::by_id(view.get_block(x, y, z)).is_some_and(|b| b.has_block_entity)));
            assert_eq!(cached.out, fresh(&chunks), "step {step}");
            let spawners: Vec<Pos> = scan_spawners(&chunks).iter().map(|f| f.0).collect();
            assert_eq!(cached.spawners, spawners, "step {step}");
        }
        assert!(hits > 500, "a lot of steps change nothing the list sees: {hits}");
    }

    /// The block entities of `out` that are within their view distance of `cam`, which is what `render_all` draws.
    fn in_range(chunks: &ChunkMap<Chunk>, out: &[(i32, i32, i32)], cam: (f64, f64, f64), factor: f64) -> Vec<(i32, i32, i32)> {
        out.iter()
            .copied()
            .filter(|&(x, y, z)| {
                let e = chunks.get(&(x >> 4, z >> 4)).and_then(|c| c.block_entities.get(&BlockPos { x: x & 15, y, z: z & 15 }));
                let d = (x as f64 + 0.5 - cam.0, y as f64 + 0.5 - cam.1, z as f64 + 0.5 - cam.2);
                e.is_some_and(|e| crate::entity_cull::block_entity_in_range(e, d.0 * d.0 + d.1 * d.1 + d.2 * d.2, factor))
            })
            .collect()
    }

    /// C3: the nearby list (the index's columns in range) holds every block entity the loop would draw, in the loop's order, through random
    /// chunk loads / unloads and block-entity and block changes (the index follows the stamps like the cached list), with beacons far away.
    #[test]
    fn the_nearby_list_keeps_every_block_entity_in_range_through_random_changes() {
        let mut rng = Lcg(0xC3C3);
        let mut chunks: ChunkMap<Chunk> = Default::default();
        let mut near = Drawn::default();
        let ids = [54, 130, 63, 144, 138, 116];
        let mut dropped = 0;
        for step in 0..1500 {
            let (cx, cz) = (rng.next(21) - 10, rng.next(21) - 10);
            match rng.next(6) {
                0 => {
                    chunks.entry((cx, cz)).or_insert_with(|| Chunk::empty(cx, cz));
                }
                1 => {
                    chunks.remove(&(cx, cz));
                }
                2 | 3 => {
                    if let Some(c) = chunks.get_mut(&(cx, cz)) {
                        let id = ids[rng.next(ids.len() as u32) as usize];
                        let (lx, y, lz) = (rng.next(16), 60 + rng.next(4), rng.next(16));
                        put(c, lx, y, lz, id);
                        c.add_block_entity(BlockEntity::create(id).unwrap(), cx * 16 + lx, y, cz * 16 + lz).unwrap();
                    }
                }
                4 => {
                    if let Some(c) = chunks.get_mut(&(cx, cz)) {
                        let keys = c.block_entities.key_list();
                        if !keys.is_empty() {
                            let k = keys[rng.next(keys.len() as u32) as usize];
                            c.block_entities.remove(&k);
                        }
                    }
                }
                _ => {
                    if let Some(c) = chunks.get_mut(&(cx, cz)) {
                        let keys = c.block_entities.key_list();
                        if !keys.is_empty() {
                            let k = keys[rng.next(keys.len() as u32) as usize];
                            put(c, k.x, k.y, k.z, if rng.next(2) == 0 { 0 } else { 54 });
                        }
                    }
                }
            }
            let cam = (rng.next(400) as f64 - 200.0 + 0.37, 64.0, rng.next(400) as f64 - 200.0 - 0.81);
            let factor = [1.0, 0.5, 2.0][rng.next(3) as usize];
            near.fill_near(&chunks, true, cam, factor);
            let all = fresh(&chunks);
            assert_eq!(in_range(&chunks, &near.out, cam, factor), in_range(&chunks, &all, cam, factor), "step {step}");
            // what is left out is out of range, and what is kept keeps the loop's order
            let mut rest = all.iter();
            assert!(near.out.iter().all(|p| rest.any(|q| q == p)), "step {step}: the order");
            dropped += all.len() - near.out.len();
        }
        assert!(dropped > 1000, "the columns out of range were dropped: {dropped}");
    }

    #[test]
    fn the_list_update_chest_shapes_made_is_used_once_for_the_same_map_and_camera() {
        let mut chunks: ChunkMap<Chunk> = Default::default();
        chunks.insert((0, 0), Chunk::empty(0, 0));
        {
            let c = chunks.get_mut(&(0, 0)).unwrap();
            put(c, 3, 64, 3, 54);
            c.add_block_entity(BlockEntity::create(54).unwrap(), 3, 64, 3).unwrap();
        }
        let cam = (1.0, 64.0, 1.0);
        let prepared = |chunks: &ChunkMap<Chunk>, cam, out| Prepared { map: chunks as *const _ as usize, cam, factor: 1.0, has_sky: true, out };
        // (a marker list no scan would make shows which path ran)
        let marker = vec![(9, 9, 9)];
        PREPARED.with(|p| *p.borrow_mut() = Some(prepared(&chunks, cam, marker.clone())));
        let mut d = Drawn::default();
        d.prepare(&chunks, true, cam, 1.0);
        assert!(d.out == marker || !cache_enabled());
        assert!(PREPARED.with(|p| p.borrow().is_none()), "taken once");
        // another camera, another map: scanned
        PREPARED.with(|p| *p.borrow_mut() = Some(prepared(&chunks, (5.0, 64.0, 1.0), marker.clone())));
        d.prepare(&chunks, true, cam, 1.0);
        assert_eq!(d.out, vec![(3, 64, 3)]);
        let other: ChunkMap<Chunk> = Default::default();
        PREPARED.with(|p| *p.borrow_mut() = Some(prepared(&other, cam, marker)));
        d.prepare(&chunks, true, cam, 1.0);
        assert_eq!(d.out, vec![(3, 64, 3)]);
        // a camera far from the only column: nothing to look at
        d.prepare(&chunks, true, (500.0, 64.0, 500.0), 1.0);
        assert!(d.out.is_empty() || !cache_enabled());
    }

    #[test]
    fn a_column_is_beyond_when_its_nearest_point_is_past_the_view_distance() {
        let col = |beacon| Col { key: (0, 0), start: 0, end: 0, beacon };
        // the camera inside the column, and 63.9 / 64 blocks off its edge
        assert!(!column_beyond(&col(false), (8.0, 64.0, 8.0), 1.0));
        assert!(!column_beyond(&col(false), (16.0 + 63.9, 64.0, 8.0), 1.0));
        assert!(column_beyond(&col(false), (16.0 + 64.0, 64.0, 8.0), 1.0));
        assert!(column_beyond(&col(false), (-64.0, 64.0, 8.0), 1.0));
        assert!(!column_beyond(&col(false), (-63.9, 64.0, 8.0), 1.0));
        // diagonal: the corner distance counts
        assert!(column_beyond(&col(false), (16.0 + 46.0, 64.0, 16.0 + 46.0), 1.0));
        assert!(!column_beyond(&col(false), (16.0 + 45.0, 64.0, 16.0 + 45.0), 1.0));
        // a beacon sees 256, the factor scales it
        assert!(!column_beyond(&col(true), (16.0 + 255.0, 64.0, 8.0), 1.0));
        assert!(column_beyond(&col(true), (16.0 + 256.0, 64.0, 8.0), 1.0));
        assert!(!column_beyond(&col(false), (16.0 + 127.0, 64.0, 8.0), 2.0));
    }

    /// C3's micro-bench (`cargo test --release -p client c3_bench -- --ignored --nocapture`): the CPU of the per-frame block-entity list work on a
    /// 41 x 41 column map with 6 block entities a column (chests, signs; 300 or so within 64 blocks), before (two full fills, three signature
    /// walks, the loop's lookups over the whole list) and after (one signature walk, one nearby list, the lookups over it).
    #[test]
    #[ignore]
    fn c3_bench() {
        let mut rng = Lcg(0xB3);
        let mut chunks: ChunkMap<Chunk> = Default::default();
        for cx in -20..=20 {
            for cz in -20..=20 {
                let mut c = Chunk::empty(cx, cz);
                for _ in 0..6 {
                    let (lx, y, lz) = (rng.next(16), 60 + rng.next(4), rng.next(16));
                    let id = [54, 63, 130][rng.next(3) as usize];
                    put(&mut c, lx, y, lz, id);
                    c.add_block_entity(BlockEntity::create(id).unwrap(), cx * 16 + lx, y, cz * 16 + lz).unwrap();
                }
                chunks.insert((cx, cz), c);
            }
        }
        let cam = (3.3, 64.0, 5.1);
        let lookups = |out: &[(i32, i32, i32)]| {
            let mut n = 0usize;
            for &(x, y, z) in out {
                let Some(e) = chunks.get(&(x >> 4, z >> 4)).and_then(|c| c.block_entities.get(&BlockPos { x: x & 15, y, z: z & 15 })) else { continue };
                let d = (x as f64 + 0.5 - cam.0, y as f64 + 0.5 - cam.1, z as f64 + 0.5 - cam.2);
                n += crate::entity_cull::block_entity_in_range(e, d.0 * d.0 + d.1 * d.1 + d.2 * d.2, 1.0) as usize;
            }
            n
        };
        let frames = 300;
        let mut old = Drawn::default();
        let t = std::time::Instant::now();
        let mut in_range = 0;
        for _ in 0..frames {
            old.fill(&chunks, true);
            old.refresh(&chunks);
            old.fill(&chunks, true);
            in_range = lookups(&old.out);
        }
        let before = t.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        let mut new = Drawn::default();
        let t = std::time::Instant::now();
        let mut in_range_new = 0;
        for _ in 0..frames {
            new.fill_near(&chunks, true, cam, 1.0);
            new.refresh(&chunks);
            in_range_new = lookups(&new.out);
        }
        let after = t.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        assert_eq!(in_range, in_range_new);
        println!("C3 list work per frame: before {before:.3} ms, after {after:.3} ms ({} of {} block entities in range, {} listed)", in_range, old.out.len(), new.out.len());
    }

    #[test]
    fn a_get_mut_does_not_change_the_key_set_and_an_insert_does() {
        let mut c = Chunk::empty(0, 0);
        put(&mut c, 1, 64, 1, 54);
        c.add_block_entity(BlockEntity::create(54).unwrap(), 1, 64, 1).unwrap();
        let s = c.block_entities.stamp();
        assert_ne!(s, 0);
        let _ = c.block_entities.get_mut(&BlockPos { x: 1, y: 64, z: 1 });
        assert_eq!(c.block_entities.stamp(), s);
        c.add_block_entity(BlockEntity::create(54).unwrap(), 1, 64, 1).unwrap();
        assert_ne!(c.block_entities.stamp(), s, "a replacement takes a new stamp");
        assert_eq!(Chunk::empty(3, 3).block_entities.stamp(), 0);
    }

    #[test]
    fn empty_and_unloaded_maps_are_fine() {
        let mut d = Drawn::default();
        let chunks: ChunkMap<Chunk> = Default::default();
        d.refresh(&chunks);
        assert!(d.cands.is_empty() && d.spawners.is_empty());
        let mut chunks = chunks;
        chunks.insert((0, 0), Chunk::empty(0, 0));
        d.refresh(&chunks);
        assert!(d.cands.is_empty());
    }

    /// RD80-1: with the world's chunk-set generation given, `refresh` does not walk the chunks while neither a chunk came or went nor a block-entity key set changed, and
    /// the lists it keeps equal a fresh scan after every kind of change (a chunk put in, a block entity added or removed, a chunk replaced); the tables list follows too.
    #[test]
    fn the_generation_fast_path_follows_the_world() {
        let mut w = mc_core::world::World::new(true);
        let mut d = Drawn::default();
        let mut rng = Lcg(0xBEEF);
        let mut skipped = 0;
        for step in 0..600 {
            let (cx, cz) = (rng.next(4) - 2, rng.next(4) - 2);
            match rng.next(6) {
                0 => w.insert_chunk(Chunk::empty(cx, cz)),
                1 | 2 => {
                    if let Some(c) = w.chunk_mut(cx, cz) {
                        let id = if rng.next(3) == 0 { 116 } else { 54 };
                        let (lx, y, lz) = (rng.next(16), 60 + rng.next(4), rng.next(16));
                        put(c, lx, y, lz, id);
                        c.add_block_entity(BlockEntity::create(id).unwrap(), cx * 16 + lx, y, cz * 16 + lz).unwrap();
                    }
                }
                3 => {
                    if let Some(c) = w.chunk_mut(cx, cz) {
                        let keys = c.block_entities.key_list();
                        if let Some(k) = keys.first() {
                            c.block_entities.remove(k);
                        }
                    }
                }
                _ => {} // nothing changes: the next refresh is the fast path
            }
            d.world_gen = Some(w.chunk_set_generation());
            let before = d.sig_gens;
            d.refresh(w.chunk_map());
            skipped += usize::from(before.is_some() && before == d.sig_gens);
            let mut fresh = Drawn::default();
            fresh.scan_candidates(w.chunk_map());
            assert_eq!(d.cands, fresh.cands, "step {step}");
            assert_eq!(d.spawners, scan_spawners(w.chunk_map()).iter().map(|f| f.0).collect::<Vec<_>>(), "spawners at step {step}");
            let tables = tables_found(w.chunk_map(), Some(w.chunk_set_generation()));
            assert_eq!(tables, tables_in(w.chunk_map()), "tables at step {step}");
        }
        assert!(skipped > 100, "the fast path ran {skipped} times");
    }

    /// RD80-MOVE: a call that listed nothing is remembered until the chunk set, a block entity key set or a spawner tag changes.
    #[test]
    fn a_pass_that_listed_no_spawner_is_remembered_until_something_changes() {
        let mut chunks: ChunkMap<Chunk> = Default::default();
        chunks.insert((0, 0), Chunk::empty(0, 0));
        let c = chunks.get_mut(&(0, 0)).unwrap();
        put(c, 5, 40, 5, 52);
        c.add_block_entity(BlockEntity::create(52).unwrap(), 5, 40, 5).unwrap();
        SPAWNERS.with(|c| c.borrow_mut().clear());
        SPAWNERS_CLEAN.with(|c| c.set(None));
        let call = |chunks: &ChunkMap<Chunk>, gen: u64| spawners_to_display_cached(chunks, Some(gen));
        let first = call(&chunks, 7);
        assert_eq!(first.len(), 1, "nothing is made yet: listed");
        assert_eq!(call(&chunks, 7).len(), 1, "and listed again (the displays are made by the caller)");
        make_spawner_displays(None, first);
        assert!(call(&chunks, 7).is_empty());
        // (the pass is remembered: a display the map lost is not noticed while nothing the call reads has moved)
        SPAWNERS.with(|c| c.borrow_mut().clear());
        assert!(call(&chunks, 7).is_empty(), "remembered");
        // a new chunk set (the world's generation moved): looked at again
        assert_eq!(call(&chunks, 8).len(), 1);
        // a block entity coming moves the key-set generation
        let to_make = call(&chunks, 8);
        make_spawner_displays(None, to_make);
        assert!(call(&chunks, 8).is_empty());
        let c = chunks.get_mut(&(0, 0)).unwrap();
        put(c, 6, 40, 5, 52);
        c.add_block_entity(BlockEntity::create(52).unwrap(), 6, 40, 5).unwrap();
        assert_eq!(call(&chunks, 8).iter().map(|f| f.0).collect::<Vec<_>>(), vec![(6, 40, 5)]);
        SPAWNERS.with(|c| c.borrow_mut().clear());
        SPAWNERS_CLEAN.with(|c| c.set(None));
    }

    #[test]
    fn the_cached_spawner_displays_equal_the_scan_and_follow_the_serial() {
        let mut chunks: ChunkMap<Chunk> = Default::default();
        chunks.insert((0, 0), Chunk::empty(0, 0));
        chunks.insert((-1, 0), Chunk::empty(-1, 0));
        let place = |chunks: &mut ChunkMap<Chunk>, x: i32, y: i32, z: i32| {
            let c = chunks.get_mut(&(x >> 4, z >> 4)).unwrap();
            put(c, x & 15, y, z & 15, 52);
            c.add_block_entity(BlockEntity::create(52).unwrap(), x, y, z).unwrap();
        };
        SPAWNERS.with(|c| c.borrow_mut().clear());
        place(&mut chunks, 5, 40, 5);
        place(&mut chunks, -3, 41, 2);
        let list = |chunks: &ChunkMap<Chunk>| spawners_to_display_cached(chunks, None).iter().map(|f| f.0).collect::<Vec<_>>();
        assert_eq!(list(&chunks), vec![(-3, 41, 2), (5, 40, 5)]);
        // (the displays are not made here: every call lists them again, as the scan does)
        assert_eq!(list(&chunks), vec![(-3, 41, 2), (5, 40, 5)]);
        // a made display with the spawner's serial is not listed again; a changed serial is
        let to_make = spawners_to_display_cached(&chunks, None);
        make_spawner_displays(None, to_make);
        assert!(list(&chunks).is_empty());
        if let Some(BlockEntity::MobSpawner(s)) = chunks.get_mut(&(0, 0)).unwrap().block_entities.get_mut(&BlockPos { x: 5, y: 40, z: 5 }) {
            s.display_serial += 1;
        }
        assert_eq!(list(&chunks), vec![(5, 40, 5)]);
        // an unloaded chunk's display is forgotten
        chunks.remove(&(0, 0));
        assert!(list(&chunks).is_empty());
        assert_eq!(SPAWNERS.with(|c| c.borrow().len()), 1);
        SPAWNERS.with(|c| c.borrow_mut().clear());
    }
}

#[cfg(test)]
mod barrel_tests {
    use super::*;

    /// The VOX barrel keeps a chest's block entity for its 27 slots but is never drawn as a chest (no model, no lid, no joining); a chest still is.
    #[test]
    fn a_barrels_storage_is_no_chest_to_draw() {
        let chest = BlockEntity::Chest(Default::default());
        assert!(has_renderer(&chest));
        assert!(is_barrel_storage(&chest, 207));
        assert!(!is_barrel_storage(&chest, 54) && !is_barrel_storage(&chest, 146) && !is_barrel_storage(&chest, 0));
        assert!(!is_barrel_storage(&BlockEntity::EnderChest(Default::default()), 207));
    }
}
