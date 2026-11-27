//! The 3D preview's CPU mesher (WG-B3): the blocks of a `Region` to triangles, with face culling, cut-away, slices, ambient
//! occlusion, and the three views (surface, caves x-ray, ore highlight).
//!
//! Face culling: a face is only made between a block and a see-through neighbour, and (surface view) only when that neighbour
//! is *visible*: reachable from the open sky through non-opaque blocks (a flood fill over the whole region, once per remesh), or
//! outside the region / cut away. Sealed caves therefore cost no faces; the region's edge shows the world cut open.
//!
//! Vertices are 16 bytes (position in sixteenths of a block inside the chunk, atlas tile and uv in sixteenths, baked shade
//! and ambient occlusion, tint, flags). Chunks are meshed in parallel on a worker pool; a newer request cancels the older.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Instant;

use crate::atlas3d::{self, Colormaps};
use crate::look::{self, face_tile, Aabb, Shape, TDef, Table, Tint};
use crate::voxel::Region;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Vertex {
    /// Sixteenths of a block from the chunk's corner.
    pub pos: [u16; 3],
    pub tile: u8,
    pub u: u8,
    pub v: u8,
    pub shade: u8,
    pub flags: u8,
    pub tint: [u8; 3],
    pub alpha: u8,
    pub pad: u8,
}

pub const FLAG_OVERLAY: u8 = 1;
pub const FLAG_GLOW: u8 = 2;
pub const FLAG_BIOME_MIX: u8 = 4;
pub const FLAG_BOOST: u8 = 8;
/// The colour of the blend preview's seam line.
pub const SEAM_LINE: [u8; 3] = [255, 40, 210];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// The world as it looks from outside.
    Surface,
    /// Only the air pockets under the surface and the walls around them.
    Caves,
    /// Ores bright and solid, everything else dimmed and see-through.
    Ores,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MeshOptions {
    pub mode: Mode,
    /// Blocks above this y are cut away (127 = none).
    pub y_max: i32,
    /// A vertical cut at this world x: (x, keep the side below it).
    pub x_cut: Option<(i32, bool)>,
    pub z_cut: Option<(i32, bool)>,
    /// Paint every face with its biome's map colour (mixed with the texture).
    pub biome_overlay: bool,
    pub ao: bool,
    /// The ore view (WG-B4) emphasises this block: it glows brighter than the other ores, and it is also picked out when it is
    /// not an ore (dirt, gravel, sand ... veins of the ore list). `None` = every ore alike.
    pub ore_focus: Option<u8>,
    /// The blend preview's seam highlight (WG-C5): chunks the draft generated inside a blend zone tinted, and the line where the
    /// saved chunks end.
    pub seam: bool,
    /// Colours of the band biomes in the overlay (WG-E3): a number that changes with them (the mesher keeps the table itself).
    pub bands: u64,
    /// ST-VK: also make the cave x-ray's volume of every chunk (`ChunkMesh::volume`): classes of the cells under the surface.
    pub volume: bool,
}

impl Default for MeshOptions {
    fn default() -> Self {
        Self { mode: Mode::Surface, y_max: i32::MAX, x_cut: None, z_cut: None, biome_overlay: false, ao: true, ore_focus: None, seam: false, bands: 0, volume: false }
    }
}

/// Lit redstone ore counts as redstone ore.
fn ore_key(id: u8) -> u8 {
    if id == 74 {
        73
    } else {
        id
    }
}

#[derive(Default)]
pub struct ChunkMesh {
    pub cx: i32,
    pub cz: i32,
    pub opaque: Vec<Vertex>,
    pub trans: Vec<Vertex>,
    /// The lowest and highest vertex row of the meshes in blocks (E1: the renderer's frustum box and the camera framing use the real range,
    /// not a fixed 0..128); `(0, 0)` for an empty mesh.
    pub y_range: (f32, f32),
    /// ST-VK: the x-ray volume of the chunk (`MeshOptions::volume`): `(brick row, 4096 classes)` of the bricks that hold anything but rock.
    pub volume: Option<Vec<(u32, Vec<u8>)>>,
}

impl ChunkMesh {
    pub fn faces(&self) -> usize {
        (self.opaque.len() + self.trans.len()) / 6
    }
}

// ------------------------------------------------------------------ the scene (region-wide data)

pub struct Scene {
    pub region: Region,
    tab: Arc<Table>,
    cm: Arc<Colormaps>,
    pub opts: MeshOptions,
    w: i32,
    x_cut: Option<(i32, bool)>,
    z_cut: Option<(i32, bool)>,
    /// Highest opaque block per column (index `x * w + z`), -1 when none; cells above it are open to the sky.
    sky_top: Vec<i16>,
    /// Flood-fill result: cell (x * w + z) * hgt + y reached from the open air.
    vis: Vec<u64>,
    /// Rows of the tallest chunk of the region (128, or more for a tall config, WG-D7).
    hgt: usize,
    /// Caves view: the terrain height to compare cave cells against (window max of `sky_top`).
    ground_ref: Vec<i16>,
    /// The band biomes' overlay colours (WG-E3).
    band_colors: Arc<crate::voxel::BandColors>,
    /// The tints of the custom biomes' blocks (WG-F4).
    band_tints: Arc<crate::voxel::BandTints>,
}

const CAVE_WINDOW: i32 = 3;

impl Scene {
    pub fn new(region: Region, tab: Arc<Table>, cm: Arc<Colormaps>, opts: MeshOptions) -> Self {
        let w = region.width();
        let hgt = region.height();
        let (ox, oz) = (region.cx0 * 16, region.cz0 * 16);
        let rel = |c: Option<(i32, bool)>, o: i32| c.map(|(x, keep_low)| (x - o, keep_low));
        let mut s = Self {
            x_cut: rel(opts.x_cut, ox),
            z_cut: rel(opts.z_cut, oz),
            sky_top: Vec::new(),
            vis: Vec::new(),
            hgt,
            ground_ref: Vec::new(),
            band_colors: Arc::new([None; 256]),
            band_tints: Arc::new([None; 256]),
            region,
            tab,
            cm,
            opts,
            w,
        };
        s.compute_sky_top();
        s.flood();
        if s.opts.mode == Mode::Caves {
            s.compute_ground_ref();
        }
        s
    }

    #[inline]
    fn has_xz_clip(&self) -> bool {
        self.x_cut.is_some() || self.z_cut.is_some()
    }

    #[inline]
    fn inside(&self, x: i32, z: i32) -> bool {
        x >= 0 && z >= 0 && x < self.w && z < self.w
    }

    /// Whether the column is cut away by a vertical cut.
    #[inline]
    fn clipped_col(&self, x: i32, z: i32) -> bool {
        if let Some((c, keep_low)) = self.x_cut {
            if (keep_low && x > c) || (!keep_low && x < c) {
                return true;
            }
        }
        if let Some((c, keep_low)) = self.z_cut {
            if (keep_low && z > c) || (!keep_low && z < c) {
                return true;
            }
        }
        false
    }

    /// Block at region-relative coordinates after the cuts: air outside the region, cut away or too high.
    #[inline]
    pub fn id(&self, x: i32, y: i32, z: i32) -> u8 {
        if y < 0 || y > self.opts.y_max.min(self.hgt as i32 - 1) || !self.inside(x, z) || self.clipped_col(x, z) {
            return 0;
        }
        self.region.id_rel(x, y, z)
    }

    #[inline]
    fn opaque_at(&self, x: i32, y: i32, z: i32) -> bool {
        self.tab.opaque[self.id(x, y, z) as usize]
    }

    fn compute_sky_top(&mut self) {
        let w = self.w;
        let top0 = self.opts.y_max.min(self.hgt as i32 - 1);
        let mut st = vec![-1i16; (w * w) as usize];
        for x in 0..w {
            for z in 0..w {
                if self.clipped_col(x, z) {
                    continue;
                }
                let mut y = top0;
                while y >= 0 {
                    if self.tab.opaque[self.region.id_rel(x, y, z) as usize] {
                        st[(x * w + z) as usize] = y as i16;
                        break;
                    }
                    y -= 1;
                }
            }
        }
        self.sky_top = st;
    }

    #[inline]
    fn top(&self, x: i32, z: i32) -> i32 {
        if self.inside(x, z) && !self.clipped_col(x, z) { self.sky_top[(x * self.w + z) as usize] as i32 } else { -1 }
    }

    #[inline]
    fn bit(&self, x: i32, y: i32, z: i32) -> bool {
        let i = ((x * self.w + z) as usize) * self.hgt + y as usize;
        self.vis[i >> 6] >> (i & 63) & 1 != 0
    }

    #[inline]
    fn set_bit(&mut self, x: i32, y: i32, z: i32) {
        let i = ((x * self.w + z) as usize) * self.hgt + y as usize;
        self.vis[i >> 6] |= 1 << (i & 63);
    }

    /// The flood fill over non-opaque cells below each column's top, seeded where they touch open cells.
    fn flood(&mut self) {
        let w = self.w;
        let hg = self.hgt as u32;
        self.vis = vec![0u64; ((w * w) as usize * self.hgt).div_ceil(64)];
        let mut queue: Vec<u32> = Vec::new();
        let pack = |x: i32, y: i32, z: i32| ((x * w + z) as u32) * hg + y as u32;
        for x in 0..w {
            for z in 0..w {
                let top = self.top(x, z);
                if top < 0 {
                    continue;
                }
                for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let ntop = self.top(x + dx, z + dz);
                    for y in (ntop + 1).max(0)..=top {
                        if !self.opaque_at(x, y, z) && !self.bit(x, y, z) {
                            self.set_bit(x, y, z);
                            queue.push(pack(x, y, z));
                        }
                    }
                }
            }
        }
        while let Some(p) = queue.pop() {
            let (xz, y) = ((p / hg) as i32, (p % hg) as i32);
            let (x, z) = (xz / w, xz % w);
            for (dx, dy, dz) in [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)] {
                let (nx, ny, nz) = (x + dx, y + dy, z + dz);
                if ny < 0 || !self.inside(nx, nz) || self.clipped_col(nx, nz) || ny > self.top(nx, nz) {
                    continue;
                }
                if self.opaque_at(nx, ny, nz) || self.bit(nx, ny, nz) {
                    continue;
                }
                self.set_bit(nx, ny, nz);
                queue.push(pack(nx, ny, nz));
            }
        }
    }

    /// The terrain height the caves view compares against: the highest natural ground block (not logs, leaves or buildings)
    /// of each column, as the maximum over a small window so a ravine or a pit does not count as "above ground".
    fn compute_ground_ref(&mut self) {
        let w = self.w;
        let top0 = self.opts.y_max.min(self.hgt as i32 - 1);
        let mut ground = vec![-1i16; (w * w) as usize];
        for x in 0..w {
            for z in 0..w {
                if self.clipped_col(x, z) {
                    continue;
                }
                let mut y = self.sky_top[(x * w + z) as usize] as i32;
                y = y.min(top0);
                while y >= 0 && !look::is_ground(self.region.id_rel(x, y, z)) {
                    y -= 1;
                }
                ground[(x * w + z) as usize] = y as i16;
            }
        }
        let r = CAVE_WINDOW;
        let mut tmp = vec![-1i16; (w * w) as usize];
        for x in 0..w {
            for z in 0..w {
                let mut m = -1i16;
                for dz in -r..=r {
                    let nz = z + dz;
                    if nz >= 0 && nz < w {
                        m = m.max(ground[(x * w + nz) as usize]);
                    }
                }
                tmp[(x * w + z) as usize] = m;
            }
        }
        let mut out = vec![-1i16; (w * w) as usize];
        for x in 0..w {
            for z in 0..w {
                let mut m = -1i16;
                for dx in -r..=r {
                    let nx = x + dx;
                    if nx >= 0 && nx < w {
                        m = m.max(tmp[(nx * w + z) as usize]);
                    }
                }
                out[(x * w + z) as usize] = m;
            }
        }
        self.ground_ref = out;
    }

    /// Open to the outside: outside the region, cut away, above the column's top (or above the world).
    #[inline]
    fn open(&self, x: i32, y: i32, z: i32) -> bool {
        if y < 0 {
            return false;
        }
        if y >= self.hgt as i32 || !self.inside(x, z) || self.clipped_col(x, z) {
            return true;
        }
        y > self.sky_top[(x * self.w + z) as usize] as i32
    }

    /// Whether a see-through cell can be seen from outside the world.
    #[inline]
    pub fn visible(&self, x: i32, y: i32, z: i32) -> bool {
        y >= 0 && (self.open(x, y, z) || self.bit(x, y, z))
    }

    /// Caves view: a see-through cell well below the surrounding terrain.
    #[inline]
    fn cave_cell(&self, x: i32, y: i32, z: i32) -> bool {
        y >= 0
            && self.inside(x, z)
            && !self.clipped_col(x, z)
            && !self.opaque_at(x, y, z)
            && y < self.ground_ref[(x * self.w + z) as usize] as i32 - 2
    }
}

// ------------------------------------------------------------------ faces

/// Corner flags (which of min / max on x, y, z), cyclic, per face (0 -y, 1 +y, 2 -z, 3 +z, 4 -x, 5 +x).
const CORNERS: [[[u8; 3]; 4]; 6] = [
    [[0, 0, 0], [1, 0, 0], [1, 0, 1], [0, 0, 1]],
    [[0, 1, 0], [0, 1, 1], [1, 1, 1], [1, 1, 0]],
    [[1, 0, 0], [0, 0, 0], [0, 1, 0], [1, 1, 0]],
    [[0, 0, 1], [1, 0, 1], [1, 1, 1], [0, 1, 1]],
    [[0, 0, 0], [0, 0, 1], [0, 1, 1], [0, 1, 0]],
    [[1, 0, 1], [1, 0, 0], [1, 1, 0], [1, 1, 1]],
];
/// The axis (0 x, 1 y, 2 z) a face is perpendicular to.
const AXIS: [usize; 6] = [1, 1, 2, 2, 0, 0];
const NORMAL: [[i32; 3]; 6] = [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]];
/// The sun on a face: bottom, top, north, south, west, east.
const FACE_SHADE: [f32; 6] = [0.5, 1.0, 0.78, 0.86, 0.62, 0.7];
const AO_LEVEL: [f32; 4] = [0.5, 0.68, 0.84, 1.0];

#[allow(clippy::too_many_arguments)]
fn push_quad(out: &mut Vec<Vertex>, base: [i32; 3], f: usize, bmin: [u8; 3], bmax: [u8; 3], tile: u8, shade: [u8; 4], tint: [u8; 3], alpha: u8, flags: u8) {
    let mut v = [Vertex::default(); 4];
    for (k, c) in CORNERS[f].iter().enumerate() {
        let p: [u8; 3] = [0, 1, 2].map(|a| if c[a] == 1 { bmax[a] } else { bmin[a] });
        let (u, vv) = match f {
            0 | 1 => (p[0], p[2]),
            2 => (16 - p[0], 16 - p[1]),
            3 => (p[0], 16 - p[1]),
            4 => (p[2], 16 - p[1]),
            _ => (16 - p[2], 16 - p[1]),
        };
        v[k] = Vertex {
            pos: [(base[0] + p[0] as i32) as u16, (base[1] + p[1] as i32) as u16, (base[2] + p[2] as i32) as u16],
            tile,
            u,
            v: vv,
            shade: shade[k],
            flags,
            tint,
            alpha,
            pad: 0,
        };
    }
    // split along the diagonal of the brighter pair so an occluded corner does not smear
    let (a0, a1, a2, a3) = (shade[0] as u32, shade[1] as u32, shade[2] as u32, shade[3] as u32);
    if a0 + a2 >= a1 + a3 {
        out.extend_from_slice(&[v[0], v[1], v[2], v[0], v[2], v[3]]);
    } else {
        out.extend_from_slice(&[v[1], v[2], v[3], v[1], v[3], v[0]]);
    }
}

fn push_cross(out: &mut Vec<Vertex>, base: [i32; 3], tile: u8, shade: u8, tint: [u8; 3], alpha: u8, flags: u8) {
    let mk = |x: i32, y: i32, z: i32, u: u8, v: u8| Vertex {
        pos: [(base[0] + x) as u16, (base[1] + y) as u16, (base[2] + z) as u16],
        tile,
        u,
        v,
        shade,
        flags,
        tint,
        alpha,
        pad: 0,
    };
    for (a, b) in [((0, 0), (16, 16)), ((16, 0), (0, 16))] {
        let q = [mk(a.0, 0, a.1, 0, 16), mk(b.0, 0, b.1, 16, 16), mk(b.0, 16, b.1, 16, 0), mk(a.0, 16, a.1, 0, 0)];
        out.extend_from_slice(&[q[0], q[1], q[2], q[0], q[2], q[3]]);
    }
}

/// Whether face `f` of box `i` of a multi-box block is covered by another box of the same block (an inner face).
fn covered_by_sibling(list: &[Aabb], i: usize, f: usize) -> bool {
    let a = AXIS[f];
    let pos = f % 2 == 1;
    let p = if pos { list[i].max[a] } else { list[i].min[a] };
    let (t1, t2) = match a {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    list.iter().enumerate().any(|(j, b)| {
        if j == i {
            return false;
        }
        let q = if pos { b.min[a] } else { b.max[a] };
        q == p
            && b.min[t1] <= list[i].min[t1]
            && b.max[t1] >= list[i].max[t1]
            && b.min[t2] <= list[i].min[t2]
            && b.max[t2] >= list[i].max[t2]
    })
}

// ------------------------------------------------------------------ meshing one chunk

pub fn mesh_chunk(sc: &Scene, cxr: i32, czr: i32) -> ChunkMesh {
    let mut mesh = mesh_faces(sc, cxr, czr);
    if sc.opts.volume {
        mesh.volume = Some(volume_bricks(sc, cxr, czr));
    }
    mesh
}

/// The x-ray classes (`render_vk::studio::xray`): 0 rock (and everything open to the sky), 1 cave air, 2 water, 3 lava, 4 coal, 5 iron, 6 gold, 7 redstone,
/// 8 diamond, 9 lapis, 10 emerald. Cells above their column's highest opaque block are the open world and class 0.
pub fn volume_class(id: u8, below_surface: bool) -> u8 {
    if !below_surface {
        return 0;
    }
    match id {
        0 => 1,
        8 | 9 => 2,
        10 | 11 => 3,
        16 => 4,
        15 => 5,
        14 => 6,
        73 | 74 => 7,
        56 => 8,
        21 => 9,
        129 => 10,
        _ => 0,
    }
}

/// The bricks (16 x 16 x 16 cells, `x + z * 16 + y * 256`) of chunk `(cxr, czr)` of the scene's region that hold a non-rock class.
pub fn volume_bricks(sc: &Scene, cxr: i32, czr: i32) -> Vec<(u32, Vec<u8>)> {
    let mut out = Vec::new();
    let w = sc.w;
    for by in 0..(sc.hgt / 16) as i32 {
        let mut brick = vec![0u8; 4096];
        let mut any = false;
        for ly in 0..16 {
            let y = by * 16 + ly;
            for lz in 0..16 {
                for lx in 0..16 {
                    let (x, z) = (cxr * 16 + lx, czr * 16 + lz);
                    if x >= w || z >= w {
                        continue;
                    }
                    let class = volume_class(sc.id(x, y, z), y <= sc.top(x, z));
                    if class != 0 {
                        brick[(lx + lz * 16 + ly * 256) as usize] = class;
                        any = true;
                    }
                }
            }
        }
        if any {
            out.push((by as u32, brick));
        }
    }
    out
}

fn mesh_faces(sc: &Scene, cxr: i32, czr: i32) -> ChunkMesh {
    let region = &sc.region;
    let (cx, cz) = (region.cx0 + cxr, region.cz0 + czr);
    let mut mesh = ChunkMesh { cx, cz, ..Default::default() };
    let Some(chunk) = region.chunk(cx, cz).cloned() else { return mesh };
    let tab = &sc.tab;
    let o = &sc.opts;
    // (the chunk's own column: a region can mix 128-high far chunks with tall ones)
    let ytop = o.y_max.min(sc.hgt as i32 - 1).min(chunk.height() as i32 - 1);
    let mode = o.mode;
    // per-column tints
    let mut grass = [[0u8; 3]; 256];
    let mut foliage = [[0u8; 3]; 256];
    let mut water = [[0u8; 3]; 256];
    let mut biome_col = [[0u8; 3]; 256];
    for i in 0..256 {
        let b = chunk.biomes[i];
        grass[i] = sc.cm.grass_for(b);
        foliage[i] = sc.cm.foliage_for(b);
        water[i] = atlas3d::water_for(b);
        // (WG-F4) a custom column biome tints with the colours of its definition, as the game's mesher does (it was plains)
        if let Some(t) = sc.band_tints[b as usize] {
            (grass[i], foliage[i], water[i]) = (t[0], t[1], t[2]);
        }
        // (WG-F3) a custom column biome (a surface biome of the document) is painted with its configured colour, not the grey of an unknown id
        biome_col[i] = sc.band_colors[b as usize].unwrap_or_else(|| crate::map::biome_color(b));
    }
    // the blend preview's seam: the tint of a blended chunk and the columns along the border to the saved chunks
    let seam_origin = if o.seam { chunk.origin } else { crate::voxel::ORIGIN_PLAIN };
    let mut seam_line = [false; 256];
    if seam_origin != crate::voxel::ORIGIN_PLAIN {
        let real = |dx: i32, dz: i32| region.chunk(cx + dx, cz + dz).is_some_and(|c| c.origin == crate::voxel::ORIGIN_REAL);
        let me_real = seam_origin == crate::voxel::ORIGIN_REAL;
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            // the neighbour is a chunk of the other kind (saved / generated): the edge columns facing it are the line
            let Some(n) = region.chunk(cx + dx, cz + dz) else { continue };
            if n.origin == crate::voxel::ORIGIN_PLAIN || real(dx, dz) == me_real {
                continue;
            }
            for k in 0..16usize {
                let (lx, lz) = match (dx, dz) {
                    (-1, _) => (0, k),
                    (1, _) => (15, k),
                    (_, -1) => (k, 0),
                    _ => (k, 15),
                };
                seam_line[lx | lz << 4] = true;
            }
        }
    }
    let (bx0, bz0) = (cxr * 16, czr * 16);
    let slow = sc.has_xz_clip();
    // block at region-relative coordinates, with the chunk's own array as the fast path
    let get = |x: i32, y: i32, z: i32| -> u8 {
        if y < 0 || y > o.y_max.min(sc.hgt as i32 - 1) {
            return 0;
        }
        if !slow {
            let (lx, lz) = (x - bx0, z - bz0);
            if (0..16).contains(&lx) && (0..16).contains(&lz) {
                return chunk.id(lx as usize, y as usize, lz as usize);
            }
        }
        sc.id(x, y, z)
    };
    // the metadata at region-relative coordinates (a block of a neighbouring chunk too)
    let meta_world = |x: i32, y: i32, z: i32| -> u8 {
        match region.chunk(region.cx0 + x.div_euclid(16), region.cz0 + z.div_euclid(16)) {
            Some(c) if y >= 0 && (y as usize) < c.height() => c.meta_at(x.rem_euclid(16) as usize, y as usize, z.rem_euclid(16) as usize),
            _ => 0,
        }
    };
    let occ = |x: i32, y: i32, z: i32| -> bool {
        if y < 0 {
            return true;
        }
        tab.opaque[get(x, y, z) as usize]
    };
    let ao_levels = |x: i32, y: i32, z: i32, f: usize| -> [u8; 4] {
        let a = AXIS[f];
        let s = NORMAL[f][a];
        let (t1, t2) = match a {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let mut out = [3u8; 4];
        for (k, c) in CORNERS[f].iter().enumerate() {
            let mut n = [x, y, z];
            n[a] += s;
            let (o1, o2) = (c[t1] as i32 * 2 - 1, c[t2] as i32 * 2 - 1);
            let mut p1 = n;
            p1[t1] += o1;
            let mut p2 = n;
            p2[t2] += o2;
            let mut pc = n;
            pc[t1] += o1;
            pc[t2] += o2;
            let (s1, s2, sc_) = (occ(p1[0], p1[1], p1[2]) as u8, occ(p2[0], p2[1], p2[2]) as u8, occ(pc[0], pc[1], pc[2]) as u8);
            out[k] = if s1 == 1 && s2 == 1 { 0 } else { 3 - (s1 + s2 + sc_) };
        }
        out
    };

    for lz in 0..16i32 {
        for lx in 0..16i32 {
            let (x, z) = (bx0 + lx, bz0 + lz);
            if sc.clipped_col(x, z) {
                continue;
            }
            let col = (lx | lz << 4) as usize;
            for y in 0..=ytop {
                let id = chunk.ids[chunk.at(lx as usize, y as usize, lz as usize)];
                if id == 0 {
                    continue;
                }
                let meta = chunk.meta_at(lx as usize, y as usize, lz as usize);
                let t: &TDef = tab.get(id, meta);
                let d = &t.def;
                if d.shape == Shape::None {
                    continue;
                }
                let base = [lx * 16, y * 16, lz * 16];
                let nbs: [u8; 6] = [get(x, y - 1, z), get(x, y + 1, z), get(x, y, z - 1), get(x, y, z + 1), get(x - 1, y, z), get(x + 1, y, z)];
                // what the ore view picks out: the ores, and the focused block of the ore list (gravel, dirt ...)
                let focus = o.ore_focus.map(ore_key);
                let oreish = |b: u8| look::is_ore(b) || focus == Some(ore_key(b));
                let d_ore = mode == Mode::Ores && oreish(id) || d.ore;
                // a buried opaque cube has nothing to show (the ore view still needs its ore faces)
                if d.opaque && !d_ore && nbs.iter().all(|&n| tab.opaque[n as usize]) {
                    continue;
                }
                let tint_of = |face: usize| -> [u8; 3] {
                    if o.biome_overlay {
                        if let Some(c) = chunk.band_at(lx as usize, y as usize, lz as usize).and_then(|id| sc.band_colors[id as usize]) {
                            return c;
                        }
                        return biome_col[col];
                    }
                    // (WG-F4) a block in a custom biome's cell takes the cell's tint, as in the game
                    let cell = chunk.band_at(lx as usize, y as usize, lz as usize).and_then(|id| sc.band_tints[id as usize]);
                    let t = match d.tint {
                        Tint::None => [255, 255, 255],
                        _ if d.overlay && face == 0 => [255, 255, 255],
                        Tint::Grass => cell.map_or(grass[col], |c| c[0]),
                        Tint::Foliage => cell.map_or(foliage[col], |c| c[1]),
                        Tint::Water => cell.map_or(water[col], |c| c[2]),
                        Tint::Fixed(c) => [(c >> 16) as u8, (c >> 8) as u8, c as u8],
                    };
                    if seam_origin == crate::voxel::ORIGIN_BLENDED {
                        // the blend preview: blended chunks multiplied toward orange
                        return [t[0], (t[1] as u32 * 150 / 255) as u8, (t[2] as u32 * 60 / 255) as u8];
                    }
                    t
                };
                let mix = if o.biome_overlay { FLAG_BIOME_MIX } else { 0 };
                let nb_pos = |f: usize| (x + NORMAL[f][0], y + NORMAL[f][1], z + NORMAL[f][2]);
                match d.shape {
                    Shape::None => {}
                    Shape::Cube | Shape::Fluid => {
                        // the box of this block
                        let (bmin, mut bmax) = ([0u8; 3], [16u8; 3]);
                        if d.shape == Shape::Fluid {
                            bmax[1] = fluid_top(id, meta, get(x, y + 1, z));
                        }
                        // which pass and look
                        let ore_view = mode == Mode::Ores;
                        let is_ore = d_ore && ore_view;
                        let to_trans = d.trans || (ore_view && !d_ore);
                        for f in 0..6 {
                            let nid = nbs[f];
                            let (nx, ny, nz) = nb_pos(f);
                            let hides = tab.opaque[nid as usize];
                            let mut same = d.same_cull && look::family(nid) == look::family(id);
                            // (E5) a fluid side next to the same fluid with a lower surface shows the part above the lower one
                            let mut y_from = 0u8;
                            if same && d.shape == Shape::Fluid && f >= 2 {
                                let (nx, ny, nz) = nb_pos(f);
                                let nh = fluid_top(nid, meta_world(nx, ny, nz), get(nx, ny + 1, nz));
                                if nh < bmax[1] {
                                    same = false;
                                    y_from = nh;
                                }
                            }
                            let ok = match mode {
                                Mode::Surface => !hides && !same && sc.visible(nx, ny, nz),
                                Mode::Caves => {
                                    if d.opaque {
                                        !hides && sc.cave_cell(nx, ny, nz)
                                    } else {
                                        !hides && !same && sc.cave_cell(x, y, z) && sc.cave_cell(nx, ny, nz)
                                    }
                                }
                                Mode::Ores => {
                                    if d_ore {
                                        !oreish(nid)
                                    } else {
                                        !hides && !same && sc.visible(nx, ny, nz)
                                    }
                                }
                            };
                            if !ok {
                                continue;
                            }
                            // fluids: a lowered top shows its side only up to its height (the box does that); a side next to
                            // a lower neighbour of the same fluid is skipped above
                            let tile = face_tile(t, f);
                            let fs = FACE_SHADE[f];
                            let levels = if o.ao && d.shape == Shape::Cube && !d.glow && !to_trans && !is_ore {
                                ao_levels(x, y, z, f)
                            } else {
                                [3; 4]
                            };
                            let (alpha, dim) = if ore_view && !d_ore {
                                (66u8, 0.55f32)
                            } else if d.trans {
                                (if id == 79 { 190 } else { 160 }, 1.0)
                            } else {
                                (255, 1.0)
                            };
                            let mut shade = [0u8; 4];
                            for k in 0..4 {
                                shade[k] = (fs * AO_LEVEL[levels[k] as usize] * dim * 255.0).round().min(255.0) as u8;
                            }
                            let mut flags = mix;
                            let mut tint = tint_of(f);
                            if d.overlay && f >= 2 && !o.biome_overlay {
                                flags |= FLAG_OVERLAY;
                            }
                            if seam_line[col] && f == 1 && !is_ore {
                                // the line: the top faces along the border, mixed with magenta
                                flags |= FLAG_BIOME_MIX;
                                tint = SEAM_LINE;
                            }
                            if d.glow {
                                flags |= FLAG_GLOW;
                            }
                            if is_ore {
                                // the texture mixed toward the ore's own hue, unshaded and boosted: reads as a glowing nugget
                                let c = look::ore_color(id);
                                flags |= FLAG_BIOME_MIX;
                                tint = [(c >> 16) as u8, (c >> 8) as u8, c as u8];
                                // with a focus the others stay in their hue but quiet (shaded, no glow); the focused block
                                // keeps the full glow
                                if focus.is_none() || focus == Some(ore_key(id)) {
                                    flags |= FLAG_GLOW | FLAG_BOOST;
                                    shade = [255; 4];
                                } else {
                                    shade = [90; 4];
                                }
                            }
                            let out = if to_trans { &mut mesh.trans } else { &mut mesh.opaque };
                            let mut lo = bmin;
                            lo[1] = y_from;
                            push_quad(out, base, f, lo, bmax, tile, shade, tint, alpha, flags);
                            if is_ore {
                                // (the ore view fades an ore with its depth under the ground: the renderer reads this byte as `a_alpha.y`)
                                let depth = (sc.top(x, z) - y).clamp(0, 255) as u8;
                                for v in out.iter_mut().rev().take(6) {
                                    v.pad = depth;
                                }
                            }
                        }
                    }
                    Shape::Cross => {
                        let show = match mode {
                            Mode::Surface => sc.visible(x, y, z),
                            _ => false,
                        };
                        if show {
                            let mut flags = mix;
                            if d.glow {
                                flags |= FLAG_GLOW;
                            }
                            push_cross(&mut mesh.opaque, base, t.side, (FACE_SHADE[3] * 255.0) as u8, tint_of(1), 255, flags);
                        }
                    }
                    Shape::Boxes(n, list) => {
                        let show = match mode {
                            Mode::Surface => sc.visible(x, y, z),
                            Mode::Caves => sc.cave_cell(x, y, z),
                            Mode::Ores => false,
                        };
                        if !show {
                            continue;
                        }
                        let list = &list[..n as usize];
                        for (i, b) in list.iter().enumerate() {
                            for f in 0..6 {
                                let a = AXIS[f];
                                let pos = f % 2 == 1;
                                // on the cell's boundary and the neighbour hides it
                                let on_edge = if pos { b.max[a] == 16 } else { b.min[a] == 0 };
                                if on_edge && tab.opaque[nbs[f] as usize] {
                                    continue;
                                }
                                if n > 1 && covered_by_sibling(list, i, f) {
                                    continue;
                                }
                                let tile = face_tile(t, f);
                                let s = (FACE_SHADE[f] * 255.0) as u8;
                                let mut flags = mix;
                                if d.glow {
                                    flags |= FLAG_GLOW;
                                }
                                let mut tint = tint_of(f);
                                if seam_line[col] && f == 1 {
                                    flags |= FLAG_BIOME_MIX;
                                    tint = SEAM_LINE;
                                }
                                push_quad(&mut mesh.opaque, base, f, b.min, b.max, tile, [s; 4], tint, 255, flags);
                            }
                        }
                    }
                }
            }
        }
    }
    mesh.y_range = vertex_rows(&mesh.opaque, &mesh.trans);
    mesh
}

/// The surface of a fluid block in sixteenths: full under the same fluid or when falling, else by its level.
fn fluid_top(id: u8, meta: u8, above: u8) -> u8 {
    if look::family(above) == look::family(id) || meta & 8 != 0 {
        16
    } else {
        (14 - ((meta & 7) as i32 * 12 / 7)).clamp(2, 14) as u8
    }
}

/// The lowest and highest vertex row of two vertex lists in blocks (`(0, 0)` when both are empty).
pub fn vertex_rows(a: &[Vertex], b: &[Vertex]) -> (f32, f32) {
    let (mut lo, mut hi) = (u16::MAX, 0u16);
    for v in a.iter().chain(b) {
        lo = lo.min(v.pos[1]);
        hi = hi.max(v.pos[1]);
    }
    if lo > hi {
        (0.0, 0.0)
    } else {
        (lo as f32 / 16.0, hi as f32 / 16.0)
    }
}

// ------------------------------------------------------------------ the worker pool

pub enum MeshMsg {
    Chunk { epoch: u64, mesh: ChunkMesh },
    Done { epoch: u64, ms: u128, faces: usize },
}

struct MShared {
    latest: AtomicU64,
}

pub struct Mesher {
    shared: Arc<MShared>,
    tx: mpsc::Sender<MeshMsg>,
    rx: mpsc::Receiver<MeshMsg>,
    threads: usize,
    epoch: u64,
    table: Arc<Table>,
    colormaps: Arc<Colormaps>,
    band_colors: Arc<crate::voxel::BandColors>,
    band_tints: Arc<crate::voxel::BandTints>,
    pub busy: bool,
    pub last_ms: Option<u128>,
    pub last_faces: usize,
}

impl Mesher {
    pub fn new(threads: usize, table: Arc<Table>, colormaps: Arc<Colormaps>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            shared: Arc::new(MShared { latest: AtomicU64::new(0) }),
            tx,
            rx,
            threads: threads.max(1),
            epoch: 0,
            table,
            colormaps,
            band_colors: Arc::new([None; 256]),
            band_tints: Arc::new([None; 256]),
            busy: false,
            last_ms: None,
            last_faces: 0,
        }
    }

    /// The colours the biome overlay paints band cells with (set before the `request` whose `opts.bands` names them).
    pub fn set_band_colors(&mut self, c: Arc<crate::voxel::BandColors>) {
        self.band_colors = c;
    }

    /// The tints of the custom biomes' blocks (set before the `request` whose `opts.bands` names them).
    pub fn set_band_tints(&mut self, t: Arc<crate::voxel::BandTints>) {
        self.band_tints = t;
    }

    /// Meshes `region` with `opts`, cancelling the request before. Returns the epoch the messages will carry.
    pub fn request(&mut self, region: Region, opts: MeshOptions) -> u64 {
        self.epoch += 1;
        self.shared.latest.store(self.epoch, Ordering::SeqCst);
        self.busy = true;
        let (epoch, shared, tx, threads) = (self.epoch, self.shared.clone(), self.tx.clone(), self.threads);
        let (tab, cm, bc, bt) = (self.table.clone(), self.colormaps.clone(), self.band_colors.clone(), self.band_tints.clone());
        std::thread::Builder::new()
            .name("mesh-job".into())
            .spawn(move || {
                let t0 = Instant::now();
                if shared.latest.load(Ordering::Relaxed) != epoch {
                    return;
                }
                let n = region.n;
                let mut sc = Scene::new(region, tab, cm, opts);
                sc.band_colors = bc;
                sc.band_tints = bt;
                // nearest the middle first
                let mut order: Vec<(i32, i32)> = (0..n).flat_map(|z| (0..n).map(move |x| (x, z))).collect();
                let m = (n as f64 - 1.0) / 2.0;
                order.sort_by(|a, b| {
                    let d = |c: &(i32, i32)| (c.0 as f64 - m).powi(2) + (c.1 as f64 - m).powi(2);
                    d(a).total_cmp(&d(b))
                });
                let next = AtomicUsize::new(0);
                let faces = AtomicUsize::new(0);
                // (a panic that gets past the chunks still ends in `Done`: the UI waits on it, and a missing one leaves it busy for good)
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| std::thread::scope(|s| {
                    for _ in 0..threads.min(order.len()).max(1) {
                        s.spawn(|| loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            if i >= order.len() || shared.latest.load(Ordering::Relaxed) != epoch {
                                return;
                            }
                            let (cx, cz) = order[i];
                            // a panicking chunk is skipped (a hole in the mesh) and the job still ends with its `Done`
                            let Ok(mesh) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| mesh_chunk(&sc, cx, cz))) else { continue };
                            faces.fetch_add(mesh.faces(), Ordering::Relaxed);
                            let _ = tx.send(MeshMsg::Chunk { epoch, mesh });
                        });
                    }
                })));
                if shared.latest.load(Ordering::Relaxed) == epoch {
                    let _ = tx.send(MeshMsg::Done { epoch, ms: t0.elapsed().as_millis(), faces: faces.load(Ordering::Relaxed) });
                }
            })
            .expect("a mesh thread");
        self.epoch
    }

    pub fn poll(&mut self) -> Vec<MeshMsg> {
        let mut out = Vec::new();
        while let Ok(m) = self.rx.try_recv() {
            match &m {
                MeshMsg::Chunk { epoch, .. } if *epoch != self.epoch => continue,
                MeshMsg::Done { epoch, ms, faces } => {
                    if *epoch != self.epoch {
                        continue;
                    }
                    self.busy = false;
                    self.last_ms = Some(*ms);
                    self.last_faces = *faces;
                }
                _ => {}
            }
            out.push(m);
        }
        out
    }
}

impl Drop for Mesher {
    fn drop(&mut self) {
        self.shared.latest.store(u64::MAX, Ordering::SeqCst);
    }
}

/// Meshes a region synchronously (the tests).
#[cfg(test)]
pub fn mesh_all(region: &Region, tab: &Arc<Table>, cm: &Arc<Colormaps>, opts: MeshOptions) -> Vec<ChunkMesh> {
    let sc = Scene::new(region.clone(), tab.clone(), cm.clone(), opts);
    let n = region.n;
    (0..n).flat_map(|z| (0..n).map(move |x| (x, z))).map(|(x, z)| mesh_chunk(&sc, x, z)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel::{idx, ChunkBlocks, Kind, CHUNK_BLOCKS};

    fn tools() -> (Arc<Table>, Arc<Colormaps>) {
        let a = atlas3d::load(None);
        (Arc::new(Table::new(&a.names)), Arc::new(a.colormaps))
    }

    /// A one-chunk region with the blocks `f(x, y, z)` returns.
    fn region(f: impl Fn(usize, usize, usize) -> u8) -> Region {
        let mut c = ChunkBlocks { cx: 0, cz: 0, kind: Kind::Raw, ids: vec![0; CHUNK_BLOCKS], meta: Vec::new(), biomes: [1; 256], origin: 0, cells: None, y0: 0 };
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..crate::voxel::HEIGHT {
                    c.ids[idx(x, y, z)] = f(x, y, z);
                }
            }
        }
        let mut r = Region::new(0, 0, 1);
        r.set(Arc::new(c));
        r
    }

    fn faces(r: &Region, opts: MeshOptions) -> (usize, usize) {
        let (t, c) = tools();
        let m = mesh_all(r, &t, &c, opts);
        (m.iter().map(|m| m.opaque.len() / 6).sum(), m.iter().map(|m| m.trans.len() / 6).sum())
    }

    const NO_AO: MeshOptions = MeshOptions { mode: Mode::Surface, y_max: 127, x_cut: None, z_cut: None, biome_overlay: false, ao: false, ore_focus: None, seam: false, bands: 0, volume: false };

    #[test]
    fn the_seam_tints_blended_chunks_and_draws_a_line_along_the_edge_of_the_saved_ones() {
        let ground = |cx: i32, origin: u8| {
            let mut c = ChunkBlocks { cx, cz: 0, kind: Kind::Full, ids: vec![0; CHUNK_BLOCKS], meta: Vec::new(), biomes: [1; 256], origin, cells: None, y0: 0 };
            for x in 0..16 {
                for z in 0..16 {
                    c.ids[idx(x, 50, z)] = 1;
                }
            }
            Arc::new(c)
        };
        let mut r = Region::new(0, 0, 2);
        r.set(ground(0, crate::voxel::ORIGIN_REAL));
        r.set(ground(1, crate::voxel::ORIGIN_BLENDED));
        let (t, c) = tools();
        let tints = |opts: MeshOptions, chunk: usize| -> Vec<[u8; 3]> { mesh_all(&r, &t, &c, opts)[chunk].opaque.iter().map(|v| v.tint).collect() };
        let line = |v: &[[u8; 3]]| v.iter().filter(|t| **t == SEAM_LINE).count();
        let orange = |v: &[[u8; 3]]| v.iter().filter(|t| **t == [255, 150, 60]).count();
        let on = MeshOptions { seam: true, ..NO_AO };
        // 16 columns along the border, one top quad (6 vertices) each, on both sides
        assert_eq!((line(&tints(on, 0)), line(&tints(on, 1))), (96, 96));
        assert_eq!(orange(&tints(on, 0)), 0, "the saved chunk keeps its colours");
        assert!(orange(&tints(on, 1)) > 0, "the blended chunk is tinted");
        // switched off: the plain picture
        for chunk in 0..2 {
            let v = tints(NO_AO, chunk);
            assert_eq!((line(&v), orange(&v)), (0, 0));
        }
    }

    /// WG-E3: the biome overlay paints a face with the band biome's colour when the block's own cell is in a band, else the column's.
    #[test]
    fn the_biome_overlay_uses_the_band_at_the_blocks_own_height() {
        use mc_core::band_cells::BiomeCells;
        // a column of stone from y 40 to 59 at (3, 3); the cells of y 48..56 (two cell rows) are band 40
        let mut cells = BiomeCells::new();
        for y in [48, 52] {
            cells.set(3, y, 3, 40);
        }
        let mut c = ChunkBlocks { cx: 0, cz: 0, kind: Kind::Full, ids: vec![0; CHUNK_BLOCKS], meta: Vec::new(), biomes: [1; 256], origin: 0, cells: Some(Arc::new(cells)), y0: 0 };
        for y in 40..60 {
            c.ids[idx(3, y, 3)] = 1;
        }
        let mut r = Region::new(0, 0, 1);
        r.set(Arc::new(c));
        let (t, cm) = tools();
        let mut sc = Scene::new(r, t, cm, MeshOptions { biome_overlay: true, ..NO_AO });
        let mut pal: crate::voxel::BandColors = [None; 256];
        pal[40] = Some([200, 10, 20]);
        sc.band_colors = Arc::new(pal);
        let tints: std::collections::BTreeSet<[u8; 3]> = mesh_chunk(&sc, 0, 0).opaque.iter().map(|v| v.tint).collect();
        let plains = crate::map::biome_color(1);
        assert!(tints.contains(&[200, 10, 20]), "{tints:?}");
        assert!(tints.contains(&plains), "the stone outside the band keeps the column biome's colour");
        // without a colour for the id the column colour is used
        sc.band_colors = Arc::new([None; 256]);
        let tints: std::collections::BTreeSet<[u8; 3]> = mesh_chunk(&sc, 0, 0).opaque.iter().map(|v| v.tint).collect();
        assert_eq!(tints, [plains].into_iter().collect());
    }

    /// WG-F3: a column whose biome is a custom surface biome is painted with the colour of its definition (it was the grey of an unknown id).
    #[test]
    fn the_biome_overlay_paints_a_custom_column_biome_with_its_colour() {
        let mut c = ChunkBlocks { cx: 0, cz: 0, kind: Kind::Full, ids: vec![0; CHUNK_BLOCKS], meta: Vec::new(), biomes: [40; 256], origin: 0, cells: None, y0: 0 };
        for y in 40..60 {
            c.ids[idx(3, y, 3)] = 1;
        }
        let mut r = Region::new(0, 0, 1);
        r.set(Arc::new(c));
        let (t, cm) = tools();
        let mut sc = Scene::new(r, t, cm, MeshOptions { biome_overlay: true, ..NO_AO });
        let tints = |sc: &Scene| -> std::collections::BTreeSet<[u8; 3]> { mesh_chunk(sc, 0, 0).opaque.iter().map(|v| v.tint).collect() };
        assert_eq!(tints(&sc), [crate::map::biome_color(40)].into_iter().collect(), "no definition: the unknown-id grey");
        let mut pal: crate::voxel::BandColors = [None; 256];
        pal[40] = Some([90, 170, 60]);
        sc.band_colors = Arc::new(pal);
        assert_eq!(tints(&sc), [[90, 170, 60]].into_iter().collect());
    }

    /// WG-F4: grass, leaves and water of a custom biome (as the column biome, or as a band cell) are tinted with the colours of its definition; any other
    /// column keeps the colormap tint.
    #[test]
    fn a_custom_biome_tints_grass_leaves_and_water_with_its_definition() {
        let build = |biome: u8, cell: Option<u8>| {
            let mut cells = None;
            if let Some(id) = cell {
                let mut bc = mc_core::band_cells::BiomeCells::new();
                for y in (40..60).step_by(4) {
                    for x in (0..16).step_by(4) {
                        for z in (0..16).step_by(4) {
                            bc.set(x, y, z, id);
                        }
                    }
                }
                cells = Some(Arc::new(bc));
            }
            let mut c = ChunkBlocks { cx: 0, cz: 0, kind: Kind::Full, ids: vec![0; CHUNK_BLOCKS], meta: Vec::new(), biomes: [biome; 256], origin: 0, cells, y0: 0 };
            c.ids[idx(3, 50, 3)] = 2;
            c.ids[idx(8, 50, 8)] = 18;
            c.ids[idx(12, 50, 12)] = 9;
            let mut r = Region::new(0, 0, 1);
            r.set(Arc::new(c));
            r
        };
        let (t, cm) = tools();
        let tints = |sc: &Scene| -> std::collections::BTreeSet<[u8; 3]> {
            let m = mesh_chunk(sc, 0, 0);
            m.opaque.iter().chain(m.trans.iter()).map(|v| v.tint).collect()
        };
        let mut pal: crate::voxel::BandTints = [None; 256];
        pal[40] = Some([[0x11, 0x22, 0x33], [0x44, 0x55, 0x66], [0x77, 0x88, 0x99]]);
        let pal = Arc::new(pal);
        let plain = |region| tints(&Scene::new(region, t.clone(), cm.clone(), NO_AO));
        let want = [[0x11, 0x22, 0x33], [0x44, 0x55, 0x66], [0x77, 0x88, 0x99]];
        // a custom column biome without a definition: plains (the colormap), as before
        let before = plain(build(40, None));
        assert!(want.iter().all(|w| !before.contains(w)), "{before:?}");
        let mut sc = Scene::new(build(40, None), t.clone(), cm.clone(), NO_AO);
        sc.band_tints = pal.clone();
        let got = tints(&sc);
        assert!(want.iter().all(|w| got.contains(w)), "grass, leaves and water take the definition's colours: {got:?}");
        // the same blocks in a vanilla column keep the colormap tint
        let mut sc = Scene::new(build(1, None), t.clone(), cm.clone(), NO_AO);
        sc.band_tints = pal.clone();
        assert_eq!(tints(&sc), plain(build(1, None)));
        // a band cell of the biome over a vanilla column: the blocks inside the cell take its tint
        let mut sc = Scene::new(build(1, Some(40)), t.clone(), cm.clone(), NO_AO);
        sc.band_tints = pal;
        let got = tints(&sc);
        assert!(want.iter().all(|w| got.contains(w)), "{got:?}");
    }

    #[test]
    fn the_xray_volume_classes_what_lies_under_the_surface_and_nothing_else() {
        // stone up to y 40 with a cave pocket, lava, a diamond and a coal ore in column (3, 3); water above the ground is open world
        let r = region(|x, y, z| match (x, y, z) {
            (3, 20, 3) => 0,
            (3, 22, 3) => 11,
            (3, 24, 3) => 56,
            (3, 26, 3) => 16,
            (5, 44, 5) => 9,
            (_, y, _) if y <= 40 => 1,
            _ => 0,
        });
        let (t, cm) = tools();
        let sc = Scene::new(r, t.clone(), cm.clone(), MeshOptions { volume: true, ..NO_AO });
        let m = mesh_chunk(&sc, 0, 0);
        let bricks = m.volume.expect("the volume was asked for");
        // only the brick row with the pocket (y 16..31) holds a class; the rock rows and the open sky rows are not stored
        assert_eq!(bricks.iter().map(|b| b.0).collect::<Vec<_>>(), vec![1]);
        let b = &bricks[0].1;
        assert_eq!(b.len(), 4096);
        let at = |x: usize, y: usize, z: usize| b[x + z * 16 + (y - 16) * 256];
        assert_eq!((at(3, 20, 3), at(3, 22, 3), at(3, 24, 3), at(3, 26, 3)), (1, 3, 8, 4));
        assert_eq!(at(4, 20, 4), 0, "plain rock is class 0");
        // the same chunk without the option makes no volume
        let plain = mesh_chunk(&Scene::new(region(|_, y, _| (y <= 40) as u8), t, cm, NO_AO), 0, 0);
        assert!(plain.volume.is_none());
        // the class table: the open world is class 0 whatever the block
        assert_eq!(volume_class(0, false), 0);
        assert_eq!(volume_class(56, false), 0);
        assert_eq!((volume_class(0, true), volume_class(8, true), volume_class(10, true), volume_class(129, true), volume_class(1, true)), (1, 2, 3, 10, 0));
    }

    #[test]
    fn a_lone_cube_has_six_faces_and_two_touching_cubes_ten() {
        let one = region(|x, y, z| (x == 5 && y == 50 && z == 5) as u8);
        assert_eq!(faces(&one, NO_AO), (6, 0));
        let two = region(|x, y, z| ((x == 5 || x == 6) && y == 50 && z == 5) as u8);
        assert_eq!(faces(&two, NO_AO), (10, 0), "the shared faces are culled");
    }

    #[test]
    fn a_stone_slab_of_ground_shows_its_top_and_the_cut_edges() {
        // 16 x 16 x 11 of stone: top 256, four edge walls 16 x 11 each (outside the region is open), no bottom
        let ground = region(|_, y, _| (y <= 10) as u8);
        assert_eq!(faces(&ground, NO_AO), (256 + 4 * 16 * 11, 0));
        // cutting everything above y 5: top at 5
        let cut = MeshOptions { y_max: 5, ..NO_AO };
        assert_eq!(faces(&ground, cut), (256 + 4 * 16 * 6, 0));
    }

    #[test]
    fn a_sealed_cave_costs_no_faces_until_the_x_ray() {
        // solid stone up to y 72 with a hollow 2 x 2 x 2 inside
        let r = region(|x, y, z| {
            let hollow = (7..9).contains(&x) && (45..47).contains(&y) && (7..9).contains(&z);
            (y <= 72 && !hollow) as u8
        });
        assert_eq!(faces(&r, NO_AO).0, 256 + 4 * 16 * 73, "the hollow's 24 faces are sealed and never made");
        let caves = MeshOptions { mode: Mode::Caves, ..NO_AO };
        assert_eq!(faces(&r, caves).0, 24, "the x-ray shows the hollow's walls and nothing else");
    }

    #[test]
    fn ores_are_bright_and_solid_and_the_rest_is_see_through() {
        // an iron ore block buried in a stone cube
        let r = region(|x, y, z| {
            let inside = (2..14).contains(&x) && (40..52).contains(&y) && (2..14).contains(&z);
            if x == 8 && y == 45 && z == 8 {
                15
            } else {
                inside as u8
            }
        });
        let (o, t) = faces(&r, MeshOptions { mode: Mode::Ores, ..NO_AO });
        assert_eq!(o, 6, "the buried ore shows all six faces in the opaque pass");
        assert_eq!(t, 6 * 12 * 12, "the stone's visible shell is dimmed into the see-through pass");
        let (o, t) = faces(&r, NO_AO);
        assert_eq!((o, t), (6 * 12 * 12, 0), "in the surface view the ore is hidden");
    }

    #[test]
    fn the_focused_block_is_picked_out_even_when_it_is_not_an_ore() {
        // a gravel vein and an iron ore block in stone
        let r = region(|x, y, z| {
            let inside = (2..14).contains(&x) && (40..52).contains(&y) && (2..14).contains(&z);
            if x == 8 && y == 45 && z == 8 {
                15
            } else if x == 4 && y == 45 && z == 4 {
                13
            } else {
                inside as u8
            }
        });
        let ores = MeshOptions { mode: Mode::Ores, ..NO_AO };
        let (o, _) = faces(&r, ores);
        assert_eq!(o, 6, "without a focus only the iron ore is picked out");
        let (o, _) = faces(&r, MeshOptions { ore_focus: Some(13), ..ores });
        assert_eq!(o, 12, "the focused gravel is solid too");
        // the shade of the unfocused ore drops, the focused one keeps the boost
        let (t, c) = tools();
        let verts = |focus: Option<u8>| -> Vec<Vertex> {
            mesh_all(&r, &t, &c, MeshOptions { ore_focus: focus, ..ores }).into_iter().flat_map(|m| m.opaque).collect()
        };
        let boosted = |v: &[Vertex]| v.iter().filter(|x| x.flags & FLAG_BOOST != 0).count();
        assert_eq!(boosted(&verts(None)), 36, "every ore alike: only the iron faces, boosted");
        assert_eq!(boosted(&verts(Some(15))), 36);
        assert_eq!(boosted(&verts(Some(13))), 36, "iron is quiet now, the gravel carries the boost");
        assert_eq!(verts(Some(13)).len(), 72);
    }

    #[test]
    fn plants_are_two_quads_and_water_is_translucent() {
        let r = region(|x, y, z| match (x, y, z) {
            (3, 20, 3) => 31,
            (8, 20, 8) => 9,
            _ => (y < 20) as u8,
        });
        let (t, c) = tools();
        let m = mesh_all(&r, &t, &c, NO_AO);
        let (o, tr) = (m[0].opaque.len() / 6, m[0].trans.len() / 6);
        assert_eq!(tr, 5, "the water cube: top and four sides (its bottom rests on the ground)");
        // ground top 256, four walls 16 x 20, and the plant's two crossed quads
        assert_eq!(o, 256 + 4 * 16 * 20 + 2);
    }

    #[test]
    fn flowing_water_shows_the_step_between_two_levels_and_the_row_range_is_real() {
        // E5: water of level 0 (surface 14/16) next to water of level 4 (8/16) on stone: the higher one shows its side above the lower
        let mut c = ChunkBlocks { cx: 0, cz: 0, kind: Kind::Raw, ids: vec![0; CHUNK_BLOCKS], meta: vec![0; CHUNK_BLOCKS / 2], biomes: [1; 256], origin: 0, cells: None, y0: 0 };
        for x in 0..16 {
            for z in 0..16 {
                c.ids[idx(x, 19, z)] = 1;
            }
        }
        c.ids[idx(8, 20, 8)] = 9;
        c.ids[idx(9, 20, 8)] = 9;
        let i = idx(9, 20, 8);
        c.meta[i >> 1] |= 4 << ((i & 1) * 4);
        let mut r = Region::new(0, 0, 1);
        r.set(Arc::new(c));
        let (t, cm) = tools();
        let m = mesh_all(&r, &t, &cm, NO_AO);
        // the shared side of the higher block (x = 9 blocks = 144 sixteenths), from the lower surface to its own
        let step: Vec<&Vertex> = m[0].trans.iter().filter(|v| v.pos[0] == 144 && v.pos[2] >= 128 && v.pos[2] <= 144 && v.pos[1] > 320).collect();
        assert!(!step.is_empty(), "the slit between the two levels is closed");
        let (lo, hi) = (step.iter().map(|v| v.pos[1]).min().unwrap(), step.iter().map(|v| v.pos[1]).max().unwrap());
        assert_eq!((lo, hi), (20 * 16 + 8, 20 * 16 + 14), "from the lower surface up to the higher one");
        // E1: the mesh reports its real rows (the stone floor at row 19 up to the water surface)
        assert_eq!(m[0].y_range, (19.0 * 1.0, 20.0 + 14.0 / 16.0));
        assert_eq!(vertex_rows(&[], &[]), (0.0, 0.0));
    }

    #[test]
    fn a_vertical_cut_removes_half_the_world_and_opens_the_cut_face() {
        let ground = region(|_, y, _| (y <= 10) as u8);
        let half = MeshOptions { x_cut: Some((7, true)), ..NO_AO };
        // columns x 0..=7 remain: top 8 x 16, walls: -z/+z 8 x 11 each, -x 16 x 11, +x (the cut) 16 x 11
        assert_eq!(faces(&ground, half), (8 * 16 + 2 * 8 * 11 + 2 * 16 * 11, 0));
    }

    #[test]
    fn ambient_occlusion_darkens_a_concave_corner() {
        // a step: the floor next to a wall is darker at the wall than in the open
        let r = region(|x, y, _| (y < 10 || (x == 8 && y < 13)) as u8);
        let (t, c) = tools();
        let m = mesh_all(&r, &t, &c, MeshOptions::default());
        let top: Vec<&Vertex> = m[0].opaque.iter().filter(|v| v.pos[1] == 10 * 16 && v.pos[0] == 8 * 16).collect();
        let open: Vec<&Vertex> = m[0].opaque.iter().filter(|v| v.pos[1] == 10 * 16 && v.pos[0] == 3 * 16).collect();
        assert!(!top.is_empty() && !open.is_empty());
        assert!(top.iter().map(|v| v.shade as u32).min() < open.iter().map(|v| v.shade as u32).min());
    }

    #[test]
    fn vertices_are_16_bytes() {
        assert_eq!(std::mem::size_of::<Vertex>(), 16);
    }

    #[test]
    fn a_missing_chunk_and_an_empty_region_mesh_to_nothing() {
        let (t, c) = tools();
        let r = Region::new(0, 0, 3);
        assert!(mesh_all(&r, &t, &c, MeshOptions::default()).iter().all(|m| m.faces() == 0));
    }

    #[test]
    fn stairs_keep_their_two_boxes_without_the_coplanar_inner_faces() {
        let list = [Aabb { min: [0, 0, 0], max: [16, 8, 16] }, Aabb { min: [8, 8, 0], max: [16, 16, 16] }];
        assert!(covered_by_sibling(&list, 1, 0), "the step's bottom lies on the base");
        assert!(!covered_by_sibling(&list, 0, 1), "the base's top is only partly covered");
    }
}
