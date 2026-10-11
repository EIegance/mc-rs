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
#[derive(Default, Clone)]
pub struct AtlasLayout {
    pub names: Vec<String>,
    index: HashMap<String, u32>,
}

impl AtlasLayout {
    /// A layout with these sprite names already in it (so that sections meshed later never need a new slot).
    pub fn seeded(names: &[String]) -> Self {
        let mut l = Self::default();
        for n in names {
            l.slot(n);
        }
        l
    }

    /// The slot of a sprite, if it is in the atlas.
    pub fn lookup(&self, name: &str) -> Option<u32> {
        self.index.get(name).copied()
    }

    pub fn slot(&mut self, name: &str) -> u32 {
        if let Some(&i) = self.index.get(name) {
            return i;
        }
        let i = self.names.len() as u32;
        self.names.push(name.to_string());
        self.index.insert(name.to_string(), i);
        i
    }

    /// (u0, v0, u1, v1) of a slot.
    pub fn uv(slot: u32) -> (f32, f32, f32, f32) {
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
    pub fn lookup(map: &[u32], temperature: f32, rainfall: f32) -> u32 {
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
    /// Several boxes (stairs, a piston head, thin blocks), each with its six textures (down, up, north, south, west, east).
    Boxes(Vec<([&'static str; 6], [f32; 6])>),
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
        // pistons: the piston face towards the facing, the plate (or the inner face when extended) shows
        29 | 33 => {
            let f = (meta & 7) as usize;
            let top = if id == 29 { "piston_top_sticky" } else { "piston_top_normal" };
            let mut tex = ["piston_side"; 6];
            tex[f.min(5)] = if meta & 8 != 0 { "piston_inner" } else { top };
            tex[[1, 0, 3, 2, 5, 4][f.min(5)]] = "piston_bottom";
            let mut shape = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
            if meta & 8 != 0 {
                match f {
                    0 => shape[1] = 0.25,
                    1 => shape[4] = 0.75,
                    2 => shape[2] = 0.25,
                    3 => shape[5] = 0.75,
                    4 => shape[0] = 0.25,
                    _ => shape[3] = 0.75,
                }
            }
            Model::Cube { tex, tint: [Tint::None; 6], shape }
        }
        34 => {
            let f = (meta & 7) as usize;
            let top = if meta & 8 != 0 { "piston_top_sticky" } else { "piston_top_normal" };
            let (plate, rod): ([f32; 6], [f32; 6]) = match f {
                0 => ([0.0, 0.0, 0.0, 1.0, 0.25, 1.0], [0.375, 0.25, 0.375, 0.625, 1.0, 0.625]),
                1 => ([0.0, 0.75, 0.0, 1.0, 1.0, 1.0], [0.375, 0.0, 0.375, 0.625, 0.75, 0.625]),
                2 => ([0.0, 0.0, 0.0, 1.0, 1.0, 0.25], [0.25, 0.375, 0.25, 0.75, 0.625, 1.0]),
                3 => ([0.0, 0.0, 0.75, 1.0, 1.0, 1.0], [0.25, 0.375, 0.0, 0.75, 0.625, 0.75]),
                4 => ([0.0, 0.0, 0.0, 0.25, 1.0, 1.0], [0.375, 0.25, 0.25, 0.625, 0.75, 1.0]),
                _ => ([0.75, 0.0, 0.0, 1.0, 1.0, 1.0], [0.0, 0.375, 0.25, 0.75, 0.625, 0.75]),
            };
            let mut p = ["piston_side"; 6];
            p[f.min(5)] = top;
            p[[1, 0, 3, 2, 5, 4][f.min(5)]] = "piston_inner";
            Model::Boxes(vec![(p, plate), (["piston_side"; 6], rod)])
        }
        // a block in transit is not drawn (it lasts two ticks)
        36 => return None,
        // stairs
        53 => stairs("planks_oak", meta),
        67 => stairs("cobblestone", meta),
        108 => stairs("brick", meta),
        109 => stairs("stonebrick", meta),
        114 => stairs("nether_brick", meta),
        128 => stairs("sandstone_normal", meta),
        134 => stairs("planks_spruce", meta),
        135 => stairs("planks_birch", meta),
        136 => stairs("planks_jungle", meta),
        156 => stairs("quartz_block_side", meta),
        85 => Model::Boxes(vec![(["planks_oak"; 6], [0.375, 0.0, 0.375, 0.625, 1.0, 0.625])]),
        113 => Model::Boxes(vec![(["nether_brick"; 6], [0.375, 0.0, 0.375, 0.625, 1.0, 0.625])]),
        75 => Model::Cross { tex: "redstone_torch_off", tint: Tint::None },
        76 => Model::Cross { tex: "redstone_torch_on", tint: Tint::None },
        69 => Model::Cross { tex: "lever", tint: Tint::None },
        51 => Model::Cross { tex: "fire_layer_0", tint: Tint::None },
        55 => Model::Flat { tex: "redstone_dust_line", tint: Tint::Fixed(if meta > 0 { 0xFF3030 } else { 0x800000 }) },
        27 => Model::Flat { tex: if meta & 8 != 0 { "rail_golden_powered" } else { "rail_golden" }, tint: Tint::None },
        28 => Model::Flat { tex: if meta & 8 != 0 { "rail_detector_powered" } else { "rail_detector" }, tint: Tint::None },
        157 => Model::Flat { tex: if meta & 8 != 0 { "rail_activator_powered" } else { "rail_activator" }, tint: Tint::None },
        93 | 94 => {
            let t = if id == 94 { "repeater_on" } else { "repeater_off" };
            Model::Boxes(vec![(["stone_slab_top", t, "stone_slab_side", "stone_slab_side", "stone_slab_side", "stone_slab_side"], [0.0, 0.0, 0.0, 1.0, 0.125, 1.0])])
        }
        23 | 158 | 61 | 62 => {
            let f = (meta & 7) as usize;
            let front = match id {
                23 => "dispenser_front_horizontal",
                158 => "dropper_front_horizontal",
                61 => "furnace_front_off",
                _ => "furnace_front_on",
            };
            let mut tex = ["furnace_side"; 6];
            tex[0] = "furnace_top";
            tex[1] = "furnace_top";
            if (2..=5).contains(&f) {
                tex[f] = front;
            }
            Model::Cube { tex, tint: [Tint::None; 6], shape: full() }
        }
        91 => {
            let mut tex = ["pumpkin_side"; 6];
            tex[0] = "pumpkin_top";
            tex[1] = "pumpkin_top";
            tex[[3, 4, 2, 5][(meta & 3) as usize]] = "pumpkin_face_on";
            Model::Cube { tex, tint: [Tint::None; 6], shape: full() }
        }
        101 => Model::Boxes(vec![(["iron_bars"; 6], [0.4375, 0.0, 0.0, 0.5625, 1.0, 1.0]), (["iron_bars"; 6], [0.0, 0.0, 0.4375, 1.0, 1.0, 0.5625])]),
        102 => Model::Boxes(vec![(["glass"; 6], [0.4375, 0.0, 0.0, 0.5625, 1.0, 1.0]), (["glass"; 6], [0.0, 0.0, 0.4375, 1.0, 1.0, 0.5625])]),
        151 => Model::Boxes(vec![(["daylight_detector_side", "daylight_detector_top", "daylight_detector_side", "daylight_detector_side", "daylight_detector_side", "daylight_detector_side"], [0.0, 0.0, 0.0, 1.0, 0.375, 1.0])]),
        116 => Model::Boxes(vec![(["enchanting_table_bottom", "enchanting_table_top", "enchanting_table_side", "enchanting_table_side", "enchanting_table_side", "enchanting_table_side"], [0.0, 0.0, 0.0, 1.0, 0.75, 1.0])]),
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

/// A stairs block: a half slab and the half step on the high side (`meta & 3`: east, west, south, north; `& 4` upside down).
fn stairs(tex: &'static str, meta: i32) -> Model {
    let up = meta & 4 != 0;
    let (y0, y1, s0, s1) = if up { (0.5, 1.0, 0.0, 0.5) } else { (0.0, 0.5, 0.5, 1.0) };
    let step = match meta & 3 {
        0 => [0.5, s0, 0.0, 1.0, s1, 1.0],
        1 => [0.0, s0, 0.0, 0.5, s1, 1.0],
        2 => [0.0, s0, 0.5, 1.0, s1, 1.0],
        _ => [0.0, s0, 0.0, 1.0, s1, 0.5],
    };
    Model::Boxes(vec![([tex; 6], [0.0, y0, 0.0, 1.0, y1, 1.0]), ([tex; 6], step)])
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


/// The faces of one box of a block (`BlockRenderer.renderStandardBlock` for a box): culled against opaque neighbours
/// where the box reaches the block's edge, lit from the neighbour (or the block itself inside).
#[allow(clippy::too_many_arguments)]
fn emit_cube(
    out: &mut Out,
    view: &View,
    id: i32,
    tex: [&'static str; 6],
    tint: [Tint; 6],
    shape: [f32; 6],
    origin: [f32; 3],
    (x, y, z): (i32, i32, i32),
    pass: usize,
    translucent: bool,
) {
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
                        emit_cube(&mut out, view, id, tex, tint, shape, origin, (x, y, z), pass, translucent);
                    }
                    Model::Boxes(parts) => {
                        for (tex, shape) in parts {
                            emit_cube(&mut out, view, id, tex, [Tint::None; 6], shape, origin, (x, y, z), pass, translucent);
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

/// Meshes the given sections (chunk x, section y, chunk z); None where a section draws nothing.
pub fn mesh_sections(
    chunks: &HashMap<(i32, i32), Chunk>,
    colors: &Colormaps,
    fancy: bool,
    layout: &mut AtlasLayout,
    keys: &[(i32, i32, i32)],
) -> Vec<((i32, i32, i32), Option<SectionMesh>)> {
    let view = View { chunks, colors, fancy };
    keys.iter().map(|&(cx, sy, cz)| ((cx, sy, cz), mesh_section(&view, layout, cx, sy, cz))).collect()
}

/// Meshes every section of the loaded chunks.
pub fn mesh_all(chunks: &HashMap<(i32, i32), Chunk>, colors: &Colormaps, fancy: bool, mut layout: AtlasLayout) -> (Vec<SectionMesh>, AtlasLayout) {
    let view = View { chunks, colors, fancy };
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
    sections: HashMap<(i32, i32, i32), [u32; 2]>,
}

/// Compiles the passes of a section mesh into display lists (0: none).
fn compile(m: &SectionMesh) -> [u32; 2] {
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
    lists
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
        let mut sections = HashMap::with_capacity(meshes.len());
        for m in meshes {
            sections.insert((m.cx, m.sy, m.cz), compile(m));
        }
        Self { atlas, sections }
    }

    /// Replaces (or removes) the compiled lists of one section.
    pub fn replace(&mut self, key: (i32, i32, i32), mesh: Option<&SectionMesh>) {
        if let Some(old) = self.sections.remove(&key) {
            for l in old {
                if l != 0 {
                    unsafe { gl::DeleteLists(l, 1) };
                }
            }
        }
        if let Some(m) = mesh {
            self.sections.insert(key, compile(m));
        }
    }

    /// The GL name of the atlas (icons and entities are drawn from it).
    pub fn atlas_id(&self) -> u32 {
        self.atlas.0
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
            for (&(cx, sy, cz), lists) in &self.sections {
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
            for lists in self.sections.values() {
                for &l in lists {
                    if l != 0 {
                        gl::DeleteLists(l, 1);
                    }
                }
            }
            gl::DeleteTextures(1, &self.atlas.0);
        }
    }
}

// ---- icons and entities (immediate mode, from the atlas)

/// The colour a tint stands for when no biome is at hand (plains).
fn tint_color(tint: Tint, colors: &Colormaps) -> u32 {
    match tint {
        Tint::Grass => Colormaps::lookup(&colors.grass, 0.8, 0.4) & 0xFFFFFF,
        Tint::Foliage => Colormaps::lookup(&colors.foliage, 0.8, 0.4) & 0xFFFFFF,
        Tint::Fixed(c) => c,
        Tint::None | Tint::Water => 0xFFFFFF,
    }
}

/// How a block looks as an inventory icon: an isometric cube (top, left and right faces) or a flat sprite.
pub enum Icon {
    Cube { top: (&'static str, u32), left: (&'static str, u32), right: (&'static str, u32) },
    Sprite { tex: &'static str, color: u32 },
}

/// The icon of a block, None when the preview does not draw the block.
pub fn icon_of(id: i32, meta: i32, colors: &Colormaps) -> Option<Icon> {
    let meta = if matches!(id, 29 | 33) { 1 } else { meta };
    Some(match model(id, meta, true)? {
        Model::Boxes(parts) => {
            let t = parts[0].0;
            Icon::Cube { top: (t[1], 0xFFFFFF), left: (t[3], 0xFFFFFF), right: (t[5], 0xFFFFFF) }
        }
        Model::Cube { tex, tint, .. } => Icon::Cube {
            top: (tex[1], tint_color(tint[1], colors)),
            left: (tex[3], tint_color(tint[3], colors)),
            right: (tex[5], tint_color(tint[5], colors)),
        },
        Model::Cross { tex, tint } | Model::Flat { tex, tint } | Model::Liquid { tex, tint } => {
            Icon::Sprite { tex, color: tint_color(tint, colors) }
        }
    })
}

fn sprite_uv(layout: &AtlasLayout, tex: &str) -> (f32, f32, f32, f32) {
    AtlasLayout::uv(layout.lookup(tex).unwrap_or(0))
}

/// Draws an icon at (x, y) in GUI coordinates, `size` pixels wide; the atlas must be bound.
pub fn draw_icon(layout: &AtlasLayout, icon: &Icon, x: f32, y: f32, size: f32) {
    let s = size;
    unsafe {
        gl::Begin(gl::QUADS);
        match icon {
            Icon::Sprite { tex, color } => {
                let (u0, v0, u1, v1) = sprite_uv(layout, tex);
                let c = rgb(*color, 1.0);
                gl::Color3f(c[0], c[1], c[2]);
                gl::TexCoord2f(u0, v0);
                gl::Vertex2f(x, y);
                gl::TexCoord2f(u0, v1);
                gl::Vertex2f(x, y + s);
                gl::TexCoord2f(u1, v1);
                gl::Vertex2f(x + s, y + s);
                gl::TexCoord2f(u1, v0);
                gl::Vertex2f(x + s, y);
            }
            Icon::Cube { top, left, right } => {
                let cx = x + s / 2.0;
                // (tex, shade, the four corners as (px, py, u, v))
                type Corner = (f32, f32, f32, f32);
                let faces: [(&(&str, u32), f32, [Corner; 4]); 3] = [
                    (top, 1.0, [(cx, y, 0.0, 0.0), (x + s, y + s * 0.25, 1.0, 0.0), (cx, y + s * 0.5, 1.0, 1.0), (x, y + s * 0.25, 0.0, 1.0)]),
                    (left, 0.8, [(x, y + s * 0.25, 0.0, 0.0), (cx, y + s * 0.5, 1.0, 0.0), (cx, y + s, 1.0, 1.0), (x, y + s * 0.75, 0.0, 1.0)]),
                    (right, 0.6, [(cx, y + s * 0.5, 0.0, 0.0), (x + s, y + s * 0.25, 1.0, 0.0), (x + s, y + s * 0.75, 1.0, 1.0), (cx, y + s, 0.0, 1.0)]),
                ];
                for (t, shade, pts) in faces {
                    let (u0, v0, u1, v1) = sprite_uv(layout, t.0);
                    let c = rgb(t.1, shade);
                    gl::Color3f(c[0], c[1], c[2]);
                    for (px, py, u, v) in pts {
                        gl::TexCoord2f(u0 + (u1 - u0) * u, v0 + (v1 - v0) * v);
                        gl::Vertex2f(px, py);
                    }
                }
            }
        }
        gl::End();
    }
}

/// Draws a block as a cube of edge `size` centred on the origin of the current matrix (an entity); the atlas must
/// be bound. `flash` draws it unshaded (a primed TNT's white flash).
pub fn draw_block_cube(layout: &AtlasLayout, colors: &Colormaps, id: i32, meta: i32, size: f32, flash: bool) {
    let (tex, tint, shape): ([&str; 6], [Tint; 6], [f32; 6]) = match model(id, meta, true) {
        Some(Model::Cube { tex, tint, shape }) => (tex, tint, shape),
        Some(Model::Boxes(parts)) => (parts[0].0, [Tint::None; 6], parts[0].1),
        Some(Model::Cross { tex, .. } | Model::Flat { tex, .. } | Model::Liquid { tex, .. }) => ([tex; 6], [Tint::None; 6], full()),
        None => (["stone"; 6], [Tint::None; 6], full()),
    };
    let _ = shape;
    unsafe {
        gl::Begin(gl::QUADS);
        for (d, &shade_d) in SHADE.iter().enumerate() {
            let (u0, v0, u1, v1) = sprite_uv(layout, tex[d]);
            let shade = if flash { 1.0 } else { shade_d };
            let c = rgb(tint_color(tint[d], colors), shade);
            gl::Color3f(c[0], c[1], c[2]);
            let quad = face_quad(d, full());
            for p in quad {
                let (u, v) = face_uv(d, p);
                gl::TexCoord2f(u0 + (u1 - u0) * u, v0 + (v1 - v0) * v);
                gl::Vertex3f((p[0] - 0.5) * size, (p[1] - 0.5) * size, (p[2] - 0.5) * size);
            }
        }
        gl::End();
    }
}

/// A small untextured cube (an item that is not a block).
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

/// The wire frame of the targeted block (slightly larger than the block).
pub fn draw_outline(bounds: [f32; 6]) {
    let e = 0.002;
    let [x0, y0, z0, x1, y1, z1] = bounds;
    let (x0, y0, z0, x1, y1, z1) = (x0 - e, y0 - e, z0 - e, x1 + e, y1 + e, z1 + e);
    unsafe {
        gl::Disable(gl::TEXTURE_2D);
        gl::LineWidth(2.0);
        gl::Color4f(0.0, 0.0, 0.0, 0.4);
        gl::Begin(gl::LINES);
        let edges = [
            ([x0, y0, z0], [x1, y0, z0]), ([x0, y1, z0], [x1, y1, z0]), ([x0, y0, z1], [x1, y0, z1]), ([x0, y1, z1], [x1, y1, z1]),
            ([x0, y0, z0], [x0, y1, z0]), ([x1, y0, z0], [x1, y1, z0]), ([x0, y0, z1], [x0, y1, z1]), ([x1, y0, z1], [x1, y1, z1]),
            ([x0, y0, z0], [x0, y0, z1]), ([x1, y0, z0], [x1, y0, z1]), ([x0, y1, z0], [x0, y1, z1]), ([x1, y1, z0], [x1, y1, z1]),
        ];
        for (a, b) in edges {
            gl::Vertex3f(a[0], a[1], a[2]);
            gl::Vertex3f(b[0], b[1], b[2]);
        }
        gl::End();
        gl::Enable(gl::TEXTURE_2D);
    }
}
