//! A simplified world renderer for the preview (not a port of `WorldRenderer`/`BlockRenderer` yet, and not verified
//! against the original): full and partial cubes, crossed plants, flat rails and lily pads, liquids; flat lighting
//! from the stored light values with vanilla's face shading; biome grass, foliage and water colours from the
//! colormaps; a block-texture atlas stitched from `textures/blocks/*.png` (first animation frame).
//! Meshes are built on the loading thread and compiled into one display list per 16x16x16 section and pass.

use mc_core::biome::Biome;
use mc_core::block;
use mc_core::chunk::Chunk;
use render_gl::{gl, Image, Texture};
use std::collections::HashMap;

/// Slots per atlas row; slots are 16x16 pixels.
const ATLAS_SLOTS: u32 = 32;

/// The atlas layout built while meshing (name -> slot); the images are loaded on the GL thread.
#[derive(Default)]
pub struct AtlasLayout {
    pub names: Vec<String>,
    index: HashMap<String, u32>,
}

impl AtlasLayout {
    fn slot(&mut self, name: &str) -> u32 {
        if let Some(&i) = self.index.get(name) {
            return i;
        }
        let i = self.names.len() as u32;
        self.names.push(name.to_string());
        self.index.insert(name.to_string(), i);
        i
    }

    /// (u0, v0, u1, v1) of a slot.
    fn uv(slot: u32) -> (f32, f32, f32, f32) {
        let s = 1.0 / ATLAS_SLOTS as f32;
        let (x, y) = ((slot % ATLAS_SLOTS) as f32, (slot / ATLAS_SLOTS) as f32);
        // half-texel inset against bleeding with nearest filtering
        let e = s / 64.0;
        (x * s + e, y * s + e, (x + 1.0) * s - e, (y + 1.0) * s - e)
    }
}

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

    /// `ColorizerGrass/Foliage.getColor(temperature, rainfall)`.
    fn lookup(map: &[u32], temperature: f32, rainfall: f32) -> u32 {
        let t = temperature.clamp(0.0, 1.0) as f64;
        let r = rainfall.clamp(0.0, 1.0) as f64 * t;
        let i = ((1.0 - t) * 255.0) as usize;
        let j = ((1.0 - r) * 255.0) as usize;
        map[j << 8 | i]
    }
}

#[derive(Clone, Copy)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub color: [u8; 4],
}

pub struct SectionMesh {
    pub cx: i32,
    pub sy: i32,
    pub cz: i32,
    /// Opaque and cut-out geometry (alpha test), then translucent geometry (blended).
    pub passes: [Vec<Vertex>; 2],
}

/// The mesher's view of the loaded chunks.
struct View<'a> {
    chunks: &'a HashMap<(i32, i32), Chunk>,
    colors: &'a Colormaps,
    fancy: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Tint {
    None,
    Grass,
    Foliage,
    Water,
    Fixed(u32),
}

impl View<'_> {
    fn chunk(&self, x: i32, z: i32) -> Option<&Chunk> {
        self.chunks.get(&(x >> 4, z >> 4))
    }

    /// The block id; outside the loaded area: None.
    fn block(&self, x: i32, y: i32, z: i32) -> Option<i32> {
        if !(0..256).contains(&y) {
            return Some(0);
        }
        self.chunk(x, z).map(|c| c.get_block(x & 15, y, z & 15))
    }

    /// `max(skyLight, blockLight)` at a position (daytime: no sky darkening).
    fn light(&self, x: i32, y: i32, z: i32) -> i32 {
        if y >= 256 {
            return 15;
        }
        if y < 0 {
            return 0;
        }
        let Some(c) = self.chunk(x, z) else { return 15 };
        match &c.sections[(y >> 4) as usize] {
            None => 15,
            Some(s) => {
                let sky = if s.sky_light.is_some() { s.get_sky_light(x & 15, y & 15, z & 15) } else { 15 };
                sky.max(s.get_block_light(x & 15, y & 15, z & 15))
            }
        }
    }

    fn biome(&self, x: i32, z: i32) -> &'static Biome {
        let id = self.chunk(x, z).map_or(1, |c| c.biomes.get(((z & 15) << 4 | (x & 15)) as usize).copied().unwrap_or(1));
        Biome::by_id(id as i32).unwrap_or(Biome::get(1))
    }

    /// A biome colour averaged over the 3x3 columns around (x, z), as `GrassBlock`/`LeavesBlock.colorMultiplier`.
    fn tint(&self, tint: Tint, x: i32, z: i32) -> u32 {
        let one = |b: &Biome| -> u32 {
            match tint {
                Tint::Grass | Tint::Foliage => {
                    let map = if tint == Tint::Grass { &self.colors.grass } else { &self.colors.foliage };
                    let c = Colormaps::lookup(map, b.temperature, b.downfall) & 0xFFFFFF;
                    if b.id == 6 {
                        ((c & 0xFEFEFE) + 0x4E0E4E) / 2 // swampland
                    } else {
                        c
                    }
                }
                Tint::Water => {
                    if b.id == 6 {
                        0xE0FFAE
                    } else {
                        0xFFFFFF
                    }
                }
                Tint::Fixed(c) => c,
                Tint::None => 0xFFFFFF,
            }
        };
        if matches!(tint, Tint::None | Tint::Fixed(_) | Tint::Water) {
            return one(self.biome(x, z));
        }
        let (mut r, mut g, mut bl) = (0, 0, 0);
        for dz in -1..=1 {
            for dx in -1..=1 {
                let c = one(self.biome(x + dx, z + dz));
                r += c >> 16 & 255;
                g += c >> 8 & 255;
                bl += c & 255;
            }
        }
        ((r / 9) & 255) << 16 | ((g / 9) & 255) << 8 | ((bl / 9) & 255)
    }

    /// Whether a neighbour hides the face of `id` next to it.
    fn hides(&self, id: i32, nb: Option<i32>) -> bool {
        let Some(nb) = nb else { return true };
        if nb == 0 {
            return false;
        }
        if nb == 18 {
            return !self.fancy;
        }
        if block::is_solid_render(nb) {
            return true;
        }
        // glass, ice and liquids hide their own kind
        let same = |a: i32, b: i32| a == b || (matches!(a, 8 | 9) && matches!(b, 8 | 9)) || (matches!(a, 10 | 11) && matches!(b, 10 | 11));
        matches!(id, 20 | 79 | 8 | 9 | 10 | 11) && same(id, nb)
    }
}

/// Face directions: down, up, north (-z), south (+z), west (-x), east (+x) - vanilla's side order.
const DIRS: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
/// Face shading (`BlockRenderer`): bottom 0.5, top 1.0, z faces 0.8, x faces 0.6.
const SHADE: [f32; 6] = [0.5, 1.0, 0.8, 0.8, 0.6, 0.6];

/// `lightBrightnessTable` (overworld, no ambient light) mapped to the day-time lightmap.
fn brightness(level: i32) -> f32 {
    let f = 1.0 - level as f32 / 15.0;
    let b = (1.0 - f) / (f * 3.0 + 1.0);
    b * 0.95 + 0.05
}

enum Model {
    Cube { tex: [&'static str; 6], tint: [Tint; 6], shape: [f32; 6] },
    Cross { tex: &'static str, tint: Tint },
    Flat { tex: &'static str, tint: Tint },
    Liquid { tex: &'static str, tint: Tint },
}

const WOOD: [&str; 4] = ["oak", "spruce", "birch", "jungle"];
const WOOL: [&str; 16] = [
    "white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "silver", "cyan", "purple", "blue",
    "brown", "green", "red", "black",
];

fn leak(s: String) -> &'static str {
    // a small, bounded set of names (memoised so repeated blocks do not allocate)
    use std::sync::{Mutex, OnceLock};
    static NAMES: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let mut m = NAMES.get_or_init(Default::default).lock().unwrap();
    if let Some(v) = m.get(&s) {
        return v;
    }
    let v: &'static str = Box::leak(s.clone().into_boxed_str());
    m.insert(s, v);
    v
}

fn cube(all: &'static str) -> Model {
    Model::Cube { tex: [all; 6], tint: [Tint::None; 6], shape: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0] }
}

/// top, bottom, side.
fn pillar(top: &'static str, bottom: &'static str, side: &'static str) -> Model {
    Model::Cube { tex: [bottom, top, side, side, side, side], tint: [Tint::None; 6], shape: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0] }
}

/// The model of a block (a simplified `BlockRenderer.render` dispatch); None: not drawn by the preview.
fn model(id: i32, meta: i32, fancy: bool) -> Option<Model> {
    let m = match id {
        0 => return None,
        1 => cube("stone"),
        2 => Model::Cube {
            tex: ["dirt", "grass_top", "grass_side", "grass_side", "grass_side", "grass_side"],
            tint: [Tint::None, Tint::Grass, Tint::None, Tint::None, Tint::None, Tint::None],
            shape: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        },
        3 => cube("dirt"),
        4 => cube("cobblestone"),
        5 => cube(leak(format!("planks_{}", WOOD[(meta & 3) as usize]))),
        6 => Model::Cross { tex: leak(format!("sapling_{}", WOOD[(meta & 3) as usize])), tint: Tint::None },
        7 => cube("bedrock"),
        8 | 9 => Model::Liquid { tex: "water_still", tint: Tint::Water },
        10 | 11 => Model::Liquid { tex: "lava_still", tint: Tint::None },
        12 => cube("sand"),
        13 => cube("gravel"),
        14 => cube("gold_ore"),
        15 => cube("iron_ore"),
        16 => cube("coal_ore"),
        17 => {
            let w = WOOD[(meta & 3) as usize];
            let (side, top) = (leak(format!("log_{w}")), leak(format!("log_{w}_top")));
            match meta & 12 {
                4 => Model::Cube { tex: [side, side, side, side, top, top], tint: [Tint::None; 6], shape: full() },
                8 => Model::Cube { tex: [side, side, top, top, side, side], tint: [Tint::None; 6], shape: full() },
                12 => cube(side),
                _ => pillar(top, top, side),
            }
        }
        18 => {
            let w = WOOD[(meta & 3) as usize];
            let tex = leak(if fancy { format!("leaves_{w}") } else { format!("leaves_{w}_opaque") });
            let tint = match meta & 3 {
                1 => Tint::Fixed(0x619961),
                2 => Tint::Fixed(0x80A755),
                _ => Tint::Foliage,
            };
            Model::Cube { tex: [tex; 6], tint: [tint; 6], shape: full() }
        }
        19 => cube("sponge"),
        20 => cube("glass"),
        21 => cube("lapis_ore"),
        22 => cube("lapis_block"),
        24 => {
            let side = ["sandstone_normal", "sandstone_carved", "sandstone_smooth"][(meta as usize).min(2)];
            pillar("sandstone_top", "sandstone_bottom", side)
        }
        30 => Model::Cross { tex: "web", tint: Tint::None },
        31 => match meta {
            0 => Model::Cross { tex: "deadbush", tint: Tint::None },
            2 => Model::Cross { tex: "fern", tint: Tint::Grass },
            _ => Model::Cross { tex: "tallgrass", tint: Tint::Grass },
        },
        32 => Model::Cross { tex: "deadbush", tint: Tint::None },
        35 => cube(leak(format!("wool_colored_{}", WOOL[(meta & 15) as usize]))),
        37 => Model::Cross { tex: "flower_dandelion", tint: Tint::None },
        38 => Model::Cross { tex: "flower_rose", tint: Tint::None },
        39 => Model::Cross { tex: "mushroom_brown", tint: Tint::None },
        40 => Model::Cross { tex: "mushroom_red", tint: Tint::None },
        41 => cube("gold_block"),
        42 => cube("iron_block"),
        43 => pillar("stone_slab_top", "stone_slab_top", "stone_slab_side"),
        44 => Model::Cube {
            tex: ["stone_slab_top", "stone_slab_top", "stone_slab_side", "stone_slab_side", "stone_slab_side", "stone_slab_side"],
            tint: [Tint::None; 6],
            shape: if meta & 8 != 0 { [0.0, 0.5, 0.0, 1.0, 1.0, 1.0] } else { [0.0, 0.0, 0.0, 1.0, 0.5, 1.0] },
        },
        45 => cube("brick"),
        46 => pillar("tnt_top", "tnt_bottom", "tnt_side"),
        47 => pillar("planks_oak", "planks_oak", "bookshelf"),
        48 => cube("cobblestone_mossy"),
        49 => cube("obsidian"),
        50 => Model::Cross { tex: "torch_on", tint: Tint::None },
        52 => cube("mob_spawner"),
        54 => Model::Cube { tex: ["planks_oak"; 6], tint: [Tint::None; 6], shape: [0.0625, 0.0, 0.0625, 0.9375, 0.875, 0.9375] },
        56 => cube("diamond_ore"),
        57 => cube("diamond_block"),
        58 => pillar("crafting_table_top", "planks_oak", "crafting_table_side"),
        59 => Model::Cross { tex: leak(format!("wheat_stage_{}", meta.clamp(0, 7))), tint: Tint::None },
        60 => Model::Cube {
            tex: ["dirt", "farmland_dry", "dirt", "dirt", "dirt", "dirt"],
            tint: [Tint::None; 6],
            shape: [0.0, 0.0, 0.0, 1.0, 0.9375, 1.0],
        },
        61 | 62 => pillar("furnace_top", "furnace_top", "furnace_side"),
        66 => Model::Flat { tex: if meta >= 6 { "rail_normal_turned" } else { "rail_normal" }, tint: Tint::None },
        73 | 74 => cube("redstone_ore"),
        78 => Model::Cube {
            tex: ["snow"; 6],
            tint: [Tint::None; 6],
            shape: [0.0, 0.0, 0.0, 1.0, ((meta & 7) + 1) as f32 / 8.0, 1.0],
        },
        79 => cube("ice"),
        80 => cube("snow"),
        81 => Model::Cube {
            tex: ["cactus_bottom", "cactus_top", "cactus_side", "cactus_side", "cactus_side", "cactus_side"],
            tint: [Tint::None; 6],
            shape: [0.0625, 0.0, 0.0625, 0.9375, 1.0, 0.9375],
        },
        82 => cube("clay"),
        83 => Model::Cross { tex: "reeds", tint: Tint::None },
        86 => pillar("pumpkin_top", "pumpkin_top", "pumpkin_side"),
        87 => cube("netherrack"),
        88 => cube("soul_sand"),
        89 => cube("glowstone"),
        97 => cube(["stone", "cobblestone", "stonebrick"][(meta as usize).min(2)]),
        98 => cube(["stonebrick", "stonebrick_mossy", "stonebrick_cracked", "stonebrick_carved"][(meta & 3) as usize]),
        99 => cube("mushroom_block_skin_brown"),
        100 => cube("mushroom_block_skin_red"),
        103 => pillar("melon_top", "melon_top", "melon_side"),
        110 => Model::Cube {
            tex: ["dirt", "mycelium_top", "mycelium_side", "mycelium_side", "mycelium_side", "mycelium_side"],
            tint: [Tint::None; 6],
            shape: full(),
        },
        111 => Model::Flat { tex: "waterlily", tint: Tint::Fixed(0x208030) },
        112 => cube("nether_brick"),
        121 => cube("end_stone"),
        129 => cube("emerald_ore"),
        133 => cube("emerald_block"),
        152 => cube("redstone_block"),
        155 => pillar("quartz_block_top", "quartz_block_bottom", "quartz_block_side"),
        159 => cube(leak(format!("hardened_clay_stained_{}", WOOL[(meta & 15) as usize]))),
        170 => pillar("hay_block_top", "hay_block_top", "hay_block_side"),
        172 => cube("hardened_clay"),
        173 => cube("coal_block"),
        _ => {
            // other blocks: their sprite as a cube when they render as one, else skipped
            let p = block::by_id(id)?;
            let name = p.sprite_name?;
            match p.render_type {
                0 => Model::Cube {
                    tex: [leak(name.to_string()); 6],
                    tint: [Tint::None; 6],
                    shape: p.shape.map(|v| v as f32),
                },
                1 | 6 => Model::Cross { tex: leak(name.to_string()), tint: Tint::None },
                _ => return None,
            }
        }
    };
    Some(m)
}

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

/// Texture coordinates (0..1 inside the sprite) of a face corner, from its position like vanilla's face renderers.
fn face_uv(d: usize, p: [f32; 3]) -> (f32, f32) {
    match d {
        0 | 1 => (p[0], p[2]),
        2 => (1.0 - p[0], 1.0 - p[1]),
        3 => (p[0], 1.0 - p[1]),
        4 => (p[2], 1.0 - p[1]),
        _ => (1.0 - p[2], 1.0 - p[1]),
    }
}

struct Out<'a> {
    layout: &'a mut AtlasLayout,
    passes: [Vec<Vertex>; 2],
}

impl Out<'_> {
    #[allow(clippy::too_many_arguments)]
    fn quad(&mut self, pass: usize, tex: &str, corners: [[f32; 3]; 4], uvs: [(f32, f32); 4], origin: [f32; 3], color: [f32; 3], alpha: u8) {
        let (u0, v0, u1, v1) = AtlasLayout::uv(self.layout.slot(tex));
        let c = [(color[0] * 255.0) as u8, (color[1] * 255.0) as u8, (color[2] * 255.0) as u8, alpha];
        for (p, (u, v)) in corners.iter().zip(uvs) {
            self.passes[pass].push(Vertex {
                pos: [p[0] + origin[0], p[1] + origin[1], p[2] + origin[2]],
                uv: [u0 + (u1 - u0) * u, v0 + (v1 - v0) * v],
                color: c,
            });
        }
    }
}

fn rgb(c: u32, f: f32) -> [f32; 3] {
    [(c >> 16 & 255) as f32 / 255.0 * f, (c >> 8 & 255) as f32 / 255.0 * f, (c & 255) as f32 / 255.0 * f]
}

/// Meshes one 16x16x16 section; None when it draws nothing.
fn mesh_section(view: &View, layout: &mut AtlasLayout, cx: i32, sy: i32, cz: i32) -> Option<SectionMesh> {
    let chunk = view.chunks.get(&(cx, cz))?;
    chunk.sections[sy as usize].as_ref()?;
    let mut out = Out { layout, passes: [Vec::new(), Vec::new()] };
    for ly in 0..16 {
        for lz in 0..16 {
            for lx in 0..16 {
                let (x, y, z) = (cx * 16 + lx, sy * 16 + ly, cz * 16 + lz);
                let id = chunk.get_block(lx, y, lz);
                if id == 0 {
                    continue;
                }
                let meta = chunk.get_metadata(lx, y, lz);
                let Some(m) = model(id, meta, view.fancy) else { continue };
                let origin = [lx as f32, ly as f32, lz as f32];
                let translucent = matches!(id, 8 | 9 | 79);
                let pass = translucent as usize;
                match m {
                    Model::Cube { tex, tint, shape } => {
                        for (d, &(dx, dy, dz)) in DIRS.iter().enumerate() {
                            let at_edge = match d {
                                0 => shape[1] <= 0.0,
                                1 => shape[4] >= 1.0,
                                2 => shape[2] <= 0.0,
                                3 => shape[5] >= 1.0,
                                4 => shape[0] <= 0.0,
                                _ => shape[3] >= 1.0,
                            };
                            let nb = view.block(x + dx, y + dy, z + dz);
                            if at_edge && view.hides(id, nb) {
                                continue;
                            }
                            let light = if at_edge { view.light(x + dx, y + dy, z + dz) } else { view.light(x, y, z) };
                            let f = SHADE[d] * brightness(light);
                            let tc = view.tint(tint[d], x, z);
                            let corners = face_quad(d, shape);
                            let uvs = corners.map(|p| face_uv(d, p));
                            out.quad(pass, tex[d], corners, uvs, origin, rgb(tc, f), if translucent { 200 } else { 255 });
                            if id == 2 && d >= 2 && view.fancy {
                                let g = view.tint(Tint::Grass, x, z);
                                out.quad(0, "grass_side_overlay", corners, uvs, origin, rgb(g, f), 255);
                            }
                        }
                    }
                    Model::Cross { tex, tint } => {
                        let f = brightness(view.light(x, y, z));
                        let c = rgb(view.tint(tint, x, z), f);
                        let (a, b) = (0.5 - 0.45, 0.5 + 0.45);
                        let q1 = [[a, 1.0, a], [a, 0.0, a], [b, 0.0, b], [b, 1.0, b]];
                        let q2 = [[a, 1.0, b], [a, 0.0, b], [b, 0.0, a], [b, 1.0, a]];
                        let uv = [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0)];
                        for q in [q1, q2] {
                            out.quad(0, tex, q, uv, origin, c, 255);
                            let mut r = q;
                            r.reverse();
                            let mut ruv = uv;
                            ruv.reverse();
                            out.quad(0, tex, r, ruv, origin, c, 255);
                        }
                    }
                    Model::Flat { tex, tint } => {
                        let f = brightness(view.light(x, y, z));
                        let c = rgb(view.tint(tint, x, z), f);
                        let h = 0.0625 / 4.0;
                        let q = [[1.0, h, 1.0], [1.0, h, 0.0], [0.0, h, 0.0], [0.0, h, 1.0]];
                        let uv = q.map(|p| (p[0], p[2]));
                        out.quad(0, tex, q, uv, origin, c, 255);
                    }
                    Model::Liquid { tex, tint } => {
                        let level = if meta >= 8 { 0 } else { meta };
                        let above = view.block(x, y + 1, z).unwrap_or(0);
                        let same = |b: i32| if matches!(id, 8 | 9) { matches!(b, 8 | 9) } else { matches!(b, 10 | 11) };
                        let h = if same(above) { 1.0 } else { 1.0 - (level + 1) as f32 / 9.0 };
                        let shape = [0.0, 0.0, 0.0, 1.0, h, 1.0];
                        for (d, &(dx, dy, dz)) in DIRS.iter().enumerate() {
                            let nb = view.block(x + dx, y + dy, z + dz);
                            let hidden = match nb {
                                None => true,
                                Some(n) => same(n) || (d != 1 && block::is_solid_render(n)) || (d == 1 && same(n)),
                            };
                            if hidden && !(d == 1 && h < 1.0 && !same(above)) {
                                continue;
                            }
                            let light = view.light(x + dx, y + dy, z + dz).max(view.light(x, y, z));
                            let f = SHADE[d] * brightness(light);
                            let tc = view.tint(tint, x, z);
                            let corners = face_quad(d, shape);
                            let uvs = corners.map(|p| face_uv(d, p));
                            out.quad(pass, tex, corners, uvs, origin, rgb(tc, f), if translucent { 190 } else { 255 });
                        }
                    }
                }
            }
        }
    }
    if out.passes[0].is_empty() && out.passes[1].is_empty() {
        return None;
    }
    Some(SectionMesh { cx, sy, cz, passes: out.passes })
}

/// Meshes every section of the loaded chunks.
pub fn mesh_all(chunks: &HashMap<(i32, i32), Chunk>, colors: &Colormaps, fancy: bool) -> (Vec<SectionMesh>, AtlasLayout) {
    let view = View { chunks, colors, fancy };
    let mut layout = AtlasLayout::default();
    let mut keys: Vec<_> = chunks.keys().copied().collect();
    keys.sort();
    let mut meshes = Vec::new();
    for (cx, cz) in keys {
        for sy in 0..16 {
            if let Some(m) = mesh_section(&view, &mut layout, cx, sy, cz) {
                meshes.push(m);
            }
        }
    }
    (meshes, layout)
}

/// The compiled world: the atlas texture and two display lists per section.
pub struct WorldRenderer {
    atlas: Texture,
    sections: Vec<(i32, i32, i32, [u32; 2])>,
}

impl WorldRenderer {
    /// Stitches the atlas (first frame of each sprite; missing sprites are magenta) and compiles the meshes.
    pub fn new(res: &mut crate::resources::Resources, layout: &AtlasLayout, meshes: &[SectionMesh]) -> Self {
        let size = ATLAS_SLOTS * 16;
        let mut rgba = vec![0u8; (size * size * 4) as usize];
        for (slot, name) in layout.names.iter().enumerate() {
            let img = res.get(&format!("textures/blocks/{name}.png")).and_then(|b| Image::decode_png(&b));
            let (sx, sy) = ((slot as u32 % ATLAS_SLOTS) * 16, (slot as u32 / ATLAS_SLOTS) * 16);
            for py in 0..16u32 {
                for px in 0..16u32 {
                    let p = match &img {
                        Ok(i) if i.width >= 16 && i.height >= 16 => {
                            // scale larger sprites down to 16x16 (first frame for animation strips)
                            let f = i.width / 16;
                            let o = (((py * f) * i.width + px * f) * 4) as usize;
                            [i.rgba[o], i.rgba[o + 1], i.rgba[o + 2], i.rgba[o + 3]]
                        }
                        _ => {
                            if (px < 8) == (py < 8) {
                                [248, 0, 248, 255]
                            } else {
                                [0, 0, 0, 255]
                            }
                        }
                    };
                    let o = (((sy + py) * size + sx + px) * 4) as usize;
                    rgba[o..o + 4].copy_from_slice(&p);
                }
            }
        }
        let atlas = Texture::upload(&Image { width: size, height: size, rgba });
        let mut sections = Vec::with_capacity(meshes.len());
        for m in meshes {
            let mut lists = [0u32; 2];
            for (p, verts) in m.passes.iter().enumerate() {
                if verts.is_empty() {
                    continue;
                }
                unsafe {
                    let id = gl::GenLists(1);
                    gl::NewList(id, gl::COMPILE);
                    gl::Begin(gl::QUADS);
                    for v in verts {
                        gl::Color4ub(v.color[0], v.color[1], v.color[2], v.color[3]);
                        gl::TexCoord2f(v.uv[0], v.uv[1]);
                        gl::Vertex3f(v.pos[0], v.pos[1], v.pos[2]);
                    }
                    gl::End();
                    gl::EndList();
                    lists[p] = id;
                }
            }
            sections.push((m.cx, m.sy, m.cz, lists));
        }
        Self { atlas, sections }
    }

    /// Draws the sections within `far` blocks of the camera (pass 0 with alpha test, then pass 1 blended).
    pub fn render(&self, cam: (f64, f64, f64), far: f64) {
        self.atlas.bind();
        let reach = far + 24.0;
        for pass in 0..2 {
            if pass == 1 {
                unsafe {
                    gl::Enable(gl::BLEND);
                    gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
                }
            }
            for &(cx, sy, cz, lists) in &self.sections {
                if lists[pass] == 0 {
                    continue;
                }
                let (ox, oy, oz) = ((cx * 16) as f64, (sy * 16) as f64, (cz * 16) as f64);
                let (dx, dz) = (ox + 8.0 - cam.0, oz + 8.0 - cam.2);
                if dx.abs() > reach || dz.abs() > reach {
                    continue;
                }
                unsafe {
                    gl::PushMatrix();
                    gl::Translated(ox - cam.0, oy - cam.1, oz - cam.2);
                    gl::CallList(lists[pass]);
                    gl::PopMatrix();
                }
            }
        }
        unsafe { gl::Disable(gl::BLEND) };
    }
}

impl Drop for WorldRenderer {
    fn drop(&mut self) {
        unsafe {
            for &(_, _, _, lists) in &self.sections {
                for l in lists {
                    if l != 0 {
                        gl::DeleteLists(l, 1);
                    }
                }
            }
            gl::DeleteTextures(1, &self.atlas.0);
        }
    }
}
