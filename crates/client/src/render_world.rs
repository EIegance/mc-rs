//! The world renderer (D155 part 2b, step 4): `WorldRenderer`'s chunk windows over `BlockRenderer`. Every 16x16x16
//! section is compiled as `RenderChunk.compile` does it (two layers, a display list each: the render offset, the
//! 1.000001 scale about the centre, the `Tesselator` batch), the window of render chunks is placed as
//! `WorldRenderer.sortChunks` places it (`chunkCount` slots per axis, wrapping round the camera), ordered by
//! `DistanceChunkSorter` and drawn through `ChunkRenderer` (up to four groups of chunks sharing a 1024-block render
//! origin, each with one translation). Meshes are tesselated off the GL thread ([`compile_chunk`]); only the display
//! lists are made on the GL thread.

use crate::atlas::Atlas;
use crate::block_renderer::{BlockRenderer, BlockView, ChunkMapView};
use mc_core::biome::Biome;
use mc_core::chunk::Chunk;
use crate::terrain_sink::{GlTerrainSink, PassDraw, Prepared, SectionDraw, SectionHandle, SectionPreparer, SectionUpload, TerrainSink, ViewState};
use render_gl::{gl, Image, TessBuffer, Texture};
// (position hashing: the sections are looked up in the sorted slot order; only Drop iterates them)
use mc_core::pos_hash::PosMap as HashMap;

/// The grass and foliage colour maps (`textures/colormap/*.png`), ARGB 256x256.
pub struct Colormaps {
    pub grass: Vec<u32>,
    pub foliage: Vec<u32>,
}

impl Colormaps {
    pub fn load(res: &mut crate::resources::Resources) -> Self {
        let load = |res: &mut crate::resources::Resources, p: &str| -> Vec<u32> {
            match res.get(p).and_then(|b| Image::decode_png(&b)) {
                Ok(img) if img.width == 256 && img.height == 256 => {
                    (0..256 * 256).map(|i| img.argb(i % 256, i / 256)).collect()
                }
                _ => vec![0xFF48B518; 256 * 256],
            }
        };
        Self { grass: load(res, "textures/colormap/grass.png"), foliage: load(res, "textures/colormap/foliage.png") }
    }

    /// `Biome.getGrassColor()` (the swamp's blend included).
    pub fn grass_color(&self, b: &Biome) -> i32 {
        let c = (Self::lookup(&self.grass, b.temperature, b.downfall) & 0xFFFFFF) as i32;
        if b.id == 6 { ((c & 16711422) + 5115470) / 2 } else { c }
    }

    /// `Biome.getFoliageColor()`.
    pub fn foliage_color(&self, b: &Biome) -> i32 {
        let c = (Self::lookup(&self.foliage, b.temperature, b.downfall) & 0xFFFFFF) as i32;
        if b.id == 6 { ((c & 16711422) + 5115470) / 2 } else { c }
    }

    /// `ColorizerGrass/Foliage.getColor(temperature, rainfall)`.
    pub fn lookup(map: &[u32], temperature: f32, rainfall: f32) -> u32 {
        let t = temperature.clamp(0.0, 1.0) as f64;
        let r = rainfall.clamp(0.0, 1.0) as f64 * t;
        let i = ((1.0 - t) * 255.0) as usize;
        let j = ((1.0 - r) * 255.0) as usize;
        map[j << 8 | i]
    }
}

/// The tesselated layers of one section (`RenderChunk.compile`): a batch only for a layer that drew something.
pub struct CompiledChunk {
    /// Section coordinates (chunk x, section y, chunk z).
    pub key: (i32, i32, i32),
    pub layers: [Option<TessBuffer>; 2],
    /// What the sink's converter made of the layers on a meshing worker (the native terrain's compact vertices); empty where it did not.
    pub prepared: [Option<Prepared>; 2],
    /// SOD-8: per layer, the animated sprites the quads sample (a bit per animator slot, `anim_lazy::AnimGrid::scan`); None where the mesher did
    /// not look (the lazy uploads were off): the section stands for every sprite.
    pub anim: Option<[u64; 2]>,
    /// PERF-STREAM: the culling facts the renderer makes of the layers (`replace`), made on the meshing worker too; None: made at the upload.
    pub pre: Option<Box<PreCull>>,
    /// The translucent layer holds stained glass or a stained pane (`bp_stained_glass`): see [`WorldRenderer::render_pass`], whose depth-only pass leaves
    /// such a frame out so that water behind the glass and glass behind water both draw.
    pub tint_glass: bool,
    /// The translucent sort (`translucent_sort`): the translucent layer's source for the sorts to come and the eye it is sorted for now; None when the
    /// option is off or the layer's order does not matter.
    pub sort: Option<crate::translucent_sort::SortMade>,
}

/// The re-sorts handed to the translucent sort's worker in one frame at most (the nearest sections first; the others follow in the next frames).
const SORT_JOBS_PER_FRAME: usize = 96;

/// The re-sorts of one frame that lasted `dt_ms`: [`SORT_JOBS_PER_FRAME`] for a frame of 4 ms or less (250 fps and more), more in proportion for
/// a slower one (up to 8x: 30 fps and below), so the backlog after a fast move drains as fast per second on a weak iGPU as on a fast PC (a fixed 96
/// a frame was 2880 a second at 30 fps against 76800 at 800 fps). A NaN or negative `dt_ms` counts as a fast frame.
fn sort_jobs_for(dt_ms: f64) -> usize {
    let scale = if dt_ms.is_finite() { (dt_ms / 4.0).clamp(1.0, 8.0) } else { 1.0 };
    (SORT_JOBS_PER_FRAME as f64 * scale) as usize
}

/// A section's key (x, y, z in sections).
type SectionKey3 = (i32, i32, i32);

/// A section whose translucent layer is sorted (`WorldRenderer::tsort`).
struct SortEntry {
    src: std::sync::Arc<crate::translucent_sort::SortSource>,
    /// The eye the layer the sink has is sorted for (NaN: none yet).
    eye: [f64; 3],
    /// The upload this source belongs to (a sort of an older one is dropped).
    gen: u64,
    /// A sort of it is on the worker.
    busy: bool,
    /// RD80-MOVE: the eye's path length (`TranslucentSort::path`) before which the section cannot need a sort (NaN: not scheduled).
    due: f64,
    /// RD80-MOVE: the section is in `TranslucentSort::need` (it needs a sort and none is out).
    queued: bool,
}

impl SortEntry {
    fn new(src: std::sync::Arc<crate::translucent_sort::SortSource>, eye: [f64; 3], gen: u64) -> Self {
        SortEntry { src, eye, gen, busy: false, due: f64::NAN, queued: false }
    }
}

/// The translucent sort's state (see `translucent_sort`).
#[derive(Default)]
struct TranslucentSort {
    on: bool,
    entries: HashMap<(i32, i32, i32), SortEntry>,
    worker: Option<crate::translucent_sort::Worker>,
    next_gen: u64,
    in_flight: usize,
    scratch: Vec<(f64, (i32, i32, i32))>,
    /// When the last frame's sort ran (the frame length for [`sort_jobs_for`]).
    last: Option<std::time::Instant>,
    /// Slice M0 (`MC_MEMSTAT`): jobs sent so far, for a section within 20 chunks of the eye, for a farther one, and of both the first sort of a layer (never sorted: NaN).
    jobs: [u64; 3],
    /// RD80-CPU-3: the eye of the last scan that found nothing to sort and the distance it may move before an entry can need one (the scan is skipped
    /// within it); None after anything that changes an entry (a new source, a finished sort).
    quiet: Option<([f64; 3], f64)>,
    /// RD80-MOVE: how far the eye has gone since the sort began (the sum of its steps from frame to frame: an upper bound of how far it is from where it was).
    path: f64,
    last_eye: Option<[f64; 3]>,
    /// RD80-MOVE: the sections not to look at before the eye's path reaches their `due` (a min-heap on the due path length, as bits: the numbers are
    /// never negative), the sections that came or changed and are to be looked at, and the ones that need a sort and wait for a job (`SortEntry::queued`).
    /// Items of a section that is gone or changed are skipped when they come up (its `due` is not theirs).
    heap: std::collections::BinaryHeap<std::cmp::Reverse<(u64, SectionKey3)>>,
    fresh: Vec<(i32, i32, i32)>,
    need: Vec<(i32, i32, i32)>,
    /// RD80-MOVE: the last frame used the due-time scan (switching it, with `MC_CP3_OFF=tsortdue` or the run-time toggle, starts the schedule over).
    due_on: bool,
}

/// PERF-STREAM: what `WorldRenderer::replace` reads off a section's layers for the occlusion culling and the section graph, made on the worker
/// that meshed it (a pure function of the layers, the opaque-texel map and the graph's seam setting): the renderer uses it when its map is the
/// one it was made with and the seam setting is the same, otherwise it scans the layers itself as before.
pub struct PreCull {
    pub opaque: std::sync::Arc<crate::occlusion::OpaqueMap>,
    /// `FaceMasks::scan` of layer 0.
    pub masks: Option<std::sync::Arc<crate::occlusion::FaceMasks>>,
    /// The section graph's entry (`section_graph::wanted()` on the worker) and the seam setting it was built with.
    pub graph: Option<(crate::section_graph::Entry, bool)>,
}

impl PreCull {
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn make(layers: [Option<&TessBuffer>; 2], opaque: &std::sync::Arc<crate::occlusion::OpaqueMap>) -> Self {
        let masks = layers[0].and_then(|b| crate::occlusion::FaceMasks::scan(b, opaque)).map(std::sync::Arc::from);
        let graph = crate::section_graph::wanted().then(|| {
            let seams = crate::section_graph::seams_open();
            let vis = layers[0].and(masks.as_deref()).map(|f| std::sync::Arc::new(crate::section_graph::SectionVis::build(Some(f))));
            (crate::section_graph::Entry { vis, spill: crate::section_graph::spill(&layers) }, seams)
        });
        Self { opaque: opaque.clone(), masks, graph }
    }
}

impl Drop for CompiledChunk {
    /// The layers' vertex buffers go back to the pool (`buf_pool`) once the section is uploaded or dropped.
    fn drop(&mut self) {
        for l in &mut self.layers {
            if let Some(b) = l.take() {
                crate::buf_pool::give(b.data);
            }
        }
    }
}

/// Render types the port draws from an approximation, reported once.
fn report_approximated(set: &std::collections::BTreeSet<i32>) {
    use std::sync::Mutex;
    static SEEN: Mutex<Vec<i32>> = Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap();
    let new: Vec<i32> = set.iter().copied().filter(|t| !seen.contains(t)).collect();
    if !new.is_empty() {
        eprintln!("render types drawn from the approximation: {new:?}");
        seen.extend(new);
    }
}

/// `RenderChunk.compile` for the section `key`: the blocks y, z, x over the section into the tesselator, layer by layer
/// (the second only when a block of another layer was met), with the chunk map as the `WorldRegion`. None where the
/// section draws nothing.
pub fn compile_chunk(
    chunks: &mc_core::pos_hash::ChunkMap<Chunk>,
    atlas: &Atlas,
    colors: &Colormaps,
    fancy: bool,
    ao: i32,
    has_sky: bool,
    key: (i32, i32, i32),
) -> Option<CompiledChunk> {
    compile_chunk_in(chunks, atlas, colors, fancy, ao, has_sky, key, None, None)
}

/// [`compile_chunk`] over a view that may be bounded (a copy of part of the world: `mesh_ahead`; a read outside it is
/// flagged in the bound).
#[allow(clippy::too_many_arguments)]
pub fn compile_chunk_in(
    chunks: &mc_core::pos_hash::ChunkMap<Chunk>,
    atlas: &Atlas,
    colors: &Colormaps,
    fancy: bool,
    ao: i32,
    has_sky: bool,
    key: (i32, i32, i32),
    bound: Option<&crate::block_renderer::ViewBound>,
    overlay: Option<&crate::client_light::LightMap>,
) -> Option<CompiledChunk> {
    let (cx, sy, cz) = key;
    // a section that is not there is all air: the compile finds no block and begins no batch
    // (WG-D6: the section may be in a band; a section outside the world's bounds is not there)
    if chunks.get(&(cx, cz)).is_none_or(|c| c.section_at(sy.wrapping_mul(16)).is_none()) {
        return None;
    }
    // (`has_sky`: the dimension has sky light; the Nether's and the End's sections store none)
    // the section's column and its eight neighbours, looked up once (every block the compile reads is in them)
    // (a bounded view is a worker's: it reads the copy of the client relight's light it was given, not the live overlay)
    let light = match bound {
        Some(_) => overlay.map(crate::client_light::OverlayRef::Copy),
        None => crate::client_light::read(),
    };
    let mut view = ChunkMapView::around_with(chunks, has_sky, cx, cz, light);
    view.bound = bound;
    compile_view(view, atlas, colors, fancy, ao, key)
}

/// [`compile_chunk_in`] over a window of nine columns given directly (index `(dz + 1) * 3 + dx + 1`, the columns round the section's), for a worker whose
/// copy shares its columns with other copies (`mesh_ahead`'s clone cache). The view is bounded: a read outside the window or the bound's sections is
/// flagged, and the map the view falls back to is empty (as a copy of the window alone was).
#[cfg(feature = "perf-layer")]
#[allow(clippy::too_many_arguments)]
pub fn compile_chunk_window(
    window: [Option<&Chunk>; 9],
    atlas: &Atlas,
    colors: &Colormaps,
    fancy: bool,
    ao: i32,
    has_sky: bool,
    key: (i32, i32, i32),
    bound: &crate::block_renderer::ViewBound,
    overlay: Option<&crate::client_light::LightMap>,
) -> Option<CompiledChunk> {
    let (cx, sy, cz) = key;
    // a section that is not there is all air: the compile finds no block and begins no batch
    if window[4].is_none_or(|c| c.section_at(sy.wrapping_mul(16)).is_none()) {
        return None;
    }
    let none = mc_core::pos_hash::ChunkMap::default();
    let light = overlay.map(crate::client_light::OverlayRef::Copy);
    let mut view = ChunkMapView::around_with(&none, has_sky, cx, cz, light);
    view.window = Some((cx.wrapping_sub(1), cz.wrapping_sub(1), window));
    // (WG-D6: the world's rows are the centre column's, which `around_with` could not see over the empty map)
    view.span = Some(window[4].map_or((0, 255), |c| {
        let b = c.bounds();
        (b.min_y, b.max_y - 1)
    }));
    view.bound = Some(bound);
    compile_view(view, atlas, colors, fancy, ao, key)
}

/// What the mesh queue's notices ask about a column (`mesh_queue::Cols`): None = the chunk is not loaded; else bit `sy - smin` is set for each section
/// of the column that holds no block (absent, or its block counter is 0): [`compile_chunk`] gives None for it whatever the columns round it hold.
pub fn column_air_mask(chunks: &mc_core::pos_hash::ChunkMap<Chunk>, x: i32, z: i32, smin: i32, scount: i32) -> Option<u64> {
    let c = chunks.get(&(x, z))?;
    let mut m = 0u64;
    for i in 0..scount.clamp(0, 64) {
        if c.section_at((smin + i).wrapping_mul(16)).is_none_or(|s| s.non_air_block_count() == 0) {
            m |= 1 << i;
        }
    }
    Some(m)
}

/// Whether the section holds no block (every cell reads 0), and its arrays are the length every read assumes (else the reads panic as they always did).
fn section_is_air(s: &mc_core::chunk::Section) -> bool {
    s.blocks.len() == 4096 && s.add.as_ref().is_none_or(|a| a.len() == 2048) && s.blocks.iter().all(|&b| b == 0) && s.add.as_ref().is_none_or(|a| a.iter().all(|&b| b == 0))
}

/// The compile of section `key` through `view` (its window, bound and overlay set).
fn compile_view(mut view: ChunkMapView<'_>, atlas: &Atlas, colors: &Colormaps, fancy: bool, ao: i32, key: (i32, i32, i32)) -> Option<CompiledChunk> {
    let (cx, sy, cz) = key;
    // SOD-23: a section without a block draws nothing and its scan finds no block: the same None, without the 4096 reads (and the renderer's set-up)
    if let Some(sec) = view.window.as_ref().and_then(|(_, _, w)| w[4]).and_then(|c| c.section_at(sy.wrapping_mul(16))) {
        if section_is_air(sec) {
            return None;
        }
    }
    // SOD-1: the cells the compile reads, copied flat once (the reads go through it; the mesh is the same)
    view.slice = crate::level_slice::LevelSlice::build(&view, cx, sy, cz);
    let mut r = BlockRenderer::new(&view, atlas, colors, fancy, ao);
    // SOD-2: the light and ambient-occlusion inputs of the cells round the section, each worked out once
    r.enable_light_cache(cx.wrapping_mul(16), sy * 16, cz.wrapping_mul(16));
    // SOD-3: the biome averages of the section's columns, each worked out once
    r.enable_tint_cache(cx.wrapping_mul(16), cz.wrapping_mul(16));
    // SOD-4: the fluid corner heights and the fluid light of the section's cells, each worked out once
    r.enable_fluid_cache(cx.wrapping_mul(16), sy * 16, cz.wrapping_mul(16));
    // (the vertex buffers come from the pool and go back to it: `CompiledChunk` gives its layers' back when it is dropped)
    drop(r.tess.set_buffer(crate::buf_pool::take()));
    let (ox, oy, oz) = (cx * 16, sy * 16, cz * 16);
    let mut layers: [Option<TessBuffer>; 2] = [None, None];
    let mut tint_glass = false;
    // the translucent sort: its back faces are culled, so water is meshed facing both ways (`translucent_sort`)
    let sort_on = crate::gfx_options::translucent_sort();
    // MESH-BITMASK: the cells of the section that are plain cubes with six solid neighbours, found with bit tests (their `tesselate_in_world` draws nothing)
    let buried = if crate::block_renderer::buried_mask_on() { view.slice.as_ref().map(|s| s.buried_rows(&view, ox, oy, oz, fancy)) } else { None };
    for layer in 0..2 {
        let (mut other, mut drew, mut begun) = (false, false, false);
        // (translucent layer: the blocks of stained glass come after the others, so that water and ice behind them are in the buffer before them: the
        // layer is drawn with depth writes, and a glass quad drawn first would hide what is behind it. A second sweep, only where one was met.)
        let mut glass_sweep = false;
        let mut sweep = 0;
        loop {
            for y in oy..oy + 16 {
                for z in oz..oz + 16 {
                    // (SOD-23: the section's own row of 16 cells read from the slice at once, a row of air skipped; the ids are the ones `get_block` gives)
                    let row = view.slice.as_ref().and_then(|s| s.block_row(ox, y, z));
                    if row.is_some_and(|r| r.iter().all(|&i| i == 0)) {
                        continue;
                    }
                    for x in ox..ox + 16 {
                        let id = match &row {
                            Some(r) => r[(x - ox) as usize] as i32,
                            None => view.get_block(x, y, z),
                        };
                        if id > 0 {
                            if !begun {
                                begun = true;
                                r.tess.begin();
                                r.tess.offset(-ox as f64, -oy as f64, -oz as f64);
                            }
                            if layer == 0 && buried.as_ref().is_some_and(|m| m[((y - oy) * 16 + (z - oz)) as usize] >> (x - ox) & 1 != 0) {
                                // (a plain cube of layer 0 inside solid cubes: what `tesselate_in_world` leaves, `drew` and `tint_glass` unchanged)
                                r.skip_buried(id);
                            } else if let Some(b) = crate::backport_blocks::render(id) {
                                if b.render_layer != layer {
                                    other = true;
                                } else if layer == 1 && is_tint_glass(id) != (sweep == 1) {
                                    glass_sweep |= sweep == 0;
                                } else if sort_on && layer == 1 && (id == 8 || id == 9) {
                                    let first = r.tess.vertex_count();
                                    drew |= r.tesselate_in_world(id, x, y, z);
                                    r.tess.mirror_up_quads_from(first);
                                } else {
                                    drew |= r.tesselate_in_world(id, x, y, z);
                                    tint_glass |= layer == 1 && sweep == 1;
                                }
                            }
                        }
                    }
                }
            }
            if sweep == 0 && glass_sweep {
                sweep = 1;
            } else {
                break;
            }
        }
        if begun {
            let buf = r.tess.take();
            drop(r.tess.set_buffer(crate::buf_pool::take()));
            r.tess.offset(0.0, 0.0, 0.0);
            if drew {
                layers[layer as usize] = Some(buf);
            } else {
                crate::buf_pool::give(buf.data);
            }
        }
        if !other {
            break;
        }
    }
    report_approximated(&r.approximated);
    crate::buf_pool::give(r.tess.set_buffer(Vec::new()));
    if layers[0].is_none() && layers[1].is_none() {
        return None;
    }
    // SOD-8: which animated sprites each layer samples (a scan of the vertices' texture coordinates, only while the lazy uploads are on)
    let anim = crate::anim_lazy::enabled().then(|| {
        let grid = atlas.anim_grid();
        layers.each_ref().map(|l| l.as_ref().map_or(0, |b| grid.scan(b)))
    });
    let sort = if sort_on { layers[1].as_mut().and_then(|l| crate::translucent_sort::at_mesh(l, key)) } else { None };
    Some(CompiledChunk { key, layers, prepared: [None, None], anim, pre: None, tint_glass, sort })
}

/// Stained glass and its pane (`bp_stained_glass`): the blocks of the translucent layer that are meshed last.
fn is_tint_glass(id: i32) -> bool {
    id == mc_backports::ids::STAINED_GLASS as i32 || id == mc_backports::ids::STAINED_GLASS_PANE as i32
}

/// Compiles the given sections; None where a section draws nothing. The results are in the order of `keys` (the
/// order they are uploaded in). With the performance layer (feature `perf-layer`) several sections compile at once
/// on scoped threads: each mesh is a function of the chunk data alone, so the meshes are the same.
pub fn compile_chunks(
    chunks: &mc_core::pos_hash::ChunkMap<Chunk>,
    atlas: &Atlas,
    colors: &Colormaps,
    fancy: bool,
    ao: i32,
    has_sky: bool,
    keys: &[(i32, i32, i32)],
) -> Vec<((i32, i32, i32), Option<CompiledChunk>)> {
    #[cfg(feature = "perf-layer")]
    {
        let cfg = mc_core::perf::config();
        if cfg.enabled && keys.len() > 1 {
            return compile_parallel(chunks, atlas, colors, fancy, ao, has_sky, keys, cfg.workers.max(2));
        }
    }
    keys.iter().map(|&k| (k, compile_chunk(chunks, atlas, colors, fancy, ao, has_sky, k))).collect()
}

/// The chunk map shared with the meshing threads for the length of a `std::thread::scope`.
#[cfg(feature = "perf-layer")]
struct SharedChunks<'a>(&'a mc_core::pos_hash::ChunkMap<Chunk>);

// SAFETY: a chunk is not `Sync` only because of `Cell`s it never changes while it is meshed (an `NbtList`'s element
// type in kept block entities); the meshing threads only read (sections, height map, biomes) and the thread that owns
// the map waits inside the scope, so nothing writes while they read.
#[cfg(feature = "perf-layer")]
unsafe impl Sync for SharedChunks<'_> {}

#[cfg(feature = "perf-layer")]
#[allow(clippy::too_many_arguments)]
fn compile_parallel(
    chunks: &mc_core::pos_hash::ChunkMap<Chunk>,
    atlas: &Atlas,
    colors: &Colormaps,
    fancy: bool,
    ao: i32,
    has_sky: bool,
    keys: &[(i32, i32, i32)],
    workers: usize,
) -> Vec<((i32, i32, i32), Option<CompiledChunk>)> {
    let shared = SharedChunks(chunks);
    let n = workers.min(keys.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut out: Vec<Option<Option<CompiledChunk>>> = (0..keys.len()).map(|_| None).collect();
    let parts: Vec<Vec<(usize, Option<CompiledChunk>)>> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..n)
            .map(|_| {
                let (shared, next) = (&shared, &next);
                s.spawn(move || {
                    let mut done = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= keys.len() {
                            return done;
                        }
                        done.push((i, compile_chunk(shared.0, atlas, colors, fancy, ao, has_sky, keys[i])));
                    }
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().expect("a meshing thread")).collect()
    });
    for (i, m) in parts.into_iter().flatten() {
        out[i] = Some(m);
    }
    keys.iter().zip(out).map(|(&k, m)| (k, m.expect("every section compiled"))).collect()
}

/// Compiles every section of the loaded chunks.
pub fn compile_all(chunks: &mc_core::pos_hash::ChunkMap<Chunk>, atlas: &Atlas, colors: &Colormaps, fancy: bool, ao: i32, has_sky: bool) -> Vec<CompiledChunk> {
    let mut cols: Vec<_> = chunks.keys().copied().collect();
    cols.sort();
    let keys: Vec<(i32, i32, i32)> = cols
        .iter()
        .flat_map(|&(cx, cz)| {
            // (WG-D6: a column of a world with bands has its sections below 0 and from 16 on)
            let b = chunks.get(&(cx, cz)).map_or(mc_core::worldgen_ext::WorldBounds::VANILLA, |c| c.bounds());
            (b.min_section()..b.max_section()).map(move |sy| (cx, sy, cz))
        })
        .collect();
    compile_chunks(chunks, atlas, colors, fancy, ao, has_sky, &keys).into_iter().filter_map(|(_, c)| c).collect()
}

/// One slot of the render chunk window (`WorldRenderer.chunks`).
struct Slot {
    origin: (i32, i32, i32),
    /// The display lists (layer 0, layer 1) of the section whose origin this is, 0 for none: a copy of `WorldRenderer.sections`' entry,
    /// kept in step by `refresh_slot` so that the per-frame walks (`render_pass`, `chunk_counts`) read an array instead of hashing
    /// every slot (10 816 of them at "Far"; Q19).
    lists: [u32; 2],
    /// SOD-8: the animated sprites of each layer's list (`CompiledChunk::anim`; every sprite where unknown), a copy kept in step by `refresh_slot`.
    anim: [u64; 2],
    /// SOD-6: the section's graph data (`WorldRenderer::graph`), a copy kept in step by `refresh_slot`.
    graph: crate::section_graph::Entry,
}

/// The last colour pass' translucent sort: the list it sorted (`pre`), the camera, the order it made (`post`), and the sort keys' buffer.
#[derive(Default)]
struct WSortCache {
    cam: (f64, f64, f64),
    pre: Vec<SectionDraw>,
    post: Vec<SectionDraw>,
    keyed: Vec<(i64, u32, u32)>,
    unsorted: Vec<SectionDraw>,
    /// The list's slots' ranks in the window's order (the tie-break of the sort when the list is made in slot order).
    ties: Vec<u32>,
    /// RD80-MOVE-2: the window slot of each entry of a list made in slot order, and the order the last sort made (as slots), for the adaptive sort.
    slot_ids: Vec<u32>,
    prev: PrevOrder,
    /// How many translucent lists were made from the bitmaps, and how many depth-only passes took the colour pass' list (the tests read them).
    made_from_bits: u64,
    twins_taken: u64,
    /// RD80-MOVE: set by the colour pass when `post` is the order it drew (the frame's translucent list and its sort): the depth-only twin that follows takes
    /// `post` as its list instead of walking the translucent slots and sorting again. Cleared by the frame's other passes and by a re-sort of the window.
    twin: Option<TwinList>,
}

/// What the depth-only pass needs besides `WSortCache::post` of the colour pass' list: its figures and the ghost setting it was made with.
#[derive(Clone, Copy)]
struct TwinList {
    keep_ghosts: bool,
    dropped: usize,
    graph_culled: u64,
    fog_culled: u64,
}

/// The translucent pass' order: the sections far to near from the camera (the squared distance of the section's centre, ties in the list's order:
/// the sort is stable). The keys are made once per section into `keyed` (a buffer kept from call to call); the result is the order that
/// `draws.sort_by(|a, b| dist(b).total_cmp(&dist(a)))` gives.
fn sort_far_to_near(draws: &mut Vec<SectionDraw>, keyed: &mut Vec<(i64, u32, u32)>, unsorted: &mut Vec<SectionDraw>, ties: Option<&[u32]>, cam: (f64, f64, f64)) {
    let dist = |o: (i32, i32, i32)| {
        let d = [f64::from(o.0) + 8.0 - cam.0, f64::from(o.1) + 8.0 - cam.1, f64::from(o.2) + 8.0 - cam.2];
        d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
    };
    // (RD80-MOVE: the sort moves 16-byte keys, not 32-byte records: the integer that orders like `f64::total_cmp`, the tie-break (the place in the list, or
    // `ties`: the rank of the section's slot in the window's order when the list was made in slot order; equal distances keep that order, as the stable sort
    // did) and the place in the list; the records are then gathered once)
    keyed.clear();
    keyed.extend(draws.iter().enumerate().map(|(i, d)| {
        let b = dist(d.origin).to_bits() as i64;
        (b ^ (((b >> 63) as u64) >> 1) as i64, ties.map_or(i as u32, |t| t[i]), i as u32)
    }));
    keyed.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    unsorted.clear();
    unsorted.extend_from_slice(draws);
    draws.clear();
    draws.extend(keyed.iter().map(|&(_, _, i)| unsorted[i as usize]));
}

/// RD80-MOVE-2: the order of the last translucent sort as window slots (`slots`), the place of each slot in it (`pos`, `NO_PLACE` for a slot that was not in the list)
/// and scratch buffers: the next sort starts from this order, which a camera that moved little leaves nearly right.
#[derive(Default)]
struct PrevOrder {
    slots: Vec<u32>,
    pos: Vec<u32>,
    by_pos: Vec<u32>,
    seq: Vec<(i64, u32, u32)>,
}

const NO_PLACE: u32 = u32::MAX;

/// [`sort_far_to_near`] for a list made in slot order (`slot_ids`: the window slot of each entry; `ties` the slots' ranks), the same order as a result (the keys
/// (distance, tie) differ from entry to entry, so every correct sort gives it): the keys are put in the order of the last sort first and sorted by the
/// stable sort, which finds the runs a nearly sorted input has and merges them, instead of sorting the keys from scratch. Entries that were not in the
/// last list come after it (the slot's place is `NO_PLACE`).
#[allow(clippy::too_many_arguments)]
fn sort_far_to_near_adaptive(draws: &mut Vec<SectionDraw>, keyed: &mut Vec<(i64, u32, u32)>, unsorted: &mut Vec<SectionDraw>, prev: &mut PrevOrder, slot_ids: &[u32], ties: &[u32], slot_count: usize, cam: (f64, f64, f64)) {
    let dist = |o: (i32, i32, i32)| {
        let d = [f64::from(o.0) + 8.0 - cam.0, f64::from(o.1) + 8.0 - cam.1, f64::from(o.2) + 8.0 - cam.2];
        d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
    };
    keyed.clear();
    keyed.extend(draws.iter().enumerate().map(|(i, d)| {
        let b = dist(d.origin).to_bits() as i64;
        (b ^ (((b >> 63) as u64) >> 1) as i64, ties[i], i as u32)
    }));
    if prev.pos.len() != slot_count {
        prev.pos.clear();
        prev.pos.resize(slot_count, NO_PLACE);
        prev.slots.clear();
    }
    prev.by_pos.clear();
    prev.by_pos.resize(prev.slots.len(), NO_PLACE);
    for (i, &sl) in slot_ids.iter().enumerate() {
        let p = prev.pos[sl as usize];
        if p != NO_PLACE {
            prev.by_pos[p as usize] = i as u32;
        }
    }
    prev.seq.clear();
    prev.seq.extend(prev.by_pos.iter().filter(|&&i| i != NO_PLACE).map(|&i| keyed[i as usize]));
    prev.seq.extend(slot_ids.iter().enumerate().filter(|&(_, &sl)| prev.pos[sl as usize] == NO_PLACE).map(|(i, _)| keyed[i]));
    prev.seq.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    for &sl in &prev.slots {
        prev.pos[sl as usize] = NO_PLACE;
    }
    prev.slots.clear();
    prev.slots.extend(prev.seq.iter().map(|k| slot_ids[k.2 as usize]));
    for (p, &sl) in prev.slots.iter().enumerate() {
        prev.pos[sl as usize] = p as u32;
    }
    unsorted.clear();
    unsorted.extend_from_slice(draws);
    draws.clear();
    draws.extend(prev.seq.iter().map(|&(_, _, i)| unsorted[i as usize]));
}

/// What the visible bitmap was made for: (cull epoch, origins' epoch, lowest section row, rows, window width, window depth).
type VisStamp = (u64, u64, i32, i32, i32, i32);

/// PERF-GEN: the slots that have a display list and animated sprites (`Slot::anim` not 0), so that the sprite catch-up
/// (`bring_sprites_up_to_date`) goes over these instead of every slot of the window with a read each. Every slot with both is in `list`
/// once (`member`) while `valid`: `refresh_slot` adds a slot that has them, the catch-up drops (lazily) the ones that lost either. `valid`
/// is false after the window was made again; the next catch-up builds the list from the slots.
#[derive(Default)]
struct AnimSlots {
    valid: bool,
    list: Vec<u32>,
    member: Vec<bool>,
    /// RD80-CPU-3: bumped whenever a slot gains or loses its lists-and-sprites state or its sprites change, or the window is made again (what the
    /// catch-up's scan reads besides the visibility).
    gen: u64,
    /// The last full scan of the catch-up: (the sprites the texture was behind with, `gen`, the visible bitmap's stamp) -> the sprite bits the visible
    /// sections sample. The same three again give the same answer (a sprite nobody shows stays behind for good, and the scan then went over every
    /// water and lava section of the window every frame).
    seen: Option<(u64, u64, VisStamp, u64)>,
    /// RD80-MOVE: per animated sprite (bit), the slots that have a list and sample it (a superset: a slot that lost the sprite leaves its list when a scan
    /// comes across it), and per slot the bits it is in the lists of (so that it is in each once). Kept in step by `refresh_slot_to` while `valid`.
    by_bit: Vec<Vec<u32>>,
    bits_of: Vec<u64>,
}

/// Resident pass lists (`TerrainSink::wants_slot_table`): what the opaque pass needs about the slots, kept in step by `refresh_slot_to`, so that the pass
/// is made from bitmaps (the visible slots AND the slots the section graph reached AND the slots with a list) and the sink keeps the slots' handles, instead
/// of a loop over the layer's list that reads every visible slot.
#[derive(Default)]
struct SlotLog {
    /// The sink keeps the slot table (asked at `with_sink` / `replace_sink`).
    on: bool,
    /// The window was made again with this many slots since the sink was told.
    reset: Option<usize>,
    /// Slots whose lists changed since the sink was told (in order; only while `on`).
    changes: Vec<crate::terrain_sink::SlotLists>,
    /// Per layer: the slots with a list (`lists[layer] != 0`).
    present: [Vec<u64>; 2],
    /// The slots whose section's geometry leaves its box (`graph.spill != 0`): the section graph may count them reached through a neighbour.
    spill: Vec<u64>,
    /// The pass' bitmap (scratch).
    out: Vec<u64>,
}

impl SlotLog {
    fn resize(&mut self, slots: usize) {
        let words = slots.div_ceil(64);
        for v in self.present.iter_mut().chain(std::iter::once(&mut self.spill)) {
            v.clear();
            v.resize(words, 0);
        }
        self.changes.clear();
        self.reset = self.on.then_some(slots);
    }

    fn put(bits: &mut [u64], i: usize, on: bool) {
        if let Some(w) = bits.get_mut(i >> 6) {
            *w = *w & !(1 << (i & 63)) | u64::from(on) << (i & 63);
        }
    }

    /// Slot `i` had the lists `old` and has `new`.
    fn set_lists(&mut self, i: usize, old: [u32; 2], new: [u32; 2]) {
        for (bits, &id) in self.present.iter_mut().zip(new.iter()) {
            Self::put(bits, i, id != 0);
        }
        if self.on && old != new {
            self.changes.push(crate::terrain_sink::SlotLists { slot: i as u32, lists: new });
        }
    }
}

impl Slot {
    /// The slot has a display list (in either layer) and animated sprites among its layers' sprites.
    fn has_list_and_anim(&self) -> bool {
        (self.lists[0] | self.lists[1]) != 0 && (self.anim[0] | self.anim[1]) != 0
    }
}

/// PERF-GEN-3: one bit per slot (the window's order): the section the slot holds is visible by the mesh queue's flags (`MeshQueue::is_visible`),
/// made from the queue's per-column masks (`prepare_visibility`) so that a pass loop over the sorted slots tests a bit (8 KB at RD 32, in the
/// first-level cache) before it reads the slot, instead of a slot (a cache miss) and a table entry per section. Made again only when the flags, the
/// slots' origins or the window changed since (`stamp`).
#[derive(Default)]
struct VisBits {
    bits: Vec<u64>,
    stamp: Option<VisStamp>,
    /// `prepare_visibility` ran for the next `render_pass` call (which uses the bits and clears this).
    ready: bool,
    /// Tests: how often the whole bitmap was made (the others were brought up to date from the change log).
    #[cfg(test)]
    full: u32,
}

/// PERF-1: the slots that have a display list in a layer, in `sorted` order (what `render_pass` and `chunk_counts` walk instead of every slot of the
/// window). `rank` is each slot's position in `sorted`; `by_layer[l]` holds the slots whose `lists[l]` is not 0, ascending by rank. Made from `sorted`
/// when it is invalid (the window or the sort changed) and patched by `refresh_slot` when a slot's lists appear or go.
#[derive(Default)]
struct Listed {
    valid: bool,
    rank: Vec<u32>,
    by_layer: [Vec<usize>; 2],
}

/// PERF-STREAM-2 (the performance layer): the re-sort of the window every 4 blocks moved, and the lists made from its order, on a worker thread.
///
/// The order is what `distance_sort` makes of the order before it and the slots' distances to the camera of the trigger, the same on a worker as on the
/// frame thread; it only reaches `sorted` (and `listed`) a frame or three later, the frames in between draw the order before (the camera has moved a
/// few centimetres by then). The slots' origins are recycled on the frame thread as before, at the trigger, before the worker's snapshot; no second
/// trigger is made while a job is out. A slot whose lists appear or go while the job runs is patched into the finished lists when they are taken.
#[derive(Default)]
struct AsyncSort {
    on: bool,
    worker: Option<SortWorker>,
    /// A job is out (its answer is not taken yet).
    in_flight: bool,
    /// The window's generation (`reload` bumps it): an answer made for another window is dropped.
    gen: u64,
    /// The slots whose "has a list in layer l" changed since the last job was made (`refresh_slot`; only while `mask_valid`): the next job's changes, and
    /// the patch of the answer of the one out.
    changed: Vec<usize>,
    /// The bits "has a list in layer l" of each slot as the worker has them (the last job's snapshot).
    sent_mask: Vec<u8>,
    /// CPU-2: the worker's copy of `sent_mask` is current (it is made again by the next job when not: a new window or worker).
    mask_valid: bool,
    /// CPU-2: the worker's last order is `sorted` (the answer was taken and `sorted` was not written since), so a job need not carry it.
    order_synced: bool,
}

struct SortWorker {
    tx: std::sync::mpsc::Sender<SortJob>,
    rx: std::sync::mpsc::Receiver<SortDone>,
}

struct SortJob {
    gen: u64,
    cam: (f64, f64, f64),
    /// Each slot's origin (indexed by slot) and bits "has a list in layer l".
    origins: SortOrigins,
    mask: SortMask,
    /// `sorted` as it was (None: the worker's last order is it).
    order: Option<Vec<usize>>,
}

/// CPU-2: where the worker gets the slots' origins: from the window's axes (the slot index is `(z * rows + y) * count_x + x`), or as a list.
enum SortOrigins {
    Axes { xs: Vec<i32>, zs: Vec<i32>, sy_min: i32, rows: i32 },
    Full(Vec<(i32, i32, i32)>),
}

/// CPU-2: the slots' bits "has a list in layer l": all of them, or the ones that changed since the job before.
enum SortMask {
    Full(Vec<u8>),
    Patch(Vec<(u32, u8)>),
}

/// What the sort worker keeps between jobs.
#[derive(Default)]
struct SortState {
    origins: Vec<(i32, i32, i32)>,
    mask: Vec<u8>,
    order: Vec<usize>,
}

struct SortDone {
    gen: u64,
    order: Vec<usize>,
    rank: Vec<u32>,
    by_layer: [Vec<usize>; 2],
}

/// Whether the re-sort may run on a worker (`MC_SORT_ASYNC=0`: never, for A/B runs).
#[cfg(feature = "perf-layer")]
pub fn async_sort_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var("MC_SORT_ASYNC").is_ok_and(|v| v == "0"))
}

/// The worker's job: the slots' distances in the order before, the sort of them, and the lists of the slots that have geometry.
fn run_sort_job(job: SortJob, state: &mut SortState, dist: &mut Vec<(f64, usize)>, tmp: &mut Vec<(f64, usize)>) -> SortDone {
    let SortJob { gen, cam, origins, mask, order } = job;
    match origins {
        SortOrigins::Full(v) => state.origins = v,
        SortOrigins::Axes { xs, zs, sy_min, rows } => {
            state.origins.clear();
            for &z in &zs {
                for y in 0..rows {
                    state.origins.extend(xs.iter().map(|&x| (x, (sy_min + y) * 16, z)));
                }
            }
        }
    }
    match mask {
        SortMask::Full(v) => state.mask = v,
        SortMask::Patch(changes) => {
            for (i, bits) in changes {
                state.mask[i as usize] = bits;
            }
        }
    }
    if let Some(o) = order {
        state.order = o;
    }
    let (origins, mask, order) = (&state.origins, &state.mask, &mut state.order);
    dist.clear();
    dist.extend(order.iter().map(|&s| (sort_distance(origins[s], cam), s)));
    distance_sort(dist, tmp);
    let mut rank = vec![0u32; dist.len()];
    let mut by_layer: [Vec<usize>; 2] = [Vec::new(), Vec::new()];
    for (i, &(_, s)) in dist.iter().enumerate() {
        order[i] = s;
        rank[s] = i as u32;
        for (layer, v) in by_layer.iter_mut().enumerate() {
            if mask[s] >> layer & 1 != 0 {
                v.push(s);
            }
        }
    }
    SortDone { gen, order: order.clone(), rank, by_layer }
}

/// `DistanceChunkSorter`'s distance of a slot with `origin` to the camera.
#[inline]
fn sort_distance(o: (i32, i32, i32), cam: (f64, f64, f64)) -> f64 {
    let (x, y, z) = (o.0 as f64 + 8.0 + -cam.0, o.1 as f64 + 8.0 + -cam.1, o.2 as f64 + 8.0 + -cam.2);
    x * x + y * y + z * z
}

fn spawn_sort_worker() -> Option<SortWorker> {
    let (tx, jobs) = std::sync::mpsc::channel::<SortJob>();
    let (done_tx, rx) = std::sync::mpsc::channel::<SortDone>();
    std::thread::Builder::new()
        .name("sort-worker".into())
        .spawn(move || {
            let (mut dist, mut tmp) = (Vec::new(), Vec::new());
            let mut state = SortState::default();
            while let Ok(job) = jobs.recv() {
                if done_tx.send(run_sort_job(job, &mut state, &mut dist, &mut tmp)).is_err() {
                    break;
                }
            }
        })
        .ok()?;
    Some(SortWorker { tx, rx })
}

static DRAW_LISTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// `draw_lists` (PERF-1): the passes and the counts walk the lists of the slots that have geometry; off, every slot of the window as before.
pub fn set_draw_lists(on: bool) {
    DRAW_LISTS.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn draw_lists() -> bool {
    DRAW_LISTS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Resident pass lists: `MC_CP3_OFF=slotlists` (a comma list, as the other CP3 kill switches) draws the opaque pass from the game's list as before.
fn slot_lists_on() -> bool {
    !crate::cp3_switch::off("slotlists")
}

/// `MC_GFX_DIFF=slot_lists`: the opaque pass is made from the game's list while this is off (the table the sink keeps stays current either way).
static SLOT_LISTS_PASS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// Opaque passes made from bitmaps, and the sections they drew (the counts of the diff).
pub static BIT_PASSES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static BIT_SECTIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The picture gate's switch: whether the opaque pass may be made from bitmaps.
pub fn set_slot_lists_pass(on: bool) {
    SLOT_LISTS_PASS.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// PERF-1: `MC_LIST_CHECK=1` compares every pass's slot list with the scan of the whole window it replaces (the slots, in order) and panics on a difference.
fn list_check() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MC_LIST_CHECK").is_some_and(|v| v != "0"))
}

/// Tests: the recycled slots take the full `replace` instead of `blank_slot` (the reference the fast path is compared with).
#[cfg(test)]
static BLANK_SLOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[inline]
fn blank_slow() -> bool {
    #[cfg(test)]
    {
        BLANK_SLOW.load(std::sync::atomic::Ordering::Relaxed)
    }
    #[cfg(not(test))]
    {
        false
    }
}

/// SOD-6: the walks of the section graph (`section_graph`): the one the frame uses, the worker that makes the next, and the changes since.
#[derive(Default)]
struct GraphRun {
    worker: Option<crate::section_graph::Worker>,
    /// The walk on the main thread (`section_graph::sync`).
    walk: crate::section_graph::Walk,
    /// The copy of the window the main-thread walk keeps (jobs for it always carry every slot).
    sync_mirror: crate::section_graph::WindowMirror,
    /// The newest finished walk, and whether the frame being drawn uses it.
    done: Option<crate::section_graph::Done>,
    used: bool,
    /// The count of changes and the window's layout number (see `section_graph::Job`).
    seq: u64,
    epoch: u64,
    /// The changes that can open a line of sight (a section whose blocking quads changed or went), as (count, slot), since the oldest walk that
    /// may still be used.
    opened: Vec<(u64, usize)>,
    /// When the last walk was handed to the worker.
    sent: Option<std::time::Instant>,
    /// RENDER-AUDIT: the watch on the walk and the sink.
    audit: Audit,
    /// CPU-2: the slots the worker's copy of the window lacks (see `MirrorLog`).
    mirror: MirrorLog,
}

/// CPU-2: which slots changed (origin, or the section data a walk reads: the layer-0 list and the graph entry) since the last job was made, so that the
/// worker, which keeps its own copy of the window (`section_graph::WindowMirror`), is sent those and not every slot. `full`: the worker has none (or
/// an out of date one): the next job carries them all.
struct MirrorLog {
    full: bool,
    bits: Vec<u64>,
    list: Vec<u32>,
}

impl Default for MirrorLog {
    fn default() -> Self {
        MirrorLog { full: true, bits: Vec::new(), list: Vec::new() }
    }
}

impl MirrorLog {
    #[inline]
    fn mark(&mut self, i: usize) {
        if self.full {
            return;
        }
        let (w, b) = (i >> 6, 1u64 << (i & 63));
        if let Some(word) = self.bits.get_mut(w) {
            if *word & b == 0 {
                *word |= b;
                self.list.push(i as u32);
            }
        }
    }

    /// The worker's copy is made again by the next job (`slots`: the window's size).
    fn reset(&mut self, slots: usize) {
        self.full = true;
        self.list.clear();
        self.bits.clear();
        self.bits.resize(slots.div_ceil(64), 0);
    }
}

/// RENDER-AUDIT: what the renderer keeps to check, while it runs, that the section graph does not hide a section a segment from the eye reaches, and to
/// heal the sections the sink lost.
#[derive(Default)]
struct Audit {
    /// The xorshift state of the sampling (0: not started).
    rng: u64,
    /// Frames with a walk that held (the audit looks at every third).
    frames: u64,
    /// The graph is left out of the frames until then: the audit caught a walk hiding a section it reaches.
    off_until: Option<std::time::Instant>,
    /// Sections checked, and walks caught.
    checked: u64,
    violations: u64,
    /// The last time a violation went to the flight recorder.
    logged: Option<std::time::Instant>,
    /// The sections the sink lost that were meshed again, and when.
    healed: HashMap<(i32, i32, i32), std::time::Instant>,
    healed_total: u64,
    /// The last frame's opaque pass: sections listed, left out by the graph, left out by the fog.
    last: [u64; 3],
}

/// How long the graph is left out after the audit caught it.
const AUDIT_OFF: std::time::Duration = std::time::Duration::from_secs(10);

/// SOD-6: the camera of a frame's terrain passes as the section graph needs it (`WorldRenderer::set_graph_view`).
#[derive(Clone, Copy, Debug)]
pub struct GraphView {
    /// The eye: the origin of the inverse model-view (`occlusion::eye_from_matrix`).
    pub eye: [f64; 3],
    /// The near plane's reach (`section_graph::near_radius`).
    pub radius: f64,
    pub frustum: crate::frustum::Frustum,
}

/// RD80-MEM-1: `MC_FAR_KEEP_CULL=1` keeps the occlusion faces and the graph's components of far sections too (the A side of the memory A/B).
fn far_keeps_cull() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MC_FAR_KEEP_CULL").is_some_and(|v| v != "0"))
}

/// Whether the sections' drawn faces are collected (`occlusion::FaceMasks`): for C1's occlusion culling or SOD-6's section graph.
fn wants_faces() -> bool {
    crate::occlusion::enabled() || crate::section_graph::wanted()
}

/// `WorldRenderer`: the compiled sections and the camera-centred window over them.
pub struct WorldRenderer {
    atlas: Texture,
    atlas_anim: i32,
    /// The mip levels below the base the sink's atlas was given (F5; 0 = none).
    mip_levels: u32,
    /// PERF C2: the mip regions of the animated sprites' strip frames, made once (cleared when the atlas is fed again).
    sprite_mips: crate::atlas_mip::SpriteMipCache,
    sections: HashMap<(i32, i32, i32), SectionHandle>,
    /// SOD-8: the animated sprites of the sections' layers (see `Slot::anim`).
    section_anim: HashMap<(i32, i32, i32), [u64; 2]>,
    /// The sections whose translucent layer holds stained glass (`CompiledChunk::tint_glass`).
    tint_glass: std::collections::HashSet<(i32, i32, i32)>,
    /// The translucent sort (`translucent_sort`): the sections whose translucent layer is sorted, and the worker that sorts them again.
    tsort: TranslucentSort,
    /// SOD-8: the animated sprites the frame's block particles sample (`set_extra_sprites`).
    extra_sprites: u64,
    /// PERF-GEN: the slots with a list and animated sprites (see [`AnimSlots`]).
    anim_slots: AnimSlots,
    /// Where the compiled sections live and are drawn from (slice VK8): the display lists (`GlTerrainSink`).
    sink: Box<dyn TerrainSink>,
    /// The visible sections of the pass being made (kept between frames to spare the allocation).
    pass_scratch: Vec<SectionDraw>,
    /// The translucent pass' sort keys (`render_pass`): the squared distance of each section, made once per section instead of twice per comparison.
    wsort_cache: WSortCache,
    /// Tests: the full detail ring the passes follow instead of the process-wide one (`lod_ring::current`).
    #[cfg(test)]
    ring_test: Option<std::sync::Arc<crate::lod_ring::Ring>>,
    /// The camera, fog and lightmap of the pass, for a sink that wants them (`set_view`).
    view: Option<ViewState>,
    /// The colour mask of the water's depth pass is off (`set_depth_only`).
    depth_only: bool,
    view_distance: i32,
    count_x: i32,
    count_z: i32,
    /// WG-D6: the sections of a column the window holds: the lowest section index and how many (vanilla 0 and 16; a world with bands has its
    /// bounds' sections).
    sy_min: i32,
    sy_count: i32,
    /// `chunks`, indexed `(z * sy_count + y) * count_x + x` (y counted from `sy_min`).
    slots: Vec<Slot>,
    /// RD80-1: per window column (`z * count_x + x`) how many of its slots hold a drawable mesh (`Slot::lists` not `[0; 2]`), kept by `refresh_slot_to`: `column_meshed` reads one number
    /// instead of 16 slots, and `meshed_gen` moves whenever a column starts or stops having a mesh (the distant terrain's cover mask is made again only then).
    col_listed: Vec<u16>,
    meshed_gen: u64,
    /// `sortedChunks`: slot indices, kept between sorts (a stable sort starts from the last order).
    sorted: Vec<usize>,
    /// PERF-STREAM: the sort's scratch (each slot's distance, the merge buffer), kept between sorts.
    sort_dist: Vec<(f64, usize)>,
    sort_tmp: Vec<(f64, usize)>,
    /// PERF-1: the slots with a list in each layer, in `sorted` order.
    listed: Listed,
    /// PERF-GEN-3: the visible-section bitmap of the slots (see [`VisBits`]).
    vis: VisBits,
    /// Resident pass lists (see [`SlotLog`]).
    slot_log: SlotLog,
    /// PERF-STREAM-2: the re-sort on a worker thread (off unless `set_async_sort`).
    async_sort: AsyncSort,
    prev_cam: (f64, f64, f64),
    /// The slots have been sorted round the camera since the window was (re)made: their origins say which sections the window
    /// holds (`in_window`). False until the first `render_pass`.
    window_sorted: bool,
    /// `occlusion::Source::mask_epoch`: a number nobody else has had, made again whenever what `masks` answers may change.
    mask_epoch: u64,
    /// `occlusion::Source::window_epoch`: made again when the window moves or is made again or the world is replaced (CULL-FARM).
    win_epoch: u64,
    /// `occlusion::Source::section_version`: made again for a section when what `masks` answers for it changes (CULL-FARM); a section never changed has none (0).
    sec_ver: HashMap<(i32, i32, i32), u64>,
    /// Occlusion culling (`occlusion`): the faces each section's layer-0 list draws, made when the list is (re)made, and the
    /// atlas' opaque texels they are judged by. Empty and None while the culling is off.
    occ: HashMap<(i32, i32, i32), std::sync::Arc<crate::occlusion::FaceMasks>>,
    /// CULL-ASYNC: the worker thread that makes the occlusion proofs of `be_cheap_culling`, and its mirror of `occ` (see `cull_async`).
    cull: Option<crate::cull_async::Handle>,
    opaque: Option<std::sync::Arc<crate::occlusion::OpaqueMap>>,
    /// SOD-6 (`section_graph`): the graph data of each section's lists, made when they are (re)made while the graph is wanted.
    graph: HashMap<(i32, i32, i32), crate::section_graph::Entry>,
    /// SOD-6b: the seam rule `graph`'s data was made under (`section_graph::seams_open`) and its generation.
    graph_seams: bool,
    graph_seams_gen: u64,
    /// SOD-6: the camera of the next frame's passes (None: no graph this frame), the walk of the frame's first pass, and whether that walk
    /// holds for the frame's passes.
    graph_view: Option<GraphView>,
    /// LOWEND-FOG: the sections the frame's terrain passes leave out because they are wholly past the fog end (`fog_cull`).
    fog_cull: Option<crate::fog_cull::Plan>,
    /// GFXFIX-3: the sink was last given dynamic lights (so an empty frame tells it to stop).
    dyn_lights_sent: bool,
    walk: GraphRun,
    /// A live world (not a viewed scene): a slot that `sortChunks` gives another origin is blank until its section is compiled again
    /// (`RenderChunk.setOrigin` -> `reset()`, `markDirty()`), whatever the port still holds for that position (slice P6-7).
    reset_recycled: bool,
    /// The sections of the slots `sort_chunks` recycled since the last `take_recycled` (with `reset_recycled`).
    recycled: Vec<(i32, i32, i32)>,
    /// C7 (`toroidal_window`): the origins `sort_chunks` last gave the window's columns and rows.
    torus: Torus,
}

/// C7: the window is a torus: slot `(x, y, z)` holds the column whose chunk x is `x` modulo the window's width (and z likewise), so the origin of a
/// slot is `(xs[x], sy * 16, zs[z])`. Moving the camera changes the origin of only the columns / rows that enter at one edge; keeping the last
/// origins of the axes lets `sort_chunks` visit just those slots instead of the whole window (`sort_chunks_scan` is the full scan).
#[derive(Default)]
struct Torus {
    xs: Vec<i32>,
    zs: Vec<i32>,
}

/// The window key of a render distance in chunks (VK-RD, the Vulkan renderer's `render_distance`): [`WINDOW_CUSTOM`] plus the chunks. The keys
/// below it are the game's presets 0..=3 (`GameOptions.viewDistance`); see `GameOptions::window_key`.
pub const WINDOW_CUSTOM: i32 = 100;

/// `WorldRenderer.reload`'s window size: `64 << 3 - viewDistance` blocks (at most 400), `/ 16 + 1` chunks. A custom render distance (a key from
/// [`WINDOW_CUSTOM`] on) is a window of the same shape without the 400 blocks cap: `2 * chunks + 1`.
pub fn chunk_count(view_distance: i32) -> i32 {
    if view_distance >= WINDOW_CUSTOM {
        return 2 * (view_distance - WINDOW_CUSTOM) + 1;
    }
    let mut n = 64i32 << (3 - view_distance);
    if n > 400 {
        n = 400;
    }
    n / 16 + 1
}

impl WorldRenderer {
    /// Uploads the atlas (at animation tick `anim`) and compiles the given sections' lists.
    pub fn new(atlas: &Atlas, anim: i32, view_distance: i32, meshes: &[CompiledChunk]) -> Self {
        Self::with_sink(atlas, anim, view_distance, meshes, Box::<GlTerrainSink>::default())
    }

    /// `new` with the terrain drawn through another sink (slice VK8).
    pub fn with_sink(atlas: &Atlas, anim: i32, view_distance: i32, meshes: &[CompiledChunk], sink: Box<dyn TerrainSink>) -> Self {
        let mut r = Self {
            atlas: atlas.upload(anim),
            atlas_anim: anim,
            mip_levels: 0,
            sprite_mips: Default::default(),
            sections: HashMap::with_capacity_and_hasher(meshes.len(), Default::default()),
            section_anim: HashMap::default(),
            tint_glass: Default::default(),
            tsort: TranslucentSort::default(),
            extra_sprites: 0,
            anim_slots: AnimSlots::default(),
            sink,
            pass_scratch: Vec::new(),
            wsort_cache: WSortCache::default(),
            #[cfg(test)]
            ring_test: None,
            view: None,
            depth_only: false,
            view_distance: -1,
            count_x: 0,
            count_z: 0,
            sy_min: 0,
            sy_count: 16,
            slots: Vec::new(),
            col_listed: Vec::new(),
            meshed_gen: next_mask_epoch(),
            sorted: Vec::new(),
            sort_dist: Vec::new(),
            sort_tmp: Vec::new(),
            listed: Listed::default(),
            vis: VisBits::default(),
            slot_log: SlotLog::default(),
            async_sort: AsyncSort::default(),
            prev_cam: (-9999.0, -9999.0, -9999.0),
            window_sorted: false,
            mask_epoch: next_mask_epoch(),
            win_epoch: next_mask_epoch(),
            sec_ver: HashMap::default(),
            occ: HashMap::default(),
            cull: crate::cull_async::enabled().then(crate::cull_async::Handle::new),
            opaque: wants_faces().then(|| std::sync::Arc::new(crate::occlusion::OpaqueMap::from_atlas(atlas))),
            graph: HashMap::default(),
            graph_seams: crate::section_graph::seams_open(),
            graph_seams_gen: crate::section_graph::seams_generation(),
            graph_view: None,
            fog_cull: None,
            dyn_lights_sent: false,
            walk: GraphRun::default(),
            reset_recycled: false,
            recycled: Vec::new(),
            torus: Torus::default(),
        };
        r.feed_atlas(atlas, Some(anim));
        // (WG-D6: a sink that outlives a world is told this one's rows, vanilla's until the game says otherwise)
        r.sink.set_section_range(0, 16);
        r.slot_log.on = r.sink.wants_slot_table() && slot_lists_on();
        r.reload(view_distance);
        for m in meshes {
            r.replace(m.key, Some(m));
        }
        r
    }

    /// Hands the atlas pixels to a sink that draws without a GL texture: the frame of every animated sprite at tick `anim`, or the first frames
    /// (`None`). A sink that wants mip levels (F5) gets the atlas with its chain, made per tile (`atlas_mip.rs`).
    fn feed_atlas(&mut self, atlas: &Atlas, anim: Option<i32>) {
        if !self.sink.wants_view() {
            return;
        }
        self.sink.atlas_opaque(atlas.width as u32, atlas.height as u32, &crate::occlusion::opaque_rects(atlas));
        self.sink.atlas_emissive(&crate::shine::emissive_mask(atlas));
        self.sprite_mips.clear();
        let levels = atlas.mip_level_cap(self.sink.mip_levels());
        if levels > 0 {
            let mips = match anim {
                Some(a) => atlas.mipped(|s| s.frame_at(a), levels),
                None => atlas.mipped(|s| &s.frames[0], levels),
            };
            self.mip_levels = levels;
            self.sink.atlas_mipped(atlas.width as u32, atlas.height as u32, &mips);
            return;
        }
        self.mip_levels = 0;
        let i = match anim {
            Some(a) => atlas.image(a),
            None => atlas.first_frames_image(),
        };
        self.sink.atlas_image(i.width, i.height, &i.rgba);
    }

    /// `reload()`: the window for a view distance; every slot at its first origin, the sort in array order.
    fn reload(&mut self, view_distance: i32) {
        self.view_distance = view_distance;
        self.count_x = chunk_count(view_distance);
        self.count_z = self.count_x;
        let n = (self.count_x * self.sy_count * self.count_z) as usize;
        self.slots.clear();
        self.listed.valid = false;
        self.anim_slots.valid = false;
        self.anim_slots.gen += 1;
        self.slot_log.resize(n);
        for i in 0..n as i32 {
            let x = i % self.count_x;
            let y = i / self.count_x % self.sy_count + self.sy_min;
            let z = i / (self.count_x * self.sy_count);
            self.slots.push(Slot { origin: (x * 16, y * 16, z * 16), lists: [0; 2], anim: [0; 2], graph: Default::default() });
        }
        self.walk.mirror.reset(n);
        self.col_listed.clear();
        self.col_listed.resize((self.count_x * self.count_z).max(0) as usize, 0);
        self.meshed_gen = next_mask_epoch();
        for i in 0..self.slots.len() {
            self.refresh_slot(i);
        }
        self.sorted = (0..n).collect();
        self.listed.valid = false;
        self.async_sort.gen += 1;
        self.async_sort.changed.clear();
        self.async_sort.mask_valid = false;
        self.async_sort.order_synced = false;
        self.prev_cam = (-9999.0, -9999.0, -9999.0);
        self.window_sorted = false;
        self.bump_window();
        self.walk.epoch += 1;
        self.recycled.clear();
        // (the slots' first origins: slot `(x, y, z)` at `(x * 16, y * 16, z * 16)`)
        self.torus.xs.clear();
        self.torus.xs.extend((0..self.count_x).map(|x| x * 16));
        self.torus.zs.clear();
        self.torus.zs.extend((0..self.count_z).map(|z| z * 16));
    }

    /// WG-D6: the sections of a column the window holds (`min_sy` and how many): the world's bounds (vanilla 0 and 16). A change starts the window
    /// over (`reload`); the compiled sections stay and are found again by their keys.
    pub fn set_section_range(&mut self, min_sy: i32, count: i32) {
        let count = count.max(1);
        if (min_sy, count) == (self.sy_min, self.sy_count) {
            return;
        }
        self.sy_min = min_sy;
        self.sy_count = count;
        self.sink.set_section_range(min_sy, count);
        self.reload(self.view_distance);
    }

    /// The sections of a column the window holds: `(lowest index, how many)`.
    pub fn section_range(&self) -> (i32, i32) {
        (self.sy_min, self.sy_count)
    }

    /// The index of the slot the window keeps section `key` in (the slot may hold another section: compare its origin).
    #[inline]
    fn slot_index(&self, key: (i32, i32, i32)) -> Option<usize> {
        let y = key.1.wrapping_sub(self.sy_min);
        if self.count_x <= 0 || y < 0 || y >= self.sy_count {
            return None;
        }
        Some(((key.2.rem_euclid(self.count_z) * self.sy_count + y) * self.count_x + key.0.rem_euclid(self.count_x)) as usize)
    }

    /// Slice P6-7: whether a slot that `sortChunks` moves to another position is blank until that section is compiled again, as
    /// vanilla's `RenderChunk.setOrigin` makes it (live worlds). Off (the default): the slot shows what the port has for the new position.
    pub fn set_reset_recycled(&mut self, on: bool) {
        self.reset_recycled = on;
    }

    /// The sections of the slots `sort_chunks` recycled since the last call (`setOrigin` -> `markDirty()`): the caller resets their flags
    /// and marks the loaded ones dirty.
    pub fn take_recycled(&mut self) -> Vec<(i32, i32, i32)> {
        std::mem::take(&mut self.recycled)
    }

    /// The slot's copy of its section's lists (see `Slot::lists`).
    fn refresh_slot(&mut self, i: usize) {
        let o = self.slots[i].origin;
        let key = (o.0 >> 4, o.1 >> 4, o.2 >> 4);
        let new = self.sections.get(&key).map_or([0; 2], |l| l.0);
        self.refresh_slot_to(i, new, Some(key));
    }

    /// [`Renderer::refresh_slot`] with the section's lists given (`key`: where the animation and graph copies come from; `None`: the section has
    /// no mesh at all, so the slot gets none of them and no map is asked).
    fn refresh_slot_to(&mut self, i: usize, new: [u32; 2], key: Option<(i32, i32, i32)>) {
        let (was_anim, old_anim) = (self.slots[i].has_list_and_anim(), self.slots[i].anim);
        let old = self.slots[i].lists;
        self.slots[i].lists = new;
        self.slot_log.set_lists(i, old, new);
        if (old != [0; 2]) != (new != [0; 2]) {
            // (the slot index is `(z * sy_count + y) * count_x + x`)
            let (cx, per) = (self.count_x as usize, (self.sy_count * self.count_x) as usize);
            let col = i / per * cx + i % cx;
            if let Some(n) = self.col_listed.get_mut(col) {
                let gained = new != [0; 2];
                *n = if gained { *n + 1 } else { *n - 1 };
                // (the column's first mesh, or its last one gone)
                if (gained && *n == 1) || (!gained && *n == 0) {
                    self.meshed_gen = next_mask_epoch();
                }
            }
        }
        if self.async_sort.mask_valid && ((old[0] != 0) != (new[0] != 0) || (old[1] != 0) != (new[1] != 0)) {
            self.async_sort.changed.push(i);
        }
        if self.listed.valid {
            // PERF-1: the slot enters or leaves the layer's list at its place in the order
            // (PERF-STREAM-2: with the re-sort on a worker a slot that loses its list stays in the layer's list, which the passes skip as they skip
            // any slot without one (a recycled window takes hundreds of slots out at once, each a move of the tail); it leaves with the next order)
            let lazy = self.async_sort.on;
            let Listed { rank, by_layer, .. } = &mut self.listed;
            for (layer, v) in by_layer.iter_mut().enumerate() {
                let (was, now) = (old[layer] != 0, new[layer] != 0);
                if was != now {
                    let r = rank[i];
                    let at = v.partition_point(|&s| rank[s] < r);
                    if now {
                        if v.get(at) != Some(&i) {
                            v.insert(at, i);
                        }
                    } else if !lazy {
                        debug_assert_eq!(v[at], i);
                        v.remove(at);
                    }
                }
            }
        }
        match key {
            Some(key) => {
                self.slots[i].anim = self.section_anim.get(&key).copied().unwrap_or([0; 2]);
                self.slots[i].graph = self.graph.get(&key).cloned().unwrap_or_default();
            }
            None => {
                self.slots[i].anim = [0; 2];
                self.slots[i].graph = Default::default();
            }
        }
        SlotLog::put(&mut self.slot_log.spill, i, self.slots[i].graph.spill != 0);
        if was_anim != self.slots[i].has_list_and_anim() || old_anim != self.slots[i].anim {
            self.anim_slots.gen += 1;
        }
        self.walk.mirror.mark(i);
        if self.anim_slots.valid && self.slots[i].has_list_and_anim() && !std::mem::replace(&mut self.anim_slots.member[i], true) {
            self.anim_slots.list.push(i as u32);
        }
        if self.anim_slots.valid && self.slots[i].has_list_and_anim() {
            let has = self.slots[i].anim[0] | self.slots[i].anim[1];
            let mut add = has & !self.anim_slots.bits_of[i];
            self.anim_slots.bits_of[i] |= add;
            while add != 0 {
                self.anim_slots.by_bit[add.trailing_zeros() as usize].push(i as u32);
                add &= add - 1;
            }
        }
    }

    /// PERF-GEN: makes [`AnimSlots`] from the slots if the window was made again since.
    fn ensure_anim_slots(&mut self) {
        if self.anim_slots.valid {
            return;
        }
        let AnimSlots { list, member, valid, by_bit, bits_of, .. } = &mut self.anim_slots;
        list.clear();
        member.clear();
        member.extend(self.slots.iter().map(Slot::has_list_and_anim));
        list.extend(member.iter().enumerate().filter(|&(_, &m)| m).map(|(i, _)| i as u32));
        by_bit.iter_mut().for_each(Vec::clear);
        by_bit.resize_with(64, Vec::new);
        bits_of.clear();
        bits_of.resize(self.slots.len(), 0);
        for &s in list.iter() {
            let slot = &self.slots[s as usize];
            let has = slot.anim[0] | slot.anim[1];
            bits_of[s as usize] = has;
            let mut b = has;
            while b != 0 {
                by_bit[b.trailing_zeros() as usize].push(s);
                b &= b - 1;
            }
        }
        *valid = true;
    }

    /// `WorldRenderer.reload()` for the current view distance: the window and the sort start over.
    pub fn reset_window(&mut self) {
        self.reload(self.view_distance);
    }

    /// `Minecraft.setWorld`'s `renderGlobal.setWorldAndLoadRenderers` for another world (a dimension change): every compiled section of
    /// the old world is dropped (its display lists freed), the window and the sort start over.
    pub fn clear_world(&mut self) {
        self.bump_window();
        if let Some(h) = self.cull.as_ref() {
            h.clear();
        }
        self.sec_ver.clear();
        self.occ.clear();
        self.graph.clear();
        for (key, handle) in self.sections.drain() {
            self.sink.remove_section(key, handle);
        }
        self.section_anim.clear();
        self.tint_glass.clear();
        self.tsort.entries.clear();
        self.tsort.quiet = None;
        self.reload(self.view_distance);
    }

    /// LIVE-GFX (`terrain_path` changed while the game runs): the sections go to another sink. Every compiled section is dropped from the old one
    /// and the atlas is fed to the new one from its first frames (the caller starts the animations over and compiles the sections again).
    pub fn replace_sink(&mut self, sink: Box<dyn TerrainSink>, atlas: &Atlas) {
        self.clear_world();
        self.sink = sink;
        // (the new sink has no slot table: the window is made again for it, every slot without lists, as `clear_world` left them)
        self.slot_log.on = self.sink.wants_slot_table() && slot_lists_on();
        self.slot_log.resize(self.slots.len());
        // (the sort worker converts with the sink's converter: the next one is made with the new sink's)
        self.tsort.worker = None;
        self.reset_atlas_first_frames(atlas);
    }

    /// The atlas at another animation tick (a scene pins the animated sprites' frames).
    pub fn set_atlas(&mut self, atlas: &Atlas, anim: i32) {
        if anim == self.atlas_anim {
            return;
        }
        self.atlas_anim = anim;
        unsafe { gl::DeleteTextures(1, &self.atlas.0) };
        self.atlas = atlas.upload(anim);
        crate::anim_lazy::refed(self.atlas);
        self.feed_atlas(atlas, Some(anim));
    }

    /// The atlas as the stitcher uploads it (frame 0 of every sprite): a live game starts here and animates from it
    /// (`AtlasAnimator`); a pinned scene replaces it through `set_atlas`.
    pub fn reset_atlas_first_frames(&mut self, atlas: &Atlas) {
        unsafe { gl::DeleteTextures(1, &self.atlas.0) };
        self.atlas = atlas.upload_first_frames();
        crate::anim_lazy::refed(self.atlas);
        self.atlas_anim = i32::MIN;
        self.feed_atlas(atlas, None);
    }

    /// A scene with `animated_textures` off: the atlas at the frames the stitcher uploads (a no-op when it already is, so the per-frame pin costs nothing).
    pub fn pin_first_frames(&mut self, atlas: &Atlas) {
        if self.atlas_anim != i32::MIN {
            self.reset_atlas_first_frames(atlas);
        }
    }

    /// A resource reload (`TextureManager.reload` makes the blocks atlas again from the packs): the new stitch is uploaded as a
    /// fresh start, and the opaque-pixel map the occlusion test reads is made from it. The compiled sections stay until they are
    /// compiled again (`WorldRenderer.reload()`: the caller marks them all).
    pub fn replace_atlas(&mut self, atlas: &Atlas) {
        self.reset_atlas_first_frames(atlas);
        self.opaque = wants_faces().then(|| std::sync::Arc::new(crate::occlusion::OpaqueMap::from_atlas(atlas)));
    }

    /// The atlas texture (the animation uploads sprite frames into it).
    pub fn atlas_texture(&self) -> Texture {
        self.atlas
    }

    /// Whether the sink draws without a GL context and needs [`set_view`](Self::set_view) before each pass.
    pub fn wants_view(&self) -> bool {
        self.sink.wants_view()
    }

    /// The camera's matrices, the fog and the lightmap of the passes that follow (a sink that `wants_view`).
    pub fn set_view(&mut self, view: ViewState) {
        self.view = Some(view);
    }

    /// The colour mask is off for the passes that follow (fancy water's depth-only pass).
    pub fn set_depth_only(&mut self, depth_only: bool) {
        self.depth_only = depth_only;
    }

    /// The translucent sort (`translucent_sort`, read by the game each frame): the translucent passes draw far to near (see [`PassDraw::sorted`]) and
    /// the colour pass brings the sorted layers up to date. Off: the sections' sort sources are dropped (the meshes made with it on are made again by
    /// the caller) and the worker stops.
    pub fn set_translucent_sorted(&mut self, on: bool) {
        if self.tsort.on != on {
            self.tsort.on = on;
            if !on {
                self.tsort.entries.clear();
                self.tsort.worker = None;
            }
            self.tsort.quiet = None;
        }
    }

    /// The translucent sort, once per frame before the colour pass of the translucent layer: the sorts the worker finished go to the sink (a GL list
    /// is made again, the native terrain copies the vertices to their place), and the sections the eye moved enough for (see
    /// `translucent_sort::moved_enough`) go to the worker, the nearest first, at most [`SORT_JOBS_PER_FRAME`] a frame. No sort is made on this
    /// thread.
    fn update_translucent_sort(&mut self, cam: (f64, f64, f64)) {
        if self.tsort.worker.is_none() {
            self.tsort.worker = Some(crate::translucent_sort::Worker::new(self.sink.preparer()));
        }
        let eye = [cam.0, cam.1, cam.2];
        let due_on = !crate::cp3_switch::off("tsortdue");
        if due_on != self.tsort.due_on {
            // (the schedule starts over: every section is looked at once)
            self.tsort.due_on = due_on;
            self.tsort.heap.clear();
            self.tsort.need.clear();
            self.tsort.fresh.clear();
            self.tsort.fresh.extend(self.tsort.entries.keys().copied());
            for e in self.tsort.entries.values_mut() {
                (e.due, e.queued) = (f64::NAN, false);
            }
        }
        if let Some(p) = self.tsort.last_eye.replace(eye) {
            self.tsort.path += (0..3).map(|i| (eye[i] - p[i]) * (eye[i] - p[i])).sum::<f64>().sqrt();
        }
        let now = std::time::Instant::now();
        let dt_ms = self.tsort.last.replace(now).map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f64() * 1000.0);
        let max_jobs = sort_jobs_for(dt_ms);
        while let Some(done) = self.tsort.worker.as_ref().and_then(|w| w.try_take()) {
            self.tsort.in_flight = self.tsort.in_flight.saturating_sub(1);
            let current = self.tsort.entries.get_mut(&done.key).filter(|e| e.gen == done.gen);
            if let Some(e) = current {
                self.tsort.quiet = None;
                e.busy = false;
                if self.tsort.due_on {
                    self.tsort.fresh.push(done.key);
                }
                e.eye = done.eye;
                if let Some(&h) = self.sections.get(&done.key) {
                    if h.0[1] != 0 {
                        let nh = crate::frame_log::span("tsort_apply", || self.sink.resort_translucent(done.key, h, &done.buf, done.prepared.as_ref()));
                        if nh != h {
                            self.mask_epoch = next_mask_epoch();
                            // (a resort changes the translucent list; the faces `masks` answers change only if the opaque list comes or goes)
                            if (h.0[0] != 0) != (nh.0[0] != 0) {
                                self.sec_ver.insert(done.key, next_mask_epoch());
                            }
                            self.sections.insert(done.key, nh);
                            if (h.0[0] != 0) != (nh.0[0] != 0) {
                                self.mirror_section(done.key);
                            }
                            if let Some(i) = self.slot_index(done.key) {
                                if self.slots.get(i).is_some_and(|s| s.origin == (done.key.0 << 4, done.key.1 << 4, done.key.2 << 4)) {
                                    self.refresh_slot(i);
                                }
                            }
                        }
                    }
                }
            }
            crate::buf_pool::give(done.buf.data);
        }
        if due_on {
            self.tsort_due_jobs(eye, max_jobs);
            return;
        }
        // (the sections to sort again, nearest first; RD80-CPU-3: nothing to do while the eye stays within the slack of the last scan that found none)
        if let Some((at, slack)) = self.tsort.quiet {
            let d2: f64 = (0..3).map(|i| (eye[i] - at[i]) * (eye[i] - at[i])).sum();
            if d2 <= slack * slack && !crate::cp3_switch::off("tsortquiet") {
                crate::frame_log::count("#tsort_jobs", 0);
                crate::cp3_switch::hit();
                return;
            }
        }
        let mut want = std::mem::take(&mut self.tsort.scratch);
        want.clear();
        let mut slack = f64::INFINITY;
        for (&key, e) in &self.tsort.entries {
            if e.busy {
                continue;
            }
            match crate::translucent_sort::quiet_slack(eye, e.eye, key) {
                Some(s) => slack = slack.min(s),
                None => {
                    let c = [f64::from(key.0) * 16.0 + 8.0 - eye[0], f64::from(key.1) * 16.0 + 8.0 - eye[1], f64::from(key.2) * 16.0 + 8.0 - eye[2]];
                    want.push((c[0] * c[0] + c[1] * c[1] + c[2] * c[2], key));
                }
            }
        }
        // (a busy entry's sort finishing, or an entry coming, ends the quiet: both reset `quiet`)
        self.tsort.quiet = want.is_empty().then_some((eye, slack));
        if want.len() > max_jobs {
            want.select_nth_unstable_by(max_jobs, |a, b| a.0.total_cmp(&b.0));
            want.truncate(max_jobs);
        }
        crate::frame_log::count("#tsort_jobs", want.len() as u64);
        for &(_, key) in &want {
            let Some(e) = self.tsort.entries.get_mut(&key) else { continue };
            let job = crate::translucent_sort::Job { key, gen: e.gen, src: e.src.clone(), eye };
            if self.tsort.worker.as_ref().is_some_and(|w| w.send(job)) {
                e.busy = true;
                self.tsort.in_flight += 1;
                let (dx, dz) = (f64::from(key.0) * 16.0 + 8.0 - eye[0], f64::from(key.2) * 16.0 + 8.0 - eye[2]);
                self.tsort.jobs[usize::from(dx * dx + dz * dz > 320.0 * 320.0)] += 1;
                self.tsort.jobs[2] += u64::from(e.eye.iter().any(|c| c.is_nan()));
            }
        }
        self.tsort.scratch = want;
    }

    /// RD80-MOVE: a section's sort entry comes (a new source, or a changed one): it is looked at by the next frame's sort update.
    fn tsort_add(&mut self, key: (i32, i32, i32), entry: SortEntry) {
        self.tsort.entries.insert(key, entry);
        if self.tsort.due_on {
            self.tsort.fresh.push(key);
        }
        self.tsort.quiet = None;
    }

    /// RD80-MOVE: the frame's sort update with a schedule. [`Self::update_translucent_sort`] used to ask every section each frame (a square root
    /// each) whether the eye had gone far enough from where its layer was sorted for; with thousands of sections some one is always nearly there, so
    /// the quiet slack was never long. Here each section is asked once and told when to be asked again: `translucent_sort::quiet_slack` is how far
    /// the eye may go before the answer can change, the eye's path length (never shorter than how far it is from where it was) is the clock, and the
    /// heap gives the sections whose time has come. The answer is the same frame by frame: a section needing a sort is found in the frame the old
    /// scan found it, then waits in `need` for a job (nearest first, at most `max_jobs` a frame, as before).
    fn tsort_due_jobs(&mut self, eye: [f64; 3], max_jobs: usize) {
        let ts = &mut self.tsort;
        let path = ts.path;
        let mut look = std::mem::take(&mut ts.fresh);
        while let Some(&std::cmp::Reverse((bits, key))) = ts.heap.peek() {
            if f64::from_bits(bits) > path {
                break;
            }
            ts.heap.pop();
            if ts.entries.get(&key).is_some_and(|e| e.due.to_bits() == bits) {
                look.push(key);
            }
        }
        for &key in &look {
            let Some(e) = ts.entries.get_mut(&key) else { continue };
            if e.busy || e.queued {
                continue;
            }
            match crate::translucent_sort::quiet_slack(eye, e.eye, key) {
                Some(slack) => {
                    let due = path + slack;
                    e.due = due;
                    ts.heap.push(std::cmp::Reverse((due.to_bits(), key)));
                }
                None => {
                    e.due = f64::NAN;
                    e.queued = true;
                    ts.need.push(key);
                }
            }
        }
        look.clear();
        ts.fresh = look;
        let mut want = std::mem::take(&mut ts.scratch);
        want.clear();
        let entries = &ts.entries;
        ts.need.retain(|key| entries.get(key).is_some_and(|e| e.queued));
        ts.need.sort_unstable();
        ts.need.dedup();
        for &key in &ts.need {
            if ts.entries.get(&key).is_some_and(|e| !e.busy) {
                let c = [f64::from(key.0) * 16.0 + 8.0 - eye[0], f64::from(key.1) * 16.0 + 8.0 - eye[1], f64::from(key.2) * 16.0 + 8.0 - eye[2]];
                want.push((c[0] * c[0] + c[1] * c[1] + c[2] * c[2], key));
            }
        }
        if want.len() > max_jobs {
            want.select_nth_unstable_by(max_jobs, |a, b| a.0.total_cmp(&b.0));
            want.truncate(max_jobs);
        }
        crate::frame_log::count("#tsort_jobs", want.len() as u64);
        for &(_, key) in &want {
            let Some(e) = ts.entries.get_mut(&key) else { continue };
            if e.busy || !e.queued {
                continue;
            }
            let job = crate::translucent_sort::Job { key, gen: e.gen, src: e.src.clone(), eye };
            if ts.worker.as_ref().is_some_and(|w| w.send(job)) {
                e.busy = true;
                e.queued = false;
                ts.in_flight += 1;
                let (dx, dz) = (f64::from(key.0) * 16.0 + 8.0 - eye[0], f64::from(key.2) * 16.0 + 8.0 - eye[2]);
                ts.jobs[usize::from(dx * dx + dz * dz > 320.0 * 320.0)] += 1;
                ts.jobs[2] += u64::from(e.eye.iter().any(|c| c.is_nan()));
            }
        }
        ts.scratch = want;
    }

    /// The sink's converter for the meshing workers.
    #[allow(dead_code)] // asked for by the performance layer
    pub fn preparer(&self) -> Option<std::sync::Arc<dyn SectionPreparer>> {
        self.sink.preparer()
    }

    /// PERF-STREAM: the opaque-texel map of the occlusion culling (None: off), for the meshing workers' [`PreCull`].
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn opaque_map(&self) -> Option<std::sync::Arc<crate::occlusion::OpaqueMap>> {
        self.opaque.clone()
    }

    /// Sprites of the atlas changed to the given frames `(sprite index, strip frame)` (`AtlasAnimator::tick`): a sink that
    /// `wants_view` has no GL texture to update.
    pub fn atlas_sprites_changed(&mut self, atlas: &Atlas, changed: &[(usize, usize)]) {
        if !self.sink.wants_view() {
            return;
        }
        for &(i, frame) in changed {
            let s = &atlas.sprites[i];
            if self.mip_levels > 0 {
                // (the sprite's base and every level: the chain of this strip frame, made once and kept; PERF C2)
                let (levels, mut scratch) = (self.mip_levels, Vec::new());
                crate::frame_log::span("anim_mips", || {
                    for region in self.sprite_mips.get_or_make(atlas, i, frame, levels, &mut scratch) {
                        self.sink.atlas_mip_region(region);
                    }
                });
                continue;
            }
            let mut rgba = Vec::with_capacity(s.frames[frame].len() * 4);
            for &c in &s.frames[frame] {
                rgba.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8, (c >> 24) as u8]);
            }
            self.sink.atlas_region(s.x as u32, s.y as u32, s.width as u32, s.height as u32, &rgba);
        }
    }

    /// Whether the window has been placed round the camera (`in_window` answers for it); false before the first `render_pass` and
    /// after a `reload`.
    pub fn window_known(&self) -> bool {
        self.window_sorted
    }

    /// LOD seam: a number that moves whenever a section's compiled lists are replaced (a chunk meshed or dropped): the distant terrain's cover mask is made
    /// again at once when it moves, instead of at the next 5th tick.
    #[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
    pub fn mesh_epoch(&self) -> u64 {
        self.mask_epoch
    }

    /// The columns the window holds, `(x0, x1, z0, z1)` inclusive (the window is a square of consecutive columns); None before it is placed.
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn window_chunks(&self) -> Option<(i32, i32, i32, i32)> {
        if !self.window_sorted || self.count_x <= 0 || self.count_z <= 0 || self.slots.is_empty() {
            return None;
        }
        let (mut x0, mut x1, mut z0, mut z1) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
        for x in 0..self.count_x {
            let o = self.slots.get(x as usize)?.origin.0 >> 4;
            (x0, x1) = (x0.min(o), x1.max(o));
        }
        for z in 0..self.count_z {
            let o = self.slots.get((z * self.sy_count * self.count_x) as usize)?.origin.2 >> 4;
            (z0, z1) = (z0.min(o), z1.max(o));
        }
        Some((x0, x1, z0, z1))
    }

    /// RD80-1: changes whenever the window moves, is made again or the world is replaced (`bump_window`).
    pub fn window_epoch(&self) -> u64 {
        self.win_epoch
    }

    /// Whether the column `(cx, cz)` is one the window's slots hold now (`WorldRenderer.chunks`, as the last `sortChunks` placed
    /// them: the window is a torus, a slot holds the column whose origin is its own). The y of a slot is its index, so only the
    /// column matters.
    pub fn in_window(&self, cx: i32, cz: i32) -> bool {
        if self.count_x <= 0 || self.slots.is_empty() {
            return false;
        }
        let (x, z) = (cx.rem_euclid(self.count_x), cz.rem_euclid(self.count_z));
        let o = self.slots[((z * self.sy_count) * self.count_x + x) as usize].origin;
        o.0 == cx.wrapping_mul(16) && o.2 == cz.wrapping_mul(16)
    }

    /// The drawn faces of the sections `render_pass` draws (see `occlusion`), for a frame that wants its proofs made on the worker thread (`cull_async`) or not: the worker is started
    /// (with the faces, versions and window as they are now) or stopped, and told where the window is.
    pub fn occlusion_source_for(&self, async_cull: bool) -> &dyn crate::occlusion::Source {
        if let Some(h) = self.cull.as_ref() {
            if async_cull && !h.is_active() && !h.is_dead() {
                h.activate();
                // (the faces that count: a section's own, while its layer-0 list exists; the versions of every section that has one)
                for (&key, m) in &self.occ {
                    if self.sections.get(&key).is_some_and(|l| l.0[0] != 0) {
                        h.section(key, Some(m.clone()), self.sec_ver.get(&key).copied().unwrap_or(0));
                    }
                }
                for (&key, &v) in &self.sec_ver {
                    if !self.occ.contains_key(&key) || !self.sections.get(&key).is_some_and(|l| l.0[0] != 0) {
                        h.section(key, None, v);
                    }
                }
            } else if !async_cull && h.is_active() {
                h.deactivate();
            }
            if h.is_active() {
                h.window(self.win_epoch, self.window_chunks());
            }
        }
        self
    }

    /// CULL-ASYNC: what `Source::masks` answers for the section (its faces while its layer-0 list exists) and its version, to the worker.
    fn mirror_section(&self, key: (i32, i32, i32)) {
        if let Some(h) = self.cull.as_ref().filter(|h| h.is_active()) {
            let masks = self.sections.get(&key).filter(|l| l.0[0] != 0).and_then(|_| self.occ.get(&key)).cloned();
            h.section(key, masks, self.sec_ver.get(&key).copied().unwrap_or(0));
        }
    }

    /// Frees the display lists of the sections of the columns outside the window that `loaded` says are not loaded (vanilla has no
    /// render chunk for a position outside the window: `sortChunks` gives its `WorldRenderer` another one). Returns how many
    /// sections were dropped. Only for a known window (`window_known`).
    pub fn drop_outside_window(&mut self, loaded: impl Fn(i32, i32) -> bool) -> usize {
        let keys: Vec<(i32, i32, i32)> = self.sections.keys().copied().filter(|k| !self.in_window(k.0, k.2) && !loaded(k.0, k.2)).collect();
        for &k in &keys {
            self.replace(k, None);
        }
        keys.len()
    }

    /// GP-1 R1: frees the real meshes of the sections of the columns `frees` names (the full detail ring: the distant terrain draws them) and returns
    /// their keys, for the mesh queue to mark again when the ring lets go.
    pub fn free_columns(&mut self, frees: &dyn Fn(i32, i32) -> bool) -> Vec<(i32, i32, i32)> {
        let keys: Vec<(i32, i32, i32)> = self.sections.keys().copied().filter(|k| frees(k.0, k.2)).collect();
        for &k in &keys {
            self.replace(k, None);
        }
        keys
    }

    /// Slice M1 (`MC_MEMSTAT`): the compiled sections and the display lists they hold.
    pub fn mem_counts(&self) -> [usize; 2] {
        [self.sections.len(), self.sections.values().map(|l| l.0.iter().filter(|&&n| n != 0).count()).sum()]
    }

    /// Slice M0 (`MC_MEMSTAT`): the bytes (KB) of what the renderer keeps per section, `far` columns apart from the real ones, and the translucent sort's job counts
    /// (columns more than 20 chunks from the eye are "far" there: a re-sort of one).
    pub fn mem_bytes(&self, far: &dyn Fn(i32, i32) -> bool) -> Vec<(&'static str, usize)> {
        // (a table's buckets: the capacity times the entry and a control byte)
        macro_rules! map_kb {
            ($m:expr, $entry:ty) => {
                ($m.capacity() * (std::mem::size_of::<$entry>() + 1)) >> 10
            };
        }
        // [far, real]: occ n / bytes, vis n / bytes / comps bytes (stripped: n), sort sources n / bytes
        let (mut occ, mut vis, mut comps, mut stripped, mut tsn, mut tsb) = ([0usize; 2], [0usize; 2], [0usize; 2], [0usize; 2], [0usize; 2], [0usize; 2]);
        let mut occ_b = [0usize; 2];
        let mut vis_b = [0usize; 2];
        for (k, m) in &self.occ {
            let i = usize::from(!far(k.0, k.2));
            occ[i] += 1;
            occ_b[i] += m.heap_bytes();
        }
        for (k, e) in &self.graph {
            let i = usize::from(!far(k.0, k.2));
            if let Some(v) = e.vis.as_deref() {
                let (all, c) = v.heap_bytes();
                vis[i] += 1;
                vis_b[i] += all;
                comps[i] += c;
                stripped[i] += usize::from(v.is_stripped());
            }
        }
        for (k, e) in &self.tsort.entries {
            let i = usize::from(!far(k.0, k.2));
            tsn[i] += 1;
            tsb[i] += e.src.buf.data.capacity() * 4 + e.src.centres.capacity() * 12 + std::mem::size_of::<crate::translucent_sort::SortSource>();
        }
        type K = (i32, i32, i32);
        let maps = map_kb!(self.occ, (K, std::sync::Arc<crate::occlusion::FaceMasks>))
            + map_kb!(self.graph, (K, crate::section_graph::Entry))
            + map_kb!(self.sections, (K, SectionHandle))
            + map_kb!(self.sec_ver, (K, u64))
            + map_kb!(self.section_anim, (K, [u64; 2]))
            + map_kb!(self.tsort.entries, (K, SortEntry))
            + map_kb!(self.tint_glass, K);
        vec![
            ("occ_far_n", occ[0]),
            ("occ_far_KB", occ_b[0] >> 10),
            ("occ_real_n", occ[1]),
            ("occ_real_KB", occ_b[1] >> 10),
            ("vis_far_n", vis[0]),
            ("vis_far_KB", vis_b[0] >> 10),
            ("vis_real_n", vis[1]),
            ("vis_real_KB", vis_b[1] >> 10),
            ("comps_far_KB", comps[0] >> 10),
            ("comps_real_KB", comps[1] >> 10),
            ("stripped_far_n", stripped[0]),
            ("stripped_real_n", stripped[1]),
            ("tsort_far_n", tsn[0]),
            ("tsort_far_KB", tsb[0] >> 10),
            ("tsort_real_n", tsn[1]),
            ("tsort_real_KB", tsb[1] >> 10),
            ("tsort_jobs_near", self.tsort.jobs[0] as usize),
            ("tsort_jobs_far", self.tsort.jobs[1] as usize),
            ("tsort_first_jobs", self.tsort.jobs[2] as usize),
            ("rw_maps_KB", maps),
            ("rw_slots_KB", (self.slots.capacity() * std::mem::size_of::<Slot>()) >> 10),
        ]
    }

    /// Replaces (or removes) the compiled lists of one section.
    pub fn replace(&mut self, key: (i32, i32, i32), mesh: Option<&CompiledChunk>) {
        self.replace_far(key, mesh, false);
    }

    /// [`replace`](Self::replace) for a section of a far column (`far`, RD80-MEM-1): drawn only, no entity and no block entity of it is ever asked an occlusion proof, so
    /// the section keeps no `FaceMasks` (`masks` answers None, "no face": the conservative case) and its `SectionVis` keeps no `comps` (the walk reads every cell of its
    /// components as reached). Its graph data, which the walk reads, is made from the faces as always. `MC_FAR_KEEP_CULL=1`: kept, as for a real section.
    pub fn replace_far(&mut self, key: (i32, i32, i32), mesh: Option<&CompiledChunk>, far: bool) {
        let far = far && mesh.is_some() && !far_keeps_cull();
        // (the faces the new list draws replace those of the old one in the same step)
        self.mask_epoch = next_mask_epoch();
        let old_masks = self.occ.remove(&key);
        let had_list = self.sections.get(&key).is_some_and(|l| l.0[0] != 0);
        let old_vis = self.slot_of(key).and_then(|i| (self.slots[i].lists[0] != 0).then(|| self.slots[i].graph.vis.clone()).flatten());
        self.graph.remove(&key);
        // (PERF-STREAM: what the meshing worker made of the layers, when it was made with this renderer's map)
        let pre = mesh.and_then(|m| m.pre.as_deref()).filter(|p| self.opaque.as_ref().is_some_and(|o| std::sync::Arc::ptr_eq(o, &p.opaque)));
        let mut fresh: Option<std::sync::Arc<crate::occlusion::FaceMasks>> = None;
        if let (Some(opaque), Some(buf)) = (self.opaque.as_ref(), mesh.and_then(|m| m.layers[0].as_ref())) {
            let masks = match pre {
                Some(p) => p.masks.clone(),
                None => crate::frame_log::span("rp_faces", || crate::occlusion::FaceMasks::scan(buf, opaque).map(std::sync::Arc::from)),
            };
            if let Some(masks) = masks {
                if !far {
                    self.occ.insert(key, masks.clone());
                }
                fresh = Some(masks);
            }
        }
        let pre_graph = pre.and_then(|p| p.graph.as_ref()).filter(|g| g.1 == crate::section_graph::seams_open());
        // (a far section's data without `comps`)
        let lean = |v: Option<std::sync::Arc<crate::section_graph::SectionVis>>| if far { v.map(|v| std::sync::Arc::new(v.without_comps())) } else { v };
        if let (true, Some(g)) = (crate::section_graph::wanted() && mesh.is_some(), pre_graph) {
            self.graph.insert(key, crate::section_graph::Entry { vis: lean(g.0.vis.clone()), spill: g.0.spill });
        } else if let (true, Some(m)) = (crate::section_graph::wanted(), mesh) {
            // SOD-6: the components of the quads the layer-0 list draws (none: it blocks nothing), and where the geometry leaves the box
            let (vis, spill) = crate::frame_log::span("graph_build", || {
                let vis = m.layers[0].as_ref().and(fresh.as_ref()).map(|f| std::sync::Arc::new(crate::section_graph::SectionVis::build(Some(&**f))));
                (lean(vis), crate::section_graph::spill(&[m.layers[0].as_ref(), m.layers[1].as_ref()]))
            });
            self.graph.insert(key, crate::section_graph::Entry { vis, spill });
        }
        if let Some(old) = self.sections.remove(&key) {
            crate::frame_log::span("rp_remove", || self.sink.remove_section(key, old));
        }
        self.section_anim.remove(&key);
        if mesh.is_some_and(|m| m.tint_glass) {
            self.tint_glass.insert(key);
        } else {
            self.tint_glass.remove(&key);
        }
        match mesh.and_then(|m| m.sort.as_ref()) {
            Some(made) => {
                self.tsort.next_gen += 1;
                let e = SortEntry::new(made.src.clone(), made.eye, self.tsort.next_gen);
                self.tsort_add(key, e);
            }
            None => {
                self.tsort.entries.remove(&key);
            }
        }
        if let Some(m) = mesh {
            self.section_anim.insert(key, m.anim.unwrap_or([crate::anim_lazy::ALL; 2]));
            let handle = crate::frame_log::span("rp_sink", || {
                self.sink.upload_section(&SectionUpload { key, lod: 0, layers: [m.layers[0].as_ref(), m.layers[1].as_ref()], prepared: [m.prepared[0].as_ref(), m.prepared[1].as_ref()] })
            });
            self.sections.insert(key, handle);
        }
        // (CULL-FARM: a section remeshed with the same faces and the same opaque list answers `masks` as before: the verdicts that read it stand)
        let has_list = self.sections.get(&key).is_some_and(|l| l.0[0] != 0);
        // (MEM-LEAK: a section that is gone keeps no version: the absent entry reads as 0, a number no list ever has, so a verdict that read it with
        // another version still fails its check; a section that comes back gets a new epoch. Without this the map, and the worker's mirror of it,
        // gained an entry for every section ever unloaded)
        let present = self.sections.contains_key(&key);
        if had_list != has_list || old_masks.as_deref() != self.occ.get(&key).map(|b| &**b) {
            if present {
                self.sec_ver.insert(key, next_mask_epoch());
            } else {
                self.sec_ver.remove(&key);
            }
            self.mirror_section(key);
        } else if !present && self.sec_ver.remove(&key).is_some() {
            self.mirror_section(key);
        }
        // (the slot that holds this section now, if the window holds its column)
        if let Some(i) = self.slot_index(key) {
            if let Some(slot) = self.slots.get(i) {
                if slot.origin == (key.0 << 4, key.1 << 4, key.2 << 4) {
                    crate::frame_log::span("rp_slot", || self.refresh_slot(i));
                    // SOD-6: quads that blocked and are gone or changed may open a line of sight (quads that come where there were none only block more)
                    let slot = &self.slots[i];
                    let now = if slot.lists[0] != 0 { slot.graph.vis.as_deref() } else { None };
                    if let Some(old) = old_vis {
                        if now != Some(&*old) {
                            self.walk.opened.push((self.walk.seq, i));
                        }
                    }
                    self.walk.seq += 1;
                }
            }
        }
    }

    /// The GL name of the atlas (entities are drawn from it).
    pub fn atlas_id(&self) -> u32 {
        self.atlas.0
    }

    /// The origin of the window's column (or row) `i` of `n` when the window starts at block `c0`: the multiple of 16 of the torus' copy that lies
    /// within half a window of `c0`.
    #[inline]
    fn window_origin(i: i32, n: i32, c0: i32) -> i32 {
        let span = n * 16;
        let half = span / 2;
        let o = i * 16;
        let mut d = o + half - c0;
        if d < 0 {
            d -= span - 1;
        }
        d /= span;
        o - d * span
    }

    /// The slot `i` is given the origin `origin` (it held another one): the walks were made for the old section, the slot is blank in a live
    /// world until its new section is compiled (`setOrigin`: `reset()` and `markDirty()`), else it shows what the port has for the new position.
    #[inline]
    fn move_slot(&mut self, i: usize, origin: (i32, i32, i32)) {
        self.slots[i].origin = origin;
        self.walk.mirror.mark(i);
        self.bump_window();
        // (SOD-6: the walks were made for the slots' old sections)
        self.walk.epoch += 1;
        if self.reset_recycled {
            // `setOrigin`: `reset()` (no lists, not compiled) and `markDirty()`
            let key = (origin.0 >> 4, origin.1 >> 4, origin.2 >> 4);
            if self.sections.contains_key(&key) || self.slot_of(key) != Some(i) || blank_slow() {
                self.replace(key, None);
            } else {
                self.blank_slot(i);
            }
            self.recycled.push(key);
        } else {
            self.refresh_slot(i);
        }
    }

    /// `replace(key, None)` for the slot `i` that has just been given `key`'s origin when no section of `key` has a mesh: every map the full
    /// `replace` removes the key from (`occ`, `graph`, `sections`, `section_anim`, `tint_glass`, `tsort.entries`) holds a key only while `sections`
    /// holds it, so nothing is there to remove, and the slot is blanked without the nine hash lookups (a camera jump moves every slot of the window:
    /// 10 to 24 ms of them at a view distance of 24 to 32). The slot's lists, the layers' lists, the walks' bookkeeping end up as `replace` leaves them.
    fn blank_slot(&mut self, i: usize) {
        let had_vis = self.slots[i].lists[0] != 0 && self.slots[i].graph.vis.is_some();
        self.refresh_slot_to(i, [0; 2], None);
        // (`replace`: the slot's line of sight changed when it had a graph and has none now)
        if had_vis {
            self.walk.opened.push((self.walk.seq, i));
        }
        self.walk.seq += 1;
    }

    /// `sortChunks(cameraX, cameraY, cameraZ)`: where the slots go, round the camera.
    ///
    /// C7 (`toroidal_window`): the window is a torus, so only the columns and rows that came in at an edge get another origin; those are found from
    /// the axes' origins of the last sort and visited in the order the full scan visits them (x, then z, then y). Off: the scan of every slot.
    fn sort_chunks(&mut self, cx: i32, cy: i32, cz: i32) {
        if !crate::ext_options::toroidal_window() || self.torus.xs.len() != self.count_x as usize || self.torus.zs.len() != self.count_z as usize {
            return self.sort_chunks_scan(cx, cy, cz);
        }
        self.sort_chunks_torus(cx, cz);
    }

    /// The toroidal `sort_chunks` (the window's axes' origins must be those of the last sort: `Torus`).
    fn sort_chunks_torus(&mut self, cx: i32, cz: i32) {
        if !self.window_sorted {
            self.bump_window();
        }
        self.window_sorted = true;
        let (x0, z0) = (cx - 8, cz - 8);
        let mut torus = std::mem::take(&mut self.torus);
        let mut new_x = Vec::with_capacity(torus.xs.len());
        let mut new_z = Vec::with_capacity(torus.zs.len());
        new_x.extend((0..self.count_x).map(|x| Self::window_origin(x, self.count_x, x0)));
        new_z.extend((0..self.count_z).map(|z| Self::window_origin(z, self.count_z, z0)));
        let moved_z: Vec<i32> = (0..self.count_z).filter(|&z| new_z[z as usize] != torus.zs[z as usize]).collect();
        let mut moved = 0u64;
        for x in 0..self.count_x {
            let ox = new_x[x as usize];
            let all_z = ox != torus.xs[x as usize];
            if !all_z && moved_z.is_empty() {
                continue;
            }
            for z in 0..self.count_z {
                if !all_z && moved_z.binary_search(&z).is_err() {
                    continue;
                }
                let oz = new_z[z as usize];
                for y in 0..self.sy_count {
                    let i = ((z * self.sy_count + y) * self.count_x + x) as usize;
                    self.move_slot(i, (ox, (self.sy_min + y) * 16, oz));
                    moved += 1;
                }
            }
        }
        torus.xs = new_x;
        torus.zs = new_z;
        self.torus = torus;
        crate::frame_log::count("#sort_moved", moved);
    }

    /// `sortChunks` as the port had it: every slot of the window is compared with where it goes (also what a window that is not made for the torus
    /// uses, and the tests' reference for `sort_chunks`).
    fn sort_chunks_scan(&mut self, cx: i32, cy: i32, cz: i32) {
        let _ = cy;
        if !self.window_sorted {
            self.bump_window();
        }
        self.window_sorted = true;
        let (x0, z0) = (cx - 8, cz - 8);
        let mut moved = 0u64;
        for x in 0..self.count_x {
            let ox = Self::window_origin(x, self.count_x, x0);
            for z in 0..self.count_z {
                let oz = Self::window_origin(z, self.count_z, z0);
                for y in 0..self.sy_count {
                    let sy = self.sy_min + y;
                    let i = ((z * self.sy_count + y) * self.count_x + x) as usize;
                    if self.slots[i].origin != (ox, sy * 16, oz) {
                        self.move_slot(i, (ox, sy * 16, oz));
                        moved += 1;
                    }
                }
            }
        }
        // (the axes' origins for the next toroidal sort)
        self.torus.xs.clear();
        self.torus.xs.extend((0..self.count_x).map(|x| Self::window_origin(x, self.count_x, x0)));
        self.torus.zs.clear();
        self.torus.zs.extend((0..self.count_z).map(|z| Self::window_origin(z, self.count_z, z0)));
        crate::frame_log::count("#sort_moved", moved);
    }

    /// `Arrays.sort(sortedChunks, new DistanceChunkSorter(camera))` (a stable merge sort).
    fn sort_by_distance(&mut self, cam: (f64, f64, f64)) {
        // (PERF-STREAM: each slot's distance once, kept next to its slot, and the adaptive stable sort where it is provably the same order:
        // see `distance_sort`; RD 32 sorts 67600 slots every 4 blocks moved: 5.5 ms before, ~2.5 ms now)
        let dist_of = |o: (i32, i32, i32)| sort_distance(o, cam);
        let mut v = std::mem::take(&mut self.sort_dist);
        v.clear();
        v.extend(self.sorted.iter().map(|&s| (dist_of(self.slots[s].origin), s)));
        let mut tmp = std::mem::take(&mut self.sort_tmp);
        distance_sort(&mut v, &mut tmp);
        crate::frame_log::count("#sort_n", v.len() as u64);
        for (dst, &(_, s)) in self.sorted.iter_mut().zip(v.iter()) {
            *dst = s;
        }
        self.sort_tmp = tmp;
        self.sort_dist = v;
        self.listed.valid = false;
        self.async_sort.order_synced = false;
    }

    /// PERF-STREAM-2: the re-sort for camera `cam` is handed to the worker (false: no worker, the caller sorts here). Called right after `sort_chunks`.
    fn start_async_sort(&mut self, cam: (f64, f64, f64)) -> bool {
        if self.async_sort.worker.is_none() {
            self.async_sort.worker = spawn_sort_worker();
            // (a new worker has nothing of the window)
            self.async_sort.mask_valid = false;
            self.async_sort.order_synced = false;
        }
        let Some(tx) = self.async_sort.worker.as_ref().map(|w| w.tx.clone()) else { return false };
        // CPU-2: the worker keeps the window's origins (made from the axes), its mask and its last order, and is sent what changed since the job before
        // (`MC_CP3_OFF=sortmirror`: a copy of all of it for each job, as before)
        let mirror = !crate::cp3_switch::off("sortmirror") && self.torus.xs.len() == self.count_x as usize && self.torus.zs.len() == self.count_z as usize;
        let mask_of = |s: &Slot| u8::from(s.lists[0] != 0) | u8::from(s.lists[1] != 0) << 1;
        let a = &mut self.async_sort;
        let origins = if mirror {
            SortOrigins::Axes { xs: self.torus.xs.clone(), zs: self.torus.zs.clone(), sy_min: self.sy_min, rows: self.sy_count }
        } else {
            SortOrigins::Full(self.slots.iter().map(|s| s.origin).collect())
        };
        let mask = if mirror && a.mask_valid && a.sent_mask.len() == self.slots.len() {
            let mut changed = std::mem::take(&mut a.changed);
            changed.sort_unstable();
            changed.dedup();
            let mut patch = Vec::with_capacity(changed.len());
            for &i in &changed {
                let bits = mask_of(&self.slots[i]);
                if a.sent_mask[i] != bits {
                    a.sent_mask[i] = bits;
                    patch.push((i as u32, bits));
                }
            }
            changed.clear();
            a.changed = changed;
            crate::frame_log::count("#sort_delta", patch.len() as u64);
            SortMask::Patch(patch)
        } else {
            a.sent_mask.clear();
            a.sent_mask.extend(self.slots.iter().map(mask_of));
            a.changed.clear();
            a.mask_valid = true;
            crate::frame_log::count("#sort_delta", self.slots.len() as u64);
            SortMask::Full(a.sent_mask.clone())
        };
        let order = if mirror && a.order_synced { None } else { Some(self.sorted.clone()) };
        let job = SortJob { gen: a.gen, cam, origins, mask, order };
        if tx.send(job).is_err() {
            a.worker = None;
            return false;
        }
        a.in_flight = true;
        crate::frame_log::count("#sort_async", 1);
        true
    }

    /// PERF-STREAM-2: the worker's order, if it is done: `sorted` and `listed` become its, patched for the lists that came or went since the snapshot.
    fn take_async_sort(&mut self) {
        if !self.async_sort.in_flight {
            return;
        }
        let Some(w) = self.async_sort.worker.as_ref() else {
            self.async_sort.in_flight = false;
            return;
        };
        match w.rx.try_recv() {
            Ok(done) => self.adopt_sort(done),
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.async_sort.worker = None;
                self.async_sort.in_flight = false;
            }
        }
    }

    fn adopt_sort(&mut self, done: SortDone) {
        self.async_sort.in_flight = false;
        let SortDone { gen, order, rank, by_layer } = done;
        if gen != self.async_sort.gen || order.len() != self.slots.len() {
            // (the window was made again while the job ran; the worker's order is not `sorted`)
            self.async_sort.order_synced = false;
            return;
        }
        self.sorted = order;
        self.async_sort.order_synced = true;
        self.listed = Listed { valid: true, rank, by_layer };
        let mut changed = std::mem::take(&mut self.async_sort.changed);
        changed.sort_unstable();
        changed.dedup();
        for &i in &changed {
            let was = self.async_sort.sent_mask[i];
            let lists = self.slots[i].lists;
            let Listed { rank, by_layer, .. } = &mut self.listed;
            for (layer, v) in by_layer.iter_mut().enumerate() {
                let (had, now) = (was >> layer & 1 != 0, lists[layer] != 0);
                if had != now {
                    let r = rank[i];
                    let at = v.partition_point(|&s| rank[s] < r);
                    if now {
                        v.insert(at, i);
                    } else {
                        debug_assert_eq!(v[at], i);
                        v.remove(at);
                    }
                }
            }
        }
        // (kept: they are the next job's changes)
        self.async_sort.changed = changed;
    }

    /// Tests: waits for the job that is out and takes its order.
    #[cfg(test)]
    fn wait_async_sort(&mut self) {
        if !self.async_sort.in_flight {
            return;
        }
        let done = self.async_sort.worker.as_ref().expect("a worker").rx.recv().expect("the answer");
        self.adopt_sort(done);
    }

    /// Whether the re-sort may run on a worker thread (the performance layer; the tests set it).
    #[cfg_attr(not(any(test, feature = "perf-layer")), allow(dead_code))]
    pub fn set_async_sort(&mut self, on: bool) {
        self.async_sort.on = on;
    }

    /// PERF-1: makes `listed` from `sorted` if it is not current.
    fn ensure_listed(&mut self) {
        if self.listed.valid {
            return;
        }
        let Listed { rank, by_layer, valid } = &mut self.listed;
        rank.clear();
        rank.resize(self.slots.len(), 0);
        for (i, &s) in self.sorted.iter().enumerate() {
            rank[s] = i as u32;
        }
        for (layer, v) in by_layer.iter_mut().enumerate() {
            v.clear();
            v.extend(self.sorted.iter().copied().filter(|&s| self.slots[s].lists[layer] != 0));
        }
        *valid = true;
    }

    /// The slots with a list in `layer` as the scan of the whole window finds them (the check of `MC_LIST_CHECK` and the tests).
    fn scan_listed(&self, layer: usize) -> Vec<usize> {
        self.sorted.iter().copied().filter(|&s| self.slots[s].lists[layer] != 0).collect()
    }

    /// `WorldRenderer.render(camera, layer)` + `renderChunks`: draws one layer (0 opaque and cut-out, 1 translucent)
    /// with the GL state the caller set up; returns how many render chunks had something in that layer.
    /// `WorldRenderer.render` / `renderChunks`: `cam` is the camera drawn at (`prevX + (x - prevX) * tickDelta`), `pos` where it is
    /// (`camera.x`: the re-sort of the chunks, when it has moved 4 blocks, and their distance order use that one).
    pub fn render_pass(&mut self, cam: (f64, f64, f64), pos: (f64, f64, f64), view_distance: i32, pass: usize, visible: &dyn Fn((i32, i32, i32)) -> bool) -> i32 {
        let _tag = render_gl::emu_tag::Scope::new(render_gl::emu_tag::Tag::Terrain);
        if view_distance != self.view_distance {
            self.reload(view_distance);
        }
        self.flush_slot_log();
        if pass == 0 {
            crate::frame_log::span("sort_take", || self.take_async_sort());
        }
        if !self.depth_only {
            self.wsort_cache.twin = None;
        }
        let d = (pos.0 - self.prev_cam.0, pos.1 - self.prev_cam.1, pos.2 - self.prev_cam.2);
        if d.0 * d.0 + d.1 * d.1 + d.2 * d.2 > 16.0 {
            self.wsort_cache.twin = None;
            // (PERF-STREAM-2: a window that is sorted already gets its next order from the worker; a job still out holds the next trigger back)
            let later = self.async_sort.on && self.window_sorted;
            if !(later && self.async_sort.in_flight) {
                self.prev_cam = pos;
                if !later {
                    // (PERF-1: `sort_by_distance` follows, and the lists are made again from the new order)
                    self.listed.valid = false;
                }
                crate::frame_log::span("sort_chunks", || self.sort_chunks(pos.0.floor() as i32, pos.1.floor() as i32, pos.2.floor() as i32));
                if later && crate::frame_log::span("sort_snap", || self.start_async_sort(pos)) {
                    // (the order follows in a frame or three)
                } else {
                    crate::frame_log::span("sort_dist", || self.sort_by_distance(pos));
                }
            }
        }
        // SOD-8: the first pass of the frame (the opaque layer) makes the sprites current for all of the frame's terrain passes
        if pass == 0 && crate::anim_lazy::active() {
            crate::frame_log::span("anim_catchup", || self.bring_sprites_up_to_date(visible));
        }
        // SOD-6: the first pass of the frame walks the section graph from the eye; the frame's passes leave out what it did not touch
        if pass == 0 {
            self.remake_graph_for_seams();
            let off = self.walk.audit.off_until.is_some_and(|t| std::time::Instant::now() < t);
            self.walk.used = match self.graph_view.take() {
                Some(view) if crate::section_graph::active() && self.window_sorted && !off => {
                    let used = crate::frame_log::span("graph", || self.walk_graph(&view));
                    // (RENDER-AUDIT: a walk that holds is checked against the sections it leaves out; a caught walk is not used, this frame or the next seconds)
                    used && self.audit_graph(&view, cam, visible)
                }
                _ => false,
            };
            crate::frame_log::count("#graph_used", u64::from(self.walk.used));
        }
        // the translucent sort: the sorts made go to the sink before the pass reads the slots' lists (a GL list is made again under a new name)
        let sorted = pass == 1 && self.tsort.on;
        if sorted && !self.depth_only {
            crate::frame_log::span("tsort", || self.update_translucent_sort(cam));
        }
        let use_graph = self.walk.used && crate::section_graph::active();
        // CLIENT-PERF-5: a sink whose pass does not read the ghosts gets the list without them (`dropped` counts them, so the figures below stay the list's)
        let keep_ghosts = self.sink.wants_ghosts(pass, self.depth_only);
        // Resident pass lists: the opaque colour pass of a sink that keeps the slot table is made from bitmaps (nothing is listed, sorted or handed over)
        if pass == 0 && !self.depth_only && !keep_ghosts && self.bits_pass_possible() {
            return crate::frame_log::span("t_bits", || self.render_pass_bits(cam, use_graph));
        }
        // RD80-MOVE: the depth-only pass that follows the translucent colour pass in the same frame takes the colour pass' sorted list
        let twin = (self.depth_only && sorted && pass == 1 && !crate::cp3_switch::off("twinlist"))
            .then(|| self.wsort_cache.twin.take())
            .flatten()
            .filter(|t| t.keep_ghosts == keep_ghosts && self.wsort_cache.cam == cam);
        let mut dropped = 0usize;
        // (the glass test below looks at the ghosts too: it decides whether the depth-only pass is left out)
        let watch_glass = !sorted && pass == 1 && !self.tint_glass.is_empty();
        let mut ghost_glass = false;
        let mut graph_culled = 0u64;
        let mut fog_culled = 0u64;
        // the chunks of this layer in sorted order (the sink groups them by render origin: the four ChunkRenderers)
        let mut draws = std::mem::take(&mut self.pass_scratch);
        draws.clear();
        // (PERF-1: only the slots that have a list in this layer, in the order of `sorted`)
        let order: &[usize] = if twin.is_some() {
            &[]
        } else if draw_lists() {
            if !self.listed.valid {
                crate::frame_log::span("listed", || self.ensure_listed());
            }
            if list_check() {
                let have: Vec<usize> = self.listed.by_layer[pass].iter().copied().filter(|&s| self.slots[s].lists[pass] != 0).collect();
                assert_eq!(have, self.scan_listed(pass), "PERF-1: the layer {pass} list differs from the scan of the window");
            }
            &self.listed.by_layer[pass]
        } else {
            &self.sorted
        };
        // (PERF-GEN-3: with the bitmap of `prepare_visibility`, a slot whose section is not visible is skipped by its bit, before the slot is read; the
        // check mode asks `visible` of every slot too and compares)
        // (the sort above may have moved slots to other sections since the bitmap was made: its stamp holds the epoch of the origins it was made for)
        let bits = std::mem::take(&mut self.vis.ready) && self.vis.stamp.is_some_and(|s| s.1 == self.walk.epoch);
        let check = bits && list_check();
        let fast = bits && !check;
        // GP-1 R1 (`lod_ring`): with the full detail ring on, the columns the distant terrain draws are left out (None otherwise: the vanilla list)
        #[cfg(test)]
        let ring = self.ring_test.clone().or_else(crate::lod_ring::current);
        #[cfg(not(test))]
        let ring = crate::lod_ring::current();
        // RD80-MOVE: the sorted translucent list is made from the bitmaps (the visible slots with a translucent list, in slot order: the slots are read in the
        // order they lie in, not the order of the window) and takes the window's order for the tie-break of its sort
        let by_slot = twin.is_none()
            && sorted
            && fast
            && ring.is_none()
            && draw_lists()
            && !crate::cp3_switch::off("tlistbits")
            && self.slot_log.present[1].len() == self.vis.bits.len()
            && self.listed.rank.len() == self.slots.len();
        let mut ties = std::mem::take(&mut self.wsort_cache.ties);
        ties.clear();
        let mut slot_ids = std::mem::take(&mut self.wsort_cache.slot_ids);
        slot_ids.clear();
        self.wsort_cache.made_from_bits += u64::from(by_slot);
        crate::frame_log::span("t_list", || {
        if by_slot {
            for w in 0..self.vis.bits.len() {
                let mut m = self.vis.bits[w] & self.slot_log.present[1][w];
                while m != 0 {
                    let s = w * 64 + m.trailing_zeros() as usize;
                    m &= m - 1;
                    let slot = &self.slots[s];
                    let list = slot.lists[1];
                    if list == 0 {
                        continue;
                    }
                    let o = slot.origin;
                    let ghost = use_graph && !self.graph_drawn(s);
                    graph_culled += u64::from(ghost);
                    let fogged = !ghost && self.fog_cull.is_some_and(|p| p.culls(cam, o));
                    fog_culled += u64::from(fogged);
                    let ghost = ghost || fogged;
                    if ghost && !keep_ghosts {
                        dropped += 1;
                        continue;
                    }
                    draws.push(SectionDraw { handle: list, origin: o, lod: 0, ghost });
                    ties.push(self.listed.rank[s]);
                    slot_ids.push(s as u32);
                }
            }
            return;
        }
        for &s in order {
            if fast && self.vis.bits[s >> 6] >> (s & 63) & 1 == 0 {
                continue;
            }
            let slot = &self.slots[s];
            let list = slot.lists[pass];
            if list == 0 {
                continue;
            }
            let o = slot.origin;
            if ring.as_ref().is_some_and(|r| r.lod_only(o.0 >> 4, o.2 >> 4)) {
                continue;
            }
            // (`renderChunks`: `!layerEmpty[layer] && visible`; the flag is `cullChunks`')
            if !fast {
                let seen = visible((o.0 >> 4, o.1 >> 4, o.2 >> 4));
                if check {
                    assert_eq!(seen, self.vis.bits[s >> 6] >> (s & 63) & 1 != 0, "PERF-GEN-3: the visible bit of slot {s} ({o:?}) differs from the flag");
                }
                if !seen {
                    continue;
                }
            }
            // SOD-6: a section no segment from the eye reaches cannot win a depth test
            // (it stays in the list as a ghost: the sinks draw their groups in the order of their first sections, see `SectionDraw::ghost`)
            let ghost = use_graph && !self.graph_drawn(s);
            graph_culled += u64::from(ghost);
            // LOWEND-FOG: a section wholly past the fog end is fog colour, nothing to draw (a ghost too: it keeps its place in the order)
            let fogged = !ghost && self.fog_cull.is_some_and(|p| p.culls(cam, o));
            fog_culled += u64::from(fogged);
            let ghost = ghost || fogged;
            if ghost && !keep_ghosts {
                dropped += 1;
                ghost_glass |= watch_glass && self.tint_glass.contains(&(o.0 >> 4, o.1 >> 4, o.2 >> 4));
                continue;
            }
            draws.push(SectionDraw { handle: list, origin: o, lod: 0, ghost });
        }
        });
        if let Some(t) = twin {
            ties.clear();
            draws.clear();
            draws.extend_from_slice(&self.wsort_cache.post);
            (dropped, graph_culled, fog_culled) = (t.dropped, t.graph_culled, t.fog_culled);
            self.wsort_cache.twins_taken += 1;
            crate::cp3_switch::hit();
        }
        if use_graph {
            crate::section_graph::TESTED.fetch_add((draws.len() + dropped) as u64, std::sync::atomic::Ordering::Relaxed);
            crate::section_graph::CULLED.fetch_add(graph_culled, std::sync::atomic::Ordering::Relaxed);
            if pass == 0 {
                crate::frame_log::count("#graph_culled", graph_culled);
            }
        }
        // Stained glass in the translucent pass (`bp_stained_glass`): fancy water's depth-only pass is left out of a frame that draws a section with
        // glass. That pass keeps only the nearest translucent surface, which would hide the water behind the glass and the glass behind water (a
        // glass block in water), and the colour pass alone (as with fast graphics) draws them all, far to near with the glass last in its section.
        // The colour pass then blends without depth writes: the quads of one section come in block order, not far to near, and a nearer glass face drawn
        // first would otherwise hide the farther one behind it along the seams.
        // The translucent sort (`translucent_sort`) replaces that: the sections far to near, each sorted inside, the colour pass first (the game draws
        // the depth-only pass after it).
        if sorted && twin.is_none() {
            // (CLIENT-PERF-4: the colour pass sorts on keys made once, the same order as `sort_by` with the distance in the comparator; its depth-only
            // twin, which follows in the same frame with the same list and camera, takes the order the colour pass made instead of sorting again)
            crate::frame_log::span("t_wsort", || {
                let cache = &mut self.wsort_cache;
                // (RD80-CPU-3: the colour pass reuses it too when its list and camera are those of the last sort, as a camera at rest has every frame;
                // `MC_CP3_OFF=wsortreuse` keeps the depth-only twin the only one)
                if (self.depth_only || !crate::cp3_switch::off("wsortreuse")) && cache.cam == cam && cache.pre == draws {
                    draws.clear();
                    draws.extend_from_slice(&cache.post);
                    if !self.depth_only {
                        crate::cp3_switch::hit();
                    }
                } else {
                    if !self.depth_only {
                        cache.cam = cam;
                        cache.pre.clear();
                        cache.pre.extend_from_slice(&draws);
                    }
                    if by_slot && !self.depth_only && !crate::cp3_switch::off("adaptsort") {
                        sort_far_to_near_adaptive(&mut draws, &mut cache.keyed, &mut cache.unsorted, &mut cache.prev, &slot_ids, &ties, self.slots.len(), cam);
                    } else {
                        sort_far_to_near(&mut draws, &mut cache.keyed, &mut cache.unsorted, by_slot.then_some(&ties[..]), cam);
                    }
                    if !self.depth_only {
                        cache.post.clear();
                        cache.post.extend_from_slice(&draws);
                    }
                }
                if !self.depth_only && pass == 1 {
                    cache.twin = Some(TwinList { keep_ghosts, dropped, graph_culled, fog_culled });
                }
            });
        }
        self.wsort_cache.ties = ties;
        self.wsort_cache.slot_ids = slot_ids;
        let glass = watch_glass && (ghost_glass || draws.iter().any(|d| self.tint_glass.contains(&(d.origin.0 >> 4, d.origin.1 >> 4, d.origin.2 >> 4))));
        let leave_out = glass && self.depth_only;
        if !leave_out {
            crate::frame_log::span("t_sink", || {
                self.sink.draw_pass(&PassDraw {
                    layer: pass,
                    depth_only: self.depth_only,
                    view: self.view.as_ref(),
                    cam,
                    atlas: self.atlas,
                    sections: &draws,
                    no_depth_write: glass && !self.depth_only,
                    sorted,
                })
            });
        }
        // (the ghosts count: the caller's choices, e.g. fancy water's colour pass after its depth pass, stay the game's)
        let listed = draws.len() + dropped;
        let count = listed as i32;
        if pass == 0 {
            self.walk.audit.last = [listed as u64, graph_culled, fog_culled];
            // (the sections the opaque pass drew: SOD-6's benches compare it with the graph on and off)
            crate::frame_log::count("#terrain_drawn", listed as u64 - graph_culled - fog_culled);
            if self.fog_cull.is_some() {
                crate::fog_cull::TESTED.fetch_add(listed as u64, std::sync::atomic::Ordering::Relaxed);
                crate::fog_cull::CULLED.fetch_add(fog_culled, std::sync::atomic::Ordering::Relaxed);
            }
            crate::frame_log::count("#fog_culled", fog_culled);
        }
        self.pass_scratch = draws;
        count
    }

    /// Resident pass lists: the sink is told the slots whose lists changed since the last pass (or that the window was made again).
    fn flush_slot_log(&mut self) {
        if self.slot_log.reset.is_none() && self.slot_log.changes.is_empty() {
            return;
        }
        let (reset, changes) = (self.slot_log.reset.take(), std::mem::take(&mut self.slot_log.changes));
        self.sink.set_slot_lists(reset, &changes);
        self.slot_log.changes = changes;
        self.slot_log.changes.clear();
    }

    /// Resident pass lists: whether the opaque pass may be made from bitmaps now. The visible bitmap must be current for the window (`prepare_visibility`), no
    /// full detail ring or fog culling may leave sections out (those tests read the slot), and the check modes (`MC_LIST_CHECK`) and the vanilla loop
    /// (`draw_lists` off) keep the list.
    fn bits_pass_possible(&self) -> bool {
        #[cfg(test)]
        let ring = self.ring_test.clone().or_else(crate::lod_ring::current);
        #[cfg(not(test))]
        let ring = crate::lod_ring::current();
        let words = self.slots.len().div_ceil(64);
        self.slot_log.on
            && SLOT_LISTS_PASS.load(std::sync::atomic::Ordering::Relaxed)
            && ring.is_none()
            && self.fog_cull.is_none()
            && draw_lists()
            && !list_check()
            && self.vis.ready
            && self.vis.stamp.is_some_and(|s| s.1 == self.walk.epoch)
            && self.vis.bits.len() == words
            && self.slot_log.present[0].len() == words
            && self.slot_log.spill.len() == words
    }

    /// Resident pass lists: `render_pass` for the opaque layer from bitmaps. The slots drawn are those with a layer 0 list, visible by the mesh queue's flags, and
    /// (with the section graph in use) reached by its walk (`graph_drawn`): the same set the loop over the layer's list keeps without ghosts.
    fn render_pass_bits(&mut self, cam: (f64, f64, f64), use_graph: bool) -> i32 {
        self.vis.ready = false;
        let words = self.vis.bits.len();
        let mut out = std::mem::take(&mut self.slot_log.out);
        out.clear();
        let (mut listed, mut drawn) = (0u64, 0u64);
        for w in 0..words {
            let seen = self.vis.bits[w] & self.slot_log.present[0][w];
            let mut keep = seen;
            if use_graph {
                // (`touched` past the walk's slots reads as touched; a slot the walk did not touch may still be reached through a neighbour its geometry spills into)
                let reached = self.walk.done.as_ref().map_or(!0, |d| d.touched_bits.get(w).copied().unwrap_or(!0));
                keep &= reached;
                let mut maybe = seen & !reached & self.slot_log.spill[w];
                while maybe != 0 {
                    let i = w * 64 + maybe.trailing_zeros() as usize;
                    maybe &= maybe - 1;
                    if self.graph_drawn(i) {
                        keep |= 1 << (i & 63);
                    }
                }
            }
            listed += u64::from(seen.count_ones());
            drawn += u64::from(keep.count_ones());
            out.push(keep);
        }
        crate::frame_log::span("t_sink", || self.sink.draw_pass_bits(&crate::terrain_sink::PassBits { layer: 0, depth_only: false, view: self.view.as_ref(), cam, bits: &out }));
        self.slot_log.out = out;
        let graph_culled = listed - drawn;
        BIT_PASSES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        BIT_SECTIONS.fetch_add(drawn, std::sync::atomic::Ordering::Relaxed);
        if use_graph {
            crate::section_graph::TESTED.fetch_add(listed, std::sync::atomic::Ordering::Relaxed);
            crate::section_graph::CULLED.fetch_add(graph_culled, std::sync::atomic::Ordering::Relaxed);
            crate::frame_log::count("#graph_culled", graph_culled);
        }
        self.walk.audit.last = [listed, graph_culled, 0];
        crate::frame_log::count("#terrain_drawn", drawn);
        crate::frame_log::count("#fog_culled", 0);
        listed as i32
    }

    /// PERF-GEN-3: makes the slot bitmap of the visible sections current for the next `render_pass` call (which then skips the slots whose bit is
    /// clear without asking `visible` or reading them). `epoch` is the mesh queue's `visible_epoch` (nothing is made again while it, the window and the
    /// slots' origins are as they were), `column` its `visible_mask` of a column's sections (None: not mirrored, `visible` is asked per section).
    /// `visible` must be the closure the pass is given.
    ///
    /// `since` / `changed` are the queue's change log (`MeshQueue::visible_log`): a bitmap made at epoch `since` for the same window is brought up to
    /// date from the columns that changed (the caller clears the log afterwards); None, or a bitmap of another epoch, makes the whole bitmap again.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_visibility(
        &mut self,
        epoch: u64,
        since: u64,
        changed: Option<&[(i32, i32)]>,
        visible: &dyn Fn((i32, i32, i32)) -> bool,
        column: &dyn Fn(i32, i32, i32, i32) -> Option<u64>,
    ) {
        self.vis.ready = false;
        let (cx, cz, sy) = (self.count_x, self.count_z, self.sy_count);
        if cx <= 0 || cz <= 0 || !(1..=64).contains(&sy) || self.slots.len() != (cx * cz * sy) as usize {
            return;
        }
        let stamp = (epoch, self.walk.epoch, self.sy_min, sy, cx, cz);
        if self.vis.stamp != Some(stamp) {
            let words = self.slots.len().div_ceil(64);
            let mut bits = std::mem::take(&mut self.vis.bits);
            let update = match (self.vis.stamp, changed) {
                (Some(old), Some(cols)) if old.0 == since && (old.1, old.2, old.3, old.4, old.5) == (stamp.1, stamp.2, stamp.3, stamp.4, stamp.5) && bits.len() == words => Some(cols),
                _ => None,
            };
            let set_column = |bits: &mut [u64], kx: i32, kz: i32, base: usize| {
                // (clear the column's bits, then set those of its visible sections)
                for y in 0..sy as usize {
                    let i = base + y * cx as usize;
                    bits[i >> 6] &= !(1 << (i & 63));
                }
                match column(kx, kz, self.sy_min, sy) {
                    Some(mut m) => {
                        while m != 0 {
                            let i = base + m.trailing_zeros() as usize * cx as usize;
                            bits[i >> 6] |= 1 << (i & 63);
                            m &= m - 1;
                        }
                    }
                    None => {
                        for y in 0..sy {
                            if visible((kx, self.sy_min + y, kz)) {
                                let i = base + y as usize * cx as usize;
                                bits[i >> 6] |= 1 << (i & 63);
                            }
                        }
                    }
                }
            };
            match update {
                Some(cols) => {
                    for &(kx, kz) in cols {
                        // (the slots of a column share their origin's x and z: `sort_chunks` sets them together; a column the window does not hold has no slot)
                        let base = (kz.rem_euclid(cz) * sy * cx + kx.rem_euclid(cx)) as usize;
                        let o = self.slots[base].origin;
                        if (o.0 >> 4, o.2 >> 4) == (kx, kz) {
                            set_column(&mut bits, kx, kz, base);
                        }
                    }
                }
                None => {
                    bits.clear();
                    bits.resize(words, 0);
                    for z in 0..cz {
                        for x in 0..cx {
                            let base = (z * sy * cx + x) as usize;
                            let o = self.slots[base].origin;
                            set_column(&mut bits, o.0 >> 4, o.2 >> 4, base);
                        }
                    }
                    #[cfg(test)]
                    {
                        self.vis.full += 1;
                    }
                }
            }
            self.vis.bits = bits;
            self.vis.stamp = Some(stamp);
        }
        self.vis.ready = true;
    }

    /// SOD-6 switched on while the game runs: the sections meshed from now on have their faces (`wants_faces`).
    pub fn ensure_faces(&mut self, atlas: &Atlas) {
        if self.opaque.is_none() && wants_faces() {
            self.opaque = Some(std::sync::Arc::new(crate::occlusion::OpaqueMap::from_atlas(atlas)));
        }
    }

    /// LOWEND-FOG: the plan of the frame's terrain passes for the sections wholly past the fog end (None: every section is drawn).
    pub fn set_fog_cull(&mut self, plan: Option<crate::fog_cull::Plan>) {
        self.fog_cull = plan;
    }

    /// GFXFIX-3: the dynamic lights of the frame's terrain passes (nothing is sent while there are none and the sink was told so).
    pub fn set_dyn_lights(&mut self, lights: &[crate::dyn_lights::Source]) {
        if lights.is_empty() && !self.dyn_lights_sent {
            return;
        }
        self.sink.set_dyn_lights(lights);
        self.dyn_lights_sent = !lights.is_empty();
    }

    /// SOD-6: the camera of the frame's next terrain passes; the first of them walks the section graph from it (None: they draw every
    /// visible section).
    pub fn set_graph_view(&mut self, view: Option<GraphView>) {
        self.graph_view = view;
        // (SOD-9: the entities of this frame ask for a walk of this frame; the first terrain pass makes it)
        self.walk.used = false;
    }

    /// The slot that holds the section `key` now (None: the window does not hold it, or it is above or below the world).
    fn slot_of(&self, key: (i32, i32, i32)) -> Option<usize> {
        let i = self.slot_index(key)?;
        let slot = self.slots.get(i)?;
        (slot.origin == (key.0.wrapping_mul(16), key.1 * 16, key.2.wrapping_mul(16))).then_some(i)
    }

    /// SOD-6: whether this frame leaves out what a walk of the section graph did not touch, and which walk (`walk.done`). A walk is made for an
    /// eye box (the eye's near reach plus `section_graph::EYE_MARGIN`) and a view cone (the frustum's corners plus `TURN_MARGIN`) and holds while
    /// the frame's eye and frustum are inside them, the window's slots hold the same sections and no section it touched lost blocking quads
    /// (`Done::holds`). It is made on a worker thread from a copy of the slots, from the frame on which the one in use stops being good enough;
    /// a frame without a walk that holds draws every visible section. With `section_graph::sync` (the differential test) it is made here, for
    /// each frame.
    fn walk_graph(&mut self, view: &GraphView) -> bool {
        let Some(corners) = crate::section_graph::corner_dirs(view.frustum.projection(), view.frustum.model()) else { return false };
        let sync = crate::section_graph::sync();
        if !sync {
            if let Some(d) = self.walk.worker.as_mut().and_then(|w| w.poll()) {
                crate::frame_log::count("#graph_visited", u64::from(d.visited));
                self.walk.done = Some(d);
            }
        }
        let holds = |run: &GraphRun| run.done.as_ref().is_some_and(|d| d.holds(run.epoch, view.eye, view.radius, &corners, &run.opened));
        let good = holds(&self.walk);
        // a new walk: none holds, or the eye or the view near the edge of the one in use, or a section changed since it was made (one that got quads
        // may hide more: a walk made while the world was loading would hold on, drawing everything)
        // (a walk that holds is made again for the sections that changed since at most every 100 ms: while chunks load and light changes,
        // sections are meshed again every frame, and the copy of the window is not free)
        let recent = self.walk.sent.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(100));
        let fresh = self.walk.done.as_ref().is_some_and(|d| {
            let moved = (0..3).map(|i| (view.eye[i] - d.eye[i]).abs()).fold(0f64, f64::max);
            let turned = crate::section_graph::Cone::around(&corners, crate::section_graph::margins().1 * 0.5);
            moved <= crate::section_graph::margins().0 * 0.5 && corners.iter().all(|c| d.cone.holds(*c)) && turned.within(&d.cone) && (self.walk.seq == d.seq || (good && recent))
        });
        if sync || !good || !fresh {
            let busy = self.walk.worker.as_ref().is_some_and(|w| w.busy());
            if sync || !busy {
                let job = crate::frame_log::span("graph_job", || self.graph_job(view, &corners, sync));
                // (changes older than the walk in use and the one being made are no longer needed)
                let keep = self.walk.done.as_ref().map_or(job.seq, |d| d.seq.min(job.seq));
                self.walk.opened.retain(|&(s, _)| s >= keep);
                if sync {
                    let d = crate::section_graph::run_job(job, &mut self.walk.sync_mirror, &mut self.walk.walk);
                    crate::frame_log::count("#graph_visited", u64::from(d.visited));
                    self.walk.done = Some(d);
                    return holds(&self.walk);
                }
                self.walk.worker.get_or_insert_with(crate::section_graph::Worker::new).send(job);
                self.walk.sent = Some(std::time::Instant::now());
                crate::frame_log::count("#graph_jobs", 1);
            }
        }
        good
    }

    /// RENDER-AUDIT: every sixteenth frame under `chunk_audit=light` (AUDIT-SAMPLE; every frame under `full`, none under `off`) with a walk that holds, up to two sections the walk left out
    /// (visible by the game's flag, with a drawn list, among the nearest) are tried with random segments from the eye to points of them that the frame
    /// can see, against the quads the walk's data was made from (`section_graph::audit_section`). A segment that reaches one unblocked means the graph
    /// hides what the screen shows: the graph is left out for [`AUDIT_OFF`] (this frame too), the finding goes to the flight recorder with the section,
    /// the eye and the walk's numbers. Returns whether the walk may be used.
    fn audit_graph(&mut self, view: &GraphView, cam: (f64, f64, f64), visible: &dyn Fn((i32, i32, i32)) -> bool) -> bool {
        let mode = crate::gfx_options::chunk_audit();
        if mode == crate::gfx_options::ChunkAudit::Off {
            return true;
        }
        self.walk.audit.frames += 1;
        if !crate::gfx_options::graph_audit_due(mode, self.walk.audit.frames) {
            return true;
        }
        let frames = self.walk.audit.frames;
        let mut rng = if self.walk.audit.rng == 0 { 0x9E37_79B9_7F4A_7C15 } else { self.walk.audit.rng };
        // the candidates: the sections the walk left out, one of five of those among the nearest (rotating), two at most
        let rotate = (frames / if mode == crate::gfx_options::ChunkAudit::Light { crate::gfx_options::graph_audit_period() } else { 3 }) as usize % 5;
        let mut picked: Vec<(usize, (i32, i32, i32))> = Vec::new();
        let mut ghosts = 0usize;
        for &s in self.sorted.iter().take(1500) {
            let slot = &self.slots[s];
            if slot.lists[0] == 0 {
                continue;
            }
            let o = slot.origin;
            let key = (o.0 >> 4, o.1 >> 4, o.2 >> 4);
            if !visible(key) || self.graph_drawn(s) || slot.graph.vis.as_deref().is_some_and(|v| v.is_stripped()) {
                continue;
            }
            ghosts += 1;
            if ghosts % 5 == rotate {
                picked.push((s, key));
                if picked.len() >= 2 {
                    break;
                }
            }
        }
        let seams = self.graph_seams;
        let quad = |dir: usize, x: i32, y: i32, z: i32| -> bool {
            let k = (x >> 4, y >> 4, z >> 4);
            let Some(i) = self.slot_of(k) else { return false };
            let slot = &self.slots[i];
            if slot.lists[0] == 0 || slot.graph.vis.is_none() {
                return false;
            }
            // (a far section keeps no faces: it counts as blocking, so the audit never blames the graph for it)
            if slot.graph.vis.as_deref().is_some_and(|v| v.is_stripped()) {
                return true;
            }
            let l = [x & 15, y & 15, z & 15];
            let axis = dir >> 1;
            if seams && (l[axis] == if dir & 1 == 1 { 15 } else { 0 } || (0..3).any(|o| o != axis && (l[o] == 0 || l[o] == 15))) {
                return false;
            }
            self.occ.get(&k).is_some_and(|m| m.get(dir, l[0], l[1], l[2]))
        };
        let in_view = |p: [f64; 3]| view.frustum.is_visible(cam, p, p);
        let mut caught = None;
        for &(_, key) in &picked {
            if let Some(p) = crate::section_graph::audit_section(view.eye, view.radius, key, 24, &mut rng, &in_view, &quad) {
                caught = Some((key, p));
                break;
            }
        }
        let checked = picked.len() as u64;
        self.walk.audit.rng = rng;
        self.walk.audit.checked += checked;
        let Some((key, p)) = caught else { return true };
        let now = std::time::Instant::now();
        let a = &mut self.walk.audit;
        a.violations += 1;
        a.off_until = Some(now + AUDIT_OFF);
        if a.logged.is_none_or(|t| now.duration_since(t) > std::time::Duration::from_secs(2)) {
            a.logged = Some(now);
            let (seq, epoch, visited) = self.walk.done.as_ref().map_or((0, 0, 0), |d| (d.seq, d.epoch, d.visited));
            let text = format!(
                "section graph hid section {key:?} that a segment from the eye {:?} reaches at {p:?} (reach {:.2}, {} ghosts, walk seq {seq} epoch {epoch} visited {visited}, {} changes since, seams {seams}); graph off for {} s (violation #{})",
                view.eye,
                view.radius,
                ghosts,
                self.walk.opened.len(),
                AUDIT_OFF.as_secs(),
                self.walk.audit.violations
            );
            eprintln!("[client] graph-audit: {text}");
            crate::flight::event("graph-audit", format_args!("{text}"));
        }
        false
    }

    /// RENDER-AUDIT: what the sink's audit found since the last call (`TerrainSink::take_audit`), to the flight recorder. Returns the sections the sink lost
    /// that the game still holds a mesh of: the caller has them meshed again, which uploads them anew (each at most once in five seconds).
    pub fn poll_audit(&mut self) -> Vec<(i32, i32, i32)> {
        let mut out = Vec::new();
        let Some(r) = self.sink.take_audit() else { return out };
        for l in &r.lines {
            eprintln!("[client] vk-audit: {l}");
            crate::flight::event("vk-audit", format_args!("{l}"));
        }
        let a = &self.walk.audit;
        if let Some(c) = &r.counters {
            crate::flight::event(
                "vk-frame",
                format_args!("{c} | graph: opaque listed {} graph-out {} fog-out {}, audit checked {} caught {}, healed {}", a.last[0], a.last[1], a.last[2], a.checked, a.violations, a.healed_total),
            );
        }
        let now = std::time::Instant::now();
        let recent = std::time::Duration::from_secs(5);
        for key in r.lost {
            if !self.sections.contains_key(&key) || self.walk.audit.healed.get(&key).is_some_and(|t| now.duration_since(*t) < recent) {
                continue;
            }
            self.walk.audit.healed.insert(key, now);
            out.push(key);
            if out.len() >= 256 {
                break;
            }
        }
        self.walk.audit.healed.retain(|_, t| now.duration_since(*t) < std::time::Duration::from_secs(60));
        if !out.is_empty() {
            self.walk.audit.healed_total += out.len() as u64;
            let text = format!("{} lost sections are meshed again, first {:?}", out.len(), out[0]);
            eprintln!("[client] vk-audit: {text}");
            crate::flight::event("vk-audit", format_args!("{text}"));
        }
        out
    }

    /// SOD-6b: when the seam rule changed (`vk_watertight_seams`, or the terrain moved to another sink), the sections' components are made again from
    /// their faces under the new rule, and the walks made under the old one are dropped.
    fn remake_graph_for_seams(&mut self) {
        let generation = crate::section_graph::seams_generation();
        if generation == self.graph_seams_gen {
            return;
        }
        self.graph_seams_gen = generation;
        self.graph_seams = crate::section_graph::seams_open();
        let keys: Vec<(i32, i32, i32)> = self.graph.iter().filter(|(_, e)| e.vis.is_some()).map(|(k, _)| *k).collect();
        for key in keys {
            let vis = self.occ.get(&key).map(|f| std::sync::Arc::new(crate::section_graph::SectionVis::build(Some(&**f))));
            if let Some(e) = self.graph.get_mut(&key) {
                e.vis = vis;
            }
        }
        for i in 0..self.slots.len() {
            let o = self.slots[i].origin;
            self.slots[i].graph = self.graph.get(&(o.0 >> 4, o.1 >> 4, o.2 >> 4)).cloned().unwrap_or_default();
            SlotLog::put(&mut self.slot_log.spill, i, self.slots[i].graph.spill != 0);
        }
        // (the walks in use and in the making were made under the other rule)
        self.walk.epoch += 1;
        self.walk.done = None;
        self.walk.mirror.reset(self.slots.len());
    }

    /// CPU-2: what the walk's copy of the window lacks: every slot (`full`, or the log says the copy is none or out of date) or the slots changed since.
    fn take_window_delta(&mut self, full: bool) -> crate::section_graph::WindowDelta {
        let vis_of = |s: &Slot| if s.lists[0] != 0 { s.graph.vis.clone() } else { None };
        if full || self.walk.mirror.full {
            self.walk.mirror.reset(self.slots.len());
            self.walk.mirror.full = false;
            return crate::section_graph::WindowDelta::Full { origins: self.slots.iter().map(|s| s.origin).collect(), vis: self.slots.iter().map(vis_of).collect() };
        }
        let mut list = std::mem::take(&mut self.walk.mirror.list);
        let changes = list
            .iter()
            .map(|&i| {
                let s = &self.slots[i as usize];
                (i, s.origin, vis_of(s))
            })
            .collect();
        for &i in &list {
            self.walk.mirror.bits[i as usize >> 6] &= !(1u64 << (i & 63));
        }
        list.clear();
        self.walk.mirror.list = list;
        crate::section_graph::WindowDelta::Patch(changes)
    }

    /// SOD-6: a walk's copy of the window: the slots' sections and components, the quads of the sections the eye box touches.
    fn graph_job(&mut self, view: &GraphView, corners: &[[f64; 3]; 4], sync: bool) -> crate::section_graph::Job {
        let radius = view.radius + crate::section_graph::margins().0;
        let (lo, hi) = (view.eye.map(|v| ((v - radius).floor() as i32) >> 4), view.eye.map(|v| ((v + radius).floor() as i32) >> 4));
        let mut masks = Vec::new();
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    if let Some(m) = self.slot_of((x, y, z)).filter(|&i| self.slots[i].lists[0] != 0).and_then(|_| self.occ.get(&(x, y, z))) {
                        masks.push(((x, y, z), (**m).clone()));
                    }
                }
            }
        }
        // CPU-2: the worker keeps the window's slots and is sent the ones that changed since the job before (the first job, a new window, a new seam rule
        // and the main-thread walk: all of them, as before: `MC_CP3_OFF=graphmirror` keeps that for every job)
        let full = sync || self.walk.worker.is_none() || crate::cp3_switch::off("graphmirror");
        let window = self.take_window_delta(full);
        crate::frame_log::count("#graph_delta", match &window {
            crate::section_graph::WindowDelta::Full { origins, .. } => origins.len() as u64,
            crate::section_graph::WindowDelta::Patch(c) => c.len() as u64,
        });
        crate::section_graph::Job {
            seams: self.graph_seams,
            seq: self.walk.seq,
            epoch: self.walk.epoch,
            eye: view.eye,
            core: view.radius,
            radius,
            cone: crate::section_graph::Cone::around(corners, crate::section_graph::margins().1),
            count: (self.count_x, self.count_z),
            rows: (self.sy_min, self.sy_count),
            window,
            masks,
        }
    }

    /// SOD-6: whether the frame's walk reached the section of slot `i` or, for a section whose geometry leaves its box, one of the
    /// sections the geometry reaches into.
    fn graph_drawn(&self, i: usize) -> bool {
        let Some(done) = self.walk.done.as_ref() else { return true };
        let touched = |j: usize| done.touched.get(j).copied().unwrap_or(true);
        if touched(i) {
            return true;
        }
        let slot = &self.slots[i];
        let spill = slot.graph.spill;
        if spill == 0 {
            return false;
        }
        let o = slot.origin;
        let key = (o.0 >> 4, o.1 >> 4, o.2 >> 4);
        let range = |axis: usize| -(i32::from(spill >> (axis * 2) & 1))..=i32::from(spill >> (axis * 2 + 1) & 1);
        for dx in range(0) {
            for dy in range(1) {
                for dz in range(2) {
                    if (dx, dy, dz) != (0, 0, 0) && self.slot_of((key.0 + dx, key.1 + dy, key.2 + dz)).is_some_and(touched) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// SOD-8: the animated sprites the frame's terrain passes sample are made current in the texture the sink draws from: its own image (the native
    /// terrain records its image copies once per frame, before the first pass, so this is called at the frame's first pass and covers both layers)
    /// or the GL atlas texture. A sprite counts as sampled when a visible section's layer has a quad on it, or a block particle of the frame has it
    /// (`extra_sprites`). When the atlas has mip levels (F5: the filter reads texels round a quad's) every animated sprite is brought up to date.
    fn bring_sprites_up_to_date(&mut self, visible: &dyn Fn((i32, i32, i32)) -> bool) {
        let native = self.sink.wants_view();
        let behind = crate::anim_lazy::pending_mask(native);
        if behind == 0 {
            return;
        }
        let mut mask = self.extra_sprites;
        if self.mip_levels > 0 {
            mask = crate::anim_lazy::ALL;
        } else {
            // (PERF-GEN: only the bits of `behind` are taken from `mask` below, and the order of the sections does not change what they add, so the
            // scan goes over the slots that have a list and animated sprites, and asks the visibility of those that sample a sprite the texture is
            // behind with. A sprite no section shows keeps `behind` set for good: the scan then went over every slot of the window, with a flag
            // lookup for each that has a list, every frame)
            self.ensure_anim_slots();
            // (RD80-CPU-3: the visible bitmap is the flags' answer for the window as it is now; with it, the same sprites behind and the same slots, the
            // scan of the last frame gives the same sprites again)
            let stamp = self.vis.stamp.filter(|s| self.vis.ready && s.1 == self.walk.epoch && !crate::cp3_switch::off("animseen"));
            if let (Some(st), Some((b, g, vs, found))) = (stamp, self.anim_slots.seen) {
                if b == behind && g == self.anim_slots.gen && vs == st {
                    mask |= found;
                    crate::frame_log::count("#anim_seen", 1);
                    crate::cp3_switch::hit();
                    return self.take_sprites(native, mask);
                }
            }
            let mut found = 0u64;
            let mut complete = true;
            crate::frame_log::count("#anim_behind", u64::from(behind.count_ones()));
            crate::frame_log::count("#anim_list", self.anim_slots.list.len() as u64);
            let mut n_vis = 0u64;
            if !crate::cp3_switch::off("animfast") {
                // RD80-MOVE: each sprite the texture is behind with is asked of the slots that sample it only (one list a sprite): the first visible one answers
                // it. The answer for a sprite does not depend on the others, so the order and the early exit of the loop below do not matter. A sprite the
                // block particles show needs no answer; then the scan is not kept (the sprites it left out are not part of what it is kept for).
                let todo_all = behind & !mask;
                let keep = stamp.is_some() && mask & behind == 0;
                let slots = &self.slots;
                let AnimSlots { by_bit, bits_of, .. } = &mut self.anim_slots;
                let mut todo = todo_all;
                let mut n_iter = 0u64;
                while todo != 0 {
                    let b = todo.trailing_zeros() as usize;
                    todo &= todo - 1;
                    let bit = 1u64 << b;
                    let list = &mut by_bit[b];
                    let mut i = 0;
                    while i < list.len() {
                        let s = list[i] as usize;
                        let slot = &slots[s];
                        n_iter += 1;
                        if !slot.has_list_and_anim() || (slot.anim[0] | slot.anim[1]) & bit == 0 {
                            bits_of[s] &= !bit;
                            list.swap_remove(i);
                            continue;
                        }
                        let o = slot.origin;
                        n_vis += 1;
                        if visible((o.0 >> 4, o.1 >> 4, o.2 >> 4)) {
                            found |= bit;
                            break;
                        }
                        i += 1;
                    }
                }
                crate::frame_log::count("#anim_iter", n_iter);
                crate::frame_log::count("#anim_vis", n_vis);
                mask |= found;
                self.anim_slots.seen = stamp.filter(|_| keep).map(|st| (behind, self.anim_slots.gen, st, found));
                return self.take_sprites(native, mask);
            }
            let AnimSlots { list, member, .. } = &mut self.anim_slots;
            let slots = &self.slots;
            let mut i = 0;
            while i < list.len() {
                let s = list[i] as usize;
                let slot = &slots[s];
                if !slot.has_list_and_anim() {
                    member[s] = false;
                    list.swap_remove(i);
                    continue;
                }
                i += 1;
                let bits = slot.anim[0] | slot.anim[1];
                if bits & behind == 0 {
                    continue;
                }
                let o = slot.origin;
                n_vis += 1;
                if !visible((o.0 >> 4, o.1 >> 4, o.2 >> 4)) {
                    continue;
                }
                mask |= bits;
                found |= bits;
                if mask & behind == behind {
                    complete = false;
                    break;
                }
            }
            crate::frame_log::count("#anim_vis", n_vis);
            // (a scan that stopped early saw only part of the sections: not kept)
            self.anim_slots.seen = stamp.filter(|_| complete).map(|st| (behind, self.anim_slots.gen, st, found));
        }
        self.take_sprites(native, mask);
    }

    /// The end of [`Self::bring_sprites_up_to_date`]: the sprites of `mask` are made current.
    fn take_sprites(&mut self, native: bool, mask: u64) {
        if native {
            let pending = crate::anim_lazy::take_terrain(mask);
            if let (false, Some(atlas)) = (pending.is_empty(), crate::anim_lazy::atlas()) {
                for &(i, frame) in &pending {
                    crate::anim_lazy::count_terrain(atlas.sprites[i].frames[frame].len());
                }
                self.atlas_sprites_changed(&atlas, &pending);
            }
        } else {
            crate::anim_lazy::use_gl_mask(mask);
        }
    }

    /// SOD-8: every animated sprite is brought up to date in the native terrain's image (the lazy uploads are switched off).
    pub fn flush_terrain_sprites(&mut self) {
        if self.sink.wants_view() {
            let pending = crate::anim_lazy::take_terrain(crate::anim_lazy::ALL);
            if let (false, Some(atlas)) = (pending.is_empty(), crate::anim_lazy::atlas()) {
                for &(i, frame) in &pending {
                    crate::anim_lazy::count_terrain(atlas.sprites[i].frames[frame].len());
                }
                self.atlas_sprites_changed(&atlas, &pending);
            }
        }
    }

    /// SOD-8: something else the frame draws samples the terrain's atlas image (the block particles, with these animated sprites): the frame's first
    /// terrain pass brings them up to date as well as those of the visible sections.
    pub fn set_extra_sprites(&mut self, mask: u64) {
        self.extra_sprites = mask;
    }

    /// The layer 0 counts of `WorldRenderer.renderChunks` (F3 `C:` / `F:` / `O:` / `E:`): every render chunk of the window
    /// (`sortedChunks`, loaded or not) is counted; one with no opaque geometry (no compiled section: vanilla's `layerEmpty`)
    /// is empty, else one the frustum test left out (`visible`) is invisible, else it is compiled. Occluded is always 0:
    /// the occlusion queries run only with `advancedOpengl`, which the port does not do.
    pub fn chunk_counts(&mut self, visible: impl Fn((i32, i32, i32)) -> bool) -> crate::debug_info::RenderCounts {
        let mut c = crate::debug_info::RenderCounts { chunks: self.sorted.len() as i32, ..Default::default() };
        // (PERF-1: the slots without a layer 0 list are the rest of the window; only the others are tested)
        let on = draw_lists();
        if on {
            self.ensure_listed();
        }
        let order: &[usize] = if on { &self.listed.by_layer[0] } else { &self.sorted };
        for &s in order {
            let slot = &self.slots[s];
            if slot.lists[0] == 0 {
                continue;
            }
            let o = slot.origin;
            if !visible((o.0 >> 4, o.1 >> 4, o.2 >> 4)) {
                c.invisible += 1;
            } else {
                c.compiled += 1;
            }
        }
        c.empty = c.chunks - c.invisible - c.compiled;
        c
    }

    /// `MC_MESH_ORDER_LOG`: whether a section of the column `(cx, cz)` in the window is flagged visible (`cullChunks`), meshed or not.
    pub fn column_drawn(&self, cx: i32, cz: i32, visible: &dyn Fn((i32, i32, i32)) -> bool) -> bool {
        if self.count_x <= 0 || self.slots.is_empty() || !self.in_window(cx, cz) {
            return false;
        }
        let (x, z) = (cx.rem_euclid(self.count_x), cz.rem_euclid(self.count_z));
        let _ = (x, z);
        (self.sy_min..self.sy_min + self.sy_count).any(|y| visible((cx, y, cz)))
    }

    /// `MC_MESH_ORDER_LOG`: whether the window holds a drawable mesh (a display list) in some section of the column `(cx, cz)`.
    pub fn column_meshed(&self, cx: i32, cz: i32) -> bool {
        if self.count_x <= 0 || self.slots.is_empty() || !self.in_window(cx, cz) {
            return false;
        }
        let (x, z) = (cx.rem_euclid(self.count_x), cz.rem_euclid(self.count_z));
        self.col_listed[(z * self.count_x + x) as usize] > 0
    }

    /// RD80-1: a number nobody else has had, made again whenever a window column gains its first or loses its last drawable mesh (`column_meshed` flips), or the window is made again.
    pub fn meshed_generation(&self) -> u64 {
        self.meshed_gen
    }
}

/// The next number for [`WorldRenderer::mask_epoch`] (one counter for all renderers: a renderer made again never repeats an old one).
fn next_mask_epoch() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl WorldRenderer {
    /// What `masks` answers may differ for any section (the window moved or was made again, the world was replaced, a slot got another section).
    fn bump_window(&mut self) {
        self.mask_epoch = next_mask_epoch();
        self.win_epoch = self.mask_epoch;
    }
}

impl crate::occlusion::Source for WorldRenderer {
    fn mask_epoch(&self) -> Option<u64> {
        Some(self.mask_epoch)
    }

    fn window_epoch(&self) -> Option<u64> {
        Some(self.win_epoch)
    }

    fn section_version(&self, key: (i32, i32, i32)) -> Option<u64> {
        Some(self.sec_ver.get(&key).copied().unwrap_or(0))
    }

    fn async_cull(&self) -> Option<&crate::cull_async::Handle> {
        self.cull.as_ref().filter(|h| h.is_active())
    }

    /// A section's faces count only while its layer-0 list exists (`replace` keeps them in step) and its column is in the window
    /// `render_pass` walks.
    fn masks(&self, sx: i32, sy: i32, sz: i32) -> Option<&crate::occlusion::FaceMasks> {
        if !self.window_sorted {
            return None;
        }
        let m = self.occ.get(&(sx, sy, sz))?;
        if !self.in_window(sx, sz) || !self.sections.get(&(sx, sy, sz)).is_some_and(|l| l.0[0] != 0) {
            return None;
        }
        Some(&**m)
    }

    /// SOD-9: the frame's walk of the section graph exists (`walk.used`: it holds for this eye and view) and touched none of the sections the box
    /// touches. A section outside the render window, or one the walk has no entry for, counts as reached.
    fn unreached(&self, b: [f64; 6]) -> bool {
        if !self.window_sorted || !self.walk.used || !crate::section_graph::active() {
            return false;
        }
        let Some(done) = self.walk.done.as_ref() else { return false };
        if !crate::occlusion::kept_on() {
            return crate::occlusion::bounds_unreached(b, |key| self.slot_of(key).is_none_or(|i| done.touched.get(i).copied().unwrap_or(true)));
        }
        // (CULL-FARM: a touched section is not enough: the cells of the box must be among those the walk reached, or in the components it reached)
        crate::occlusion::bounds_unreached_cells(b, |key, lo, hi| match self.slot_of(key) {
            None => true,
            Some(i) => {
                let Some(&touched) = done.touched.get(i) else { return true };
                let start = done.starts.iter().find(|s| s.0 == key).map(|s| &s.1);
                crate::section_graph::cells_reached(touched, start, done.reached.get(i).copied().unwrap_or(!0), done.vis.get(i).and_then(|v| v.as_deref()), lo, hi)
            }
        })
    }
}

impl Drop for WorldRenderer {
    fn drop(&mut self) {
        // (SOD-8: the lazy uploads were bound to this renderer's texture)
        crate::anim_lazy::disable_for(self.atlas);
        for (key, handle) in self.sections.drain() {
            self.sink.remove_section(key, handle);
        }
        unsafe {
            gl::DeleteTextures(1, &self.atlas.0);
        }
    }
}

// ---- entities (immediate mode, from the atlas)

/// Face shading (`BlockRenderer`): bottom 0.5, top 1.0, z faces 0.8, x faces 0.6.
const SHADE: [f32; 6] = [0.5, 1.0, 0.8, 0.8, 0.6, 0.6];

fn full() -> [f32; 6] {
    [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]
}

/// The quad of a face of the box `s` (min x, y, z, max x, y, z): four corners, counter-clockwise from outside.
fn face_quad(d: usize, s: [f32; 6]) -> [[f32; 3]; 4] {
    let [x0, y0, z0, x1, y1, z1] = s;
    match d {
        0 => [[x0, y0, z1], [x0, y0, z0], [x1, y0, z0], [x1, y0, z1]],
        1 => [[x1, y1, z1], [x1, y1, z0], [x0, y1, z0], [x0, y1, z1]],
        2 => [[x0, y1, z0], [x1, y1, z0], [x1, y0, z0], [x0, y0, z0]],
        3 => [[x0, y1, z1], [x0, y0, z1], [x1, y0, z1], [x1, y1, z1]],
        4 => [[x0, y1, z1], [x0, y1, z0], [x0, y0, z0], [x0, y0, z1]],
        _ => [[x1, y0, z1], [x1, y0, z0], [x1, y1, z0], [x1, y1, z1]],
    }
}

/// A small untextured cube (an item that is not a block).
#[allow(dead_code)]
pub fn draw_plain_cube(size: f32, color: [f32; 3]) {
    unsafe {
        gl::Disable(gl::TEXTURE_2D);
        gl::Begin(gl::QUADS);
        for (d, &shade) in SHADE.iter().enumerate() {
            gl::Color3f(color[0] * shade, color[1] * shade, color[2] * shade);
            for p in face_quad(d, full()) {
                gl::Vertex3f((p[0] - 0.5) * size, (p[1] - 0.5) * size, (p[2] - 0.5) * size);
            }
        }
        gl::End();
        gl::Enable(gl::TEXTURE_2D);
    }
}

/// `WorldRenderer.renderBlockOutline` for the box `bounds` (world coordinates, the block's `getOutlineShape`): blended black
/// 0.4 lines 2 wide without depth writes or alpha test, the box grown by 0.002F and moved by minus the camera in double
/// arithmetic, then two line loops and the four verticals as `renderOutline` orders them.
pub fn draw_outline(bounds: [f64; 6], cam: (f64, f64, f64)) {
    let e = 0.002f32 as f64;
    let (x0, y0, z0) = (bounds[0] - e + -cam.0, bounds[1] - e + -cam.1, bounds[2] - e + -cam.2);
    let (x1, y1, z1) = (bounds[3] + e + -cam.0, bounds[4] + e + -cam.1, bounds[5] + e + -cam.2);
    let v = |x: f64, y: f64, z: f64| unsafe { gl::Vertex3f(x as f32, y as f32, z as f32) };
    unsafe {
        gl::Enable(gl::BLEND);
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        gl::Color4f(0.0, 0.0, 0.0, 0.4);
        gl::LineWidth(2.0);
        gl::Disable(gl::TEXTURE_2D);
        gl::DepthMask(gl::FALSE);
        gl::Disable(gl::ALPHA_TEST);
        for y in [y0, y1] {
            gl::Begin(gl::LINE_STRIP);
            v(x0, y, z0);
            v(x1, y, z0);
            v(x1, y, z1);
            v(x0, y, z1);
            v(x0, y, z0);
            gl::End();
        }
        gl::Begin(gl::LINES);
        v(x0, y0, z0);
        v(x0, y1, z0);
        v(x1, y0, z0);
        v(x1, y1, z0);
        v(x1, y0, z1);
        v(x1, y1, z1);
        v(x0, y0, z1);
        v(x0, y1, z1);
        gl::End();
        gl::Enable(gl::ALPHA_TEST);
        gl::DepthMask(gl::TRUE);
        gl::Enable(gl::TEXTURE_2D);
        gl::Disable(gl::BLEND);
    }
}

/// `DistanceChunkSorter.compare`: `(int) ((d(a) - d(b)) * 1024.0)`, negative when `a` goes first.
fn distance_cmp(da: f64, db: f64) -> i32 {
    ((da - db) * 1024.0) as i32
}

/// `Arrays.sort(sortedChunks, new DistanceChunkSorter(camera))` over `(distance, slot)` pairs in the previous order: the order of the stable
/// bottom-up merge sort the port was made with ([`merge_sort_distances`]), found (PERF-STREAM) by the standard library's adaptive stable sort by
/// distance plus a replay of the merges inside each group of near ties.
///
/// The comparator truncates `(da - db) * 1024`, so two sections less than 1/1024 apart compare equal while each may differ from a third: not an
/// ordering, and the merge sort's answer depends on its own steps. Sorted by distance, cut the list wherever two neighbours compare as "before"
/// through the comparator itself: the float subtraction, the product and the truncation are monotone, so every element of a group then compares
/// "before" every element of a later group, and the merges, which keep their runs grouped, put the groups in this order. Inside a group the merges
/// decide between two of its elements exactly as they would with the others removed, except that the runs are the blocks of the WHOLE list
/// (positions `k * 2w ..`), so a group of near ties is merged again by the original positions of its elements ([`merge_group`]); a group of equal
/// distances, or of distances all within 1/1024 of each other (the comparator says equal for every pair), keeps the previous order (the merge
/// sort takes the left run on equality). The previous order is nearly sorted after a move of 4 blocks, which the adaptive sort takes fast
/// (RD 32: 67600 slots in 2 ms; the merge sort took 5.5 ms).
fn distance_sort(v: &mut Vec<(f64, usize)>, tmp: &mut Vec<(f64, usize)>) {
    let n = v.len();
    // (the distance and the position in the previous order)
    tmp.clear();
    tmp.extend(v.iter().enumerate().map(|(i, p)| (p.0, i)));
    tmp.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut groups, mut grouped) = (0u64, 0u64);
    let mut i = 0;
    while i < n {
        let mut j = i + 1;
        let mut near = false;
        while j < n && distance_cmp(tmp[j - 1].0, tmp[j].0) >= 0 {
            near |= tmp[j - 1].0 != tmp[j].0;
            j += 1;
        }
        if near {
            if distance_cmp(tmp[i].0, tmp[j - 1].0) == 0 {
                // (the whole group compares equal, its ends too: usually distances equal but for the last bit of the float sums; equal
                // elements keep the previous order in every merge)
                tmp[i..j].sort_unstable_by_key(|e| e.1);
            } else {
                groups += 1;
                grouped += (j - i) as u64;
                merge_group(&mut tmp[i..j], n);
            }
        }
        i = j;
    }
    crate::frame_log::count("#sort_groups", groups);
    crate::frame_log::count("#sort_grouped", grouped);
    for t in tmp.iter_mut() {
        t.1 = v[t.1].1;
    }
    std::mem::swap(v, tmp);
}

/// The bottom-up merges of a list of `n` restricted to one group of near ties (`(distance, position in the list)`): the group's elements in the
/// order the whole list's merge sort gives them (see [`distance_sort`]).
fn merge_group(group: &mut [(f64, usize)], n: usize) {
    group.sort_by_key(|e| e.1);
    // (each run: its block at this width, and its elements)
    let mut runs: Vec<(usize, Vec<(f64, usize)>)> = group.iter().map(|&e| (e.1, vec![e])).collect();
    let mut width = 1;
    while width < n {
        let mut next = Vec::with_capacity(runs.len());
        let mut it = runs.into_iter().peekable();
        while let Some((block, left)) = it.next() {
            if block & 1 == 0 && it.peek().is_some_and(|r| r.0 == block + 1) {
                let (_, right) = it.next().unwrap();
                let mut out = Vec::with_capacity(left.len() + right.len());
                let (mut l, mut r) = (0, 0);
                while l < left.len() && r < right.len() {
                    if distance_cmp(right[r].0, left[l].0) < 0 {
                        out.push(right[r]);
                        r += 1;
                    } else {
                        out.push(left[l]);
                        l += 1;
                    }
                }
                out.extend_from_slice(&left[l..]);
                out.extend_from_slice(&right[r..]);
                next.push((block >> 1, out));
            } else {
                next.push((block >> 1, left));
            }
        }
        runs = next;
        width *= 2;
    }
    let mut k = 0;
    for (_, run) in runs {
        for e in run {
            group[k] = e;
            k += 1;
        }
    }
}

/// The bottom-up stable merge sort the port was made with, through `distance_cmp`: the reference of `distance_sort` (its tests).
#[cfg(test)]
fn merge_sort_distances(v: &mut Vec<(f64, usize)>, tmp: &mut Vec<(f64, usize)>) {
    tmp.clear();
    tmp.extend_from_slice(v);
    let n = v.len();
    let mut width = 1;
    while width < n {
        let mut i = 0;
        while i < n {
            let mid = (i + width).min(n);
            let hi = (i + 2 * width).min(n);
            let (mut l, mut r, mut k) = (i, mid, i);
            while l < mid && r < hi {
                if distance_cmp(v[r].0, v[l].0) < 0 {
                    tmp[k] = v[r];
                    r += 1;
                } else {
                    tmp[k] = v[l];
                    l += 1;
                }
                k += 1;
            }
            tmp[k..k + (mid - l)].copy_from_slice(&v[l..mid]);
            k += mid - l;
            tmp[k..k + (hi - r)].copy_from_slice(&v[r..hi]);
            i += 2 * width;
        }
        std::mem::swap(v, tmp);
        width *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_jobs_per_frame_follow_the_frame_length() {
        // a fast frame keeps the 96; a slow one gets more so the jobs per second hold up
        assert_eq!(sort_jobs_for(1.25), SORT_JOBS_PER_FRAME);
        assert_eq!(sort_jobs_for(0.0), SORT_JOBS_PER_FRAME);
        assert_eq!(sort_jobs_for(f64::NAN), SORT_JOBS_PER_FRAME);
        let per_s = |fps: f64| sort_jobs_for(1000.0 / fps) as f64 * fps;
        assert!(per_s(60.0) > 96.0 * 60.0 * 2.0 && per_s(30.0) >= 8.0 * 96.0 * 30.0 - 1.0);
        // a stall does not hand the worker an unbounded batch
        assert_eq!(sort_jobs_for(5000.0), 8 * SORT_JOBS_PER_FRAME);
    }

    /// CLIENT-PERF-4: the keyed sort of the translucent pass gives the order of `sort_by` with the distance in the comparator, ties included (stable).
    #[test]
    fn the_keyed_far_to_near_sort_is_the_comparator_sort() {
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move |m: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % m
        };
        let (mut keyed, mut unsorted) = (Vec::new(), Vec::new());
        let mut ties_buf = Vec::new();
        for n in [0usize, 1, 2, 7, 100, 1500] {
            for case in 0..4 {
                // (few distinct origins: many ties; the handle tells equal origins apart, so a wrong tie order shows)
                let spread = if case == 0 { 3 } else { 40 };
                let draws: Vec<SectionDraw> = (0..n)
                    .map(|i| SectionDraw { handle: i as u32 + 1, origin: (next(spread) as i32 * 16 - 100, next(8) as i32 * 16, next(spread) as i32 * 16), lod: 0, ghost: next(2) == 0 })
                    .collect();
                let cam = (next(400) as f64 / 4.0 - 20.0, 70.5, next(400) as f64 / 4.0 - 20.0);
                let dist = |o: (i32, i32, i32)| {
                    let d = [f64::from(o.0) + 8.0 - cam.0, f64::from(o.1) + 8.0 - cam.1, f64::from(o.2) + 8.0 - cam.2];
                    d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
                };
                let mut want = draws.clone();
                want.sort_by(|a, b| dist(b.origin).total_cmp(&dist(a.origin)));
                let mut got = draws.clone();
                sort_far_to_near(&mut got, &mut keyed, &mut unsorted, None, cam);
                assert_eq!(got, want, "n {n} case {case}");
                // (RD80-MOVE: a list made in another order, with the rank of each in the order `draws` has: the same result)
                let mut order: Vec<usize> = (0..n).collect();
                for i in (1..n).rev() {
                    order.swap(i, next(i as u64 + 1) as usize);
                }
                let mut shuffled: Vec<SectionDraw> = order.iter().map(|&i| draws[i]).collect();
                ties_buf.clear();
                ties_buf.extend(order.iter().map(|&i| i as u32));
                sort_far_to_near(&mut shuffled, &mut keyed, &mut unsorted, Some(&ties_buf), cam);
                assert_eq!(shuffled, want, "n {n} case {case} shuffled");
            }
        }
    }

    /// RD80-MOVE-2: the adaptive sort gives the order of the plain one, over a walk of cameras with slots that come and go and a window that is made again.
    #[test]
    fn the_adaptive_sort_gives_the_order_of_the_plain_sort() {
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move |m: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % m
        };
        let (mut keyed, mut unsorted, mut keyed2, mut unsorted2) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut prev = PrevOrder::default();
        // a window of 40 x 40 columns x 4 rows of slots; each has an origin; a slot may have a list or not
        let slot_count = 6400usize;
        let origin_of = |s: usize| (((s % 40) as i32) * 16, ((s / 1600) as i32) * 16, (((s / 40) % 40) as i32) * 16);
        let mut cam = (300.0f64, 40.5f64, 300.0f64);
        let mut present: Vec<bool> = (0..slot_count).map(|_| next(3) != 0).collect();
        for frame in 0..300 {
            match next(20) {
                0 => cam = (next(640) as f64, 40.5, next(640) as f64),
                1 => {
                    for _ in 0..30 {
                        let s = next(slot_count as u64) as usize;
                        present[s] = !present[s];
                    }
                }
                _ => {
                    cam.0 += next(100) as f64 / 100.0;
                    cam.2 -= next(100) as f64 / 100.0;
                }
            }
            // the list in slot order with the ties the window's order gives (here a fixed permutation of the slots); some visible slots drop out each frame
            let slot_ids: Vec<u32> = (0..slot_count).filter(|&s| present[s] && (frame % 2 == 0 || next(5) != 0)).map(|s| s as u32).collect();
            let ties: Vec<u32> = slot_ids.iter().map(|&s| (s * 7919) % 6400).collect();
            let draws: Vec<SectionDraw> = slot_ids.iter().map(|&s| SectionDraw { handle: s + 1, origin: origin_of(s as usize), lod: 0, ghost: false }).collect();
            let mut want = draws.clone();
            sort_far_to_near(&mut want, &mut keyed2, &mut unsorted2, Some(&ties), cam);
            let mut got = draws.clone();
            sort_far_to_near_adaptive(&mut got, &mut keyed, &mut unsorted, &mut prev, &slot_ids, &ties, slot_count, cam);
            assert_eq!(got, want, "frame {frame}");
            if frame == 200 {
                // the window made again with another number of slots: the old places are forgotten
                let few: Vec<u32> = slot_ids.iter().copied().take(5).collect();
                let tie5: Vec<u32> = few.iter().map(|&s| s % 5).collect();
                let d5: Vec<SectionDraw> = few.iter().map(|&s| SectionDraw { handle: s + 1, origin: origin_of(s as usize), lod: 0, ghost: false }).collect();
                let mut w = d5.clone();
                sort_far_to_near(&mut w, &mut keyed2, &mut unsorted2, Some(&tie5), cam);
                let mut g = d5.clone();
                sort_far_to_near_adaptive(&mut g, &mut keyed, &mut unsorted, &mut prev, &few, &tie5, slot_count + 1, cam);
                assert_eq!(g, w);
                // (and back to the old size: the places of the five are forgotten with the table)
            }
        }
        let mut e: Vec<SectionDraw> = Vec::new();
        sort_far_to_near_adaptive(&mut e, &mut keyed, &mut unsorted, &mut prev, &[], &[], slot_count, cam);
        assert!(e.is_empty());
    }

    /// VK-RD: the presets' windows are vanilla's (`64 << 3 - viewDistance` blocks, at most 400, `/ 16 + 1`); a custom render distance of N chunks
    /// has the same shape without the cap: `2 N + 1` columns.
    #[test]
    fn the_window_of_a_preset_is_vanillas_and_a_custom_distance_is_2n_plus_1() {
        assert_eq!([0, 1, 2, 3].map(chunk_count), [26, 17, 9, 5]);
        for n in [2, 3, 8, 16, 24, 32] {
            assert_eq!(chunk_count(WINDOW_CUSTOM + n), 2 * n + 1);
        }
    }

    /// The mesh queue's air answer: not loaded -> None; a loaded empty column is all air; a block clears the bit of its section only.
    #[test]
    fn the_air_mask_of_a_column_has_a_bit_per_section_without_a_block() {
        let mut chunks: mc_core::pos_hash::ChunkMap<Chunk> = Default::default();
        assert_eq!(column_air_mask(&chunks, 0, 0, 0, 16), None);
        chunks.insert((0, 0), Chunk::empty(0, 0));
        assert_eq!(column_air_mask(&chunks, 0, 0, 0, 16), Some(0xFFFF));
        let c = chunks.get_mut(&(0, 0)).unwrap();
        assert!(c.set_block(3, 70, 3, 1, 0, true));
        assert_eq!(column_air_mask(&chunks, 0, 0, 0, 16), Some(0xFFFF & !(1 << 4)));
        // the same answer as the compile's: a section the mask calls air compiles to nothing
        let c = chunks.get_mut(&(0, 0)).unwrap();
        assert!(c.set_block(3, 70, 3, 0, 0, true));
        assert_eq!(column_air_mask(&chunks, 0, 0, 0, 16), Some(0xFFFF), "a block removed again: the counter is back at 0");
    }

    /// What a recording sink saw.
    #[derive(Debug, PartialEq)]
    enum Ev {
        Remove((i32, i32, i32), [u32; 2]),
        Draw(usize, Vec<(u32, (i32, i32, i32))>),
    }

    #[derive(Clone, Default)]
    struct Rec(std::rc::Rc<std::cell::RefCell<Vec<Ev>>>);

    impl TerrainSink for Rec {
        fn upload_section(&mut self, _: &SectionUpload) -> SectionHandle {
            unreachable!("a TessBuffer needs a GL context; the tests insert handles directly")
        }
        fn remove_section(&mut self, key: (i32, i32, i32), handle: SectionHandle) {
            self.0.borrow_mut().push(Ev::Remove(key, handle.0));
        }
        fn draw_pass(&mut self, pass: &PassDraw) {
            self.0.borrow_mut().push(Ev::Draw(pass.layer, pass.sections.iter().map(|s| (s.handle, s.origin)).collect()));
        }
    }

    /// A sink that records every entry with its ghost flag and says whether it wants the ghosts (CLIENT-PERF-5).
    #[derive(Clone)]
    struct GhostRec(std::rc::Rc<std::cell::RefCell<Vec<GhostPass>>>, bool);
    /// One pass: (handle, ghost) of each entry.
    type GhostPass = Vec<(u32, bool)>;

    impl TerrainSink for GhostRec {
        fn upload_section(&mut self, _: &SectionUpload) -> SectionHandle {
            unreachable!()
        }
        fn remove_section(&mut self, _: (i32, i32, i32), _: SectionHandle) {}
        fn draw_pass(&mut self, pass: &PassDraw) {
            self.0.borrow_mut().push(pass.sections.iter().map(|s| (s.handle, s.ghost)).collect());
        }
        fn wants_ghosts(&self, _: usize, _: bool) -> bool {
            self.1
        }
    }

    /// CLIENT-PERF-5: a sink that does not read ghosts gets the list without them; the count the pass returns (and so the caller's choices) is the same.
    #[test]
    fn a_sink_that_ignores_ghosts_gets_the_list_without_them_and_the_count_is_unchanged() {
        let run = |keep: bool| {
            let rec = GhostRec(Default::default(), keep);
            let mut r = headless_with(0, Box::new(rec.clone()));
            // (10, 4, 0) is 160 blocks from the camera: past the fog end below, so its section is a ghost
            for (key, h) in [((0, 4, 0), 7), ((10, 4, 0), 8), ((1, 4, 0), 9)] {
                r.sections.insert(key, SectionHandle([h, 0]));
            }
            r.sort_chunks(8, 70, 8);
            for i in 0..r.slots.len() {
                r.refresh_slot(i);
            }
            r.set_fog_cull(crate::fog_cull::Plan::new(crate::fog_cull::Mode::On, crate::fog_cull::FogFacts { linear: true, radial: true, start: 5.0, end: 20.0 }, crate::fog_cull::Sky::None));
            let n = r.render_pass((8.0, 70.0, 8.0), (8.0, 70.0, 8.0), 0, 0, &|_| true);
            let seen = rec.0.borrow()[0].clone();
            (n, seen)
        };
        let (n_keep, kept) = run(true);
        let (n_drop, dropped) = run(false);
        assert_eq!(n_keep, 3);
        assert_eq!(n_drop, 3, "the ghosts still count");
        assert_eq!(kept.iter().filter(|e| e.1).count(), 1, "one ghost with the sink that reads them: {kept:?}");
        let live: Vec<_> = kept.iter().copied().filter(|e| !e.1).collect();
        assert_eq!(dropped, live, "without the ghosts the same live entries in the same order");
    }

    /// A sink that takes uploads (PERF-STREAM's test of `replace`): every section gets a handle, nothing is drawn.
    #[derive(Default)]
    struct Takes(u32);

    impl TerrainSink for Takes {
        fn upload_section(&mut self, _: &SectionUpload) -> SectionHandle {
            self.0 += 1;
            SectionHandle([self.0, 0])
        }
        fn remove_section(&mut self, _: (i32, i32, i32), _: SectionHandle) {}
        fn draw_pass(&mut self, _: &PassDraw) {}
    }

    impl WorldRenderer {
        /// The test's stand-in for `replace`'s last step: the slot that holds `key` copies its lists.
        fn replace_slot_of(&mut self, key: (i32, i32, i32)) {
            if let Some(i) = self.slot_of(key) {
                self.refresh_slot(i);
            }
        }
    }

    /// A renderer without a GL context: the sink records instead of making display lists, and the atlas texture is not deleted
    /// (the value is forgotten, not dropped).
    fn headless(view_distance: i32) -> std::mem::ManuallyDrop<WorldRenderer> {
        headless_with(view_distance, Box::<Rec>::default())
    }

    fn headless_with(view_distance: i32, sink: Box<dyn TerrainSink>) -> std::mem::ManuallyDrop<WorldRenderer> {
        let mut r = WorldRenderer {
            atlas: Texture(0),
            atlas_anim: 0,
            mip_levels: 0,
            sprite_mips: Default::default(),
            sections: HashMap::default(),
            section_anim: HashMap::default(),
            tint_glass: Default::default(),
            tsort: TranslucentSort::default(),
            extra_sprites: 0,
            anim_slots: AnimSlots::default(),
            sink,
            pass_scratch: Vec::new(),
            wsort_cache: WSortCache::default(),
            #[cfg(test)]
            ring_test: None,
            view: None,
            depth_only: false,
            view_distance: -1,
            count_x: 0,
            count_z: 0,
            sy_min: 0,
            sy_count: 16,
            slots: Vec::new(),
            col_listed: Vec::new(),
            meshed_gen: next_mask_epoch(),
            sorted: Vec::new(),
            sort_dist: Vec::new(),
            sort_tmp: Vec::new(),
            listed: Listed::default(),
            vis: VisBits::default(),
            slot_log: SlotLog::default(),
            async_sort: AsyncSort::default(),
            prev_cam: (-9999.0, -9999.0, -9999.0),
            window_sorted: false,
            mask_epoch: next_mask_epoch(),
            win_epoch: next_mask_epoch(),
            sec_ver: HashMap::default(),
            occ: HashMap::default(),
            cull: crate::cull_async::enabled().then(crate::cull_async::Handle::new),
            opaque: None,
            graph: HashMap::default(),
            graph_seams: crate::section_graph::seams_open(),
            graph_seams_gen: crate::section_graph::seams_generation(),
            graph_view: None,
            fog_cull: None,
            dyn_lights_sent: false,
            walk: GraphRun::default(),
            reset_recycled: false,
            recycled: Vec::new(),
            torus: Torus::default(),
        };
        r.slot_log.on = r.sink.wants_slot_table();
        r.reload(view_distance);
        std::mem::ManuallyDrop::new(r)
    }

    /// A sink that draws without a GL texture (the native terrain): it keeps the atlas rectangles it is handed.
    #[derive(Clone, Default)]
    struct Native(std::rc::Rc<std::cell::RefCell<Vec<(u32, u32)>>>);

    impl TerrainSink for Native {
        fn upload_section(&mut self, _: &SectionUpload) -> SectionHandle {
            unreachable!("the tests insert handles directly")
        }
        fn remove_section(&mut self, _: (i32, i32, i32), _: SectionHandle) {}
        fn draw_pass(&mut self, _: &PassDraw) {}
        fn wants_view(&self) -> bool {
            true
        }
        fn atlas_region(&mut self, x: u32, y: u32, _: u32, _: u32, _: &[u8]) {
            self.0.borrow_mut().push((x, y));
        }
    }

    /// SOD-8: the first terrain pass of a frame writes the animated sprites that its visible sections' layers sample (both layers: the sink takes its
    /// image copies once per frame, before the first pass) and those of the frame's block particles, once; the later passes of the frame and the frames
    /// until the animation moves on write nothing; a sprite only an invisible section has waits until that section is seen.
    #[test]
    fn the_first_pass_brings_the_sprites_of_the_visible_sections_up_to_date() {
        use crate::atlas::{Sprite, SpriteAnim};
        let animated = |name: &str, x: i32, y: i32| {
            let mut s = Sprite::test_sprite(name, x, y, 16);
            s.frames = vec![vec![0; 256]; 2];
            s.anim = Some(SpriteAnim { index: vec![0, 1], time: vec![-1, -1], default_time: 1, explicit: false });
            s
        };
        // slots: water (sprite 0), lava (1), fire (2)
        let atlas = std::sync::Arc::new(Atlas::test_atlas(64, 64, vec![animated("water", 16, 0), animated("lava", 32, 16), animated("fire", 0, 32), Sprite::test_sprite("missingno", 48, 48, 16)]));
        crate::anim_lazy::enable(atlas, Texture(0), &[(0, 0), (1, 0), (2, 0)], true);
        let rec = Native::default();
        let mut r = headless_with(0, Box::new(rec.clone()));
        let (a, b, c) = ((0, 4, 0), (1, 4, 0), (3, 4, 0));
        for (key, lists, anim) in [(a, [7, 0], [0b001, 0]), (b, [0, 9], [0, 0b010]), (c, [8, 0], [0b100, 0])] {
            r.sections.insert(key, SectionHandle(lists));
            r.section_anim.insert(key, anim);
        }
        r.sort_chunks(8, 70, 8);
        for i in 0..r.slots.len() {
            r.refresh_slot(i);
        }
        let pass = |r: &mut WorldRenderer, layer: usize, visible: &dyn Fn((i32, i32, i32)) -> bool| r.render_pass((8.0, 70.0, 8.0), (8.0, 70.0, 8.0), 0, layer, visible);
        let not_c = |k: (i32, i32, i32)| k != c;
        // nothing is behind yet
        pass(&mut r, 0, &not_c);
        assert!(rec.0.borrow().is_empty());
        // the animation moves on: water and lava change frame (fire too, but only the invisible section has it)
        crate::anim_lazy::note_shown(&[(0, 1), (1, 1), (2, 1)]);
        pass(&mut r, 0, &not_c);
        assert_eq!(rec.0.borrow().as_slice(), &[(16, 0), (32, 16)], "water from section a's layer 0, lava from section b's layer 1; fire waits");
        rec.0.borrow_mut().clear();
        pass(&mut r, 1, &not_c);
        pass(&mut r, 1, &not_c);
        pass(&mut r, 0, &not_c);
        assert!(rec.0.borrow().is_empty(), "nothing more until the animation moves");
        // PERF-GEN: the fire is still behind (nothing shows it), and the catch-up asks the visibility of the sections that sample it only: section c
        // (2 flags for the layer-0 walk of a and c, 1 for the catch-up), not also a and b whose sprites are up to date
        let asked = std::cell::Cell::new(0);
        pass(&mut r, 0, &|k| {
            asked.set(asked.get() + 1);
            k != c
        });
        assert_eq!(asked.get(), 3);
        assert!(rec.0.borrow().is_empty());
        // the section with the fire comes into view
        pass(&mut r, 0, &|_| true);
        assert_eq!(rec.0.borrow().as_slice(), &[(0, 32)]);
        rec.0.borrow_mut().clear();
        // block particles with the lava sprite: written although no section shows it
        crate::anim_lazy::note_shown(&[(0, 0), (1, 0), (2, 0)]);
        r.set_extra_sprites(0b010);
        pass(&mut r, 0, &|_| false);
        assert_eq!(rec.0.borrow().as_slice(), &[(32, 16)]);
        r.set_extra_sprites(0);
        rec.0.borrow_mut().clear();
        // PERF-GEN: section a loses its lists; the water sprite is behind but no section shows it any more, and the catch-up drops a from the index of
        // the slots with lists and sprites (b and c stay), then draws nothing
        let a_slot = r.slot_of(a).unwrap();
        assert!(r.anim_slots.valid && r.anim_slots.member[a_slot] && r.anim_slots.bits_of[a_slot] != 0);
        r.replace(a, None);
        pass(&mut r, 0, &not_c);
        assert!(rec.0.borrow().is_empty(), "water is behind, fire too but its section is out of view");
        // (RD80-MOVE: the per-sprite lists drop it when the scan of the water sprite's list comes across it; the old index when its scan runs)
        assert_eq!(r.anim_slots.bits_of[a_slot], 0);
        let mut left: Vec<_> = r.anim_slots.by_bit.iter().flatten().map(|&s| r.slots[s as usize].origin).collect();
        left.sort_unstable();
        left.dedup();
        assert_eq!(left, vec![(16, 64, 0), (48, 64, 0)]);
        // a section that gets sprites later enters the index, once however often its slot is refreshed
        r.sections.insert(a, SectionHandle([7, 0]));
        r.section_anim.insert(a, [0b001, 0]);
        r.refresh_slot(a_slot);
        r.refresh_slot(a_slot);
        assert_eq!(r.anim_slots.list.iter().filter(|&&s| s as usize == a_slot).count(), 1);
        assert_eq!(r.anim_slots.by_bit.iter().flatten().filter(|&&s| s as usize == a_slot).count(), 1);
        // the window made again: the index is rebuilt from the slots at the next catch-up, with the same members
        r.reset_window();
        assert!(!r.anim_slots.valid);
        r.sort_chunks(8, 70, 8);
        for i in 0..r.slots.len() {
            r.refresh_slot(i);
        }
        r.ensure_anim_slots();
        let mut again: Vec<_> = r.anim_slots.list.iter().map(|&s| r.slots[s as usize].origin).collect();
        again.sort_unstable();
        assert_eq!(again, vec![(0, 64, 0), (16, 64, 0), (48, 64, 0)]);
        crate::anim_lazy::disable();
    }

    /// RD80-CPU-3: a sprite no visible section samples stays behind; with the visible bitmap of the same epoch, the same sprites behind and no slot changed,
    /// the catch-up does not ask the visibility of the sections again, and every change that could alter its answer (a new epoch, a section's sprites, a
    /// slot's lists) is seen.
    #[test]
    fn the_catch_up_remembers_that_no_visible_section_shows_a_sprite() {
        use crate::atlas::{Sprite, SpriteAnim};
        let animated = |name: &str, x: i32, y: i32| {
            let mut s = Sprite::test_sprite(name, x, y, 16);
            s.frames = vec![vec![0; 256]; 2];
            s.anim = Some(SpriteAnim { index: vec![0, 1], time: vec![-1, -1], default_time: 1, explicit: false });
            s
        };
        let atlas = std::sync::Arc::new(Atlas::test_atlas(64, 64, vec![animated("water", 16, 0), animated("lava", 32, 16), animated("fire", 0, 32), Sprite::test_sprite("missingno", 48, 48, 16)]));
        crate::anim_lazy::enable(atlas, Texture(0), &[(0, 0), (1, 0), (2, 0)], true);
        let rec = Native::default();
        let mut r = headless_with(0, Box::new(rec.clone()));
        let (a, c) = ((0, 4, 0), (3, 4, 0));
        for (key, lists, anim) in [(a, [7, 0], [0b001, 0]), (c, [8, 0], [0b100, 0])] {
            r.sections.insert(key, SectionHandle(lists));
            r.section_anim.insert(key, anim);
        }
        r.sort_chunks(8, 70, 8);
        for i in 0..r.slots.len() {
            r.refresh_slot(i);
        }
        let asked = std::cell::Cell::new(0);
        // (a frame: the bitmap for the epoch, the first pass; returns how often the pass asked the visibility of a section)
        let frame = |r: &mut WorldRenderer, epoch: u64, see_c: bool| {
            asked.set(0);
            r.prepare_visibility(epoch, 0, None, &|k| k != c || see_c, &|_, _, _, _| None);
            r.render_pass(
                (8.0, 70.0, 8.0),
                (8.0, 70.0, 8.0),
                0,
                0,
                &|k| {
                    asked.set(asked.get() + 1);
                    k != c || see_c
                },
            );
            asked.get()
        };
        frame(&mut r, 1, false);
        assert!(rec.0.borrow().is_empty());
        // everything goes to frame 1; c is out of view and has the fire: only the water is written
        crate::anim_lazy::note_shown(&[(0, 1), (1, 1), (2, 1)]);
        frame(&mut r, 2, false);
        assert_eq!(rec.0.borrow().as_slice(), &[(16, 0)], "water is written, fire waits");
        rec.0.borrow_mut().clear();
        // the first frame of the epoch scans (and asks about c), the next ones of it do not
        let first = frame(&mut r, 3, false);
        assert_eq!(frame(&mut r, 3, false) + 1, first, "the scan asked about the one section with the sprite behind");
        assert_eq!(frame(&mut r, 3, false) + 1, first);
        // a new epoch with c in view: the fire is written
        frame(&mut r, 4, true);
        assert_eq!(rec.0.borrow().as_slice(), &[(0, 32)]);
        rec.0.borrow_mut().clear();
        // lava is behind and no section has it: scanned once more (the sprites behind changed), then remembered
        frame(&mut r, 4, true);
        assert_eq!(r.anim_slots.seen.map(|k| (k.0, k.3)), Some((0b010, 0)), "behind with lava only, no section shows it");
        let gen = r.anim_slots.gen;
        // c gets the lava sprite: the slot changed, the answer is made again
        let c_slot = r.slot_of(c).unwrap();
        r.section_anim.insert(c, [0b110, 0]);
        r.refresh_slot(c_slot);
        frame(&mut r, 4, true);
        assert!(r.anim_slots.gen > gen);
        assert_eq!(rec.0.borrow().as_slice(), &[(32, 16)], "lava, from the changed slot");
        crate::anim_lazy::disable();
    }

    #[test]
    fn replace_removes_the_old_handles_before_the_new_upload_and_the_pass_draws_the_visible_sorted_sections() {
        let rec = Rec::default();
        let mut r = headless_with(0, Box::new(rec.clone()));
        for key in [(0, 4, 0), (3, 4, 0), (1, 4, 0)] {
            r.sections.insert(key, SectionHandle([7, 0]));
        }
        r.replace((1, 4, 0), None);
        r.sections.insert((0, 4, 0), SectionHandle([7, 9]));
        r.sections.insert((3, 4, 0), SectionHandle([7, 0]));
        r.sort_chunks(8, 70, 8);
        for i in 0..r.slots.len() {
            r.refresh_slot(i);
        }
        assert_eq!(rec.0.borrow().as_slice(), &[Ev::Remove((1, 4, 0), [7, 0])]);
        rec.0.borrow_mut().clear();
        // a pass walks `sorted` (nearest first), skips the invisible and the empty layer, and counts what it handed over
        let n0 = r.render_pass((8.0, 70.0, 8.0), (8.0, 70.0, 8.0), 0, 0, &|k| k != (3, 4, 0));
        let n1 = r.render_pass((8.0, 70.0, 8.0), (8.0, 70.0, 8.0), 0, 1, &|_| true);
        assert_eq!((n0, n1), (1, 1));
        assert_eq!(
            rec.0.borrow().as_slice(),
            &[Ev::Draw(0, vec![(7, (0, 64, 0))]), Ev::Draw(1, vec![(9, (0, 64, 0))])],
            "layer 0: the invisible (3, 4, 0) is left out; layer 1: only (0, 4, 0) has a translucent handle"
        );
        rec.0.borrow_mut().clear();
        // a pass with nothing to draw still reaches the sink (the atlas is bound)
        assert_eq!(r.render_pass((8.0, 70.0, 8.0), (8.0, 70.0, 8.0), 0, 0, &|_| false), 0);
        assert_eq!(rec.0.borrow().as_slice(), &[Ev::Draw(0, vec![])]);
    }

    /// A sink that keeps the slot table and records, per opaque pass, the handles it drew: from the list (`draw_pass`) or from the bitmap (`draw_pass_bits`).
    #[derive(Clone, Default)]
    struct BitsRec(std::rc::Rc<std::cell::RefCell<BitsLog>>);

    /// The sink's slot table, the passes it drew (from bits, handles) and how often it was told the table.
    type BitsLog = (Vec<[u32; 2]>, Vec<(bool, Vec<u32>)>, u32);

    impl TerrainSink for BitsRec {
        fn upload_section(&mut self, _: &SectionUpload) -> SectionHandle {
            unreachable!()
        }
        fn remove_section(&mut self, _: (i32, i32, i32), _: SectionHandle) {}
        fn draw_pass(&mut self, pass: &PassDraw) {
            let mut ids: Vec<u32> = pass.sections.iter().map(|s| s.handle).collect();
            ids.sort_unstable();
            self.0.borrow_mut().1.push((false, ids));
        }
        fn wants_ghosts(&self, _: usize, _: bool) -> bool {
            false
        }
        fn wants_slot_table(&self) -> bool {
            true
        }
        fn set_slot_lists(&mut self, reset: Option<usize>, changes: &[crate::terrain_sink::SlotLists]) {
            let mut st = self.0.borrow_mut();
            if let Some(n) = reset {
                st.0.clear();
                st.0.resize(n, [0; 2]);
            }
            for c in changes {
                st.0[c.slot as usize] = c.lists;
            }
            st.2 += 1;
        }
        fn draw_pass_bits(&mut self, pass: &crate::terrain_sink::PassBits) {
            let mut st = self.0.borrow_mut();
            let mut ids = Vec::new();
            for (w, &word) in pass.bits.iter().enumerate() {
                for b in 0..64 {
                    if word >> b & 1 != 0 {
                        let id = st.0[w * 64 + b][pass.layer];
                        if id != 0 {
                            ids.push(id);
                        }
                    }
                }
            }
            ids.sort_unstable();
            st.1.push((true, ids));
        }
    }

    /// The opaque pass made from bitmaps draws the very sections the loop over the layer's list does, through window moves, sections that come and go
    /// and a changing visibility; the sink's slot table follows `refresh_slot` exactly.
    #[test]
    fn the_opaque_pass_from_bitmaps_draws_what_the_list_loop_draws() {
        let rec = BitsRec::default();
        let mut r = headless_with(WINDOW_CUSTOM + 3, Box::new(rec.clone()));
        assert!(r.slot_log.on);
        let mut rng = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        let mut id = 0u32;
        let mut epoch = 1u64;
        let mut cam = (8.0f64, 70.0f64, 8.0f64);
        for round in 0..12 {
            // sections come and go (some with only a translucent list, some with none)
            for _ in 0..60 {
                let key = ((next() % 9) as i32 - 4, 4 + (next() % 3) as i32, (next() % 9) as i32 - 4);
                match next() % 4 {
                    0 => {
                        r.sections.remove(&key);
                    }
                    1 => {
                        id += 1;
                        r.sections.insert(key, SectionHandle([0, id]));
                    }
                    _ => {
                        id += 1;
                        r.sections.insert(key, SectionHandle([id, if next() % 2 == 0 { id } else { 0 }]));
                    }
                }
            }
            // the window moves now and then
            if round % 3 == 2 {
                cam = (cam.0 + 40.0, cam.1, cam.2 - 25.0);
            }
            r.sort_chunks(cam.0 as i32, cam.1 as i32, cam.2 as i32);
            for i in 0..r.slots.len() {
                r.refresh_slot(i);
            }
            let salt = next();
            let visible = move |k: (i32, i32, i32)| (k.0 as u64).wrapping_mul(31).wrapping_add((k.1 as u64).wrapping_mul(131)).wrapping_add((k.2 as u64).wrapping_mul(7919)).wrapping_add(salt) % 3 != 0;
            epoch += 1;
            // (a first pass makes the sort the window wants, which can recycle slots)
            r.render_pass(cam, cam, WINDOW_CUSTOM + 3, 1, &visible);
            rec.0.borrow_mut().1.clear();
            // bitmaps: the visible bits are current
            r.prepare_visibility(epoch, 0, None, &visible, &|_, _, _, _| None);
            let n_bits = r.render_pass(cam, cam, WINDOW_CUSTOM + 3, 0, &visible);
            // the list loop: the bits are not made for this call
            let n_list = r.render_pass(cam, cam, WINDOW_CUSTOM + 3, 0, &visible);
            let log = rec.0.borrow();
            assert_eq!(log.1.len(), 2, "round {round}");
            assert_eq!((log.1[0].0, log.1[1].0), (true, false), "round {round}: the first pass is the bitmap one, the second the list");
            assert_eq!(log.1[0].1, log.1[1].1, "round {round}: the same handles");
            assert_eq!(n_bits, n_list, "round {round}: the same count");
            // the sink's table is the window's
            let table: Vec<[u32; 2]> = r.slots.iter().map(|s| s.lists).collect();
            assert_eq!(log.0, table, "round {round}: the slot table");
        }
    }

    /// CPU-2: the worker's copy of the window, brought up to date with the deltas the log makes, equals the full copy, over random changes
    /// (lists, graph entries, moved slots, a new window, a new seam rule).
    #[test]
    fn the_graph_workers_window_copy_equals_the_full_copy_over_random_changes() {
        let mut r = headless(WINDOW_CUSTOM + 3);
        r.sort_chunks(8, 70, 8);
        let mut mirror = crate::section_graph::WindowMirror::default();
        mirror.apply(r.take_window_delta(true));
        let mut seed = 0x1234_5678_9ABC_DEF1u64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let vis = |_k: u64| Some(std::sync::Arc::new(crate::section_graph::SectionVis::open()));
        let mut cam = (8i32, 70i32, 8i32);
        let mut old = Vec::new();
        for round in 0..60 {
            for _ in 0..next(300) {
                let i = next(r.slots.len() as u64) as usize;
                let key = r.slots[i].origin;
                let key = (key.0 >> 4, key.1 >> 4, key.2 >> 4);
                let lists = [next(3) as u32, next(2) as u32];
                match next(3) {
                    0 => {
                        r.graph.insert(key, crate::section_graph::Entry { vis: vis(next(9)), spill: 0 });
                        r.refresh_slot_to(i, lists, Some(key));
                    }
                    1 => {
                        r.graph.remove(&key);
                        r.refresh_slot_to(i, lists, Some(key));
                    }
                    _ => r.refresh_slot_to(i, lists, None),
                }
            }
            if next(3) == 0 {
                cam = (cam.0 + next(40) as i32 - 20, 70, cam.2 + next(40) as i32 - 20);
                r.sort_chunks(cam.0, cam.1, cam.2);
            }
            if round == 30 {
                r.reload(WINDOW_CUSTOM + 2);
                r.sort_chunks(cam.0, cam.1, cam.2);
            }
            old.push(mirror.vis.clone());
            let d = r.take_window_delta(round == 45);
            mirror.apply(d);
            let want_origins: Vec<_> = r.slots.iter().map(|s| s.origin).collect();
            assert_eq!(mirror.origins, want_origins, "round {round}: origins");
            assert_eq!(mirror.vis.len(), r.slots.len(), "round {round}");
            for (i, s) in r.slots.iter().enumerate() {
                let want = if s.lists[0] != 0 { s.graph.vis.as_ref() } else { None };
                let got = mirror.vis.get(i).and_then(|v| v.as_ref());
                let same = match (want, got) {
                    (None, None) => true,
                    (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
                    _ => false,
                };
                assert!(same, "round {round}: slot {i}");
            }
            assert!(r.walk.mirror.list.is_empty());
        }
        // (a table a finished walk keeps is not changed by the later deltas)
        assert!(old.iter().any(|t| !t.is_empty()));
    }

    /// The section graph's part of the bitmap pass: a slot the walk did not touch is drawn only when its geometry spills into a touched neighbour.
    #[test]
    fn the_bitmap_pass_keeps_the_slots_the_walk_reached_or_the_spill_reaches() {
        let rec = BitsRec::default();
        let mut r = headless_with(WINDOW_CUSTOM + 2, Box::new(rec.clone()));
        r.sort_chunks(8, 70, 8);
        let n = r.slots.len();
        let touched: Vec<bool> = (0..n).map(|i| i % 3 == 0).collect();
        for i in 0..r.slots.len() {
            r.refresh_slot_to(i, [i as u32 + 1, 0], None);
            // every fifth slot spills towards +x
            r.slots[i].graph.spill = u8::from(i % 5 == 0);
            let spills = r.slots[i].graph.spill != 0;
            SlotLog::put(&mut r.slot_log.spill, i, spills);
        }
        r.walk.done = Some(crate::section_graph::Done {
            seq: 1,
            epoch: 0,
            eye: [0.0; 3],
            radius: 1.0,
            cone: crate::section_graph::Cone::around(&[[0.0, 0.0, 1.0]; 4], 0.1),
            touched_bits: crate::section_graph::pack_touched(&touched),
            touched,
            sources: vec![],
            ok: true,
            visited: 0,
            reached: vec![],
            starts: vec![],
            vis: Default::default(),
        });
        r.vis.bits = vec![!0u64; n.div_ceil(64)];
        r.vis.ready = true;
        r.vis.stamp = Some((0, r.walk.epoch, r.sy_min, r.sy_count, r.count_x, r.count_z));
        r.flush_slot_log();
        let listed = r.render_pass_bits((8.0, 70.0, 8.0), true);
        assert_eq!(listed as usize, n);
        let log = rec.0.borrow();
        let want: Vec<u32> = (0..n).filter(|&i| r.graph_drawn(i)).map(|i| i as u32 + 1).collect();
        assert!(want.len() > n / 3 && want.len() < n, "the spill adds slots but not all of them");
        assert_eq!(log.1[0].1, want);
        // with the graph off every slot with a list is drawn
        drop(log);
        r.vis.ready = true;
        r.render_pass_bits((8.0, 70.0, 8.0), false);
        assert_eq!(rec.0.borrow().1[1].1.len(), n);
    }

    #[test]
    fn the_slot_table_is_told_again_when_the_window_is_made_again_or_the_sink_replaced() {
        let rec = BitsRec::default();
        let mut r = headless_with(WINDOW_CUSTOM + 2, Box::new(rec.clone()));
        r.sort_chunks(8, 70, 8);
        r.sections.insert((0, 4, 0), SectionHandle([5, 0]));
        for i in 0..r.slots.len() {
            r.refresh_slot(i);
        }
        r.flush_slot_log();
        let at = r.slot_index((0, 4, 0)).unwrap();
        assert_eq!(rec.0.borrow().0[at], [5, 0]);
        // a bigger window: the table is made again, then the section is found again by its key
        r.reload(WINDOW_CUSTOM + 3);
        r.flush_slot_log();
        assert_eq!(rec.0.borrow().0.len(), r.slots.len());
        assert!(rec.0.borrow().0.iter().all(|l| *l == [0; 2]) || r.slots.iter().zip(rec.0.borrow().0.iter()).all(|(s, l)| s.lists == *l));
        // nothing to tell: the sink is not called
        let calls = rec.0.borrow().2;
        r.flush_slot_log();
        assert_eq!(rec.0.borrow().2, calls);
    }

    #[test]
    fn the_ring_leaves_out_the_ready_columns_past_n_and_free_columns_drops_their_meshes() {
        let rec = Rec::default();
        let mut r = headless_with(0, Box::new(rec.clone()));
        // sections in columns 0, 1, 3 (x), the window holds them
        for (n, key) in [(0, 4, 0), (1, 4, 0), (3, 4, 0), (3, 5, 0)].into_iter().enumerate() {
            r.sections.insert(key, SectionHandle([7 + n as u32, 0]));
        }
        r.sort_chunks(8, 70, 8);
        for i in 0..r.slots.len() {
            r.refresh_slot(i);
        }
        let cam = (8.0, 70.0, 8.0);
        let handles = |rec: &Rec| match rec.0.borrow().last() {
            Some(Ev::Draw(_, v)) => v.iter().map(|d| d.1 .0 >> 4).collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        };
        rec.0.borrow_mut().clear();
        assert_eq!(r.render_pass(cam, cam, 0, 0, &|_| true), 4);
        // N 1 round the player's column (0, 0): column 3 is past it; ready: left out, both its sections
        let mut ring = crate::lod_ring::Ring::new(1, (0, 0), (-4, 4, -4, 4));
        r.ring_test = Some(std::sync::Arc::new(ring.clone()));
        rec.0.borrow_mut().clear();
        assert_eq!(r.render_pass(cam, cam, 0, 0, &|_| true), 4, "no column is ready yet: the real terrain draws everything");
        ring.set_ready(3, 0);
        ring.set_ready(1, 0);
        r.ring_test = Some(std::sync::Arc::new(ring.clone()));
        rec.0.borrow_mut().clear();
        assert_eq!(r.render_pass(cam, cam, 0, 0, &|_| true), 2, "column 3 (two sections) is the distant terrain's; column 1 is within N");
        assert_eq!(handles(&rec), vec![0, 1], "columns 0 and 1");
        // the translucent layer follows the same rule
        r.sections.insert((3, 6, 0), SectionHandle([0, 40]));
        r.sections.insert((1, 6, 0), SectionHandle([0, 41]));
        r.sort_chunks(8, 70, 8);
        for i in 0..r.slots.len() {
            r.refresh_slot(i);
        }
        rec.0.borrow_mut().clear();
        assert_eq!(r.render_pass(cam, cam, 0, 1, &|_| true), 1);
        assert_eq!(handles(&rec), vec![1]);
        // freeing: the sections of the columns `frees` names go, with their handles, and are reported
        r.sections.insert((5, 4, 0), SectionHandle([50, 0]));
        let mut far = crate::lod_ring::Ring::new(0, (0, 0), (-8, 8, -8, 8));
        far.set_ready(3, 0);
        far.set_ready(5, 0);
        rec.0.borrow_mut().clear();
        let freed = r.free_columns(&|x, z| far.frees(x, z));
        assert_eq!(freed, vec![(5, 4, 0)], "past N + 3 = 3 and ready: column 5 only (column 3 is at the margin)");
        assert_eq!(rec.0.borrow().as_slice(), &[Ev::Remove((5, 4, 0), [50, 0])]);
        assert!(!r.sections.contains_key(&(5, 4, 0)) && r.sections.contains_key(&(3, 4, 0)));
        assert!(r.free_columns(&|_, _| false).is_empty());
    }

    /// PERF-GEN-3: a pass that skips the slots by the bitmap of `prepare_visibility` draws what the pass that asks `visible` of every section draws
    /// (columns the mirror does not hold fall back to the closure); the bitmap is brought up to date from the change log, or made again when the log
    /// does not reach back to it or the window's slots moved, and a pass that was not prepared (or whose sort moved the slots) asks the closure.
    #[test]
    fn the_visible_bitmap_draws_what_the_closure_draws() {
        let rec = Rec::default();
        let mut r = headless_with(0, Box::new(rec.clone()));
        let keys = [(0, 4, 0), (1, 4, 0), (2, 5, 0), (3, 4, 0), (0, 4, 1), (1, 6, 1), (3, 3, 3), (4, 0, 2), (0, 15, 0)];
        for (n, k) in keys.iter().enumerate() {
            r.sections.insert(*k, SectionHandle([7 + n as u32, 20 + n as u32]));
        }
        r.sort_chunks(8, 70, 8);
        for i in 0..r.slots.len() {
            r.refresh_slot(i);
        }
        let hidden = std::cell::RefCell::new(std::collections::HashSet::from([(1, 4, 0), (2, 5, 0), (1, 6, 1)]));
        let visible = |k: (i32, i32, i32)| !hidden.borrow().contains(&k);
        // (the column (3, 3) is not mirrored)
        let column = |x: i32, z: i32, y0: i32, n: i32| -> Option<u64> {
            (!(x == 3 && z == 3)).then(|| (0..n).filter(|&i| visible((x, y0 + i, z))).fold(0u64, |m, i| m | 1 << i))
        };
        let cam = (8.0, 70.0, 8.0);
        let pass = |r: &mut WorldRenderer, layer: usize| {
            rec.0.borrow_mut().clear();
            let n = r.render_pass(cam, cam, 0, layer, &visible);
            (n, format!("{:?}", rec.0.borrow()))
        };
        let prepare = |r: &mut WorldRenderer, epoch: u64, since: u64, log: Option<&[(i32, i32)]>| r.prepare_visibility(epoch, since, log, &visible, &column);
        let every_bit = |r: &WorldRenderer| {
            for s in 0..r.slots.len() {
                let o = r.slots[s].origin;
                assert_eq!(r.vis.bits[s >> 6] >> (s & 63) & 1 != 0, visible((o.0 >> 4, o.1 >> 4, o.2 >> 4)), "slot {s}");
            }
        };
        for layer in 0..2 {
            let plain = pass(&mut r, layer);
            assert_eq!(plain.0, 6, "nine sections, three hidden");
            prepare(&mut r, 1, 0, None);
            assert_eq!(pass(&mut r, layer), plain);
            // the bitmap is spent by the pass it was made for: the next one asks the closure
            assert!(!r.vis.ready);
            assert_eq!(pass(&mut r, layer), plain);
            // the same epoch: the bitmap is kept (the flags did not change)
            prepare(&mut r, 1, 1, Some(&[]));
            assert_eq!(pass(&mut r, layer), plain);
        }
        assert_eq!(r.vis.full, 1);
        // flags change with the epoch: the bitmap follows from the log (columns outside the window, and the unmirrored column (3, 3), among them)
        hidden.borrow_mut().insert((0, 4, 0));
        hidden.borrow_mut().remove(&(2, 5, 0));
        hidden.borrow_mut().insert((3, 3, 3));
        let plain = pass(&mut r, 0);
        prepare(&mut r, 5, 1, Some(&[(0, 0), (2, 0), (3, 3), (1000, -1000)]));
        every_bit(&r);
        assert_eq!(pass(&mut r, 0), plain);
        assert_eq!(r.vis.full, 1, "from the log");
        // a log that does not reach back to the bitmap's epoch, or that overflowed, makes it again
        hidden.borrow_mut().remove(&(1, 4, 0));
        prepare(&mut r, 6, 3, Some(&[(1, 0)]));
        every_bit(&r);
        prepare(&mut r, 7, 6, None);
        every_bit(&r);
        assert_eq!(r.vis.full, 3);
        // the window's slots move to other sections (a sort): the bitmap made for the old origins is not used
        prepare(&mut r, 7, 7, Some(&[]));
        r.sort_chunks(40, 70, 8);
        for i in 0..r.slots.len() {
            r.refresh_slot(i);
        }
        r.prev_cam = (40.0, 70.0, 8.0);
        rec.0.borrow_mut().clear();
        let moved = r.render_pass((40.0, 70.0, 8.0), (40.0, 70.0, 8.0), 0, 0, &visible);
        let with_stale = format!("{:?}", rec.0.borrow());
        rec.0.borrow_mut().clear();
        let again = r.render_pass((40.0, 70.0, 8.0), (40.0, 70.0, 8.0), 0, 0, &visible);
        assert_eq!((moved, with_stale), (again, format!("{:?}", rec.0.borrow())));
        // and made again for the new origins
        prepare(&mut r, 7, 7, Some(&[]));
        every_bit(&r);
        assert_eq!(r.vis.full, 4);
    }

    /// A sink that wants the view: records what a pass carried.
    #[derive(Clone, Default)]
    struct ViewRec(std::rc::Rc<std::cell::RefCell<Vec<String>>>);

    impl TerrainSink for ViewRec {
        fn upload_section(&mut self, _: &SectionUpload) -> SectionHandle {
            unreachable!()
        }
        fn remove_section(&mut self, _: (i32, i32, i32), _: SectionHandle) {}
        fn draw_pass(&mut self, pass: &PassDraw) {
            let marker = pass.view.map(|v| (v.lightmap[0], v.fog.end, v.proj[0]));
            self.0.borrow_mut().push(format!("layer {} depth_only {} view {:?} cam {:?}", pass.layer, pass.depth_only, marker, pass.cam));
        }
        fn wants_view(&self) -> bool {
            true
        }
    }

    fn view(marker: u32) -> ViewState {
        ViewState {
            proj: [2.0; 16],
            model_view: [1.0; 16],
            fog: crate::terrain_sink::FogState { kind: crate::terrain_sink::FogKind::Linear, start: 1.0, end: 64.0, density: 0.0, color: [0.5; 3], radial: false },
            lightmap: [marker; 256],
        }
    }

    #[test]
    fn a_pass_carries_the_view_and_the_depth_only_flag_the_game_set() {
        let rec = ViewRec::default();
        let mut r = headless_with(0, Box::new(rec.clone()));
        assert!(r.wants_view());
        // no view set yet: the pass says so
        r.render_pass((1.0, 70.0, 2.0), (1.0, 70.0, 2.0), 0, 0, &|_| true);
        r.set_view(view(0xAB));
        r.render_pass((1.0, 70.0, 2.0), (1.0, 70.0, 2.0), 0, 0, &|_| true);
        r.set_depth_only(true);
        r.render_pass((1.0, 70.0, 2.0), (1.0, 70.0, 2.0), 0, 1, &|_| true);
        r.set_depth_only(false);
        r.set_view(view(0xCD));
        r.render_pass((1.0, 70.0, 2.0), (1.0, 70.0, 2.0), 0, 1, &|_| true);
        let ev = rec.0.borrow();
        assert_eq!(ev.len(), 4);
        assert_eq!(ev[0], "layer 0 depth_only false view None cam (1.0, 70.0, 2.0)");
        assert_eq!(ev[1], "layer 0 depth_only false view Some((171, 64.0, 2.0)) cam (1.0, 70.0, 2.0)");
        assert_eq!(ev[2], "layer 1 depth_only true view Some((171, 64.0, 2.0)) cam (1.0, 70.0, 2.0)");
        assert_eq!(ev[3], "layer 1 depth_only false view Some((205, 64.0, 2.0)) cam (1.0, 70.0, 2.0)");
    }

    /// RD80-MOVE: the sorted translucent list made from the bitmaps (slot order, the window's rank as the tie-break) is the list the walk over the window's order
    /// makes: the same sections in the same order, ties (sections as far from the eye as each other) included, for the colour pass and its depth-only twin.
    #[test]
    fn the_translucent_list_from_the_bitmaps_is_the_list_of_the_walk() {
        #[derive(Clone, Default)]
        #[allow(clippy::type_complexity)]
        struct Seen(std::rc::Rc<std::cell::RefCell<Vec<(bool, Vec<(i32, i32, i32)>)>>>);
        impl TerrainSink for Seen {
            fn upload_section(&mut self, _: &SectionUpload) -> SectionHandle {
                unreachable!()
            }
            fn remove_section(&mut self, _: (i32, i32, i32), _: SectionHandle) {}
            fn draw_pass(&mut self, pass: &PassDraw) {
                self.0.borrow_mut().push((pass.depth_only, pass.sections.iter().map(|s| s.origin).collect()));
            }
        }
        let rec = Seen::default();
        let mut r = headless_with(0, Box::new(rec.clone()));
        r.set_translucent_sorted(true);
        let keys: Vec<(i32, i32, i32)> = (-2..=2).flat_map(|x| (-2..=2).map(move |z| (x, 4, z))).collect();
        for (n, &key) in keys.iter().enumerate() {
            // (every other one has a list in layer 1)
            if n % 3 != 1 {
                r.sections.insert(key, SectionHandle([0, 5 + n as u32]));
            }
        }
        r.sort_chunks(8, 70, 8);
        for i in 0..r.slots.len() {
            r.refresh_slot(i);
        }
        let hidden = (1, 4, 1);
        let seen = move |k: (i32, i32, i32)| k != hidden;
        let cam = (8.0, 70.0, 8.0);
        let mut frames = Vec::new();
        for bitmap in [false, true] {
            rec.0.borrow_mut().clear();
            if bitmap {
                r.prepare_visibility(1, 0, None, &seen, &|_, _, _, _| None);
                assert!(r.vis.ready);
            }
            r.render_pass(cam, cam, 0, 1, &seen);
            r.set_depth_only(true);
            if bitmap {
                r.prepare_visibility(1, 0, None, &seen, &|_, _, _, _| None);
            }
            r.render_pass(cam, cam, 0, 1, &seen);
            r.set_depth_only(false);
            frames.push(rec.0.borrow().clone());
        }
        let (walk, bits) = (&frames[0], &frames[1]);
        assert_eq!(walk.len(), 2);
        assert!(walk[0].1.len() > 6, "a list with ties in it: {:?}", walk[0].1);
        assert_eq!(walk, bits, "the list from the bitmaps and its depth-only twin are the walk's");
        assert_eq!((r.wsort_cache.made_from_bits, r.wsort_cache.twins_taken), (1, 2), "the bitmap run made one list and took it for the twin (the walk's twin too)");
        assert_eq!(walk[0].1, walk[1].1);
        assert!(!walk[0].1.contains(&(hidden.0 << 4, hidden.1 << 4, hidden.2 << 4)));
    }

    /// RD80-MOVE: the due-time schedule of the translucent sort finds a section that needs a sort in the frame the full scan would: no section that is
    /// not waiting for a job (`queued`) has `moved_enough`, over a random walk of the eye with new sections coming, and sorted ones (a new `eye`)
    /// being scheduled again.
    #[test]
    fn the_due_schedule_never_misses_a_section_the_full_scan_finds() {
        let mut t = render_gl::Tesselator::new();
        t.begin();
        for (y, z) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            t.vertex_uv(2.0, y, z, 0.0, 0.0);
        }
        let src = std::sync::Arc::new(crate::translucent_sort::SortSource::new(t.take()));
        let mut r = headless_with(0, Box::new(Rec::default()));
        r.tsort.due_on = true;
        // (a small deterministic generator)
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut eye = [0.0f64, 70.0, 0.0];
        for k in 0..400 {
            let key = ((next() * 60.0) as i32 - 30, 4, (next() * 60.0) as i32 - 30);
            let at = [eye[0] + next() * 6.0 - 3.0, eye[1], eye[2] + next() * 6.0 - 3.0];
            r.tsort_add(key, SortEntry::new(src.clone(), at, k));
        }
        for frame in 0..3000 {
            // (a walk, now and then a jump, now and then still)
            let step = if frame % 700 == 699 { 90.0 } else if frame % 5 == 0 { 0.0 } else { 0.4 };
            eye = [eye[0] + (next() - 0.4) * step, eye[1] + (next() - 0.5) * step * 0.1, eye[2] + (next() - 0.4) * step];
            if frame % 50 == 0 {
                let key = ((next() * 60.0) as i32 - 30, 4, (next() * 60.0) as i32 - 30);
                r.tsort_add(key, SortEntry::new(src.clone(), eye, 1000 + frame as u64));
            }
            let p = r.tsort.last_eye.replace(eye);
            if let Some(p) = p {
                r.tsort.path += (0..3).map(|i| (eye[i] - p[i]) * (eye[i] - p[i])).sum::<f64>().sqrt();
            }
            r.tsort_due_jobs(eye, 8);
            for (&key, e) in &r.tsort.entries {
                if !e.queued {
                    assert!(!crate::translucent_sort::moved_enough(eye, e.eye, key), "frame {frame}: {key:?} needs a sort and is not waiting for one");
                }
            }
            // (the worker is not there: what waits is what the full scan would have wanted; some get their sort, as if the worker had answered)
            if frame % 7 == 0 {
                let done: Vec<_> = r.tsort.need.iter().copied().take(3).collect();
                for key in done {
                    if let Some(e) = r.tsort.entries.get_mut(&key) {
                        (e.eye, e.queued, e.due) = (eye, false, f64::NAN);
                        r.tsort.fresh.push(key);
                    }
                }
            }
        }
        assert!(r.tsort.entries.values().any(|e| e.queued), "the walk made some sections need a sort");
    }

    #[test]
    fn translucent_sort_draws_far_to_near_and_resorts_on_the_worker() {
        /// What a sorting sink saw: the passes (layer, depth only, sorted, origins) and the re-sorts (key, old handle, the quads' red values).
        #[derive(Clone, Default)]
        #[allow(clippy::type_complexity)]
        struct SortRec(std::rc::Rc<std::cell::RefCell<(Vec<(usize, bool, bool, Vec<(i32, i32, i32)>)>, Vec<((i32, i32, i32), SectionHandle, Vec<u32>)>)>>);
        impl TerrainSink for SortRec {
            fn upload_section(&mut self, _: &SectionUpload) -> SectionHandle {
                unreachable!()
            }
            fn remove_section(&mut self, _: (i32, i32, i32), _: SectionHandle) {}
            fn draw_pass(&mut self, pass: &PassDraw) {
                self.0.borrow_mut().0.push((pass.layer, pass.depth_only, pass.sorted, pass.sections.iter().map(|s| s.origin).collect()));
            }
            fn resort_translucent(&mut self, key: (i32, i32, i32), handle: SectionHandle, buf: &TessBuffer, _: Option<&Prepared>) -> SectionHandle {
                let reds = buf.data.chunks(32).map(|q| q[5] & 0xFF).collect();
                self.0.borrow_mut().1.push((key, handle, reds));
                SectionHandle([handle.0[0], handle.0[1] + 100])
            }
        }
        let rec = SortRec::default();
        let mut r = headless_with(0, Box::new(rec.clone()));
        for key in [(0, 4, 0), (1, 4, 0), (-1, 4, 0)] {
            r.sections.insert(key, SectionHandle([0, 9]));
        }
        r.sort_chunks(8, 70, 8);
        for i in 0..r.slots.len() {
            r.refresh_slot(i);
        }
        let all = |_: (i32, i32, i32)| true;
        // off: the game's order, nothing sorted (the vanilla pass)
        let cam = (20.0, 70.0, 8.0);
        r.render_pass(cam, cam, 0, 1, &all);
        assert!(!rec.0.borrow().0[0].2);
        // on: the sections far to near from the eye (x = 20: the section at x -16 is farthest), the flag for the sink
        r.set_translucent_sorted(true);
        // a section with a source: two faces facing +x at x = 2 (red 0) and x = 9 (red 1), never sorted yet
        let mut t = render_gl::Tesselator::new();
        t.begin();
        for (red, x) in [(0, 2.0), (1, 9.0)] {
            t.color_i(red, 0, 0, 255);
            for (y, z) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
                t.vertex_uv(x, y, z, 0.0, 0.0);
            }
        }
        let src = std::sync::Arc::new(crate::translucent_sort::SortSource::new(t.take()));
        r.tsort_add((1, 4, 0), SortEntry::new(src, [f64::NAN; 3], 1));
        let sorted_here = crate::translucent_sort::sorts_here();
        rec.0.borrow_mut().0.clear();
        r.render_pass(cam, cam, 0, 1, &all);
        {
            let seen = rec.0.borrow();
            assert_eq!(seen.0[0], (1, false, true, vec![(-16, 64, 0), (0, 64, 0), (16, 64, 0)]));
        }
        // the depth-only pass after it: the same order, flagged
        r.set_depth_only(true);
        r.render_pass(cam, cam, 0, 1, &all);
        r.set_depth_only(false);
        assert_eq!(rec.0.borrow().0[1], (1, true, true, vec![(-16, 64, 0), (0, 64, 0), (16, 64, 0)]));
        // the job went to the worker; a later frame takes its result to the sink: from x = 20 the face at x = 9 (section x 16 + 9 = 25) is nearer
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while rec.0.borrow().1.is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
            r.render_pass(cam, cam, 0, 1, &all);
        }
        assert_eq!(rec.0.borrow().1, vec![((1, 4, 0), SectionHandle([0, 9]), vec![1, 0])]);
        assert_eq!(crate::translucent_sort::sorts_here(), sorted_here, "the frame thread sorted nothing");
        // the new handle is the section's and its slot's
        assert_eq!(r.sections[&(1, 4, 0)], SectionHandle([0, 109]));
        let i = r.slot_of((1, 4, 0)).expect("the slot");
        assert_eq!(r.slots[i].lists[1], 109);
        let e = &r.tsort.entries[&(1, 4, 0)];
        assert!(!e.busy && e.eye == [20.0, 70.0, 8.0]);
        // the eye has not moved: no new job; a stale result (another generation) is dropped
        let jobs = rec.0.borrow().1.len();
        r.render_pass(cam, cam, 0, 1, &all);
        assert_eq!(rec.0.borrow().1.len(), jobs);
        assert!(!r.tsort.entries[&(1, 4, 0)].busy);
        // a moved eye sorts again, the other way round (from x = 40 the face at x = 18 is the farther)
        let back = (40.0, 70.0, 8.0);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while rec.0.borrow().1.len() == jobs && std::time::Instant::now() < deadline {
            r.render_pass(back, back, 0, 1, &all);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(rec.0.borrow().1.last().map(|j| (j.1, j.2.clone())), Some((SectionHandle([0, 109]), vec![0, 1])));
        assert_eq!(crate::translucent_sort::sorts_here(), sorted_here, "the frame thread sorted nothing");
        // a replaced section forgets its source; off drops them all
        r.replace((1, 4, 0), None);
        assert!(!r.tsort.entries.contains_key(&(1, 4, 0)));
        r.set_translucent_sorted(false);
        assert!(r.tsort.entries.is_empty() && r.tsort.worker.is_none());
    }

    #[test]
    fn a_frame_with_stained_glass_leaves_out_the_depth_only_pass_of_the_water() {
        let rec = Rec::default();
        let mut r = headless_with(0, Box::new(rec.clone()));
        for key in [(0, 4, 0), (1, 4, 0)] {
            r.sections.insert(key, SectionHandle([0, 9]));
        }
        r.sort_chunks(8, 70, 8);
        for i in 0..r.slots.len() {
            r.refresh_slot(i);
        }
        let all = |_: (i32, i32, i32)| true;
        let depth_pass = |r: &mut WorldRenderer, depth_only: bool| {
            rec.0.borrow_mut().clear();
            r.set_depth_only(depth_only);
            let n = r.render_pass((8.0, 70.0, 8.0), (8.0, 70.0, 8.0), 0, 1, &all);
            r.set_depth_only(false);
            (n, rec.0.borrow().len())
        };
        // no glass: the depth-only pass draws, as in 1.6.4
        assert_eq!(depth_pass(&mut r, true), (2, 1));
        // glass in one of the sections: the depth-only pass is not drawn (the count stays, the colour pass follows), the colour pass is
        r.tint_glass.insert((1, 4, 0));
        assert_eq!(depth_pass(&mut r, true), (2, 0));
        assert_eq!(depth_pass(&mut r, false), (2, 1));
        // glass in a section outside the pass, or the set cleared: back to the vanilla pass
        r.tint_glass.clear();
        r.tint_glass.insert((7, 4, 7));
        assert_eq!(depth_pass(&mut r, true), (2, 1));
        // the opaque layer is never affected
        r.tint_glass.insert((0, 4, 0));
        r.set_depth_only(true);
        rec.0.borrow_mut().clear();
        r.render_pass((8.0, 70.0, 8.0), (8.0, 70.0, 8.0), 0, 0, &all);
        r.set_depth_only(false);
        assert_eq!(rec.0.borrow().len(), 1);
        // a replaced or removed section forgets its glass; a world change clears them
        r.replace((0, 4, 0), None);
        assert!(!r.tint_glass.contains(&(0, 4, 0)) && r.tint_glass.contains(&(7, 4, 7)));
        r.clear_world();
        assert!(r.tint_glass.is_empty());
    }

    /// The translucent layer of the section (0, 0, 0) of the flat world with water at (2, 6, 2) and, when `glass`, stained glass blocks at (12.., 4, 12):
    /// the glass is meshed after the water although its blocks come first in the y, z, x order of the compile.
    #[test]
    fn stained_glass_is_meshed_after_the_water_of_its_section() {
        let Some((atlas, colors)) = crate::mesh_bench::resources() else {
            eprintln!("no client jar: skipped");
            return;
        };
        let flat = mc_core::server::start_flat(42, "", true);
        let chunks = flat.world.chunk_map().clone();
        let spawn = (flat.spawn.0 >> 4, flat.spawn.2 >> 4);
        let compile = |glass: bool| {
            let mut chunks = chunks.clone();
            let c = chunks.get_mut(&spawn).expect("the spawn column");
            if c.sections[0].is_none() {
                c.sections[0] = Some(Box::new(mc_core::chunk::Section::new(0, true)));
            }
            let sec = c.sections[0].as_mut().unwrap();
            sec.set_block(2, 6, 2, 9);
            if glass {
                for x in 12..14 {
                    sec.set_block(x, 4, 12, 201);
                    sec.set_metadata(x, 4, 12, 11);
                }
                sec.set_block(8, 4, 12, 202);
            }
            let stained = mc_backports::Backports::none().with(mc_backports::Feature::StainedGlass, true);
            mc_core::bp_ext::render::scoped(stained, || compile_chunk(&chunks, &atlas, &colors, true, 2, true, (spawn.0, 0, spawn.1)))
        };
        let water = compile(false).expect("the water draws");
        let both = compile(true).expect("the water and the glass draw");
        assert!(!water.tint_glass && both.tint_glass);
        let (w, b) = (water.layers[1].as_ref().expect("water layer"), both.layers[1].as_ref().expect("translucent layer"));
        assert!(b.vertex_count > w.vertex_count, "glass adds quads");
        assert_eq!(b.data[..w.data.len()], w.data[..], "the water's quads come first, the glass's after them");
        // a section with glass and nothing else translucent has the glass only
        assert!(both.layers[0].is_none() || both.layers[0].as_ref().is_some_and(|l| l.vertex_count > 0));
    }

    #[test]
    fn the_gl_sink_does_not_want_the_view_or_a_preparer() {
        let r = headless(0);
        assert!(!r.wants_view());
        assert!(r.preparer().is_none());
    }

    /// MEM-LEAK: a section that is unloaded leaves no version behind (the map used to gain an entry per section ever unloaded).
    #[test]
    fn an_unloaded_section_keeps_no_version() {
        use crate::occlusion::Source;
        let mut r = headless(0);
        for i in 0..1000 {
            // (a section with an opaque list, and one with only a translucent list: both had a version)
            r.sections.insert((i, 1, 5), SectionHandle([if i % 2 == 0 { 3 } else { 0 }, 4]));
            r.sec_ver.insert((i, 1, 5), next_mask_epoch());
        }
        assert_eq!(r.sec_ver.len(), 1000);
        for i in 0..1000 {
            r.replace((i, 1, 5), None);
        }
        assert!(r.sec_ver.is_empty(), "{} versions left", r.sec_ver.len());
        assert_eq!(r.section_version((3, 1, 5)), Some(0), "the version of a section that is not there reads 0");
        // a section that was never there costs nothing either
        r.replace((77, 1, 5), None);
        assert!(r.sec_ver.is_empty());
    }

    #[test]
    fn clear_world_hands_every_handle_back() {
        let rec = Rec::default();
        let mut r = headless_with(0, Box::new(rec.clone()));
        r.sections.insert((5, 1, 5), SectionHandle([3, 4]));
        r.sections.insert((6, 1, 5), SectionHandle([0, 4]));
        r.clear_world();
        let mut ev: Vec<_> = rec.0.borrow_mut().drain(..).map(|e| format!("{e:?}")).collect();
        ev.sort();
        assert_eq!(ev, vec!["Remove((5, 1, 5), [3, 4])", "Remove((6, 1, 5), [0, 4])"]);
        assert!(r.sections.is_empty());
    }

    /// `be_cheap_culling` trusts `mask_epoch`: whatever changes what `masks` answers - a section made or dropped, the window moved or made again,
    /// the world cleared - gives a number nobody had before; a frame that changes none of it keeps it.
    #[test]
    fn the_mask_epoch_moves_with_everything_the_section_lookup_reads() {
        use crate::occlusion::Source;
        let mut r = headless(2);
        let mut seen = vec![r.mask_epoch().unwrap()];
        let mut fresh = |r: &WorldRenderer, what: &str| {
            let e = r.mask_epoch().unwrap();
            assert!(!seen.contains(&e), "{what}: the epoch is one nobody had");
            seen.push(e);
        };
        assert_eq!(r.mask_epoch(), r.mask_epoch(), "reading it changes nothing");
        r.replace((1, 2, 3), None);
        fresh(&r, "a section made (replace)");
        r.sections.insert((0, 0, 0), SectionHandle([7, 0]));
        let before = r.mask_epoch();
        r.refresh_slot(0);
        assert_eq!(r.mask_epoch(), before, "a slot's copy of the lists is not what the lookup reads");
        r.move_slot(0, (16 * 40, 0, 16 * 40));
        fresh(&r, "a slot moved (the window moved)");
        r.reload(2);
        fresh(&r, "the window made again");
        r.clear_world();
        fresh(&r, "the world cleared");
        // another renderer never repeats a number
        let other = headless(2);
        assert!(!seen.contains(&other.mask_epoch().unwrap()));
    }

    /// CULL-ASYNC: the worker is told the window as the rectangle `window_chunks` gives; it must hold exactly the columns `in_window` says (the torus' slots
    /// are consecutive columns), through steps and teleports.
    #[test]
    fn the_windows_rectangle_is_the_columns_in_window_holds() {
        for view in [2, 8] {
            let mut r = headless(view);
            assert_eq!(r.window_chunks(), None, "not placed yet");
            let mut rng = Lcg(0xC011 + view as u64);
            let (mut cx, mut cz) = (8, 8);
            for _ in 0..60 {
                if rng.below(8) == 0 {
                    cx = rng.below(60000) - 30000;
                    cz = rng.below(60000) - 30000;
                } else {
                    cx += rng.below(41) - 20;
                    cz += rng.below(41) - 20;
                }
                r.sort_chunks(cx, 70, cz);
                let (x0, x1, z0, z1) = r.window_chunks().expect("placed");
                for x in x0 - 2..=x1 + 2 {
                    for z in z0 - 2..=z1 + 2 {
                        assert_eq!(r.in_window(x, z), (x0..=x1).contains(&x) && (z0..=z1).contains(&z), "view {view} column ({x}, {z}) of ({x0}..{x1}, {z0}..{z1})");
                    }
                }
            }
        }
    }

    /// C7's tests: a small generator (the walks are the same on every run).
    struct Lcg(u64);

    impl Lcg {
        fn below(&mut self, n: u32) -> i32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) as u32 % n) as i32
        }
    }

    /// Sections with a list in the keys round the origin (a third of them, or all), in both the renderers' maps and slots.
    fn compiled_round_origin(r: &mut WorldRenderer, reach: i32, third: bool) {
        let mut n = 1;
        for x in -reach..reach {
            for z in -reach..reach {
                for y in 0..16 {
                    if !third || (x * 31 + z * 17 + y * 7).rem_euclid(3) == 0 {
                        n += 1;
                        r.sections.insert((x, y, z), SectionHandle([n, 0]));
                    }
                }
            }
        }
        for i in 0..r.slots.len() {
            r.refresh_slot(i);
        }
    }

    /// Two windows are the same: every slot's origin and lists, the epoch of the walks, the recycled sections, the held sections.
    fn same_window(a: &WorldRenderer, b: &WorldRenderer, what: &str) {
        assert_eq!(a.slots.len(), b.slots.len(), "{what}");
        for (i, (x, y)) in a.slots.iter().zip(&b.slots).enumerate() {
            assert_eq!(x.origin, y.origin, "{what}: the origin of slot {i}");
            assert_eq!(x.lists, y.lists, "{what}: the lists of slot {i}");
        }
        assert_eq!(a.walk.epoch, b.walk.epoch, "{what}: the epoch");
        assert_eq!(a.recycled, b.recycled, "{what}: the recycled sections, in order");
        assert_eq!(a.window_sorted, b.window_sorted, "{what}");
        let keys = |r: &WorldRenderer| {
            let mut k: Vec<_> = r.sections.keys().copied().collect();
            k.sort_unstable();
            k
        };
        assert_eq!(keys(a), keys(b), "{what}: the held sections");
    }

    /// C7 `toroidal_window`: over random walks (steps, teleports, a new render distance now and then) the window that only moves the entering columns
    /// has the origins, lists, recycled sections (in order) and draw order of the one that scans every slot, with and without blanking.
    #[test]
    fn the_toroidal_window_moves_the_slots_as_the_scan_does() {
        for (view, live, third) in [(0, false, true), (0, true, true), (WINDOW_CUSTOM + 5, true, false), (WINDOW_CUSTOM + 12, false, true), (1, true, true)] {
            let mut a = headless_with(view, Box::<Takes>::default());
            let mut b = headless_with(view, Box::<Takes>::default());
            for r in [&mut a, &mut b] {
                r.set_reset_recycled(live);
                compiled_round_origin(r, 40, third);
            }
            let mut rng = Lcg(0x5eed ^ view as u64);
            let (mut cx, mut cz) = (8, 8);
            for step in 0..90 {
                match rng.below(14) {
                    0 => {
                        cx = rng.below(60000) - 30000;
                        cz = rng.below(60000) - 30000;
                    }
                    1 => {
                        let v = [0, 1, 2, WINDOW_CUSTOM + 3, WINDOW_CUSTOM + 9, view][rng.below(6) as usize];
                        a.reload(v);
                        b.reload(v);
                    }
                    2 => {
                        // a column of new meshes arrives (a section list is made for a key)
                        let key = (rng.below(80) - 40, rng.below(16), rng.below(80) - 40);
                        for r in [&mut a, &mut b] {
                            r.sections.insert(key, SectionHandle([9999, 0]));
                            r.replace_slot_of(key);
                        }
                    }
                    3 => {}
                    _ => {
                        cx += rng.below(41) - 20;
                        cz += rng.below(41) - 20;
                    }
                }
                a.sort_chunks_torus(cx, cz);
                b.sort_chunks_scan(cx, 70, cz);
                same_window(&a, &b, &format!("view {view} live {live} step {step} camera ({cx}, {cz})"));
                let cam = (cx as f64 + 0.5, 70.0, cz as f64 + 0.25);
                a.sort_by_distance(cam);
                b.sort_by_distance(cam);
                assert_eq!(a.sorted, b.sorted, "view {view} step {step}: the draw order");
                a.recycled.clear();
                b.recycled.clear();
            }
        }
    }

    /// A camera jump (and ordinary steps, teleports and meshes arriving in between) leaves every slot, its lists and graph copy, the walks' bookkeeping
    /// (`epoch`, `seq`, `opened`) and the recycled sections as the full `replace` of each recycled slot leaves them: `blank_slot` is the same, quicker.
    #[test]
    fn a_blanked_slot_is_what_the_full_replace_leaves() {
        let run = |slow: bool| {
            BLANK_SLOW.store(slow, std::sync::atomic::Ordering::Relaxed);
            let mut r = headless_with(WINDOW_CUSTOM + 5, Box::<Takes>::default());
            r.set_reset_recycled(true);
            compiled_round_origin(&mut r, 40, true);
            let vis = || Some(std::sync::Arc::new(crate::section_graph::SectionVis::build(None)));
            let mut rng = Lcg(0xb1a4);
            let (mut cx, mut cz) = (8, 8);
            let mut trace = Vec::new();
            for step in 0..60 {
                match rng.below(8) {
                    0 => {
                        cx = rng.below(60000) - 30000;
                        cz = rng.below(60000) - 30000;
                    }
                    1 | 2 => {
                        // meshes arrive, some with a line-of-sight graph
                        for _ in 0..40 {
                            let key = (cx.div_euclid(16) + rng.below(30) - 15, rng.below(16), cz.div_euclid(16) + rng.below(30) - 15);
                            r.sections.insert(key, SectionHandle([7000 + step as u32, 0]));
                            if rng.below(2) == 0 {
                                r.graph.insert(key, crate::section_graph::Entry { vis: vis(), spill: 1 });
                            }
                            r.replace_slot_of(key);
                        }
                    }
                    _ => {
                        cx += rng.below(41) - 20;
                        cz += rng.below(41) - 20;
                    }
                }
                r.sort_chunks(cx, 70, cz);
                let slots: Vec<_> = r.slots.iter().map(|s| (s.origin, s.lists, s.anim, s.graph.vis.is_some(), s.graph.spill)).collect();
                trace.push((slots, r.walk.epoch, r.walk.seq, r.walk.opened.clone(), r.recycled.clone()));
                r.recycled.clear();
                // (the recycled sections are blank until compiled again: some come back at once)
                for key in trace.last().unwrap().4.iter().step_by(7) {
                    r.sections.insert(*key, SectionHandle([5, 5]));
                    r.replace_slot_of(*key);
                }
            }
            trace
        };
        let (fast, slow) = (run(false), run(true));
        BLANK_SLOW.store(false, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(fast.len(), slow.len());
        for (i, (f, s)) in fast.iter().zip(&slow).enumerate() {
            assert!(f == s, "step {i}: the window differs between the fast blank and the full replace");
        }
        assert!(fast.iter().any(|t| !t.3.is_empty()), "the walks' `opened` list was exercised");
    }

    /// C7: the same through `sort_chunks` itself (the setting's dispatch), and a window whose slots were not made for the torus (a stale axis) falls
    /// back to the scan and ends up right.
    #[test]
    fn sort_chunks_falls_back_to_the_scan_when_the_axes_do_not_fit() {
        let mut a = headless_with(0, Box::<Takes>::default());
        let mut b = headless_with(0, Box::<Takes>::default());
        a.torus.xs.pop();
        for (cx, cz) in [(8, 8), (30, -4), (-500, 7000)] {
            a.sort_chunks(cx, 70, cz);
            b.sort_chunks_scan(cx, 70, cz);
            same_window(&a, &b, &format!("camera ({cx}, {cz})"));
            assert_eq!(a.torus.xs.len(), a.count_x as usize);
        }
    }

    /// C7 bench (`cargo test --release -- --ignored --nocapture sort_chunks_bench`): the main thread's ms for `sort_chunks` while the camera walks
    /// 16 blocks a step at render distance 32, every section of the window compiled, scan vs torus, blanking as in a live world.
    #[test]
    #[ignore]
    fn sort_chunks_bench() {
        for view in [WINDOW_CUSTOM + 16, WINDOW_CUSTOM + 32] {
            let mut ms = [0f64; 2];
            let mut worst = [0f64; 2];
            for (k, torus) in [false, true].into_iter().enumerate() {
                let mut r = headless_with(view, Box::<Takes>::default());
                r.set_reset_recycled(true);
                compiled_round_origin(&mut r, 60, false);
                r.sort_chunks_scan(8, 70, 8);
                r.take_recycled();
                let steps = 200;
                for s in 0..steps {
                    let cx = 8 + 16 * (s + 1);
                    let t = std::time::Instant::now();
                    if torus {
                        r.sort_chunks_torus(cx, 8);
                    } else {
                        r.sort_chunks_scan(cx, 70, 8);
                    }
                    let d = t.elapsed().as_secs_f64() * 1000.0;
                    ms[k] += d;
                    worst[k] = worst[k].max(d);
                    r.take_recycled();
                    // (a window that has its sections: the camera's new row is compiled by the time the next step comes)
                    for z in -60..60 {
                        for y in 0..16 {
                            let key = (cx + view - WINDOW_CUSTOM, y, z);
                            r.sections.insert(key, SectionHandle([1, 0]));
                        }
                    }
                }
                ms[k] /= steps as f64;
            }
            eprintln!("sort_chunks bench, window {} wide ({} slots): scan {:.3} ms (max {:.3}), torus {:.3} ms (max {:.3}) per 16 blocks", 2 * (view - WINDOW_CUSTOM) + 1, (2 * (view - WINDOW_CUSTOM) + 1).pow(2) * 16, ms[0], worst[0], ms[1], worst[1]);
        }
    }

    #[test]
    fn the_window_is_known_once_the_slots_are_sorted_round_the_camera() {
        let mut r = headless(0);
        assert!(!r.window_known());
        r.sort_chunks(8, 70, 8);
        assert!(r.window_known());
        // 26 x 26 columns round the camera's column (0, 0), the torus' seam on the far side
        let count = r.count_x;
        assert_eq!(count, 26);
        let held = (-40..40).flat_map(|x| (-40..40).map(move |z| (x, z))).filter(|&(x, z)| r.in_window(x, z)).count();
        assert_eq!(held, (count * count) as usize, "every slot holds exactly one column");
        assert!(r.in_window(0, 0) && r.in_window(-12, 12) && r.in_window(12, -12));
        assert!(!r.in_window(300, 300) && !r.in_window(-30, 0));
        // a teleport 4000 blocks east: the old area is no longer the window's, the new one is
        r.sort_chunks(4008, 70, 8);
        assert!(!r.in_window(0, 0) && r.in_window(250, 0));
        r.reload(0);
        assert!(!r.window_known(), "a new window starts unsorted: nothing is pruned by it");
    }

    /// WG-D6: a window over a tall column keeps one slot per (column, section) for the sections -8..32, finds a section's slot by its key, and a
    /// section outside the world's rows has none.
    #[test]
    fn a_tall_window_holds_the_sections_of_the_bands() {
        let mut r = headless(0);
        assert_eq!(r.section_range(), (0, 16));
        r.set_section_range(-8, 40);
        assert_eq!(r.section_range(), (-8, 40));
        r.sort_chunks(8, 70, 8);
        for key in [(0, -8, 0), (0, -1, 0), (0, 0, 0), (0, 15, 0), (0, 16, 0), (0, 31, 0), (12, -5, -12), (-13, 20, 12)] {
            let i = r.slot_of(key).unwrap_or_else(|| panic!("{key:?} has a slot"));
            assert_eq!(r.slots[i].origin, (key.0 * 16, key.1 * 16, key.2 * 16));
        }
        assert!(r.slot_of((0, -9, 0)).is_none() && r.slot_of((0, 32, 0)).is_none(), "outside the world's rows");
        // a column is in the window by its x and z; its sections are found by the keys
        assert!(r.in_window(0, 0) && !r.in_window(300, 0));
        // an upload into a band section reaches its slot's lists; the column counts as meshed
        r.sections.insert((3, -4, 2), SectionHandle([7, 0]));
        assert!(!r.column_meshed(3, 2));
        r.replace_slot_of((3, -4, 2));
        assert!(r.column_meshed(3, 2) && !r.column_meshed(2, 2));
        assert!(r.column_drawn(3, 2, &|k| k.1 == -8), "a visible section of the column, however deep");
        assert!(!r.column_drawn(3, 2, &|k| k.1 == 32));
        // back to a vanilla world: the window starts over with 16 rows
        r.set_section_range(0, 16);
        assert_eq!(r.slots.len(), 26 * 26 * 16);
    }

    /// RD80-1: the per-column counters behind `column_meshed` equal a scan of the column's slots through random mesh changes, window moves (a teleport recycles slots) and a reload;
    /// `meshed_generation` moves whenever some column's answer flips.
    #[test]
    fn the_column_mesh_counters_equal_a_scan_of_the_slots() {
        let mut r = headless(0);
        r.sort_chunks(8, 70, 8);
        let scan = |r: &WorldRenderer, cx: i32, cz: i32| {
            r.in_window(cx, cz) && {
                let (x, z) = (cx.rem_euclid(r.count_x), cz.rem_euclid(r.count_z));
                (0..r.sy_count).any(|y| r.slots[((z * r.sy_count + y) * r.count_x + x) as usize].lists != [0; 2])
            }
        };
        let mut seed = 0x9E37u64;
        let mut next = |n: u32| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as u32 % n) as i32
        };
        let (mut flips, mut gen_moves) = (0, 0);
        for step in 0..600 {
            let before: Vec<bool> = (-16..16).flat_map(|x| (-16..16).map(move |z| (x, z))).map(|(x, z)| r.column_meshed(x, z)).collect();
            let gen = r.meshed_generation();
            match next(8) {
                0..=3 => {
                    let key = (next(14) - 7, next(16), next(14) - 7);
                    r.sections.insert(key, SectionHandle([1 + next(5) as u32, 0]));
                    r.replace_slot_of(key);
                }
                4 | 5 => {
                    let key = (next(14) - 7, next(16), next(14) - 7);
                    r.sections.remove(&key);
                    r.replace_slot_of(key);
                }
                6 => r.sort_chunks(next(6) * 16 * 4 + 8, 70, next(6) * 16 * 4 + 8),
                _ => r.reload(0),
            }
            let after: Vec<bool> = (-16..16).flat_map(|x| (-16..16).map(move |z| (x, z))).map(|(x, z)| r.column_meshed(x, z)).collect();
            for (i, (x, z)) in (-16..16).flat_map(|x| (-16..16).map(move |z| (x, z))).enumerate() {
                assert_eq!(after[i], scan(&r, x, z), "column ({x}, {z}) at step {step}");
            }
            if before != after {
                flips += 1;
                gen_moves += usize::from(r.meshed_generation() != gen);
                assert_ne!(r.meshed_generation(), gen, "a column flipped at step {step}");
            }
        }
        assert!(flips > 20 && gen_moves == flips, "flips {flips}, generation moves {gen_moves}");
    }

    #[test]
    fn a_recycled_slot_is_blank_in_a_live_world() {
        // the window follows a teleport 3200 blocks east: the slot of column (200, 0) held column (-8, 0), it holds (200, 0) now
        for live in [false, true] {
            let mut r = headless(0);
            r.set_reset_recycled(live);
            r.sort_chunks(8, 70, 8);
            // (the first sort moves slots from their first origins)
            r.take_recycled();
            r.sections.insert((200, 4, 0), SectionHandle([0, 0]));
            r.sort_chunks(3208, 70, 8);
            let recycled = r.take_recycled();
            if live {
                assert!(recycled.contains(&(200, 4, 0)), "setOrigin: the slot starts over");
                assert!(!r.sections.contains_key(&(200, 4, 0)), "... without the lists the port kept for that position");
                assert_eq!(recycled.len(), 26 * 26 * 16, "every slot of the window moved");
            } else {
                assert!(recycled.is_empty());
                assert!(r.sections.contains_key(&(200, 4, 0)), "a viewed scene keeps what it has");
            }
        }
    }

    /// A sink that wants the atlas pixels and asks for `levels` mip levels (F5): what it was given, as text.
    struct MipSink {
        levels: u32,
        seen: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
    }

    impl TerrainSink for MipSink {
        fn upload_section(&mut self, _: &SectionUpload) -> SectionHandle {
            unreachable!()
        }
        fn remove_section(&mut self, _: (i32, i32, i32), _: SectionHandle) {}
        fn draw_pass(&mut self, _: &PassDraw) {}
        fn wants_view(&self) -> bool {
            true
        }
        fn mip_levels(&self) -> u32 {
            self.levels
        }
        fn atlas_image(&mut self, w: u32, h: u32, _: &[u8]) {
            self.seen.borrow_mut().push(format!("image {w}x{h}"));
        }
        fn atlas_region(&mut self, x: u32, y: u32, w: u32, h: u32, _: &[u8]) {
            self.seen.borrow_mut().push(format!("region {x},{y} {w}x{h}"));
        }
        fn atlas_mipped(&mut self, w: u32, h: u32, m: &crate::atlas_mip::AtlasMips) {
            self.seen.borrow_mut().push(format!("mipped {w}x{h} tile {} big {} levels {}", m.tile, m.big.len(), m.levels.len()));
        }
        fn atlas_mip_region(&mut self, r: &crate::atlas_mip::MipRegion) {
            self.seen.borrow_mut().push(format!("mip level {} {},{} {}x{}", r.level, r.x, r.y, r.w, r.h));
        }
    }

    /// An 8 x 8 atlas of four 4 x 4 sprites (the last is `missingno`): room for two mip levels.
    fn four_sprites() -> Atlas {
        let at = |name: &str, x, y| crate::atlas::Sprite::test_sprite(name, x, y, 4);
        Atlas::test_atlas(8, 8, vec![at("a", 0, 0), at("b", 4, 0), at("c", 0, 4), at("missingno", 4, 4)])
    }

    #[test]
    fn a_sink_that_wants_mip_levels_gets_the_chain_and_every_level_of_a_changed_sprite() {
        for (wanted, levels) in [(2u32, 2u32), (1, 1), (4, 2)] {
            let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let mut r = headless_with(0, Box::new(MipSink { levels: wanted, seen: seen.clone() }));
            let atlas = four_sprites();
            r.feed_atlas(&atlas, Some(0));
            assert_eq!(seen.borrow().as_slice(), [format!("mipped 8x8 tile 4 big 0 levels {levels}")], "wanted {wanted}: the cap is what the sprites' places allow");
            assert_eq!(r.mip_levels, levels);
            seen.borrow_mut().clear();
            // an animated sprite's next frame: the base level and each level, at the shifted place
            r.atlas_sprites_changed(&atlas, &[(1, 0)]);
            let mut want = vec!["mip level 0 4,0 4x4".to_string()];
            want.extend((1..=levels).map(|k| format!("mip level {k} {},0 {}x{}", 4 >> k, 4 >> k, 4 >> k)));
            assert_eq!(*seen.borrow(), want, "wanted {wanted}");
        }
    }

    /// PERF C2: a frame change after the first hands the sink the same regions; feeding the atlas again (a reload) drops the stored chains.
    #[test]
    fn the_stored_chains_are_dropped_when_the_atlas_is_fed_again() {
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut r = headless_with(0, Box::new(MipSink { levels: 2, seen: seen.clone() }));
        let atlas = four_sprites();
        r.feed_atlas(&atlas, Some(0));
        seen.borrow_mut().clear();
        r.atlas_sprites_changed(&atlas, &[(1, 0)]);
        let first = seen.borrow().clone();
        assert_eq!(r.sprite_mips.len(), 1);
        seen.borrow_mut().clear();
        r.atlas_sprites_changed(&atlas, &[(1, 0)]);
        assert_eq!(*seen.borrow(), first, "the second change of the frame sends the stored regions");
        r.feed_atlas(&atlas, Some(0));
        assert_eq!(r.sprite_mips.len(), 0);
    }

    #[test]
    fn a_sink_without_mip_levels_gets_the_plain_atlas_and_plain_regions() {
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut r = headless_with(0, Box::new(MipSink { levels: 0, seen: seen.clone() }));
        let atlas = four_sprites();
        r.feed_atlas(&atlas, None);
        r.atlas_sprites_changed(&atlas, &[(2, 0)]);
        assert_eq!(*seen.borrow(), ["image 8x8", "region 0,4 4x4"]);
        assert_eq!(r.mip_levels, 0);
    }

    #[test]
    fn sections_outside_the_window_and_not_loaded_are_dropped() {
        let mut r = headless(0);
        r.sort_chunks(8, 70, 8);
        for key in [(0, 4, 0), (1, 0, 1), (200, 4, 200), (201, 4, 200), (-200, 1, 7)] {
            r.sections.insert(key, SectionHandle([0, 0]));
        }
        // (201, 200) is loaded still (a small render distance leaves loaded chunks outside the window)
        let dropped = r.drop_outside_window(|x, z| (x, z) == (201, 200));
        assert_eq!(dropped, 2, "(200, 200) and (-200, 7): outside the window and not loaded");
        let mut left: Vec<_> = r.sections.keys().copied().collect();
        left.sort();
        assert_eq!(left, vec![(0, 4, 0), (1, 0, 1), (201, 4, 200)]);
    }

    /// PERF-1: the per-layer slot lists, patched by `refresh_slot` as sections appear, change and go and made again after every sort, hand the sink
    /// the sequence the scan of the whole window made, and `chunk_counts` gives the numbers the scan gave.
    #[test]
    fn the_layer_lists_match_the_scan_of_the_window_through_uploads_removals_and_sorts() {
        layer_lists_match_the_scan(0, 16, false);
    }

    /// PERF-STREAM-2: the same with the re-sort on a worker: the sections come and go while a job is out, and the order it brings is patched.
    #[test]
    fn the_layer_lists_match_the_scan_with_the_sort_on_a_worker() {
        layer_lists_match_the_scan(0, 16, true);
    }

    /// PERF-STREAM-2: the order the worker brings is the order the frame thread's sort makes, camera after camera, and it arrives only after the
    /// frame that asked for it; a window made again meanwhile drops the answer.
    #[test]
    fn the_worker_sort_gives_the_frame_threads_order_a_frame_later() {
        let (mut a, mut b) = (headless(0), headless(0));
        a.set_async_sort(true);
        let visible = |_: (i32, i32, i32)| true;
        let cams: [(f64, f64, f64); 6] = [(200.0, 70.0, 200.0), (204.5, 70.0, 200.0), (210.0, 72.0, 196.0), (8.0, 8.0, 8.0), (-100.25, 63.1, 371.9), (-96.0, 64.0, 376.0)];
        for (i, cam) in cams.into_iter().enumerate() {
            let before = a.sorted.clone();
            for r in [&mut a, &mut b] {
                r.render_pass(cam, cam, 0, 0, &visible);
            }
            if i > 0 {
                assert_eq!(a.sorted, before, "camera {cam:?}: the frame that asks keeps the order it had");
                assert!(a.async_sort.in_flight, "camera {cam:?}");
            }
            a.wait_async_sort();
            assert_eq!(a.sorted, b.sorted, "camera {cam:?}");
            assert!(!a.async_sort.in_flight);
            if i > 0 {
                assert!(a.async_sort.order_synced && a.async_sort.mask_valid, "camera {cam:?}: the worker keeps the order and the mask");
            }
        }
        // a job out while the window is made again: its answer is dropped, the new window keeps its own order
        a.render_pass((500.0, 70.0, 500.0), (500.0, 70.0, 500.0), 0, 0, &visible);
        assert!(a.async_sort.in_flight);
        a.reset_window();
        let fresh = a.sorted.clone();
        a.wait_async_sort();
        assert_eq!(a.sorted, fresh);
        assert!(!a.async_sort.in_flight);
        // (and the next frame sorts the new window on its own thread, a sorted window being the condition of the worker)
        a.render_pass((500.0, 70.0, 500.0), (500.0, 70.0, 500.0), 0, 0, &visible);
        assert!(!a.async_sort.in_flight, "the first sort of a window is made at once");
    }

    /// WG-D6: the same over a window whose columns have the sections of a world with bands (-8..32).
    #[test]
    fn the_layer_lists_match_the_scan_of_a_tall_window() {
        layer_lists_match_the_scan(-8, 40, false);
    }

    /// PERF-STREAM: the distance sort with each slot's distance computed once gives the order of the comparator that computes both
    /// distances in every comparison (`DistanceChunkSorter`, ported first), from the same previous order, camera after camera.
    #[test]
    fn the_distance_sort_keeps_its_order_with_the_distances_made_once() {
        fn reference(prev: &[usize], slots: &[Slot], cam: (f64, f64, f64)) -> Vec<usize> {
            let cmp = |a: usize, b: usize| -> i32 {
                let d = |s: usize| {
                    let o = slots[s].origin;
                    let (x, y, z) = (o.0 as f64 + 8.0 + -cam.0, o.1 as f64 + 8.0 + -cam.1, o.2 as f64 + 8.0 + -cam.2);
                    x * x + y * y + z * z
                };
                ((d(a) - d(b)) * 1024.0) as i32
            };
            let mut v = prev.to_vec();
            let mut tmp = v.clone();
            let n = v.len();
            let mut width = 1;
            while width < n {
                let mut i = 0;
                while i < n {
                    let mid = (i + width).min(n);
                    let hi = (i + 2 * width).min(n);
                    let (mut l, mut r, mut k) = (i, mid, i);
                    while l < mid && r < hi {
                        if cmp(v[r], v[l]) < 0 {
                            tmp[k] = v[r];
                            r += 1;
                        } else {
                            tmp[k] = v[l];
                            l += 1;
                        }
                        k += 1;
                    }
                    tmp[k..k + (mid - l)].copy_from_slice(&v[l..mid]);
                    k += mid - l;
                    tmp[k..k + (hi - r)].copy_from_slice(&v[r..hi]);
                    i += 2 * width;
                }
                std::mem::swap(&mut v, &mut tmp);
                width *= 2;
            }
            v
        }
        let mut r = headless_with(0, Box::new(Rec::default()));
        r.set_section_range(0, 16);
        // (cameras on block centres and section centres give equal distances and near ties)
        let cams: [(f64, f64, f64); 7] = [(200.0, 70.0, 200.0), (204.5, 70.0, 200.0), (208.0, 72.0, 196.0), (8.0, 8.0, 8.0), (-100.25, 63.1, 371.9), (-96.0, 64.0, 376.0), (1.0e5 + 0.5, 90.0, -3.0e4)];
        for cam in cams {
            r.sort_chunks(cam.0.floor() as i32, cam.1.floor() as i32, cam.2.floor() as i32);
            let prev = r.sorted.clone();
            let want = reference(&prev, &r.slots, cam);
            r.sort_by_distance(cam);
            assert_eq!(r.sorted, want, "camera {cam:?}");
        }
        assert!(r.sorted.len() > 10_000);
    }

    /// PERF-STREAM: the adaptive sort with the merges replayed inside the groups of near ties (under 1/1024 apart, where the comparator is not
    /// an ordering) gives the merge sort's order on any input.
    #[test]
    fn the_distance_sort_falls_back_to_the_merge_sort_on_near_ties() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for round in 0..3000 {
            let n = 1 + (next() % if round % 10 == 0 { 3000 } else { 300 }) as usize;
            let v: Vec<(f64, usize)> = (0..n)
                .map(|i| {
                    let base = (next() % 40) as f64 * 16.0;
                    // some exact ties, some near ties (chains of them a ten-thousandth apart), most far apart
                    let d = match next() % 10 {
                        0 => base,
                        1 | 2 => base + (next() % 8) as f64 * 0.0003,
                        _ => base + (next() % 1000) as f64 * 0.37,
                    };
                    (d, i)
                })
                .collect();
            let mut want = v.clone();
            merge_sort_distances(&mut want, &mut Vec::new());
            let mut got = v.clone();
            distance_sort(&mut got, &mut Vec::new());
            assert_eq!(got.iter().map(|p| p.1).collect::<Vec<_>>(), want.iter().map(|p| p.1).collect::<Vec<_>>(), "round {round}");
        }
        // a near tie the comparator cannot order: the fallback gives the merge sort's answer
        let v = vec![(1.0005, 0), (1.0, 1), (1.0009, 2), (1.0002, 3)];
        let mut want = v.clone();
        merge_sort_distances(&mut want, &mut Vec::new());
        let mut got = v;
        distance_sort(&mut got, &mut Vec::new());
        assert_eq!(got, want);
    }

    /// PERF-STREAM: a section whose culling facts the meshing worker made (`PreCull`) gets the occlusion masks and the section graph entry the
    /// renderer makes itself from the layers; one made with another map is scanned again.
    #[test]
    fn the_culling_facts_made_on_the_worker_are_the_renderers() {
        let Some((atlas, colors)) = crate::mesh_bench::resources() else {
            eprintln!("no client jar: skipped");
            return;
        };
        let w = crate::mesh_bench::biome_world("forest", 4, 2);
        let map = std::sync::Arc::new(crate::occlusion::OpaqueMap::from_atlas(&atlas));
        let other = std::sync::Arc::new(crate::occlusion::OpaqueMap::from_atlas(&atlas));
        let mut plain = headless_with(0, Box::<Takes>::default());
        let mut pre = headless_with(0, Box::<Takes>::default());
        plain.opaque = Some(map.clone());
        pre.opaque = Some(map.clone());
        let mut with_masks = 0;
        for (i, &key) in w.keys.iter().enumerate() {
            let Some(mut m) = compile_chunk(&w.chunks, &atlas, &colors, true, 2, true, key) else { continue };
            plain.replace(key, Some(&m));
            // every fifth with a map that is not the renderer's: not used
            let used = if i % 5 == 0 { &other } else { &map };
            m.pre = Some(Box::new(PreCull::make([m.layers[0].as_ref(), m.layers[1].as_ref()], used)));
            pre.replace(key, Some(&m));
            let bits = |r: &WorldRenderer| r.occ.get(&key).map(|f| (0..6).map(|d| f.dir_bits(d).copied()).collect::<Vec<_>>());
            assert_eq!(bits(&plain), bits(&pre), "{key:?}: the masks");
            with_masks += usize::from(plain.occ.contains_key(&key));
            let g = |r: &WorldRenderer| r.graph.get(&key).map(|e| (e.vis.as_deref().map(|v| format!("{v:?}")), e.spill));
            assert_eq!(g(&plain), g(&pre), "{key:?}: the section graph entry");
        }
        assert!(with_masks > 10, "{with_masks} sections with faces");
    }

    /// A sink that gives every upload a handle and draws nothing.
    struct Uploads;

    impl TerrainSink for Uploads {
        fn upload_section(&mut self, _: &SectionUpload) -> SectionHandle {
            SectionHandle([1, 0])
        }
        fn remove_section(&mut self, _: (i32, i32, i32), _: SectionHandle) {}
        fn draw_pass(&mut self, _: &PassDraw) {}
    }

    /// RD80-MEM-1: a section of a far column keeps no occlusion faces (a real one does), a far one replaced by a real mesh gets them (promotion), and the memstat
    /// byte counts split them by `far`.
    #[test]
    fn a_far_section_keeps_no_occlusion_faces() {
        // the top face of the cell (3, 4, 5), as the occlusion scan test writes it
        let top = [[4.0f32, 5.0, 6.0, 0.1, 0.1], [4.0, 5.0, 5.0, 0.1, 0.2], [3.0, 5.0, 5.0, 0.2, 0.2], [3.0, 5.0, 6.0, 0.2, 0.1]];
        let mut data = Vec::new();
        for v in &top {
            data.extend_from_slice(&[v[0].to_bits(), v[1].to_bits(), v[2].to_bits(), v[3].to_bits(), v[4].to_bits(), 0, 0, 0]);
        }
        let buf = TessBuffer { data, vertex_count: 4, mode: 7, textured: true, colored: false, has_brightness: false, has_normals: false };
        let mesh = |key| CompiledChunk { key, layers: [Some(buf.clone()), None], prepared: [None, None], anim: None, pre: None, tint_glass: false, sort: None };
        let mut r = headless_with(0, Box::new(Uploads));
        r.opaque = Some(std::sync::Arc::new(crate::occlusion::OpaqueMap::all_opaque()));
        let (near, far) = ((1, 4, 1), (9, 4, 9));
        r.replace_far(near, Some(&mesh(near)), false);
        r.replace_far(far, Some(&mesh(far)), true);
        assert!(r.occ.contains_key(&near), "a real section keeps its faces");
        assert!(!r.occ.contains_key(&far), "a far one keeps none");
        assert!(r.sections.contains_key(&far), "but it is drawn");
        let is_far = |x: i32, _z: i32| x >= 8;
        let bytes = r.mem_bytes(&is_far);
        let get = |k: &str| bytes.iter().find(|b| b.0 == k).unwrap().1;
        assert_eq!((get("occ_far_n"), get("occ_real_n")), (0, 1));
        // a far section's promotion: the real mesh brings the faces
        r.replace_far(far, Some(&mesh(far)), false);
        assert!(r.occ.contains_key(&far));
        // a far removal is a plain removal
        r.replace_far(far, None, true);
        assert!(!r.occ.contains_key(&far) && !r.sections.contains_key(&far));
    }

    fn layer_lists_match_the_scan(min_sy: i32, rows: i32, on_worker: bool) {
        let rec = Rec::default();
        let mut r = headless_with(0, Box::new(rec.clone()));
        r.set_async_sort(on_worker);
        r.set_section_range(min_sy, rows);
        assert_eq!(r.slots.len(), (26 * 26 * rows) as usize);
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let visible = |k: (i32, i32, i32)| (k.0 * 7 + k.1 * 3 + k.2) % 5 != 0;
        let scan = |r: &WorldRenderer, pass: usize| -> Vec<(u32, (i32, i32, i32))> {
            r.sorted
                .iter()
                .map(|&s| &r.slots[s])
                .filter(|sl| sl.lists[pass] != 0 && visible((sl.origin.0 >> 4, sl.origin.1 >> 4, sl.origin.2 >> 4)))
                .map(|sl| (sl.lists[pass], sl.origin))
                .collect()
        };
        let scan_counts = |r: &WorldRenderer| {
            let mut c = crate::debug_info::RenderCounts { chunks: r.sorted.len() as i32, ..Default::default() };
            for &s in &r.sorted {
                let sl = &r.slots[s];
                let key = (sl.origin.0 >> 4, sl.origin.1 >> 4, sl.origin.2 >> 4);
                if sl.lists[0] == 0 {
                    c.empty += 1;
                } else if !visible(key) {
                    c.invisible += 1;
                } else {
                    c.compiled += 1;
                }
            }
            (c.chunks, c.empty, c.invisible, c.compiled)
        };
        let mut cam = (200.0, 70.0, 200.0);
        for round in 0..60 {
            // sections come, change and go (inside the window, some outside it)
            for _ in 0..300 {
                let key = (next(40) as i32 - 5, min_sy + next(rows as u64) as i32, next(40) as i32 - 5);
                match next(3) {
                    0 => {
                        r.sections.remove(&key);
                    }
                    1 => {
                        r.sections.insert(key, SectionHandle([1 + next(1000) as u32, if next(2) == 0 { 0 } else { 1 + next(1000) as u32 }]));
                    }
                    _ => {
                        r.sections.insert(key, SectionHandle([0, 1 + next(1000) as u32]));
                    }
                }
                r.replace_slot_of(key);
            }
            if on_worker {
                // (the job the last round's pass sent is done and its order is taken, with the changes made since patched in)
                r.wait_async_sort();
            }
            if round % 3 == 0 {
                // the camera moves far enough to sort again
                cam = (cam.0 + 5.0 + next(20) as f64, cam.1, cam.2 - 6.0 + next(10) as f64);
            }
            assert_eq!(r.chunk_counts(visible).chunks, r.sorted.len() as i32);
            let c = r.chunk_counts(visible);
            assert_eq!((c.chunks, c.empty, c.invisible, c.compiled), scan_counts(&r), "round {round}");
            rec.0.borrow_mut().clear();
            r.render_pass(cam, cam, 0, 0, &visible);
            r.render_pass(cam, cam, 0, 1, &visible);
            let events = std::mem::take(&mut *rec.0.borrow_mut());
            assert_eq!(events, vec![Ev::Draw(0, scan(&r, 0)), Ev::Draw(1, scan(&r, 1))], "round {round}");
            r.ensure_listed();
            for layer in 0..2 {
                // (with the sort on a worker a slot that lost its list may stay in the list until the next order, which the passes skip)
                let have: Vec<usize> = r.listed.by_layer[layer].iter().copied().filter(|&s| r.slots[s].lists[layer] != 0).collect();
                assert_eq!(have, r.scan_listed(layer));
                if !on_worker {
                    assert_eq!(r.listed.by_layer[layer], have);
                }
            }
            if round == 59 {
                assert!(scan(&r, 0).len() > 100 && scan(&r, 1).len() > 100, "the test draws something");
            }
        }
    }

    /// What a compile made, for comparing two of them (the vertex count and bytes of each layer).
    fn mesh_signature(c: &Option<CompiledChunk>) -> Vec<Option<(usize, Vec<u8>)>> {
        match c {
            None => Vec::new(),
            Some(c) => c.layers.iter().map(|l| l.as_ref().map(|b| (b.vertex_count as usize, format!("{:?}", b.data).into_bytes()))).collect(),
        }
    }

    fn vertices(c: &Option<CompiledChunk>) -> usize {
        c.as_ref().map_or(0, |c| c.layers.iter().flatten().map(|l| l.vertex_count as usize).sum())
    }

    /// STONECUTTER-INVISIBLE (user 2026-11-06): every block id the game adds to 1.6.4's (the stonecutter, stained glass and its pane, the observer, the wither
    /// rose, the inverted detector, the easel and the disc lathe) draws where it is exposed, in every state a section can be meshed in: at the corners of a
    /// chunk and of a section, with the neighbouring chunks loaded or not, whatever backports are switched on (a block a world has keeps drawing with its
    /// switch off).
    #[test]
    fn every_non_vanilla_block_draws_where_it_is_exposed_whatever_is_loaded_and_switched_on() {
        let Some((atlas, colors)) = crate::mesh_bench::resources() else {
            eprintln!("no client jar: skipped");
            return;
        };
        let flat = mc_core::server::start_flat(42, "", true);
        let spawn = (flat.spawn.0 >> 4, flat.spawn.2 >> 4);
        let mut full = flat.world.chunk_map().clone();
        full.retain(|k, _| (k.0 - spawn.0).abs() <= 1 && (k.1 - spawn.1).abs() <= 1);
        // (206..218: VOX WP-B's workstations, the kiln's cauldron model included)
        let ids = [200, 201, 202, 203, 204, 205, 232, 233, 206, 207, 208, 209, 210, 211, 212, 214, 215, 217, 218];
        // (x, y, z) in the chunk: the middle, the corners of the chunk, the top and the bottom cell of a section
        let spots = [(8, 5, 8), (0, 5, 0), (15, 5, 15), (15, 15, 0), (8, 16, 8), (0, 31, 15)];
        for neighbours in [true, false] {
            let mut chunks = full.clone();
            if !neighbours {
                chunks.retain(|k, _| *k == spawn);
            }
            for (name, set) in [("none", mc_backports::Backports::none()), ("all", mc_backports::Backports::all())] {
                for &id in &ids {
                    for meta in [0, 3, 11] {
                        for &(x, y, z) in &spots {
                            let sy = y >> 4;
                            let compile = |with: bool| {
                                let mut chunks = chunks.clone();
                                let c = chunks.get_mut(&spawn).expect("the spawn column");
                                for i in 0..=sy as usize {
                                    if c.sections[i].is_none() {
                                        c.sections[i] = Some(Box::new(mc_core::chunk::Section::new((i as i32) * 16, true)));
                                    }
                                }
                                if with {
                                    let sec = c.sections[sy as usize].as_mut().unwrap();
                                    sec.set_block(x, y & 15, z, id);
                                    sec.set_metadata(x, y & 15, z, meta);
                                }
                                mc_core::bp_ext::render::scoped(set, || compile_chunk(&chunks, &atlas, &colors, true, 2, true, (spawn.0, sy, spawn.1)))
                            };
                            let (without, with) = (vertices(&compile(false)), vertices(&compile(true)));
                            assert!(with > without, "block {id}:{meta} at ({x}, {y}, {z}), backports {name}, neighbours {neighbours}: {without} -> {with} vertices");
                        }
                    }
                }
            }
        }
    }

    /// The same sections meshed from the same data are the same mesh, however the chunks came in: a world of the new blocks at random places, its
    /// chunks loaded in several orders with a mesh made after each arrival (the mesher keeps pools and per-thread caches), against one mesh of the whole.
    #[test]
    fn sections_with_the_new_blocks_mesh_the_same_whatever_the_load_order() {
        let Some((atlas, colors)) = crate::mesh_bench::resources() else {
            eprintln!("no client jar: skipped");
            return;
        };
        let flat = mc_core::server::start_flat(42, "", true);
        let mut full = flat.world.chunk_map().clone();
        let spawn = (flat.spawn.0 >> 4, flat.spawn.2 >> 4);
        let mut rng = Lcg(0x5eed_0200);
        let ids = [200, 201, 202, 203, 204, 205, 232, 233, 207, 208, 209, 1, 20, 9, 5];
        let mut keys: Vec<(i32, i32)> = full.keys().copied().filter(|&(x, z)| (x - spawn.0).abs() <= 1 && (z - spawn.1).abs() <= 1).collect();
        keys.sort_unstable();
        for k in &keys {
            let c = full.get_mut(k).unwrap();
            if c.sections[0].is_none() {
                c.sections[0] = Some(Box::new(mc_core::chunk::Section::new(0, true)));
            }
            let sec = c.sections[0].as_mut().unwrap();
            for _ in 0..60 {
                let (x, y, z) = (rng.below(16), 4 + rng.below(10), rng.below(16));
                sec.set_block(x, y, z, ids[rng.below(ids.len() as u32) as usize]);
                sec.set_metadata(x, y, z, rng.below(16));
            }
        }
        let on = mc_backports::Backports::all();
        let compile = |chunks: &mc_core::pos_hash::ChunkMap<Chunk>, key: (i32, i32, i32)| mc_core::bp_ext::render::scoped(on, || compile_chunk(chunks, &atlas, &colors, true, 2, true, key));
        let key = (spawn.0, 0, spawn.1);
        let whole = compile(&full, key);
        assert!(vertices(&whole) > 0);
        assert_eq!(mesh_signature(&compile(&full, key)), mesh_signature(&whole), "a second mesh of the same data");
        for round in 0..6 {
            let mut order = keys.clone();
            for i in (1..order.len()).rev() {
                order.swap(i, rng.below(i as u32 + 1) as usize);
            }
            let mut loaded = mc_core::pos_hash::ChunkMap::<Chunk>::default();
            for k in order {
                loaded.insert(k, full[&k].clone());
                // (a mesh of the section so far: with some neighbours missing)
                let _ = compile(&loaded, key);
            }
            assert_eq!(mesh_signature(&compile(&loaded, key)), mesh_signature(&whole), "round {round}");
        }
    }
}
