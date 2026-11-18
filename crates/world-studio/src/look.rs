//! How a block looks in the 3D preview (WG-B3): its shape (cube, plant cross, boxes, fluid), which texture each face takes
//! (names of the 1.6.4 `assets/minecraft/textures/blocks/*.png`), how it is tinted and whether it hides its neighbours.
//!
//! This is a viewer table, not game logic: it covers every block the overworld generator can place (terrain, population,
//! structures) and shows anything else as a magenta cube. Shapes are close, not exact (a fence is a post, a pane a plus).

/// A box in sixteenths of a block inside its cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Aabb {
    pub min: [u8; 3],
    pub max: [u8; 3],
}

const fn bx(x0: u8, y0: u8, z0: u8, x1: u8, y1: u8, z1: u8) -> Aabb {
    Aabb { min: [x0, y0, z0], max: [x1, y1, z1] }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Nothing to draw (air, and blocks the preview does not draw).
    None,
    Cube,
    /// Two crossed quads (plants, torches, cobweb).
    Cross,
    /// Up to four boxes (slabs, stairs, fences, rails, ...); unused entries equal the first.
    Boxes(u8, [Aabb; 4]),
    /// Water and lava: a cube whose top is lowered unless the same fluid is above.
    Fluid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    None,
    Grass,
    Foliage,
    Fixed(u32),
    Water,
}

#[derive(Clone, Copy, Debug)]
pub struct Def {
    pub shape: Shape,
    /// A full solid cube: hides the faces of its neighbours.
    pub opaque: bool,
    /// Drawn in the translucent pass (water, ice).
    pub trans: bool,
    /// Light-emitting: drawn without shading (lava, torches, glowstone).
    pub glow: bool,
    /// Faces between two blocks of this family are not drawn (leaves, glass, ice, fluids).
    pub same_cull: bool,
    pub top: &'static str,
    pub bottom: &'static str,
    pub side: &'static str,
    pub tint: Tint,
    /// Grass side: `grass_side_overlay` is tinted over `side`.
    pub overlay: bool,
    /// Log axis: 0 = y, 1 = x, 2 = z (the end faces take `top`).
    pub axis: u8,
    pub ore: bool,
    /// The colour used when the jar is missing (0xRRGGBB).
    pub flat: u32,
}

impl Def {
    const NONE: Def = Def {
        shape: Shape::None,
        opaque: false,
        trans: false,
        glow: false,
        same_cull: false,
        top: "?",
        bottom: "?",
        side: "?",
        tint: Tint::None,
        overlay: false,
        axis: 0,
        ore: false,
        flat: 0,
    };

    fn cube(top: &'static str, bottom: &'static str, side: &'static str, flat: u32) -> Def {
        Def { shape: Shape::Cube, opaque: true, top, bottom, side, flat, ..Def::NONE }
    }

    fn solid(tex: &'static str, flat: u32) -> Def {
        Def::cube(tex, tex, tex, flat)
    }

    fn ore(tex: &'static str, flat: u32) -> Def {
        Def { ore: true, ..Def::solid(tex, flat) }
    }

    fn cross(tex: &'static str, flat: u32) -> Def {
        Def { shape: Shape::Cross, top: tex, bottom: tex, side: tex, flat, ..Def::NONE }
    }

    fn boxes(list: &[Aabb], top: &'static str, bottom: &'static str, side: &'static str, flat: u32) -> Def {
        let mut a = [list[0]; 4];
        a[..list.len()].copy_from_slice(list);
        Def { shape: Shape::Boxes(list.len() as u8, a), top, bottom, side, flat, ..Def::NONE }
    }

    fn cutout(tex: &'static str, flat: u32) -> Def {
        Def { opaque: false, same_cull: true, ..Def::solid(tex, flat) }
    }

    fn tinted(self, t: Tint) -> Def {
        Def { tint: t, ..self }
    }
}

const WOOL: [(&str, u32); 16] = [
    ("wool_colored_white", 0xe4e4e4),
    ("wool_colored_orange", 0xea7e35),
    ("wool_colored_magenta", 0xbe49c9),
    ("wool_colored_light_blue", 0x6b8ac9),
    ("wool_colored_yellow", 0xc2b51c),
    ("wool_colored_lime", 0x3bbd30),
    ("wool_colored_pink", 0xd98199),
    ("wool_colored_gray", 0x414141),
    ("wool_colored_silver", 0xa0a7a7),
    ("wool_colored_cyan", 0x2f6f88),
    ("wool_colored_purple", 0x7e34bf),
    ("wool_colored_blue", 0x2c3da5),
    ("wool_colored_brown", 0x56331c),
    ("wool_colored_green", 0x384d18),
    ("wool_colored_red", 0x9e2b27),
    ("wool_colored_black", 0x181414),
];

const CLAY: [&str; 16] = [
    "hardened_clay_stained_white",
    "hardened_clay_stained_orange",
    "hardened_clay_stained_magenta",
    "hardened_clay_stained_light_blue",
    "hardened_clay_stained_yellow",
    "hardened_clay_stained_lime",
    "hardened_clay_stained_pink",
    "hardened_clay_stained_gray",
    "hardened_clay_stained_silver",
    "hardened_clay_stained_cyan",
    "hardened_clay_stained_purple",
    "hardened_clay_stained_blue",
    "hardened_clay_stained_brown",
    "hardened_clay_stained_green",
    "hardened_clay_stained_red",
    "hardened_clay_stained_black",
];

fn planks(meta: u8) -> (&'static str, u32) {
    match meta & 3 {
        0 => ("planks_oak", 0x9c7f4e),
        1 => ("planks_spruce", 0x674d2c),
        2 => ("planks_birch", 0xc3b077),
        _ => ("planks_jungle", 0x9a6c49),
    }
}

/// The two slab-halves / stair-steps of a stair block of metadata `meta`.
fn stairs(meta: u8) -> ([Aabb; 4], u8) {
    let up = meta & 4 != 0;
    let (lo, hi) = if up { ((8, 16), (0, 8)) } else { ((0, 8), (8, 16)) };
    let base = bx(0, lo.0, 0, 16, lo.1, 16);
    let step = match meta & 3 {
        0 => bx(8, hi.0, 0, 16, hi.1, 16),
        1 => bx(0, hi.0, 0, 8, hi.1, 16),
        2 => bx(0, hi.0, 8, 16, hi.1, 16),
        _ => bx(0, hi.0, 0, 16, hi.1, 8),
    };
    ([base, step, base, base], 2)
}

fn stair_def(meta: u8, tex: &'static str, flat: u32) -> Def {
    let (a, n) = stairs(meta);
    Def::boxes(&a[..n as usize], tex, tex, tex, flat)
}

/// The look of block `id` with metadata `meta` (`Shape::None` for air and for what the preview leaves out).
pub fn def(id: u8, meta: u8) -> Def {
    let m = meta;
    match id {
        0 => Def::NONE,
        1 => Def::solid("stone", 0x7d7d7d),
        2 => Def { overlay: true, tint: Tint::Grass, ..Def::cube("grass_top", "dirt", "grass_side", 0x5d9b3a) },
        // coarse dirt (`bp_coarse_dirt`, dirt 3:1): the dirt tile (1.6.4's jar has no coarse tile), a greyer flat colour
        3 if m == 1 => Def::solid("dirt", 0x7a6a58),
        3 => Def::solid("dirt", 0x866043),
        4 => Def::solid("cobblestone", 0x7a7a7a),
        5 => {
            let (t, c) = planks(m);
            Def::solid(t, c)
        }
        6 => Def::cross(["sapling_oak", "sapling_spruce", "sapling_birch", "sapling_jungle"][(m & 3) as usize], 0x4a8a2a),
        7 => Def::solid("bedrock", 0x2e2e2e),
        8 | 9 => Def { shape: Shape::Fluid, opaque: false, trans: true, same_cull: true, tint: Tint::Water, ..Def::solid("water_still", 0x2f5fcf) },
        10 | 11 => Def { shape: Shape::Fluid, opaque: false, glow: true, same_cull: true, ..Def::solid("lava_still", 0xd9630f) },
        12 => Def::solid("sand", 0xdbd3a0),
        13 => Def::solid("gravel", 0x837f7e),
        14 => Def::ore("gold_ore", 0xd9c146),
        15 => Def::ore("iron_ore", 0xd8af93),
        16 => Def::ore("coal_ore", 0x2b2b2b),
        17 => {
            let (end, bark, c) = match m & 3 {
                0 => ("log_oak_top", "log_oak", 0x6b5530),
                1 => ("log_spruce_top", "log_spruce", 0x3b2a17),
                2 => ("log_birch_top", "log_birch", 0xd7d3c8),
                _ => ("log_jungle_top", "log_jungle", 0x584619),
            };
            let axis = match m & 12 {
                4 => 1,
                8 => 2,
                _ => 0,
            };
            if m & 12 == 12 {
                Def::solid(bark, c)
            } else {
                Def { axis, ..Def::cube(end, end, bark, c) }
            }
        }
        18 => {
            let (t, tint, c) = match m & 3 {
                0 => ("leaves_oak", Tint::Foliage, 0x3f7f1f),
                1 => ("leaves_spruce", Tint::Fixed(0x619961), 0x2f5f2f),
                2 => ("leaves_birch", Tint::Fixed(0x80a755), 0x6f9f45),
                _ => ("leaves_jungle", Tint::Foliage, 0x2f8f1f),
            };
            Def::cutout(t, c).tinted(tint)
        }
        19 => Def::solid("sponge", 0xc9c94a),
        20 => Def::cutout("glass", 0xc8e6ee),
        21 => Def::ore("lapis_ore", 0x2e4a9c),
        22 => Def::solid("lapis_block", 0x1f3f9c),
        23 | 158 => Def::cube("furnace_top", "furnace_top", "dispenser_front_horizontal", 0x6f6f6f),
        24 => {
            let side = match m & 3 {
                1 => "sandstone_carved",
                2 => "sandstone_smooth",
                _ => "sandstone_normal",
            };
            Def::cube("sandstone_top", "sandstone_bottom", side, 0xd8cf9b)
        }
        25 => Def::cube("noteblock", "noteblock", "noteblock", 0x6b4a32),
        26 => Def::boxes(&[bx(0, 3, 0, 16, 9, 16)], "bed_feet_top", "planks_oak", "bed_feet_side", 0xa82020),
        27 | 28 => Def::boxes(&[bx(0, 0, 0, 16, 1, 16)], if id == 27 { "rail_golden" } else { "rail_detector" }, "rail_normal", "rail_normal", 0xa59a3a),
        30 => Def { same_cull: false, ..Def::cross("web", 0xe0e0e0) },
        31 => match m {
            2 => Def::cross("fern", 0x4b8a3b).tinted(Tint::Grass),
            _ => Def::cross("tallgrass", 0x4a8a2a).tinted(Tint::Grass),
        },
        32 => Def::cross("deadbush", 0x7a5a2a),
        35 => {
            let (t, c) = WOOL[(m & 15) as usize];
            Def::solid(t, c)
        }
        37 => Def::cross("flower_dandelion", 0xf0e020),
        38 => Def::cross("flower_rose", 0xc02020),
        39 => Def::cross("mushroom_brown", 0x8f6b4a),
        40 => Def::cross("mushroom_red", 0xc83030),
        41 => Def::solid("gold_block", 0xf6d93f),
        42 => Def::solid("iron_block", 0xdcdcdc),
        43 => match m & 7 {
            1 => Def::cube("sandstone_top", "sandstone_bottom", "sandstone_normal", 0xd8cf9b),
            2 => Def::solid("planks_oak", 0x9c7f4e),
            3 => Def::solid("cobblestone", 0x7a7a7a),
            4 => Def::solid("brick", 0x965a4c),
            5 => Def::solid("stonebrick", 0x7a7a7a),
            _ => Def::cube("stone_slab_top", "stone_slab_top", "stone_slab_side", 0x9f9f9f),
        },
        44 | 126 => {
            let (top, side, c) = if id == 126 {
                let (t, c) = planks(m);
                (t, t, c)
            } else {
                match m & 7 {
                    1 => ("sandstone_top", "sandstone_normal", 0xd8cf9b),
                    2 => ("planks_oak", "planks_oak", 0x9c7f4e),
                    3 => ("cobblestone", "cobblestone", 0x7a7a7a),
                    4 => ("brick", "brick", 0x965a4c),
                    5 => ("stonebrick", "stonebrick", 0x7a7a7a),
                    _ => ("stone_slab_top", "stone_slab_side", 0x9f9f9f),
                }
            };
            let b = if m & 8 != 0 { bx(0, 8, 0, 16, 16, 16) } else { bx(0, 0, 0, 16, 8, 16) };
            Def::boxes(&[b], top, top, side, c)
        }
        45 => Def::solid("brick", 0x965a4c),
        46 => Def::cube("tnt_top", "tnt_bottom", "tnt_side", 0xc83a2a),
        47 => Def::cube("planks_oak", "planks_oak", "bookshelf", 0x6b4a2a),
        48 => Def::solid("cobblestone_mossy", 0x5f7f5f),
        49 => Def::solid("obsidian", 0x14101e),
        50 => Def { glow: true, ..Def::cross("torch_on", 0xffd060) },
        51 => Def { glow: true, ..Def::cross("fire_layer_0", 0xff9020) },
        52 => Def { opaque: false, ..Def::solid("mob_spawner", 0x1f2a3a) },
        53 => stair_def(m, "planks_oak", 0x9c7f4e),
        54 | 130 | 146 => Def::boxes(&[bx(1, 0, 1, 15, 14, 15)], "planks_oak", "planks_oak", "planks_oak", 0x9a6a2a),
        55 => Def::boxes(&[bx(0, 0, 0, 16, 1, 16)], "redstone_dust_line", "redstone_dust_line", "redstone_dust_line", 0x8a1010),
        56 => Def::ore("diamond_ore", 0x5decf5),
        57 => Def::solid("diamond_block", 0x5decf5),
        58 => Def::cube("crafting_table_top", "planks_oak", "crafting_table_side", 0x9c7f4e),
        59 => Def::cross(["wheat_stage_0", "wheat_stage_1", "wheat_stage_2", "wheat_stage_3", "wheat_stage_4", "wheat_stage_5", "wheat_stage_6", "wheat_stage_7"][(m & 7) as usize], 0xb8a040),
        60 => Def::boxes(&[bx(0, 0, 0, 16, 15, 16)], if m > 0 { "farmland_wet" } else { "farmland_dry" }, "dirt", "dirt", 0x5a3a1e),
        61 | 62 => Def::cube("furnace_top", "furnace_top", "furnace_side", 0x6f6f6f),
        64 | 71 => {
            let (lo, hi, c) = if id == 64 { ("door_wood_lower", "door_wood_upper", 0x9c7f4e) } else { ("door_iron_lower", "door_iron_upper", 0xd0d0d0) };
            Def::boxes(&[bx(0, 0, 0, 16, 16, 3)], if m & 8 != 0 { hi } else { lo }, lo, if m & 8 != 0 { hi } else { lo }, c)
        }
        65 => {
            let b = match m {
                2 => bx(0, 0, 15, 16, 16, 16),
                3 => bx(0, 0, 0, 16, 16, 1),
                4 => bx(15, 0, 0, 16, 16, 16),
                _ => bx(0, 0, 0, 1, 16, 16),
            };
            Def::boxes(&[b], "ladder", "ladder", "ladder", 0x8a6a3a)
        }
        66 => {
            let t = if m >= 6 { "rail_normal_turned" } else { "rail_normal" };
            Def::boxes(&[bx(0, 0, 0, 16, 1, 16)], t, t, t, 0x8a7a6a)
        }
        67 => stair_def(m, "cobblestone", 0x7a7a7a),
        70 | 72 => Def::boxes(&[bx(1, 0, 1, 15, 1, 15)], if id == 70 { "stone" } else { "planks_oak" }, "stone", "stone", 0x7d7d7d),
        73 | 74 => Def::ore("redstone_ore", 0x8f1f1f),
        75 | 76 => Def { glow: true, ..Def::cross("redstone_torch_on", 0xff3020) },
        78 => Def::boxes(&[bx(0, 0, 0, 16, (((m & 7) + 1) * 2).min(16), 16)], "snow", "snow", "snow", 0xf5fafa),
        79 => Def { opaque: false, trans: true, same_cull: true, ..Def::solid("ice", 0x9ec8ff) },
        80 => Def::solid("snow", 0xf5fafa),
        81 => Def::boxes(&[bx(1, 0, 1, 15, 16, 15)], "cactus_top", "cactus_bottom", "cactus_side", 0x2f7f2f),
        82 => Def::solid("clay", 0xa0a6b4),
        83 => Def::cross("reeds", 0x8fbf6f).tinted(Tint::Grass),
        84 => Def::cube("jukebox_top", "jukebox_side", "jukebox_side", 0x6b4a32),
        85 => Def::boxes(&[bx(6, 0, 6, 10, 16, 10)], "planks_oak", "planks_oak", "planks_oak", 0x9c7f4e),
        86 => Def::cube("pumpkin_top", "pumpkin_top", "pumpkin_side", 0xd8761a),
        87 => Def::solid("netherrack", 0x6f2f2f),
        88 => Def::solid("soul_sand", 0x54402f),
        89 => Def { glow: true, ..Def::solid("glowstone", 0xe0b060) },
        91 => Def { glow: true, ..Def::cube("pumpkin_top", "pumpkin_top", "pumpkin_face_on", 0xe0901a) },
        96 => Def::boxes(&[bx(0, 0, 0, 16, 3, 16)], "trapdoor", "trapdoor", "trapdoor", 0x7a5a2a),
        97 => match m {
            1 => Def::solid("cobblestone", 0x7a7a7a),
            2 => Def::solid("stonebrick", 0x7a7a7a),
            _ => Def::solid("stone", 0x7d7d7d),
        },
        98 => Def::solid(["stonebrick", "stonebrick_mossy", "stonebrick_cracked", "stonebrick_carved"][(m & 3) as usize], 0x7a7a7a),
        99 | 100 => {
            let skin = if id == 99 { "mushroom_block_skin_brown" } else { "mushroom_block_skin_red" };
            let c = if id == 99 { 0x8f6b4a } else { 0xc83030 };
            match m {
                0 => Def::solid("mushroom_block_inside", 0xd8c8a0),
                10 => Def::solid("mushroom_block_skin_stem", 0xd8d4c8),
                _ => Def::solid(skin, c),
            }
        }
        101 => Def::boxes(&[bx(7, 0, 0, 9, 16, 16), bx(0, 0, 7, 16, 16, 9)], "iron_bars", "iron_bars", "iron_bars", 0xa0a0a0),
        102 => Def::boxes(&[bx(7, 0, 0, 9, 16, 16), bx(0, 0, 7, 16, 16, 9)], "glass_pane_top", "glass_pane_top", "glass", 0xc8e6ee),
        103 => Def::cube("melon_top", "melon_top", "melon_side", 0x8fb02f),
        104 | 105 => Def::cross("pumpkin_stem_disconnected", 0x6f9f3f),
        106 => {
            // a thin sheet on every side the metadata names (1 south, 2 west, 4 north, 8 east); none = the top
            let mut v = Vec::new();
            if m & 1 != 0 {
                v.push(bx(0, 0, 15, 16, 16, 16));
            }
            if m & 2 != 0 {
                v.push(bx(0, 0, 0, 1, 16, 16));
            }
            if m & 4 != 0 {
                v.push(bx(0, 0, 0, 16, 16, 1));
            }
            if m & 8 != 0 {
                v.push(bx(15, 0, 0, 16, 16, 16));
            }
            if v.is_empty() {
                v.push(bx(0, 15, 0, 16, 16, 16));
            }
            Def::boxes(&v, "vine", "vine", "vine", 0x3f7f2f).tinted(Tint::Foliage)
        }
        108 => stair_def(m, "brick", 0x965a4c),
        109 => stair_def(m, "stonebrick", 0x7a7a7a),
        110 => Def::cube("mycelium_top", "dirt", "mycelium_side", 0x6f5f7f),
        111 => Def::boxes(&[bx(0, 0, 0, 16, 1, 16)], "waterlily", "waterlily", "waterlily", 0x208030).tinted(Tint::Fixed(0x208030)),
        112 => Def::solid("nether_brick", 0x2f1a1f),
        113 => Def::boxes(&[bx(6, 0, 6, 10, 16, 10)], "nether_brick", "nether_brick", "nether_brick", 0x2f1a1f),
        114 => stair_def(m, "nether_brick", 0x2f1a1f),
        115 => Def::cross("nether_wart_stage_2", 0x9f1f2f),
        116 => Def::boxes(&[bx(0, 0, 0, 16, 12, 16)], "enchanting_table_top", "enchanting_table_bottom", "enchanting_table_side", 0x6f1f2f),
        120 => Def::boxes(&[bx(0, 0, 0, 16, 13, 16)], "endframe_top", "end_stone", "endframe_side", 0x5f8f6f),
        121 => Def::solid("end_stone", 0xdcdc9f),
        123 | 124 => Def { glow: id == 124, ..Def::solid(if id == 124 { "redstone_lamp_on" } else { "redstone_lamp_off" }, 0x9f6f3f) },
        125 => {
            let (t, c) = planks(m);
            Def::solid(t, c)
        }
        128 => stair_def(m, "sandstone_normal", 0xd8cf9b),
        129 => Def::ore("emerald_ore", 0x1fbf5f),
        133 => Def::solid("emerald_block", 0x1fbf5f),
        134 => stair_def(m, "planks_spruce", 0x674d2c),
        135 => stair_def(m, "planks_birch", 0xc3b077),
        136 => stair_def(m, "planks_jungle", 0x9a6c49),
        137 => Def::solid("command_block", 0xb08050),
        138 => Def::boxes(&[bx(0, 0, 0, 16, 16, 16)], "beacon", "beacon", "beacon", 0x5fd0d0),
        139 => Def::boxes(&[bx(4, 0, 4, 12, 16, 12)], "cobblestone", "cobblestone", "cobblestone", 0x7a7a7a),
        141 => Def::cross(["carrots_stage_0", "carrots_stage_1", "carrots_stage_2", "carrots_stage_3"][((m & 7) / 2).min(3) as usize], 0x4a8a2a),
        142 => Def::cross(["potatoes_stage_0", "potatoes_stage_1", "potatoes_stage_2", "potatoes_stage_3"][((m & 7) / 2).min(3) as usize], 0x4a8a2a),
        152 => Def::solid("redstone_block", 0xb01010),
        155 => Def::solid("quartz_block_side", 0xece6df),
        159 => Def::solid(CLAY[(m & 15) as usize], 0x9a6f5a),
        170 => Def::cube("hay_block_top", "hay_block_top", "hay_block_side", 0xb89a1a),
        171 => Def::boxes(&[bx(0, 0, 0, 16, 1, 16)], WOOL[(m & 15) as usize].0, WOOL[(m & 15) as usize].0, WOOL[(m & 15) as usize].0, WOOL[(m & 15) as usize].1),
        172 => Def::solid("hardened_clay", 0x965a43),
        173 => Def::solid("coal_block", 0x181818),
        // packed ice (`bp_packed_ice`, 219): the ice tile as an opaque cube
        219 => Def::solid("ice", 0xa0b8f0),
        // doors' hardware, signs, levers, buttons, skulls, flower pots, ... are left out
        63 | 68 | 69 | 77 | 90 | 92 | 93 | 94 | 107 | 117 | 118 | 119 | 122 | 127 | 131 | 132 | 140 | 143 | 144 | 145 => Def::NONE,
        _ => Def::solid("?", 0xb040b0),
    }
}

/// Whether a block hides the faces of its neighbours (a full solid cube). Independent of metadata.
pub fn is_opaque(id: u8) -> bool {
    def(id, 0).opaque
}

/// Natural ground (what the terrain stage and the surface stage make, plus ores and clay), as opposed to trees and buildings.
pub fn is_ground(id: u8) -> bool {
    matches!(id, 1 | 2 | 3 | 7 | 12 | 13 | 14 | 15 | 16 | 21 | 24 | 56 | 73 | 74 | 80 | 82 | 110 | 129)
}

/// The colour an ore glows in in the ore view (0xRRGGBB): one clear hue per ore.
pub fn ore_color(id: u8) -> u32 {
    match id {
        14 => 0xffd93a,
        15 => 0xff9a4d,
        16 => 0xa8b0b8,
        21 => 0x3a6bff,
        56 => 0x3affea,
        73 | 74 => 0xff3030,
        129 => 0x3aff6a,
        // blocks of the ore list that are not ores: shown only when the ore view focuses on them
        3 => 0xc8873c,
        13 => 0xe8d8b8,
        12 => 0xf2e08a,
        82 => 0xf0a0c8,
        _ => 0xffffff,
    }
}

/// The ores with their names, for the legend.
pub const ORES: [(u8, &str); 7] = [(16, "coal"), (15, "iron"), (14, "gold"), (73, "redstone"), (21, "lapis"), (56, "diamond"), (129, "emerald")];

pub fn is_ore(id: u8) -> bool {
    matches!(id, 14 | 15 | 16 | 21 | 56 | 73 | 74 | 129)
}

/// 8/9 and 10/11 are one fluid each (flowing and still).
pub fn family(id: u8) -> u8 {
    match id {
        8 => 9,
        10 => 11,
        i => i,
    }
}

/// Every texture name any block can ask for, in a stable order; `grass_side_overlay` follows `grass_side` (the shader reads
/// the overlay at tile + 1). Tile 0 is the "unknown" tile.
pub fn tile_names() -> Vec<&'static str> {
    let mut set = std::collections::BTreeSet::new();
    for id in 0..=255u8 {
        for meta in 0..16u8 {
            let d = def(id, meta);
            if d.shape == Shape::None {
                continue;
            }
            set.insert(d.top);
            set.insert(d.bottom);
            set.insert(d.side);
        }
    }
    set.remove("?");
    set.remove("grass_side_overlay");
    let mut v = vec!["?"];
    for n in set {
        v.push(n);
        if n == "grass_side" {
            v.push("grass_side_overlay");
        }
    }
    v
}

/// The flat colour of every tile (for a missing jar): the first block that uses it.
pub fn tile_flat_colors(names: &[&'static str]) -> Vec<u32> {
    let mut out = vec![0x808080u32; names.len()];
    let mut done = vec![false; names.len()];
    out[0] = 0xb040b0;
    done[0] = true;
    let pos = |n: &str| names.iter().position(|x| *x == n);
    for id in 0..=255u8 {
        for meta in 0..16u8 {
            let d = def(id, meta);
            if d.shape == Shape::None {
                continue;
            }
            for n in [d.top, d.bottom, d.side] {
                if let Some(i) = pos(n) {
                    if !done[i] {
                        out[i] = d.flat;
                        done[i] = true;
                    }
                }
            }
        }
    }
    if let Some(i) = pos("grass_side_overlay") {
        out[i] = 0x5d9b3a;
    }
    out
}

/// A block's texture indices, resolved against an atlas name list.
#[derive(Clone, Copy)]
pub struct TDef {
    pub def: Def,
    pub top: u8,
    pub bottom: u8,
    pub side: u8,
}

/// The whole table, id x meta, with texture indices.
pub struct Table {
    pub defs: Vec<TDef>,
    pub opaque: [bool; 256],
}

impl Table {
    pub fn new(names: &[&'static str]) -> Self {
        let find = |n: &str| names.iter().position(|x| *x == n).unwrap_or(0) as u8;
        let mut defs = Vec::with_capacity(4096);
        let mut opaque = [false; 256];
        for id in 0..=255u8 {
            opaque[id as usize] = is_opaque(id);
            for meta in 0..16u8 {
                let d = def(id, meta);
                defs.push(TDef { def: d, top: find(d.top), bottom: find(d.bottom), side: find(d.side) });
            }
        }
        Self { defs, opaque }
    }

    #[inline]
    pub fn get(&self, id: u8, meta: u8) -> &TDef {
        &self.defs[(id as usize) << 4 | (meta & 15) as usize]
    }
}

/// The texture of face `f` (0 -y, 1 +y, 2 -z, 3 +z, 4 -x, 5 +x).
#[inline]
pub fn face_tile(t: &TDef, f: usize) -> u8 {
    match t.def.axis {
        1 if f >= 4 => t.top,
        2 if (2..4).contains(&f) => t.top,
        1 | 2 => t.side,
        _ => match f {
            0 => t.bottom,
            1 => t.top,
            _ => t.side,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_atlas_fits_and_pairs_the_grass_overlay() {
        let names = tile_names();
        assert!(names.len() <= 256, "{} tiles do not fit a 16 x 16 atlas", names.len());
        let g = names.iter().position(|n| *n == "grass_side").unwrap();
        assert_eq!(names[g + 1], "grass_side_overlay");
        assert_eq!(names[0], "?");
    }

    #[test]
    fn every_block_the_generator_places_has_a_look() {
        // terrain, surface, population and structure blocks
        for id in [1u8, 2, 3, 4, 5, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 21, 24, 31, 32, 37, 38, 39, 40, 48, 49, 50, 52, 54, 56, 66, 73, 78, 79, 81, 82, 83, 86, 98, 99, 100, 106, 110, 111, 129] {
            let d = def(id, 0);
            assert_ne!(d.shape, Shape::None, "block {id}");
            assert_ne!(d.side, "?", "block {id} is shown as the unknown block");
        }
    }

    #[test]
    fn packed_ice_and_coarse_dirt_have_a_look() {
        let (ice, coarse, dirt) = (def(219, 0), def(3, 1), def(3, 0));
        assert_eq!((ice.shape, ice.opaque, ice.side), (Shape::Cube, true, "ice"));
        assert_eq!((coarse.shape, coarse.side), (Shape::Cube, "dirt"));
        assert_ne!(coarse.flat, dirt.flat, "the flat colour tells them apart without the jar");
        assert!(is_opaque(219));
    }

    #[test]
    fn stairs_and_slabs_have_their_boxes() {
        let Shape::Boxes(n, a) = def(53, 0).shape else { panic!() };
        assert_eq!(n, 2);
        assert_eq!(a[0].max[1], 8);
        let Shape::Boxes(_, a) = def(44, 8).shape else { panic!() };
        assert_eq!(a[0].min[1], 8, "an upper slab sits in the top half");
    }

    #[test]
    fn ore_ids_are_flagged_and_only_cubes_are_opaque() {
        for id in 0..=255u8 {
            let d = def(id, 0);
            assert_eq!(d.ore, is_ore(id), "id {id}");
            if d.opaque {
                assert_eq!(d.shape, Shape::Cube, "id {id}");
            }
        }
    }

    #[test]
    fn a_log_on_its_side_shows_its_rings_on_the_ends() {
        let names = tile_names();
        let t = Table::new(&names);
        let log = t.get(17, 4); // axis x
        assert_eq!(face_tile(log, 5), log.top);
        assert_eq!(face_tile(log, 1), log.side);
        let up = t.get(17, 0);
        assert_eq!(face_tile(up, 1), up.top);
        assert_eq!(face_tile(up, 3), up.side);
    }
}
