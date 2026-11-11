//! The new-block base of the backports on the client (BP-10; the game side is `mc_core::bp_ext::blocks`): how a backport block is drawn (its render row,
//! its sprites), how its item looks in a slot and in the 3D hand, where the creative inventory lists it and what it is called.
//!
//! **Textures**: a block's sprites are atlas names `bp_<...>` (the manifest's `textures/blocks/bp_<...>.png`). While the block's switch is on, the block atlas
//! holds each one - the file of the backports' folder (`vendor-private/backports`), or else the manifest's fallback made of a vanilla sprite
//! ([`crate::backport::block_sprites`]). With the switch off the atlas is the vanilla one and the name is an *alias* of the fallback's vanilla sprite
//! ([`aliases`]: no new pixels, the same index), so a block a world already has still draws, in its vanilla look. The renderers (OpenGL and Vulkan) both
//! take the atlas image and the meshes from this one atlas and mesher, so a texture lands in both.
//!
//! Adding a block: its render row in [`SPECS`] (copy a vanilla row, replace the faces that differ), its sprites in [`SPRITES`] (and the manifest row), its
//! item and 3D item in [`item_gui`] / [`block_gui`], its creative place in [`creative_after`], its name in [`lang_default`].

use crate::block_render_table::{self as table, BlockRender};
use crate::item_gui_table::{BlockGui, Entry, ItemGui};
use mc_backports::Backports;
use std::sync::OnceLock;

/// A sprite index of a [`BlockRender`] at or above this names a backport sprite ([`SPRITES`]), below it the vanilla `SPRITE_NAMES`.
pub const SPRITE_BASE: u16 = 0x8000;

/// The backport sprites a block draws with: the atlas name, which is also the manifest file `textures/blocks/<name>.png`. Index 0 is the inverted
/// detector's top, 1..=16 the stained glass colours and 17..=32 the pane tops, each in metadata order (`GLASS_FIRST`, `PANE_TOP_FIRST`; light grey is `silver`),
/// 33 the wither rose, 34..=38 the observer (`OBSERVER_FIRST`: front, back, back lit, side, top), 39..=42 the stonecutter (`STONECUTTER_FIRST`: top, side,
/// other side, bottom).
pub static SPRITES: [&str; 59] = [
    "bp_daylight_detector_inverted_top",
    "bp_glass_white", "bp_glass_orange", "bp_glass_magenta", "bp_glass_light_blue", "bp_glass_yellow", "bp_glass_lime", "bp_glass_pink", "bp_glass_gray", "bp_glass_silver", "bp_glass_cyan", "bp_glass_purple", "bp_glass_blue", "bp_glass_brown", "bp_glass_green", "bp_glass_red", "bp_glass_black",
    "bp_glass_pane_top_white", "bp_glass_pane_top_orange", "bp_glass_pane_top_magenta", "bp_glass_pane_top_light_blue", "bp_glass_pane_top_yellow", "bp_glass_pane_top_lime", "bp_glass_pane_top_pink", "bp_glass_pane_top_gray", "bp_glass_pane_top_silver", "bp_glass_pane_top_cyan", "bp_glass_pane_top_purple", "bp_glass_pane_top_blue", "bp_glass_pane_top_brown", "bp_glass_pane_top_green", "bp_glass_pane_top_red", "bp_glass_pane_top_black",
    "bp_wither_rose",
    "bp_observer_front", "bp_observer_back", "bp_observer_back_on", "bp_observer_side", "bp_observer_top",
    "bp_stonecutter_top", "bp_stonecutter_side", "bp_stonecutter_other_side", "bp_stonecutter_bottom",
    // 43..=58: the opaque stained glass of Fast graphics (`GLASS_OPAQUE_FIRST`), in metadata order
    "bp_glass_white_opaque", "bp_glass_orange_opaque", "bp_glass_magenta_opaque", "bp_glass_light_blue_opaque", "bp_glass_yellow_opaque", "bp_glass_lime_opaque", "bp_glass_pink_opaque", "bp_glass_gray_opaque", "bp_glass_silver_opaque", "bp_glass_cyan_opaque", "bp_glass_purple_opaque", "bp_glass_blue_opaque", "bp_glass_brown_opaque", "bp_glass_green_opaque", "bp_glass_red_opaque", "bp_glass_black_opaque",
];

const STONECUTTER_FIRST: usize = 39;
const GLASS_OPAQUE_FIRST: usize = 43;

/// The sprite of the face `face` (0 bottom, 1 top, 2 north, 3 south, 4 west, 5 east) of a stonecutter with metadata `meta` (0 south, 1 west, 2 north, 3 east:
/// the way its front faces, `bp_ext::stonecutter::facing_for_yaw`): Bedrock's classic full block, the top, the bottom, the side texture on the two faces
/// along the facing (north / south for 0 and 2, west / east for 1 and 3) and the other side texture on the faces across it.
pub fn stonecutter_sprite(face: usize, meta: i32) -> &'static str {
    let along_z = meta & 1 == 0;
    SPRITES[STONECUTTER_FIRST + match face {
        1 => 0,
        0 => 3,
        2 | 3 if along_z => 1,
        4 | 5 if !along_z => 1,
        _ => 2,
    }]
}

const OBSERVER_FIRST: usize = 34;

/// The observer's model turned as a whole, per facing (the piston's numbering: 0 down .. 5 east). For each world face (0 down, 1 up, 2 north, 3 south,
/// 4 west, 5 east): the model face the turn carries onto it (0 down, 1 up, 2 north = front, 3 south = back, 4 west, 5 east = sides) and the turn in
/// degrees, clockwise seen from outside ([`observer_turn_degrees`]). Rules: the modern `blockstates/observer.json` turns the one model north none,
/// east y 90, south y 180, west y 270, down x 90, up x 270 (the front faces the facing), with `uvlock` off, so each texture turns with its face. A
/// turn maps north -> east -> south -> west under y (clockwise seen from above) and north -> down, down -> south, south -> up, up -> north under x 90.
const OBSERVER_TURNS: [[(usize, i32); 6]; 6] = [
    [(2, 0), (3, 0), (1, 180), (0, 180), (4, 270), (5, 90)],
    [(3, 180), (2, 180), (0, 0), (1, 0), (4, 90), (5, 270)],
    [(0, 0), (1, 0), (2, 0), (3, 0), (4, 0), (5, 0)],
    [(0, 180), (1, 180), (3, 0), (2, 0), (5, 0), (4, 0)],
    [(0, 90), (1, 270), (5, 0), (4, 0), (2, 0), (3, 0)],
    [(0, 270), (1, 90), (4, 0), (5, 0), (3, 0), (2, 0)],
];

/// The model face and the turn of world face `face` of an observer with the facing bits `facing` (0..=7, [`mc_core::bp_ext::blocks::observer_facing`]):
/// [`OBSERVER_TURNS`], where 6 and 7 are a vertical observer placed looking east / west - the model of down / up turned a quarter about the vertical
/// axis after the vertical turn (the arrow faces land on the west and east sides; the world face takes what the face a quarter turn anticlockwise from
/// above carried, the top and bottom textures turning with it). The arrow (model faces 0 and 1) runs towards the back: the modern models' `up` face
/// has `uv [0, 16, 16, 0]`, so the texture's top edge points to the model's south, the back, on both of them; the mesher's code 0 of the top and
/// bottom faces points it north, so those two take half a turn more.
fn observer_placement(facing: i32, face: usize) -> (usize, i32) {
    let across = facing == 6 || facing == 7;
    let vertical = if across { facing - 6 } else { facing };
    let Some(row) = usize::try_from(vertical).ok().and_then(|f| OBSERVER_TURNS.get(f)) else { return (face, 0) };
    // (the y turn is clockwise seen from above: north -> east -> south -> west -> north, so the face at `face` had the one before it)
    let (source, extra) = if across {
        match face {
            0 => (0, 270),
            1 => (1, 90),
            2 => (4, 0),
            3 => (5, 0),
            4 => (3, 0),
            _ => (2, 0),
        }
    } else {
        (face, 0)
    };
    let (model, turn) = row[source];
    let turn = (turn + extra + if model < 2 { 180 } else { 0 }) % 360;
    (model, turn)
}

/// The turn of the texture of face `face` (0 bottom, 1 top, 2 north, 3 south, 4 west, 5 east) of an observer that watches `facing`, in degrees
/// clockwise seen from outside (0, 90, 180 or 270).
pub fn observer_turn_degrees(facing: i32, face: i32) -> i32 {
    observer_placement(facing, face as usize).1
}

/// The sprite of the face `face` (0 bottom, 1 top, 2 north, 3 south, 4 west, 5 east) of an observer with metadata `meta` (bits 0..2 the facing, bit 8
/// pulsing): the model's front on the watched side, its back (lit while pulsing) on the opposite one, the top texture on the faces the model's up and
/// down land on (the arrow runs along the facing) and the side texture on the rest, each as the whole-model turn puts it ([`OBSERVER_TURNS`]).
pub fn observer_sprite(face: usize, meta: i32) -> &'static str {
    let (model, _) = observer_placement(meta & 7, face);
    let name = match model {
        2 => 0,
        3 => if meta & 8 != 0 { 2 } else { 1 },
        0 | 1 => 4,
        _ => 3,
    };
    SPRITES[OBSERVER_FIRST + name]
}

/// The render pass of a backport block's item (`Block.getRenderBlockPass()`): 1 for stained glass and its panes - their textures are translucent, so the
/// item in a slot, in the hand and on the ground is drawn with blending (as the block is, in the chunk mesher's second layer) - 0 for the rest.
pub fn item_render_pass(id: i32) -> i32 {
    i32::from(id == 201 || id == 202)
}

const GLASS_FIRST: usize = 1;
const PANE_TOP_FIRST: usize = 17;

/// The 16 stained glass sprites, in metadata order.
pub fn stained_glass_sprites() -> &'static [&'static str] {
    &SPRITES[GLASS_FIRST..GLASS_FIRST + 16]
}

/// The sprite of stained glass (and the side of a stained pane) of colour `meta`.
pub fn glass_sprite(meta: i32) -> &'static str {
    SPRITES[GLASS_FIRST + (meta & 15) as usize]
}

/// The opaque stained glass of colour `meta`: what Fast graphics draw instead of [`glass_sprite`] (in the solid pass, like the opaque leaves; `bp_glass_<colour>_opaque`).
pub fn glass_opaque_sprite(meta: i32) -> &'static str {
    SPRITES[GLASS_OPAQUE_FIRST + (meta & 15) as usize]
}

/// The top strip of a stained pane of colour `meta`.
pub fn pane_top_sprite(meta: i32) -> &'static str {
    SPRITES[PANE_TOP_FIRST + (meta & 15) as usize]
}

/// The name of the backport sprite behind a [`BlockRender`] sprite index (`SPRITE_BASE + n`).
pub fn sprite_name(i: u16) -> Option<&'static str> {
    SPRITES.get(usize::from(i.checked_sub(SPRITE_BASE)?)).copied()
}

/// The index that names the backport sprite `name` in a [`BlockRender`].
fn sprite_index(name: &str) -> u16 {
    SPRITE_BASE + SPRITES.iter().position(|s| *s == name).expect("a name of SPRITES") as u16
}

/// One block's render row: the vanilla row it copies and the faces (0 bottom, 1 top, 2..5 sides) it draws with another sprite.
struct Spec {
    id: i32,
    like: i32,
    faces: &'static [(usize, &'static str)],
}

static SPECS: [Spec; 2] = [
    Spec { id: 205, like: 151, faces: &[(1, "bp_daylight_detector_inverted_top")] },
    // the wither rose: the rose's cross-model row with its own sprite on every face
    Spec { id: 204, like: 38, faces: &[(0, "bp_wither_rose"), (1, "bp_wither_rose"), (2, "bp_wither_rose"), (3, "bp_wither_rose"), (4, "bp_wither_rose"), (5, "bp_wither_rose")] },
];

/// The row of stained glass (201: glass's, in the translucent pass, one sprite per colour on every face) or of its pane (202: the pane's).
fn stained_row(id: i32, like: i32) -> (i32, BlockRender) {
    let base = table::by_id(like).expect("the vanilla row a backport block copies");
    let mut sprites = base.sprites;
    for (meta, faces) in sprites.iter_mut().enumerate() {
        *faces = [sprite_index(glass_sprite(meta as i32)); 6];
    }
    // render pass 1: the chunk mesher's water layer, drawn after the opaque one, sorted with water and ice (both renderers take the layers of `CompiledChunk`)
    (id, BlockRender { render_type: base.render_type, render_layer: 1, is_cube: base.is_cube, solid_render: base.solid_render, shape: base.shape, sprites })
}

/// The observer's row (203): a stone cube whose faces follow the facing and the pulse in the metadata ([`observer_sprite`]).
fn observer_row() -> (i32, BlockRender) {
    let base = table::by_id(1).expect("stone's row");
    let mut sprites = base.sprites;
    for (meta, faces) in sprites.iter_mut().enumerate() {
        for (face, s) in faces.iter_mut().enumerate() {
            *s = sprite_index(observer_sprite(face, meta as i32));
        }
    }
    (203, BlockRender { render_type: 0, render_layer: 0, is_cube: true, solid_render: true, shape: base.shape, sprites })
}

/// The stonecutter's row (200): a stone cube with the four Bedrock textures ([`stonecutter_sprite`]).
fn stonecutter_row() -> (i32, BlockRender) {
    let base = table::by_id(1).expect("stone's row");
    let mut sprites = base.sprites;
    for (meta, faces) in sprites.iter_mut().enumerate() {
        for (face, s) in faces.iter_mut().enumerate() {
            *s = sprite_index(stonecutter_sprite(face, meta as i32));
        }
    }
    (200, BlockRender { render_type: 0, render_layer: 0, is_cube: true, solid_render: true, shape: base.shape, sprites })
}

fn rows() -> &'static [(i32, BlockRender)] {
    static R: OnceLock<Vec<(i32, BlockRender)>> = OnceLock::new();
    R.get_or_init(|| {
        let mut v: Vec<(i32, BlockRender)> = vec![stonecutter_row(), stained_row(201, 20), stained_row(202, 102), observer_row()];
        v.extend(SPECS.iter().map(|s| {
            let base = table::by_id(s.like).expect("the vanilla row a backport block copies");
            let mut sprites = base.sprites;
            for (face, name) in s.faces {
                for meta in sprites.iter_mut() {
                    meta[*face] = sprite_index(name);
                }
            }
            (s.id, BlockRender { render_type: base.render_type, render_layer: base.render_layer, is_cube: base.is_cube, solid_render: base.solid_render, shape: base.shape, sprites })
        }));
        v
    })
}

/// The render row of a block id: the original's table, else a backport block's. (Every caller that used `block_render_table::by_id` asks this.)
#[inline]
pub fn render(id: i32) -> Option<&'static BlockRender> {
    table::by_id(id)
        .or_else(|| if mc_core::bp_ext::blocks::in_range(id) { rows().iter().find(|r| r.0 == id).map(|r| &r.1) } else { None })
        // (CUSTOM-ART's Easel and Disc Lathe)
        .or_else(|| crate::custom_art_blocks::render(id))
}

/// `(name, vanilla sprite)` of every backport sprite that has no file or switch behind it: the atlas indexes the name as the vanilla sprite of the
/// manifest's fallback, so a block of a world whose switch is off draws as its vanilla look (and a missing file never reaches `missingno`).
pub fn aliases() -> Vec<(&'static str, String)> {
    SPRITES
        .iter()
        .filter_map(|name| {
            let dest = format!("textures/blocks/{name}.png");
            let e = mc_backports::assets::manifest().iter().find(|e| e.dest == dest)?;
            match &e.fallback {
                mc_backports::assets::Fallback::Sprite(s) | mc_backports::assets::Fallback::Tint { sprite: s, .. } => Some((*name, s.clone())),
                _ => None,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------------------------- items

const TINT: [i32; 2] = [0xffffffu32 as i32, 0x0u32 as i32];

/// The inverted daylight detector as an item (the daylight detector's, with another name and its top).
pub static INVERTED_DETECTOR_GUI: ItemGui = ItemGui {
    id: 205,
    meta: 0,
    ench: None,
    rarity: 15,
    glint: false,
    atlas: 0,
    is_3d: true,
    layered: false,
    sprite: [Some("bp_daylight_detector_inverted_top"), None],
    tint: TINT,
    max_size: 64,
    max_damage: 0,
    tooltip: &["\u{e000}tile.bp.invertedDaylightDetector.name\u{e001}\u{e004}"],
};

/// ... and as a 3D block in the hand and in a slot.
pub static INVERTED_DETECTOR_BLOCK_GUI: BlockGui = BlockGui {
    id: 205,
    meta: 0,
    render_type: 0,
    color: 0xffffffu32 as i32,
    bounds: [0.0, 0.0, 0.0, 1.0, 0.375, 1.0],
    sprites_meta: [Some("daylight_detector_side"), Some("bp_daylight_detector_inverted_top"), Some("daylight_detector_side"), Some("daylight_detector_side"), Some("daylight_detector_side"), Some("daylight_detector_side")],
    sprites: [Some("daylight_detector_side"), Some("bp_daylight_detector_inverted_top"), Some("daylight_detector_side"), Some("daylight_detector_side"), Some("daylight_detector_side"), Some("daylight_detector_side")],
};

/// The wither rose as an item: flat, like the rose (a block of the blocks atlas drawn as a sprite).
pub static WITHER_ROSE_GUI: ItemGui = ItemGui {
    id: 204,
    meta: 0,
    ench: None,
    rarity: 15,
    glint: false,
    atlas: 0,
    is_3d: false,
    layered: false,
    sprite: [Some("bp_wither_rose"), None],
    tint: TINT,
    max_size: 64,
    max_damage: 0,
    tooltip: &["\u{e000}tile.bp.witherRose.name\u{e001}\u{e004}"],
};

/// The observer as an item (the eyes on the side that faces the viewer, like a dispenser).
pub static OBSERVER_GUI: ItemGui = ItemGui {
    id: 203,
    meta: 0,
    ench: None,
    rarity: 15,
    glint: false,
    atlas: 0,
    is_3d: true,
    layered: false,
    sprite: [Some("bp_observer_top"), None],
    tint: TINT,
    max_size: 64,
    max_damage: 0,
    tooltip: &["\u{e000}tile.bp.observer.name\u{e001}\u{e004}"],
};

/// ... and as a 3D block in the hand and in a slot.
pub static OBSERVER_BLOCK_GUI: BlockGui = BlockGui {
    id: 203,
    meta: 0,
    render_type: 0,
    color: 0xffffffu32 as i32,
    bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    sprites_meta: [Some("bp_observer_top"), Some("bp_observer_top"), Some("bp_observer_side"), Some("bp_observer_front"), Some("bp_observer_side"), Some("bp_observer_side")],
    sprites: [Some("bp_observer_top"), Some("bp_observer_top"), Some("bp_observer_side"), Some("bp_observer_front"), Some("bp_observer_side"), Some("bp_observer_side")],
};

/// `bp_observer`: the mesher's turn code of face `face` (0 bottom, 1 top, 2 north, 3 south, 4 west, 5 east) of an observer that watches `facing`:
/// [`observer_turn_degrees`] in the mesher's numbering (`*_face_rotation`: 1 for 90, 2 for 270, 3 for 180 degrees; 0 unturned). The mesher's
/// codes 1 and 2 are not the same way round as their degrees, so the codes are not in order.
pub fn observer_face_rotation(facing: i32, face: i32) -> i32 {
    match observer_turn_degrees(facing, face) {
        90 => 1,
        180 => 3,
        270 => 2,
        _ => 0,
    }
}

/// [`observer_face_rotation`] for the six faces of an observer with `facing` (the mesher's per-face rotations, bottom first).
pub fn observer_face_rotations(facing: i32) -> [i32; 6] {
    std::array::from_fn(|face| observer_face_rotation(facing, face as i32))
}

/// The stonecutter as an item (a cube: the top texture, like the other blocks' flat view).
pub static STONECUTTER_GUI: ItemGui = ItemGui {
    id: 200,
    meta: 0,
    ench: None,
    rarity: 15,
    glint: false,
    atlas: 0,
    is_3d: true,
    layered: false,
    sprite: [Some("bp_stonecutter_top"), None],
    tint: TINT,
    max_size: 64,
    max_damage: 0,
    tooltip: &["\u{e000}tile.bp.stonecutter.name\u{e001}\u{e004}"],
};

/// ... and as a 3D block in the hand and in a slot (bottom, top, north, south, west, east).
pub static STONECUTTER_BLOCK_GUI: BlockGui = BlockGui {
    id: 200,
    meta: 0,
    render_type: 0,
    color: 0xffffffu32 as i32,
    bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    sprites_meta: [Some("bp_stonecutter_bottom"), Some("bp_stonecutter_top"), Some("bp_stonecutter_side"), Some("bp_stonecutter_side"), Some("bp_stonecutter_other_side"), Some("bp_stonecutter_other_side")],
    sprites: [Some("bp_stonecutter_bottom"), Some("bp_stonecutter_top"), Some("bp_stonecutter_side"), Some("bp_stonecutter_side"), Some("bp_stonecutter_other_side"), Some("bp_stonecutter_other_side")],
};

/// The stained glass and pane entries, one per colour: `(items of 201, items of 202, blocks of 201)`. Built once; the strings are leaked (32 short ones).
type StainedTables = (Vec<ItemGui>, Vec<ItemGui>, Vec<BlockGui>);

fn stained() -> &'static StainedTables {
    static T: OnceLock<StainedTables> = OnceLock::new();
    T.get_or_init(|| {
        let mut glass = Vec::new();
        let mut panes = Vec::new();
        let mut blocks = Vec::new();
        for meta in 0..16 {
            let sprite = glass_sprite(meta);
            let tip = |key: &str| -> &'static [&'static str] {
                let text: &'static str = Box::leak(format!("\u{e000}tile.bp.{key}.{meta}.name\u{e001}\u{e004}").into_boxed_str());
                Box::leak(vec![text].into_boxed_slice())
            };
            let item = |id: i32, is_3d: bool, key: &str| ItemGui {
                id,
                meta,
                ench: None,
                rarity: 15,
                glint: false,
                atlas: 0,
                is_3d,
                layered: false,
                sprite: [Some(sprite), None],
                tint: TINT,
                max_size: 64,
                max_damage: 0,
                tooltip: tip(key),
            };
            glass.push(item(201, true, "stainedGlass"));
            panes.push(item(202, false, "stainedGlassPane"));
            blocks.push(BlockGui {
                id: 201,
                meta,
                render_type: 0,
                color: 0xffffffu32 as i32,
                bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                sprites_meta: [Some(sprite); 6],
                sprites: [Some(sprite); 6],
            });
        }
        (glass, panes, blocks)
    })
}

/// The item entry of a backport block id and colour (always: an item in an inventory outlives its switch).
pub fn item_gui(id: i32, meta: i32) -> Option<&'static ItemGui> {
    match id {
        205 => Some(&INVERTED_DETECTOR_GUI),
        200 => Some(&STONECUTTER_GUI),
        203 => Some(&OBSERVER_GUI),
        204 => Some(&WITHER_ROSE_GUI),
        201 => stained().0.get((meta & 15) as usize),
        202 => stained().1.get((meta & 15) as usize),
        _ => None,
    }
}

/// The 3D block entry of a backport block id (the stained pane is a flat item, like the glass pane).
pub fn block_gui(id: i32, meta: i32) -> Option<&'static BlockGui> {
    match id {
        205 => Some(&INVERTED_DETECTOR_BLOCK_GUI),
        200 => Some(&STONECUTTER_BLOCK_GUI),
        203 => Some(&OBSERVER_BLOCK_GUI),
        201 => stained().2.get((meta & 15) as usize),
        _ => None,
    }
}

/// English text for the keys of the backport blocks (1.6.4's language file has none).
pub fn lang_default(key: &str) -> Option<&'static str> {
    match key {
        "tile.bp.invertedDaylightDetector.name" => Some("Inverted Daylight Sensor"),
        "tile.bp.observer.name" => Some("Observer"),
        "tile.bp.stonecutter.name" => Some("Stonecutter"),
        "tile.bp.witherRose.name" => Some("Wither Rose"),
        // (`tile.bp.stainedGlass.<colour>.name`, the colour being the metadata)
        _ => {
            let rest = key.strip_prefix("tile.bp.")?.strip_suffix(".name")?;
            let (kind, meta) = rest.rsplit_once('.')?;
            let meta: usize = meta.parse().ok().filter(|m| *m < 16)?;
            match kind {
                "stainedGlass" => Some(mc_core::bp_ext::blocks::GLASS_NAMES[meta]),
                "stainedGlassPane" => Some(mc_core::bp_ext::blocks::PANE_NAMES[meta]),
                _ => None,
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------- creative inventory

/// Where the creative inventory lists a backport block: `(tab, after this entry, block id, how many metadata values)`. Tab 0 is Building Blocks, 1
/// Decorations, 2 Redstone and 5 the search (`item_gui_table::TABS`); a block follows its vanilla sibling, its metadata values in order (the 16 colours).
/// The search tab holds both glass and pane, so the panes follow the glass pane there.
const CREATIVE: [(i32, Entry, i32, i32); 10] = [
    // the stonecutter follows the furnace, beside the crafting table (Decorations has no Functional tab; the search tab too)
    (1, (61, 0, None), 200, 1),
    (5, (61, 0, None), 200, 1),
    // the observer follows the dropper (Redstone tab and search)
    (2, (158, 0, None), 203, 1),
    (5, (158, 0, None), 203, 1),
    (0, (20, 0, None), 201, 16),
    (1, (102, 0, None), 202, 16),
    (5, (20, 0, None), 201, 16),
    (5, (102, 0, None), 202, 16),
    // the wither rose follows the rose (Decorations; the search tab too)
    (1, (38, 0, None), 204, 1),
    (5, (38, 0, None), 204, 1),
];

/// The creative list of `tab` with the backport blocks whose switch is on, each after its vanilla sibling (appended when the sibling is not in the list).
pub fn creative_after(b: Backports, tab: i32, list: &mut Vec<Entry>) {
    for (t, after, id, n) in CREATIVE {
        if t != tab || !mc_core::bp_ext::blocks::in_creative(b, id) {
            continue;
        }
        let at = list.iter().position(|e| *e == after).map_or(list.len(), |i| i + 1);
        for meta in 0..n {
            list.insert(at + meta as usize, (id, meta, None));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_backports::Feature;
    use crate::item_gui_table::Entry;

    #[test]
    fn the_render_row_is_the_detectors_with_the_inverted_top() {
        let (n, i) = (table::by_id(151).unwrap(), render(205).expect("a row for the inverted detector"));
        assert!(table::by_id(205).is_none(), "the generated table is the original's");
        assert_eq!((n.render_type, n.render_layer, n.is_cube, n.solid_render, n.shape), (i.render_type, i.render_layer, i.is_cube, i.solid_render, i.shape));
        for meta in 0..16 {
            assert_eq!(i.sprite(0, meta), Some("daylight_detector_side"));
            assert_eq!(i.sprite(1, meta), Some("bp_daylight_detector_inverted_top"));
            for face in 2..6 {
                assert_eq!(i.sprite(face, meta), n.sprite(face, meta));
            }
        }
        assert!(render(206).is_none() && render(199).is_none());
        assert_eq!(render(151).map(|r| r as *const _), table::by_id(151).map(|r| r as *const _), "a vanilla id is the original's row");
        assert_eq!(sprite_name(SPRITE_BASE + 1), Some("bp_glass_white"));
        assert_eq!(sprite_name(SPRITE_BASE + SPRITES.len() as u16), None);
        assert_eq!(sprite_name(5), None);
    }

    #[test]
    fn every_sprite_of_a_row_is_a_listed_backport_sprite_with_a_manifest_row_and_a_fallback() {
        for r in rows() {
            for meta in &r.1.sprites {
                for &i in meta {
                    if i >= SPRITE_BASE {
                        assert!(sprite_name(i).is_some(), "{i}");
                    }
                }
            }
        }
        let al = aliases();
        assert_eq!(al.len(), SPRITES.len(), "every sprite has a manifest fallback");
        assert_eq!(al[0], ("bp_daylight_detector_inverted_top", "daylight_detector_top".to_string()));
        assert_eq!(al[1], ("bp_glass_white", "glass".to_string()), "without the file stained glass draws as glass");
        assert_eq!(al[17], ("bp_glass_pane_top_white", "glass_pane_top".to_string()));
        assert!(al[1..17].iter().all(|a| a.1 == "glass") && al[17..33].iter().all(|a| a.1 == "glass_pane_top"));
        // every sprite is its own name (the atlas indexes by it) and the manifest holds the real 1.12.2 file of each
        let mut names: Vec<_> = SPRITES.to_vec();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), SPRITES.len());
        for e in mc_backports::assets::entries_for("bp_stained_glass") {
            assert_eq!((e.source, e.version.as_str()), (mc_backports::assets::Source::User, "user"), "the user's own textures");
            assert!(SPRITES.iter().any(|s| e.dest == format!("textures/blocks/{s}.png")), "{}", e.dest);
        }
        // the fallback names a sprite of the vanilla atlas
        assert!(crate::block_render_table::ATLAS_SPRITES.contains(&"daylight_detector_top"));
    }

    #[test]
    fn the_creative_inventory_lists_the_block_after_its_sibling_only_with_the_switch_on() {
        let on = Backports::none().with(Feature::InvertedDetector, true);
        let redstone = crate::item_gui_table::TABS[2].items;
        let mut off = redstone.to_vec();
        creative_after(Backports::none(), 2, &mut off);
        assert_eq!(off, redstone, "off: 1.6.4's list");
        let mut l = redstone.to_vec();
        creative_after(on, 2, &mut l);
        assert_eq!(l, redstone, "the inverted detector is the same item as the normal one: no creative entry");
        let mut search = crate::item_gui_table::SEARCH.to_vec();
        creative_after(on, 5, &mut search);
        assert!(!search.contains(&(205, 0, None)));
        // not in the other tabs
        let mut other = crate::item_gui_table::TABS[0].items.to_vec();
        creative_after(on, 0, &mut other);
        assert_eq!(other.len(), crate::item_gui_table::TABS[0].items.len());
        // only its own switch
        let mut wrong = redstone.to_vec();
        creative_after(Backports::none().with(Feature::Sponge, true), 2, &mut wrong);
        assert_eq!(wrong, redstone);
    }

    #[test]
    fn the_stained_glass_items_are_drawn_in_the_translucent_pass_like_their_blocks() {
        for id in [201, 202] {
            assert_eq!(item_render_pass(id), 1, "{id}");
            assert_eq!(render(id).map(|r| r.render_layer), Some(1), "the block's layer is the item's pass");
        }
        for id in [0, 1, 20, 102, 200, 203, 204, 205] {
            assert_eq!(item_render_pass(id), 0, "{id}");
        }
    }

    #[test]
    fn a_stonecutter_shows_its_side_texture_along_its_facing() {
        let name = |face, meta| stonecutter_sprite(face, meta);
        // facing south / north (0, 2): the side on north and south, the other side on west and east (as before facings)
        for meta in [0, 2] {
            assert_eq!((name(2, meta), name(3, meta), name(4, meta), name(5, meta)), ("bp_stonecutter_side", "bp_stonecutter_side", "bp_stonecutter_other_side", "bp_stonecutter_other_side"));
        }
        // facing west / east (1, 3): turned
        for meta in [1, 3] {
            assert_eq!((name(2, meta), name(3, meta), name(4, meta), name(5, meta)), ("bp_stonecutter_other_side", "bp_stonecutter_other_side", "bp_stonecutter_side", "bp_stonecutter_side"));
        }
        for meta in 0..4 {
            assert_eq!((name(1, meta), name(0, meta)), ("bp_stonecutter_top", "bp_stonecutter_bottom"));
        }
        let row = render(200).unwrap();
        assert_eq!(row.sprite(2, 1), Some("bp_stonecutter_other_side"));
        assert_eq!(row.sprite(4, 1), Some("bp_stonecutter_side"));
        assert_eq!(row.sprite(2, 0), Some("bp_stonecutter_side"));
    }

    #[test]
    fn the_item_has_a_name_a_gui_entry_and_a_3d_block() {
        assert_eq!(item_gui(205, 0).map(|g| g.id), Some(205));
        assert_eq!(block_gui(205, 0).map(|g| g.sprites[1]), Some(Some("bp_daylight_detector_inverted_top")));
        assert!(item_gui(151, 0).is_none() && block_gui(206, 0).is_none());
        let lang = crate::lang::Lang::load(b"");
        assert_eq!(lang.translate("tile.bp.invertedDaylightDetector.name"), "Inverted Daylight Sensor");
        // the pick gives the normal detector (modern: one block with a state)
        assert_eq!(crate::pick_block::pick_item(205, 0), 151);
    }

    #[test]
    fn the_wither_rose_is_a_cross_flower_with_its_own_sprite_a_flat_item_and_a_decorations_entry() {
        let (rose, wr) = (table::by_id(38).unwrap(), render(204).expect("a row for the wither rose"));
        assert!(table::by_id(204).is_none(), "the generated table is the original's");
        assert_eq!((wr.render_type, wr.render_layer, wr.is_cube, wr.solid_render, wr.shape), (rose.render_type, rose.render_layer, rose.is_cube, rose.solid_render, rose.shape));
        assert_eq!(wr.render_type, 1, "the cross model");
        for meta in 0..16 {
            for face in 0..6 {
                assert_eq!(wr.sprite(face, meta), Some("bp_wither_rose"));
            }
        }
        // the fallback without the file is the vanilla rose's sprite (an alias: no new pixels)
        let al = aliases();
        assert_eq!(al.iter().find(|a| a.0 == "bp_wither_rose").cloned(), Some(("bp_wither_rose", "flower_rose".to_string())));
        assert!(crate::block_render_table::ATLAS_SPRITES.contains(&"flower_rose"));
        let e = mc_backports::assets::entries_for("bp_wither_rose").next().expect("a manifest row");
        assert_eq!((e.version.as_str(), e.dest.as_str()), ("1.21.7", "textures/blocks/bp_wither_rose.png"));
        // the item is flat, with a name
        let g = item_gui(204, 0).unwrap();
        assert_eq!((g.id, g.is_3d, g.sprite[0]), (204, false, Some("bp_wither_rose")));
        assert!(block_gui(204, 0).is_none());
        assert_eq!(lang_default("tile.bp.witherRose.name"), Some("Wither Rose"));
        assert_eq!(crate::pick_block::pick_item(204, 0), 204);
        // creative: Decorations and the search tab, right after the rose; nowhere with the switch off
        let on = Backports::none().with(Feature::WitherRose, true);
        let mut deco = crate::item_gui_table::TABS[1].items.to_vec();
        creative_after(Backports::none(), 1, &mut deco);
        assert_eq!(deco, crate::item_gui_table::TABS[1].items);
        creative_after(on, 1, &mut deco);
        let at = deco.iter().position(|e| *e == (38, 0, None)).unwrap();
        assert_eq!(deco[at + 1], (204, 0, None));
        assert_eq!(deco.len(), crate::item_gui_table::TABS[1].items.len() + 1);
        let mut search = crate::item_gui_table::SEARCH.to_vec();
        creative_after(on, 5, &mut search);
        assert_eq!(search.iter().filter(|e| e.0 == 204).count(), 1);
        let lang = crate::lang::Lang::load(b"");
        let stack = crate::item_render::stack_of(&(204, 0, None));
        assert!(crate::item_render::gui(&stack).is_some());
        assert_eq!(crate::item_render::hover_name(&stack, &lang), "Wither Rose");
        // a flower pot's wither rose is the pot's plant (metadata 12)
        assert_eq!(mc_core::world::World::flower_pot_metadata(&mc_core::item::ItemStack::new(204, 1, 0)), 12);
    }

    #[test]
    fn the_opaque_glass_names_follow_the_colours_and_have_manifest_rows() {
        assert_eq!(glass_opaque_sprite(0), "bp_glass_white_opaque");
        assert_eq!(glass_opaque_sprite(8), "bp_glass_silver_opaque", "light grey is `silver`, the user's file is light_gray");
        assert_eq!(glass_opaque_sprite(16 + 15), "bp_glass_black_opaque");
        for m in 0..16 {
            let s = glass_opaque_sprite(m);
            let row = mc_backports::assets::manifest().iter().find(|e| e.dest == format!("textures/blocks/{s}.png")).unwrap_or_else(|| panic!("{s}"));
            assert!(row.path.ends_with("_stained_glass_opaque.png"), "{}", row.path);
        }
        // the sponge's two files are the user's too
        for (dest, file) in [("textures/blocks/bp_sponge.png", "sponge.png"), ("textures/blocks/bp_sponge_wet.png", "wet_sponge.png")] {
            let e = mc_backports::assets::manifest().iter().find(|e| e.dest == dest).unwrap();
            assert_eq!((e.source, e.path.as_str()), (mc_backports::assets::Source::User, file));
        }
    }

    #[test]
    fn stained_glass_has_a_translucent_row_with_the_sprite_of_its_colour_on_every_face() {
        let (g, p) = (render(201).expect("a row for stained glass"), render(202).expect("a row for the stained pane"));
        let (glass, pane) = (table::by_id(20).unwrap(), table::by_id(102).unwrap());
        // the render pass is the translucent one (the chunk mesher's water / ice layer: both renderers draw `CompiledChunk`'s second layer after the opaque one)
        assert_eq!((g.render_layer, p.render_layer), (1, 1));
        assert_eq!((glass.render_layer, pane.render_layer), (0, 0), "the vanilla rows keep pass 0");
        assert_eq!((g.render_type, g.is_cube, g.solid_render, g.shape), (glass.render_type, glass.is_cube, glass.solid_render, glass.shape));
        assert_eq!((p.render_type, p.is_cube, p.solid_render, p.shape), (pane.render_type, pane.is_cube, pane.solid_render, pane.shape));
        assert!(table::by_id(201).is_none() && table::by_id(202).is_none(), "the generated table is the original's");
        for meta in 0..16 {
            for face in 0..6 {
                assert_eq!(g.sprite(face, meta), Some(glass_sprite(meta)));
                assert_eq!(p.sprite(face, meta), Some(glass_sprite(meta)));
            }
            assert_eq!(pane_top_sprite(meta), SPRITES[17 + meta as usize]);
        }
        assert_eq!(glass_sprite(0), "bp_glass_white");
        assert_eq!(glass_sprite(8), "bp_glass_silver", "light grey is `silver` in 1.12.2");
        assert_eq!(glass_sprite(14), "bp_glass_red");
        assert_eq!(glass_sprite(16 + 15), "bp_glass_black", "the low four bits");
        assert_eq!(pane_top_sprite(3), "bp_glass_pane_top_light_blue");
    }

    #[test]
    fn the_creative_inventory_lists_16_stained_glass_and_16_panes_beside_their_vanilla_blocks() {
        let on = Backports::none().with(Feature::StainedGlass, true);
        let tabs = &crate::item_gui_table::TABS;
        let count = |l: &[Entry], id: i32| l.iter().filter(|e| e.0 == id).count();
        // off: 1.6.4's lists
        for tab in [0, 1, 5] {
            let base: Vec<Entry> = if tab == 5 { crate::item_gui_table::SEARCH.to_vec() } else { tabs[tab as usize].items.to_vec() };
            let mut l = base.clone();
            creative_after(Backports::none(), tab, &mut l);
            assert_eq!(l, base);
            let mut other = base.clone();
            creative_after(Backports::none().with(Feature::Sponge, true), tab, &mut other);
            assert_eq!(other, base, "another switch");
        }
        // Building Blocks: the 16 colours in order right after the glass
        let mut building = tabs[0].items.to_vec();
        creative_after(on, 0, &mut building);
        let at = building.iter().position(|e| *e == (20, 0, None)).unwrap();
        for meta in 0..16 {
            assert_eq!(building[at + 1 + meta as usize], (201, meta, None));
        }
        assert_eq!(count(&building, 201), 16);
        assert_eq!(building.len(), tabs[0].items.len() + 16);
        // Decorations: the panes after the glass pane
        let mut deco = tabs[1].items.to_vec();
        creative_after(on, 1, &mut deco);
        let at = deco.iter().position(|e| *e == (102, 0, None)).unwrap();
        assert!((0..16).all(|m| deco[at + 1 + m as usize] == (202, m, None)));
        assert_eq!((count(&deco, 202), count(&deco, 201)), (16, 0));
        // the search tab has all 32
        let mut search = crate::item_gui_table::SEARCH.to_vec();
        creative_after(on, 5, &mut search);
        assert_eq!((count(&search, 201), count(&search, 202)), (16, 16));
        assert_eq!(search.len(), crate::item_gui_table::SEARCH.len() + 32);
        // across the whole creative inventory (every tab once): 32 entries of the two blocks
        let mut all = 0;
        for tab in [0, 1, 5] {
            let mut l = if tab == 5 { crate::item_gui_table::SEARCH.to_vec() } else { tabs[tab as usize].items.to_vec() };
            creative_after(on, tab, &mut l);
            all += l.iter().filter(|e| e.0 == 201 || e.0 == 202).count();
        }
        assert_eq!(all, 64, "16 + 16 in a tab and again in the search");
        // every entry has a GUI entry with its own name
        let lang = crate::lang::Lang::load(b"");
        for e in search.iter().filter(|e| e.0 == 201 || e.0 == 202) {
            let stack = crate::item_render::stack_of(e);
            assert!(crate::item_render::gui(&stack).is_some(), "{e:?}");
            let name = crate::item_render::hover_name(&stack, &lang);
            let want = mc_core::bp_ext::blocks::display_name_meta(e.0, e.1).unwrap();
            assert_eq!(name, want, "{e:?}");
        }
        assert_eq!(crate::item_render::hover_name(&crate::item_render::stack_of(&(201, 14, None)), &lang), "Red Stained Glass");
        assert_eq!(crate::item_render::hover_name(&crate::item_render::stack_of(&(202, 8, None)), &lang), "Light Gray Stained Glass Pane");
    }

    #[test]
    fn the_stained_items_draw_with_the_sprite_of_their_colour_the_pane_flat_and_the_glass_as_a_cube() {
        for meta in 0..16 {
            let (g, p) = (item_gui(201, meta).unwrap(), item_gui(202, meta).unwrap());
            assert_eq!((g.id, g.meta, g.is_3d, g.sprite[0]), (201, meta, true, Some(glass_sprite(meta))));
            assert_eq!((p.id, p.meta, p.is_3d, p.sprite[0]), (202, meta, false, Some(glass_sprite(meta))), "a flat item like the glass pane");
            let b = block_gui(201, meta).unwrap();
            assert_eq!((b.id, b.meta, b.sprites[0], b.sprites[5]), (201, meta, Some(glass_sprite(meta)), Some(glass_sprite(meta))));
            // the same entries come out of the client's item path
            let stack = crate::item_render::stack_of(&(201, meta, None));
            assert_eq!(crate::item_render::gui(&stack).map(|g| g.meta), Some(meta));
            assert_eq!(crate::item_render::block_gui(201, meta).map(|g| g.meta), Some(meta));
        }
        assert!(block_gui(202, 0).is_none(), "the pane item is flat");
        assert!(item_gui(201, 17).is_some(), "a damage past 15 reads the low four bits");
        assert_eq!(lang_default("tile.bp.stainedGlass.14.name"), Some("Red Stained Glass"));
        assert_eq!(lang_default("tile.bp.stainedGlassPane.0.name"), Some("White Stained Glass Pane"));
        assert_eq!(lang_default("tile.bp.stainedGlass.16.name"), None);
        assert_eq!(lang_default("tile.bp.stainedGlass.x.name"), None);
        assert_eq!(lang_default("tile.bp.other.3.name"), None);
        // the pick gives the stained item itself (id and colour)
        assert_eq!(crate::pick_block::pick_item(201, 7), 201);
    }
    #[test]
    fn the_observer_row_puts_the_eyes_on_the_watched_side_and_the_output_on_the_opposite_one_lit_while_pulsing() {
        let r = render(203).expect("a row for the observer");
        assert!(table::by_id(203).is_none(), "the generated table is the original's");
        assert_eq!((r.render_type, r.render_layer, r.is_cube, r.solid_render, r.shape), (0, 0, true, true, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]));
        // every facing, off and pulsing (metadata bit 8): face 0 bottom, 1 top, 2 north, 3 south, 4 west, 5 east. The front is on the watched
        // face and the back opposite; the top texture is on the faces the model's up and down land on (north / south for a vertical observer,
        // down / up for a sideways one), the side texture on the rest
        for facing in 0..6usize {
            let opposite = facing ^ 1;
            for lit in [false, true] {
                let meta = facing as i32 | if lit { 8 } else { 0 };
                for face in 0..6usize {
                    let top = if facing < 2 { face == 2 || face == 3 } else { face < 2 };
                    let want = if face == facing {
                        "bp_observer_front"
                    } else if face == opposite {
                        if lit { "bp_observer_back_on" } else { "bp_observer_back" }
                    } else if top {
                        "bp_observer_top"
                    } else {
                        "bp_observer_side"
                    };
                    assert_eq!(r.sprite(face as i32, meta), Some(want), "facing {facing} lit {lit} face {face}");
                }
            }
        }
        // a north-watching observer: eyes north, output south, the top texture above and below, the side texture east and west
        assert_eq!([0, 1, 2, 3, 4, 5].map(|f| r.sprite(f, 2).unwrap()), ["bp_observer_top", "bp_observer_top", "bp_observer_front", "bp_observer_back", "bp_observer_side", "bp_observer_side"]);
        // a stray metadata (6, 7) does not index out of anything
        for meta in [6, 7, 14, 15] {
            assert!((0..6).all(|f| r.sprite(f, meta).is_some()));
        }
        // the five textures are in the manifest with the observer's switch, the 1.13.2 ones, and have a vanilla fallback alias
        let files: Vec<_> = mc_backports::assets::entries_for("bp_observer").map(|e| (e.dest.clone(), e.version.clone())).collect();
        assert_eq!(files.len(), 5);
        for n in ["front", "back", "back_on", "side", "top"] {
            assert!(files.contains(&(format!("textures/blocks/bp_observer_{n}.png"), "1.13.2".to_string())), "{n}");
        }
        let al = aliases();
        let of = |n: &str| al.iter().find(|a| a.0 == n).map(|a| a.1.clone());
        assert_eq!(of("bp_observer_front").as_deref(), Some("dispenser_front_horizontal"));
        for (_, target) in al.iter().filter(|a| a.0.starts_with("bp_observer")) {
            assert!(crate::block_render_table::ATLAS_SPRITES.contains(&target.as_str()), "{target} is a sprite of the vanilla atlas");
        }
    }

    #[test]
    fn the_observer_faces_take_the_whole_model_turn_for_all_six_facings() {
        // Rules: the modern `blockstates/observer.json` turns one model per facing - north none, east y 90, south y 180, west y 270, down x 90,
        // up x 270 - and the model is front = north, back = south, top = up and down, sides = east and west. `uvlock` is off, so each texture
        // turns with its face: a y turn carries north -> east -> south -> west (clockwise seen from above), an x 90 turn carries north -> down ->
        // south -> up -> north. Each entry is (texture, degrees clockwise seen from outside) for the world faces down, up, north, south, west, east.
        let r = render(203).expect("a row for the observer");
        // The arrow points to the back (the modern `up` face has `uv [0, 16, 16, 0]`, so the texture's top edge is at the model's south on top and
        // bottom). 6 and 7 are a vertical observer placed looking east / west: the model of down / up turned a quarter about the vertical axis.
        let want: [[(&str, i32); 6]; 8] = [
            // down (x 90): the front faces down, the back up, the arrow runs up the north and south faces, the sides turn 270 / 90
            [("bp_observer_front", 0), ("bp_observer_back", 0), ("bp_observer_top", 0), ("bp_observer_top", 0), ("bp_observer_side", 270), ("bp_observer_side", 90)],
            // up (x 270): the front faces up, the arrow runs down the north and south faces
            [("bp_observer_back", 180), ("bp_observer_front", 180), ("bp_observer_top", 180), ("bp_observer_top", 180), ("bp_observer_side", 90), ("bp_observer_side", 270)],
            // north (none): the arrow runs south (the back) on the top and bottom
            [("bp_observer_top", 180), ("bp_observer_top", 180), ("bp_observer_front", 0), ("bp_observer_back", 0), ("bp_observer_side", 0), ("bp_observer_side", 0)],
            // south (y 180): the arrow runs north
            [("bp_observer_top", 0), ("bp_observer_top", 0), ("bp_observer_back", 0), ("bp_observer_front", 0), ("bp_observer_side", 0), ("bp_observer_side", 0)],
            // west (y 270): the arrow runs east
            [("bp_observer_top", 270), ("bp_observer_top", 90), ("bp_observer_side", 0), ("bp_observer_side", 0), ("bp_observer_front", 0), ("bp_observer_back", 0)],
            // east (y 90): the arrow runs west
            [("bp_observer_top", 90), ("bp_observer_top", 270), ("bp_observer_side", 0), ("bp_observer_side", 0), ("bp_observer_back", 0), ("bp_observer_front", 0)],
            // down, placed looking east / west: the arrow runs up the west and east faces, the north and south ones carry the sides
            [("bp_observer_front", 270), ("bp_observer_back", 90), ("bp_observer_side", 270), ("bp_observer_side", 90), ("bp_observer_top", 0), ("bp_observer_top", 0)],
            // up, placed looking east / west: the arrow runs down the west and east faces
            [("bp_observer_back", 90), ("bp_observer_front", 270), ("bp_observer_side", 90), ("bp_observer_side", 270), ("bp_observer_top", 180), ("bp_observer_top", 180)],
        ];
        // the mesher's codes: 90 -> 1, 270 -> 2, 180 -> 3 (`tesselate_*_face` branch on them)
        let code = |deg: i32| match deg {
            90 => 1,
            180 => 3,
            270 => 2,
            _ => 0,
        };
        for facing in 0..8i32 {
            let rotations = super::observer_face_rotations(facing);
            for face in 0..6usize {
                let (tex, deg) = want[facing as usize][face];
                assert_eq!(r.sprite(face as i32, facing), Some(tex), "facing {facing} face {face}");
                assert_eq!(super::observer_turn_degrees(facing, face as i32), deg, "facing {facing} face {face}");
                assert_eq!(rotations[face], code(deg), "the mesher's code, facing {facing} face {face}");
            }
            // the lit back keeps its turn
            for (face, &(tex, _)) in want[facing as usize].iter().enumerate() {
                let lit = if tex == "bp_observer_back" { "bp_observer_back_on" } else { tex };
                assert_eq!(r.sprite(face as i32, facing | 8), Some(lit), "lit, facing {facing} face {face}");
            }
        }
    }

    /// The world direction (as a step) the texture's top edge points to on world face `face` (0 bottom, 1 top, 2 north, 3 south, 4 west, 5 east) after
    /// `deg` degrees clockwise seen from outside: a face's unturned texture has its top edge up (north on the top and bottom faces), and the viewer's
    /// right is `looking x up`.
    fn texture_top(face: usize, deg: i32) -> [i32; 3] {
        let (up, right) = match face {
            0 => ([0, 0, -1], [-1, 0, 0]),
            1 => ([0, 0, -1], [1, 0, 0]),
            2 => ([0, 1, 0], [-1, 0, 0]),
            3 => ([0, 1, 0], [1, 0, 0]),
            4 => ([0, 1, 0], [0, 0, 1]),
            _ => ([0, 1, 0], [0, 0, -1]),
        };
        let neg = |v: [i32; 3]| v.map(|c| -c);
        match deg.rem_euclid(360) / 90 {
            0 => up,
            1 => right,
            2 => neg(up),
            _ => neg(right),
        }
    }

    #[test]
    fn the_observer_arrow_points_to_the_back_for_every_facing_and_placement() {
        // the step of each facing: down, up, north, south, west, east
        let step: [[i32; 3]; 6] = [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]];
        let r = render(203).expect("a row for the observer");
        for meta in 0..8i32 {
            let facing = mc_core::bp_ext::blocks::observer_facing(meta) as usize;
            let back = step[facing].map(|c| -c);
            let arrows: Vec<usize> = (0..6usize).filter(|&f| r.sprite(f as i32, meta) == Some("bp_observer_top")).collect();
            assert_eq!(arrows.len(), 2, "meta {meta}: two arrow faces");
            for f in arrows {
                assert_eq!(texture_top(f, super::observer_turn_degrees(meta, f as i32)), back, "meta {meta} face {f}: the arrow runs towards the back");
            }
            // the arrow faces are the two across the facing, along the placement axis: vertical observers have them north / south, or west / east (6, 7)
            let across: Vec<usize> = (0..6usize).filter(|&f| r.sprite(f as i32, meta) == Some("bp_observer_top")).collect();
            let want: &[usize] = match meta {
                0 | 1 => &[2, 3],
                6 | 7 => &[4, 5],
                2 | 3 => &[0, 1],
                _ => &[0, 1],
            };
            assert_eq!(across, want, "meta {meta}");
        }
    }

    #[test]
    fn the_observer_item_is_named_listed_after_the_dropper_and_draws_as_a_cube() {
        let on = Backports::none().with(Feature::Observer, true);
        let redstone = crate::item_gui_table::TABS[2].items;
        let mut off = redstone.to_vec();
        creative_after(Backports::none(), 2, &mut off);
        assert_eq!(off, redstone, "off: 1.6.4's list");
        let mut l = redstone.to_vec();
        creative_after(on, 2, &mut l);
        let at = l.iter().position(|e| *e == (158, 0, None)).unwrap();
        assert_eq!(l[at + 1], (203, 0, None), "after the dropper");
        assert_eq!(l.len(), redstone.len() + 1);
        let mut search = crate::item_gui_table::SEARCH.to_vec();
        creative_after(on, 5, &mut search);
        assert!(search.contains(&(203, 0, None)));
        let g = item_gui(203, 0).expect("an item entry");
        assert_eq!((g.id, g.is_3d), (203, true));
        assert_eq!(block_gui(203, 0).map(|b| b.sprites_meta[3]), Some(Some("bp_observer_front")));
        let lang = crate::lang::Lang::load(b"");
        assert_eq!(lang.translate("tile.bp.observer.name"), "Observer");
        let stack = crate::item_render::stack_of(&(203, 0, None));
        assert!(crate::item_render::gui(&stack).is_some());
        assert_eq!(crate::item_render::hover_name(&stack, &lang), "Observer");
        // the pick gives the observer itself, whatever its facing
        assert_eq!(crate::pick_block::pick_item(203, 5), 203);
    }

    #[test]
    fn the_stonecutter_row_is_the_classic_bedrock_cube_with_its_four_textures_and_a_vanilla_fallback() {
        let r = render(200).expect("a row for the stonecutter");
        assert!(table::by_id(200).is_none(), "the generated table is the original's");
        assert_eq!((r.render_type, r.render_layer, r.is_cube, r.solid_render, r.shape), (0, 0, true, true, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]));
        // bottom, top, and the side on the faces along the facing: north / south for the even metadata (0 south, 2 north), west / east for the odd ones
        for meta in 0..16 {
            let (z, x) = ("bp_stonecutter_side", "bp_stonecutter_other_side");
            let (z, x) = if meta & 1 == 0 { (z, x) } else { (x, z) };
            assert_eq!([0, 1, 2, 3, 4, 5].map(|f| r.sprite(f, meta).unwrap()), ["bp_stonecutter_bottom", "bp_stonecutter_top", z, z, x, x], "meta {meta}");
        }
        // the manifest: the four block textures from the Bedrock samples, each with a vanilla sprite as the fallback (an alias: no new pixels)
        let blocks: Vec<_> = mc_backports::assets::entries_for("bp_stonecutter").filter(|e| e.dest.starts_with("textures/blocks/")).collect();
        assert_eq!(blocks.len(), 4);
        assert!(blocks.iter().all(|e| e.version.starts_with('v')), "bedrock-samples, not a Java jar");
        let al = aliases();
        for n in ["top", "side", "other_side", "bottom"] {
            let target = al.iter().find(|a| a.0 == format!("bp_stonecutter_{n}")).map(|a| a.1.clone()).expect("a fallback");
            assert!(crate::block_render_table::ATLAS_SPRITES.contains(&target.as_str()), "{target}");
        }
        // the menu's panel and sprites are in the manifest too (read by the screen, not stitched)
        let gui: Vec<_> = mc_backports::assets::entries_for("bp_stonecutter").filter(|e| e.dest.starts_with("textures/gui/")).map(|e| e.dest.clone()).collect();
        for f in [crate::container_screens::stonecutter::PANEL, "textures/gui/bp_stonecutter_recipe.png", "textures/gui/bp_stonecutter_scroller.png", "textures/gui/bp_stonecutter_scroller_disabled.png"] {
            assert!(gui.iter().any(|g| g == f), "{f}");
        }
    }

    #[test]
    fn the_stonecutter_item_is_named_a_cube_and_listed_in_decorations_after_the_furnace() {
        let on = Backports::none().with(Feature::Stonecutter, true);
        let deco = crate::item_gui_table::TABS[1].items;
        let mut off = deco.to_vec();
        creative_after(Backports::none(), 1, &mut off);
        assert_eq!(off, deco, "off: 1.6.4's list");
        let mut l = deco.to_vec();
        creative_after(on, 1, &mut l);
        let at = l.iter().position(|e| *e == (61, 0, None)).unwrap();
        assert_eq!(l[at + 1], (200, 0, None), "right after the furnace, beside the crafting table");
        assert_eq!(l.len(), deco.len() + 1);
        assert!(l.iter().position(|e| *e == (58, 0, None)).unwrap() < at, "the crafting table is before it");
        let mut search = crate::item_gui_table::SEARCH.to_vec();
        creative_after(on, 5, &mut search);
        assert_eq!(search.iter().filter(|e| e.0 == 200).count(), 1);
        // not in the other tabs, not for another switch
        let mut other = crate::item_gui_table::TABS[0].items.to_vec();
        creative_after(on, 0, &mut other);
        assert!(!other.iter().any(|e| e.0 == 200));
        let mut wrong = deco.to_vec();
        creative_after(Backports::none().with(Feature::Observer, true), 1, &mut wrong);
        assert!(!wrong.iter().any(|e| e.0 == 200));
        let g = item_gui(200, 0).expect("an item entry");
        assert_eq!((g.id, g.is_3d), (200, true));
        assert_eq!(block_gui(200, 0).map(|b| (b.sprites[1], b.sprites[2], b.sprites[4])), Some((Some("bp_stonecutter_top"), Some("bp_stonecutter_side"), Some("bp_stonecutter_other_side"))));
        let lang = crate::lang::Lang::load(b"");
        let stack = crate::item_render::stack_of(&(200, 0, None));
        assert!(crate::item_render::gui(&stack).is_some());
        assert_eq!(crate::item_render::hover_name(&stack, &lang), "Stonecutter");
        assert_eq!(crate::pick_block::pick_item(200, 0), 200);
    }
}
