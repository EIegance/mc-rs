//! The VOX workstation and village blocks on the client (VOX WP-B; the game side is `mc_core::bp_ext::vox_blocks`): how each is drawn (its render row and its faces),
//! how its item looks in a slot and in the hand, where the creative inventory lists it and what it is called. The textures are the user's own
//! (`vendor-private/textures/`, the manifest's `vox_*` sprites, [`crate::backport_blocks::SPRITES`] from [`SPRITE_FIRST`] on); a block whose texture file is
//! missing, or whose switch (`bp_vox_blocks`) is off, draws with the manifest's vanilla fallback sprite.
//!
//! Faces: the blocks with a front ([`mc_core::bp_ext::vox_blocks::has_front`]) face the player like the stonecutter - metadata 0..=3 is the way the front looks
//! (0 south, 1 west, 2 north, 3 east). The barrel turns as a whole (metadata 0..=5 the side of its opening, bit 8 open). The kiln is the cauldron's model
//! (`render_type` 24) with the user's flat top, and its lava is drawn by `BlockRenderer::tesselate_cauldron`.

use crate::backport_blocks::sprite_index;
use crate::block_render_table::{self as table, BlockRender, SPRITE_NAMES};
use crate::item_gui_table::{BlockGui, Entry, ItemGui};
use mc_backports::Backports;
use mc_core::bp_ext::vox_blocks as vox;
use std::sync::OnceLock;

/// The index of the first VOX sprite in [`crate::backport_blocks::SPRITES`] (a test pins it to the manifest).
#[cfg(test)]
pub const SPRITE_FIRST: usize = 43;

/// One face's picture: a sprite of the user's textures or one of 1.6.4's.
#[derive(Clone, Copy)]
enum Spr {
    User(&'static str),
    Vanilla(&'static str),
}

impl Spr {
    fn name(self) -> &'static str {
        match self {
            Spr::User(n) | Spr::Vanilla(n) => n,
        }
    }

    fn index(self) -> u16 {
        match self {
            Spr::User(n) => sprite_index(n),
            Spr::Vanilla(n) => SPRITE_NAMES.iter().position(|s| *s == n).unwrap_or_else(|| panic!("{n} is not a sprite of the block table")) as u16,
        }
    }
}

/// The look of a cube block: the top, the bottom, the front (the face the block looks at), the back (opposite) and the other four sides.
struct Look {
    id: i32,
    /// The key of the English name (`tile.vox.<key>.name`) and the name.
    key: &'static str,
    name: &'static str,
    top: Spr,
    bottom: Spr,
    front: Spr,
    back: Spr,
    side: Spr,
}

use Spr::{User as U, Vanilla as V};

const LOOKS: [Look; 8] = [
    Look { id: vox::COMPOSTER, key: "composter", name: "Composter", top: U("vox_composter_top"), bottom: U("vox_composter_bottom"), front: U("vox_composter_side"), back: U("vox_composter_side"), side: U("vox_composter_side") },
    Look { id: vox::BUTCHER_BLOCK, key: "butcherBlock", name: "Butcher Block", top: U("vox_butcher_top"), bottom: U("vox_butcher_bottom"), front: U("vox_butcher_front"), back: U("vox_butcher_front"), side: U("vox_butcher_side") },
    Look { id: vox::CARTOGRAPHY_TABLE, key: "cartographyTable", name: "Cartography Table", top: U("vox_carto_top"), bottom: V("planks_oak"), front: U("vox_carto_north"), back: U("vox_carto_south"), side: U("vox_carto_side") },
    Look { id: vox::FLETCHING_TABLE, key: "fletchingTable", name: "Fletching Table", top: U("vox_fletching_top"), bottom: V("planks_oak"), front: U("vox_fletching_front"), back: U("vox_fletching_front"), side: U("vox_fletching_side") },
    Look { id: vox::LOOM, key: "loom", name: "Loom", top: U("vox_loom_top"), bottom: U("vox_loom_bottom"), front: U("vox_loom_front"), back: U("vox_loom_side"), side: U("vox_loom_side") },
    Look { id: vox::GRINDSTONE, key: "grindstone", name: "Grindstone", top: U("vox_grindstone_top"), bottom: U("vox_grindstone_bottom"), front: U("vox_grindstone_front"), back: U("vox_grindstone_front"), side: U("vox_grindstone_side") },
    Look { id: vox::SMITHING_TABLE, key: "smithingTable", name: "Smithing Table", top: U("vox_smithing_top"), bottom: U("vox_smithing_bottom"), front: U("vox_smithing_front"), back: U("vox_smithing_front"), side: U("vox_smithing_side") },
    // (no textures of the user's yet: a desk of crafting-table wood with a bookshelf front; a post of spruce logs)
    Look { id: vox::LEDGER, key: "ledger", name: "Ledger", top: V("crafting_table_top"), bottom: V("planks_spruce"), front: V("bookshelf"), back: V("planks_spruce"), side: V("planks_spruce") },
];

const GUARD_POST: Look = Look { id: vox::GUARD_POST, key: "guardPost", name: "Guard Post", top: V("log_spruce_top"), bottom: V("log_spruce_top"), front: V("log_spruce"), back: V("log_spruce"), side: V("log_spruce") };

/// The faces a front of metadata 0..=3 looks at: south, west, north, east (the yaw quarters' order).
const FRONT_FACE: [usize; 4] = [3, 4, 2, 5];
/// The opposite of each face (0 bottom, 1 top, 2 north, 3 south, 4 west, 5 east).
const OPPOSITE: [usize; 6] = [1, 0, 3, 2, 5, 4];

fn all_looks() -> impl Iterator<Item = &'static Look> {
    LOOKS.iter().chain(std::iter::once(&GUARD_POST))
}

/// The sprite of face `face` (0 bottom, 1 top, 2 north, 3 south, 4 west, 5 east) of a cube block with metadata `meta`.
fn cube_sprite(l: &Look, face: usize, meta: i32) -> Spr {
    match face {
        1 => l.top,
        0 => l.bottom,
        _ if !vox::has_front(l.id) => l.side,
        _ => {
            let front = FRONT_FACE[(meta & 3) as usize];
            if face == front {
                l.front
            } else if face == OPPOSITE[front] {
                l.back
            } else {
                l.side
            }
        }
    }
}

/// The sprite of face `face` of a barrel with metadata `meta`: the opening on the side it faces (the open one while a player has it open), the back on the
/// opposite side, the staves on the four others.
pub fn barrel_sprite(face: usize, meta: i32) -> &'static str {
    let facing = vox::barrel_facing(meta);
    if facing > 5 {
        return "vox_barrel_side";
    }
    let facing = facing as usize;
    if face == facing {
        if vox::barrel_open(meta) { "vox_barrel_front_open" } else { "vox_barrel_front" }
    } else if face == OPPOSITE[facing] {
        "vox_barrel_back"
    } else {
        "vox_barrel_side"
    }
}

/// The turn of each face of a barrel that faces `facing`, as the mesher's rotation codes (0 none, 1 a quarter, 2 a quarter the other way): the staves' grain
/// runs along the barrel's axis, so on a barrel lying north-south the west and east faces turn, and on one lying east-west the faces round it do. Bottom, top,
/// north, south, west, east.
///
/// The two quarter turns are not interchangeable: the iron hoops are not centred in the texture (a light edge, a dark one), so the four faces round the axis
/// must all carry the texture's v (the hoop's profile) in the SAME direction along the axis, or the hoops break at the edges. Measured from the mesher's
/// vertex tables (a full cube): the top face's code 1 runs v towards -x and its code 0 towards +z; the bottom's code 1 towards +x, 2 towards -x, 0 towards +z;
/// north's 1 towards +x, 2 towards -x; south's 1 towards -x; the west face (which reads the "east" code, a vanilla quirk) 1 towards -z, 2 towards +z; the east
/// face 1 towards +z. So v runs towards +z on a barrel lying north-south and towards -x on one lying east-west.
pub fn barrel_face_rotations(facing: i32) -> [i32; 6] {
    match facing & 7 {
        2 | 3 => [0, 0, 0, 0, 2, 1],
        4 | 5 => [2, 1, 2, 1, 0, 0],
        _ => [0; 6],
    }
}

/// The turn of the top face of a block with metadata `meta`, as the mesher's rotation code (0..=3; the codes' "up" of the texture, read off
/// `tesselate_top_face`: 0 north, 1 east, 2 west, 3 south): the loom's top has its threads running out to the texture's upper edge, which must meet the front
/// face's upper edge, so the texture's up points at the way the front looks (meta 0 south, 1 west, 2 north, 3 east). The grindstone's top does the same
/// (its top layer faces the player). 0 (no turn) for every other block.
pub fn top_rotation(id: i32, meta: i32) -> i32 {
    if id != vox::LOOM && id != vox::GRINDSTONE {
        return 0;
    }
    [3, 2, 0, 1][(meta & 3) as usize]
}

fn cube_row(base: &BlockRender, face_of: impl Fn(usize, i32) -> u16) -> BlockRender {
    let mut sprites = base.sprites;
    for (meta, faces) in sprites.iter_mut().enumerate() {
        for (face, s) in faces.iter_mut().enumerate() {
            *s = face_of(face, meta as i32);
        }
    }
    BlockRender { render_type: 0, render_layer: 0, is_cube: true, solid_render: true, shape: base.shape, sprites }
}

/// The kiln's row (208): the cauldron's row (render type 24, not a cube, the sides, the bottom) with the user's flat top.
fn kiln_row() -> (i32, BlockRender) {
    let base = table::by_id(118).expect("the cauldron's row");
    let mut sprites = base.sprites;
    for faces in sprites.iter_mut() {
        faces[1] = sprite_index("vox_kiln_top");
    }
    (vox::KILN, BlockRender { render_type: base.render_type, render_layer: base.render_layer, is_cube: base.is_cube, solid_render: base.solid_render, shape: base.shape, sprites })
}

/// The bell's two boxes (render type 40, drawn by `BlockRenderer::tesselate_bell` and by `item_render`): the flared lip (8x2x8 pixels) and the body on it (6x7x6),
/// each as `(uv bounds, offset)`. The bounds are the box the mesher crops the sprite by, chosen to be exactly the pixels of the modern block textures (the
/// opaque corner of each 16x16 file: the top and the bottom 8x8, the side 8 wide with the lip in rows 7..9 and the body, 6 wide, in rows 0..7); the offset moves the
/// drawn box from there to its place (the lip's pixels 4..12 across and 0..2 up, the body's 5..11 across and 2..9 up).
pub const BELL_PARTS: [([f64; 6], (f64, f64, f64)); 2] = [
    ([0.0, 7.0 / 16.0, 0.0, 0.5, 9.0 / 16.0, 0.5], (0.25, -7.0 / 16.0, 0.25)),
    ([1.0 / 16.0, 9.0 / 16.0, 1.0 / 16.0, 7.0 / 16.0, 1.0, 7.0 / 16.0], (0.25, -7.0 / 16.0, 0.25)),
];

/// The bell's row (216): a part-cube drawn by its own routine (render type 0 with the id, see `tesselate_in_world`), not a cube, the three textures.
fn bell_row() -> (i32, BlockRender) {
    let base = table::by_id(1).expect("stone's row");
    let (top, bottom, side) = (sprite_index("vox_bell_top"), sprite_index("vox_bell_bottom"), sprite_index("vox_bell_side"));
    let mut sprites = base.sprites;
    for faces in sprites.iter_mut() {
        *faces = [bottom, top, side, side, side, side];
    }
    (vox::BELL, BlockRender { render_type: 0, render_layer: 0, is_cube: false, solid_render: false, shape: vox::BELL_SHAPE, sprites })
}

/// The render rows of the VOX blocks, in id order.
pub fn rows() -> Vec<(i32, BlockRender)> {
    let stone = table::by_id(1).expect("stone's row");
    let mut v: Vec<(i32, BlockRender)> = all_looks().map(|l| (l.id, cube_row(stone, |face, meta| cube_sprite(l, face, meta).index()))).collect();
    v.push((vox::BARREL, cube_row(stone, |face, meta| sprite_index(barrel_sprite(face, meta)))));
    v.push(kiln_row());
    v.push(bell_row());
    v.sort_by_key(|r| r.0);
    v
}

// ---------------------------------------------------------------------------------------------------------------- items

const TINT: [i32; 2] = [0xffffffu32 as i32, 0x0u32 as i32];

struct Entries {
    items: Vec<ItemGui>,
    blocks: Vec<BlockGui>,
}

fn leak_tip(key: &str) -> &'static [&'static str] {
    let text: &'static str = Box::leak(format!("\u{e000}tile.vox.{key}.name\u{e001}\u{e004}").into_boxed_str());
    Box::leak(vec![text].into_boxed_slice())
}

/// The item and the 3D block of each VOX block (bottom, top, north, south, west, east; a front on the south side, as the observer's).
fn entries() -> &'static Entries {
    static E: OnceLock<Entries> = OnceLock::new();
    E.get_or_init(|| {
        let mut items = Vec::new();
        let mut blocks = Vec::new();
        let mut add = |id: i32, key: &str, sprites: [&'static str; 6]| {
            items.push(ItemGui {
                id,
                meta: 0,
                ench: None,
                rarity: 15,
                glint: false,
                atlas: 0,
                is_3d: true,
                layered: false,
                sprite: [Some(sprites[1]), None],
                tint: TINT,
                max_size: 64,
                max_damage: 0,
                tooltip: leak_tip(key),
            });
            blocks.push(BlockGui {
                id,
                meta: 0,
                render_type: match id {
                    vox::KILN => 24,
                    vox::BELL => 40,
                    _ => 0,
                },
                color: 0xffffffu32 as i32,
                bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                sprites_meta: sprites.map(Some),
                sprites: sprites.map(Some),
            });
        };
        for l in all_looks() {
            // (the front looks south: meta 0)
            let faces: [Spr; 6] = std::array::from_fn(|f| cube_sprite(l, f, 0));
            add(l.id, l.key, faces.map(Spr::name));
        }
        // the barrel in a slot: the opening on top
        add(vox::BARREL, "barrel", ["vox_barrel_back", "vox_barrel_front", "vox_barrel_side", "vox_barrel_side", "vox_barrel_side", "vox_barrel_side"]);
        // the kiln: the cauldron's model (render type 24 in `item_render`: walls, floor and lava inside) with the user's flat top, as it is placed
        add(vox::KILN, "kiln", ["cauldron_bottom", "vox_kiln_top", "cauldron_side", "cauldron_side", "cauldron_side", "cauldron_side"]);
        // the bell: its two boxes, 1.5 times as big as in the world so it reads in a slot (`item_render`, render type 40)
        add(vox::BELL, "bell", ["vox_bell_bottom", "vox_bell_top", "vox_bell_side", "vox_bell_side", "vox_bell_side", "vox_bell_side"]);
        Entries { items, blocks }
    })
}

/// The item entry of a VOX block id.
pub fn item_gui(id: i32) -> Option<&'static ItemGui> {
    entries().items.iter().find(|e| e.id == id)
}

/// The 3D block entry of a VOX block id.
pub fn block_gui(id: i32) -> Option<&'static BlockGui> {
    entries().blocks.iter().find(|e| e.id == id)
}

/// English text for `tile.vox.<key>.name` and the barrel's window title.
pub fn lang_default(key: &str) -> Option<&'static str> {
    if key == "container.barrel" {
        return Some("Barrel");
    }
    let rest = key.strip_prefix("tile.vox.")?.strip_suffix(".name")?;
    match rest {
        "barrel" => Some("Barrel"),
        "kiln" => Some("Kiln"),
        "bell" => Some("Bell"),
        _ => all_looks().find(|l| l.key == rest).map(|l| l.name),
    }
}

// ---------------------------------------------------------------------------------------------------------------- creative inventory

/// Where the creative inventory lists the VOX blocks: Decorations (tab 1) and the search (tab 5), in a row after the stonecutter (which follows the furnace; the
/// row is appended to the end when the stonecutter is not in the list). Each block follows the one before it.
const ORDER: [i32; 12] = [
    vox::BUTCHER_BLOCK,
    vox::KILN,
    vox::COMPOSTER,
    vox::BARREL,
    vox::GRINDSTONE,
    vox::SMITHING_TABLE,
    vox::FLETCHING_TABLE,
    vox::LOOM,
    vox::CARTOGRAPHY_TABLE,
    vox::LEDGER,
    vox::GUARD_POST,
    vox::BELL,
];

/// The creative list of `tab` with the VOX blocks while `bp_vox_blocks` is on.
pub fn creative_after(b: Backports, tab: i32, list: &mut Vec<Entry>) {
    if tab != 1 && tab != 5 {
        return;
    }
    let mut after: Entry = (200, 0, None);
    for id in ORDER {
        if !mc_core::bp_ext::blocks::in_creative(b, id) {
            continue;
        }
        let at = list.iter().position(|e| *e == after).map_or(list.len(), |i| i + 1);
        list.insert(at, (id, 0, None));
        after = (id, 0, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backport_blocks::{render, sprite_name, SPRITES};
    use mc_backports::Feature;

    #[test]
    fn the_sprite_list_holds_the_manifests_vox_files_in_order() {
        let files: Vec<String> = mc_backports::assets::entries_for("bp_vox_blocks").filter(|e| e.dest.starts_with("textures/blocks/")).map(|e| e.dest.clone()).collect();
        // (the last two sprites are packed ice and coarse dirt, BP-15: not VOX files)
        assert_eq!(files.len(), SPRITES.len() - SPRITE_FIRST - 2, "one manifest row per VOX sprite");
        for (n, f) in files.iter().enumerate() {
            assert_eq!(*f, format!("textures/blocks/{}.png", SPRITES[SPRITE_FIRST + n]), "sprite {n}");
        }
        // the fallbacks name vanilla sprites of the atlas
        for (name, vanilla) in crate::backport_blocks::aliases().iter().skip(SPRITE_FIRST) {
            assert!(table::ATLAS_SPRITES.contains(&vanilla.as_str()), "{name} falls back to {vanilla}");
        }
    }

    #[test]
    fn every_vox_block_has_a_row_and_an_item_and_the_front_turns_with_the_metadata() {
        for id in [206, 207, 208, 209, 210, 211, 212, 214, 215, 216, 217, 218] {
            assert!(render(id).is_some(), "row {id}");
            assert!(item_gui(id).is_some() && block_gui(id).is_some(), "item {id}");
            assert!(crate::backport::extra_gui(id, 0, None).is_some() && crate::backport::extra_block_gui(id, 0).is_some(), "the backport tables reach {id}");
        }
        assert!(std::ptr::eq(render(213).unwrap(), crate::fallback_look::block_row()));
        // the bell is not a cube: its row has its own small box and the three bell sprites
        let bell = render(216).unwrap();
        assert!(!bell.is_cube && !bell.solid_render && bell.shape == vox::BELL_SHAPE);
        assert_eq!(bell.sprites[0][1], sprite_index("vox_bell_top"));
        assert_eq!(bell.sprites[0][0], sprite_index("vox_bell_bottom"));
        assert_eq!(bell.sprites[0][2], sprite_index("vox_bell_side"));
        assert_eq!(block_gui(216).unwrap().render_type, 40);
        // the butcher block: front where it looks and behind, the side texture beside, top and bottom
        let r = render(209).unwrap();
        for (meta, front) in [(0, 3), (1, 4), (2, 2), (3, 5)] {
            for face in 0..6 {
                let want = match face {
                    1 => "vox_butcher_top",
                    0 => "vox_butcher_bottom",
                    f if f == front || f == OPPOSITE[front as usize] as i32 => "vox_butcher_front",
                    _ => "vox_butcher_side",
                };
                assert_eq!(r.sprite(face, meta), Some(want), "meta {meta} face {face}");
            }
        }
        // a composter and a guard post have no front: every side alike
        let c = render(206).unwrap();
        assert!((2..6).all(|f| c.sprite(f, 2) == Some("vox_composter_side")) && c.sprite(1, 0) == Some("vox_composter_top"));
        // the cartography table: its north texture on the front, the south one behind
        let t = render(210).unwrap();
        assert_eq!((t.sprite(2, 2), t.sprite(3, 2), t.sprite(4, 2)), (Some("vox_carto_north"), Some("vox_carto_south"), Some("vox_carto_side")));
        // the ledger's front is a bookshelf
        assert_eq!(render(218).unwrap().sprite(3, 0), Some("bookshelf"));
    }

    #[test]
    fn the_kiln_is_the_cauldron_with_the_users_top() {
        let (k, c) = (render(208).unwrap(), table::by_id(118).unwrap());
        assert_eq!((k.render_type, k.is_cube, k.solid_render), (c.render_type, c.is_cube, c.solid_render));
        assert_eq!(k.render_type, 24);
        for meta in 0..16 {
            assert_eq!(k.sprite(1, meta), Some("vox_kiln_top"));
            for face in [0, 2, 3, 4, 5] {
                assert_eq!(k.sprite(face, meta), c.sprite(face, meta));
            }
        }
    }

    #[test]
    fn the_kiln_item_is_the_cauldron_model_with_the_users_top_in_a_slot_in_the_hand_and_dropped() {
        // one BlockGui feeds the slot, the hand and the dropped item (`item_render::block_gui`): render type 24 (the cauldron model: walls, floor, lava inside),
        // the cauldron's sides and bottom and the user's flat top; every other VOX block stays a plain cube (0)
        for meta in [0, 1, 2, 3] {
            let g = crate::item_render::block_gui(vox::KILN, meta).expect("the kiln has a 3D item");
            assert_eq!(g.render_type, 24);
            assert_eq!(g.sprites_meta, ["cauldron_bottom", "vox_kiln_top", "cauldron_side", "cauldron_side", "cauldron_side", "cauldron_side"].map(Some));
            assert_eq!(g.sprites, g.sprites_meta);
            assert_eq!(g.bounds, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        }
        let gui = crate::item_render::gui(&mc_core::item::ItemStack::new(vox::KILN, 1, 0)).expect("the item entry");
        assert!(gui.is_3d && gui.atlas == 0, "drawn as a block in the inventory, the hand and when dropped");
        for id in [206, 207, 209, 210, 211, 212, 214, 215, 217, 218] {
            assert_eq!(crate::item_render::block_gui(id, 0).map(|g| g.render_type), Some(0), "block {id}");
        }
        // the placed kiln's row and its item agree on the faces that are not the user's top
        let r = render(208).unwrap();
        let g = block_gui(vox::KILN).unwrap();
        for face in [0, 1, 2, 3, 4, 5] {
            assert_eq!(r.sprite(face, 0), g.sprites[face as usize], "face {face}");
        }
    }

    /// The faces of a block with metadata 0..=3, every facing: (front, back, the two sides) as sprite names.
    fn round(r: &crate::block_render_table::BlockRender, meta: i32) -> (&'static str, &'static str, [&'static str; 2]) {
        let front = FRONT_FACE[meta as usize];
        let sides: Vec<usize> = (2..6).filter(|&f| f != front && f != OPPOSITE[front]).collect();
        let at = |f: usize| r.sprite(f as i32, meta).unwrap();
        (at(front), at(OPPOSITE[front]), [at(sides[0]), at(sides[1])])
    }

    #[test]
    fn the_grindstone_butcher_block_and_smithing_table_show_the_front_texture_front_and_back_and_the_side_texture_on_the_two_sides() {
        for (id, front, side) in [(214, "vox_grindstone_front", "vox_grindstone_side"), (209, "vox_butcher_front", "vox_butcher_side"), (215, "vox_smithing_front", "vox_smithing_side")] {
            let r = render(id).unwrap();
            for meta in 0..4 {
                assert_eq!(round(r, meta), (front, front, [side, side]), "block {id} meta {meta}");
                assert_eq!(r.sprite(1, meta), Some(match id { 214 => "vox_grindstone_top", 209 => "vox_butcher_top", _ => "vox_smithing_top" }));
                assert_eq!(r.sprite(0, meta), Some(match id { 214 => "vox_grindstone_bottom", 209 => "vox_butcher_bottom", _ => "vox_smithing_bottom" }));
            }
            // the item (front looks south, meta 0): the south face is the front, the north one too, the west and east faces the side
            let g = block_gui(id).unwrap();
            assert_eq!((g.sprites[3], g.sprites[2], g.sprites[4], g.sprites[5]), (Some(front), Some(front), Some(side), Some(side)), "item {id}");
        }
    }

    #[test]
    fn the_other_blocks_with_a_front_keep_their_faces_in_every_facing() {
        // the loom: its front on the front only, the side texture on the back and the two sides
        let l = render(212).unwrap();
        for meta in 0..4 {
            assert_eq!(round(l, meta), ("vox_loom_front", "vox_loom_side", ["vox_loom_side"; 2]), "loom {meta}");
            assert_eq!((l.sprite(1, meta), l.sprite(0, meta)), (Some("vox_loom_top"), Some("vox_loom_bottom")));
        }
        // the fletching table: the front on both ends; the cartography table: its own north / south textures where they are, the side texture across
        let f = render(211).unwrap();
        for meta in 0..4 {
            assert_eq!(round(f, meta), ("vox_fletching_front", "vox_fletching_front", ["vox_fletching_side"; 2]), "fletching {meta}");
        }
        // the composter has every side alike (no front), the user's top and now its own bottom
        let c = render(206).unwrap();
        assert_eq!([0, 1, 2, 5].map(|f| c.sprite(f, 0)), [Some("vox_composter_bottom"), Some("vox_composter_top"), Some("vox_composter_side"), Some("vox_composter_side")]);
        // the composter's manifest rows: sides = top-left, top = top-right, bottom = bottom-left of the user's 32x32 map
        let rows: Vec<_> = mc_backports::assets::entries_for("bp_vox_blocks").filter(|e| e.dest.contains("vox_composter")).map(|e| (e.dest.clone(), e.path.clone())).collect();
        assert_eq!(
            rows,
            [
                ("textures/blocks/vox_composter_side.png".to_string(), "Composter/composter.tl.png".to_string()),
                ("textures/blocks/vox_composter_top.png".to_string(), "Composter/composter.tr.png".to_string()),
                ("textures/blocks/vox_composter_bottom.png".to_string(), "Composter/composter.bl.png".to_string()),
            ]
        );
    }

    /// Which way the texture's upper edge points on the top face for a rotation code (read off `tesselate_top_face` and the item `Shape::top`: code 0 has v
    /// running towards +z, so its top edge is at the north; 1 has v towards -x: east; 2 has v towards +x: west; 3 has v towards -z: south).
    fn top_edge_towards(code: i32) -> usize {
        match code {
            0 => 2,
            1 => 5,
            2 => 4,
            3 => 3,
            _ => panic!("no such code"),
        }
    }

    #[test]
    fn the_looms_top_turns_with_its_facing_so_its_threads_run_on_into_the_front() {
        // the texture's upper edge (where the threads end) lies at the face the front looks at, for each of the four facings
        for meta in 0..4 {
            assert_eq!(top_edge_towards(top_rotation(vox::LOOM, meta)), FRONT_FACE[meta as usize], "loom meta {meta}");
        }
        // four facings, four different turns; the high metadata bits do not matter
        let mut codes: Vec<i32> = (0..4).map(|m| top_rotation(vox::LOOM, m)).collect();
        codes.sort_unstable();
        assert_eq!(codes, [0, 1, 2, 3]);
        assert_eq!(top_rotation(vox::LOOM, 4 + 2), top_rotation(vox::LOOM, 2));
        // no other block turns its top
        for id in [206, 207, 208, 209, 210, 211, 215, 217, 218, 1] {
            assert_eq!((0..16).map(|m| top_rotation(id, m)).max(), Some(0), "block {id}");
        }
    }

    #[test]
    fn the_grindstones_top_turns_with_its_facing_so_its_top_layer_lines_up_with_the_front() {
        // mirrors the loom's test: the texture's upper edge lies at the face the front looks at, in all four facings
        for meta in 0..4 {
            assert_eq!(top_edge_towards(top_rotation(vox::GRINDSTONE, meta)), FRONT_FACE[meta as usize], "grindstone meta {meta}");
        }
        let mut codes: Vec<i32> = (0..4).map(|m| top_rotation(vox::GRINDSTONE, m)).collect();
        codes.sort_unstable();
        assert_eq!(codes, [0, 1, 2, 3]);
        assert_eq!(top_rotation(vox::GRINDSTONE, 4 + 2), top_rotation(vox::GRINDSTONE, 2));
        // the top's face-to-UV rotation as the renderer reads it (the same code path as the loom's)
        let r = render(214).unwrap();
        for meta in 0..4 {
            assert_eq!(r.sprite(1, meta), Some("vox_grindstone_top"), "grindstone top meta {meta}");
            assert_eq!(top_edge_towards(top_rotation(214, meta)), FRONT_FACE[meta as usize], "grindstone row meta {meta}");
        }
    }

    #[test]
    fn the_barrel_opens_towards_its_facing_and_its_grain_follows_its_axis() {
        let r = render(207).unwrap();
        // facing up (1): the opening on top, the back below, the staves round it, no turns
        assert_eq!([0, 1, 2, 3, 4, 5].map(|f| r.sprite(f, 1).unwrap()), ["vox_barrel_back", "vox_barrel_front", "vox_barrel_side", "vox_barrel_side", "vox_barrel_side", "vox_barrel_side"]);
        assert_eq!(barrel_face_rotations(1), [0; 6]);
        // facing north (2), open: the open opening on the north face
        assert_eq!(r.sprite(2, 2 | 8), Some("vox_barrel_front_open"));
        assert_eq!(r.sprite(3, 2 | 8), Some("vox_barrel_back"));
        assert_eq!(r.sprite(2, 2), Some("vox_barrel_front"));
        assert_eq!(barrel_face_rotations(2), [0, 0, 0, 0, 2, 1], "lying north-south: the west and east faces turn, opposite ways");
        assert_eq!(barrel_face_rotations(5), [2, 1, 2, 1, 0, 0], "lying east-west");
        // a metadata outside 0..=5 (6, 7) is a plain stave barrel, never a panic
        assert!((0..6).all(|f| r.sprite(f, 6) == Some("vox_barrel_side")));
        // every facing opens exactly one face
        for facing in 0..6 {
            let n = (0..6).filter(|&f| r.sprite(f, facing) == Some("vox_barrel_front")).count();
            assert_eq!(n, 1, "facing {facing}");
        }
    }

    /// Which way the texture's v runs along the world axis on a face of a full cube for a rotation code, read off the mesher's vertex tables
    /// (`tesselate_*_face` in block_renderer.rs); the west face reads the "east" code and the east face the "west" one, so these are by face of the cube.
    fn v_along_axis(face: usize, code: i32) -> &'static str {
        match (face, code) {
            (0, 0) | (1, 0) | (4, 2) | (5, 1) => "+z",
            (0, 1) | (2, 1) => "+x",
            (0, 2) | (1, 1) | (2, 2) | (3, 1) => "-x",
            (4, 1) => "-z",
            _ => panic!("face {face} code {code} is not in the table"),
        }
    }

    #[test]
    fn the_hoops_of_a_lying_barrel_run_the_same_way_on_the_four_faces_round_its_axis() {
        // north-south (2, 3): bottom, top, west, east; east-west (4, 5): bottom, top, north, south
        for (facings, ring) in [([2, 3], [0usize, 1, 4, 5]), ([4, 5], [0, 1, 2, 3])] {
            for facing in facings {
                let rot = barrel_face_rotations(facing);
                let dirs: Vec<_> = ring.iter().map(|&f| v_along_axis(f, rot[f])).collect();
                assert!(dirs.iter().all(|d| *d == dirs[0]), "facing {facing}: {dirs:?}");
                // the end faces never turn
                let (a, b) = if facing < 4 { (2, 3) } else { (4, 5) };
                assert_eq!((rot[a], rot[b]), (0, 0), "facing {facing}");
            }
        }
        // the same turns for the two ends of an axis, and an upright barrel turns nothing
        assert_eq!(barrel_face_rotations(2), barrel_face_rotations(3));
        assert_eq!(barrel_face_rotations(4), barrel_face_rotations(5));
        assert_eq!(barrel_face_rotations(0), [0; 6]);
    }

    #[test]
    fn the_creative_inventory_lists_the_blocks_in_a_row_after_the_stonecutter_only_with_the_switch_on() {
        let on = Backports::none().with(Feature::VoxBlocks, true).with(Feature::Stonecutter, true);
        let mut tab = crate::item_gui_table::TABS[1].items.to_vec();
        creative_after(Backports::none(), 1, &mut tab);
        assert_eq!(tab, crate::item_gui_table::TABS[1].items, "off: 1.6.4's list");
        creative_after(on, 1, &mut tab);
        assert_eq!(tab.len(), crate::item_gui_table::TABS[1].items.len() + ORDER.len());
        let first = tab.iter().position(|e| e.0 == vox::BUTCHER_BLOCK).unwrap();
        for (n, id) in ORDER.iter().enumerate() {
            assert_eq!(tab[first + n], (*id, 0, None), "in order");
        }
        // the other tabs are untouched
        for other in [0, 2, 3, 4] {
            let mut l = crate::item_gui_table::TABS[other].items.to_vec();
            creative_after(on, other as i32, &mut l);
            assert_eq!(l, crate::item_gui_table::TABS[other].items);
        }
        let mut search = crate::item_gui_table::SEARCH.to_vec();
        creative_after(on, 5, &mut search);
        assert!(search.contains(&(vox::LEDGER, 0, None)));
        // through the backports' own list the row follows the stonecutter (which follows the furnace)
        let mut full = crate::item_gui_table::TABS[1].items.to_vec();
        crate::backport_blocks::creative_after(on, 1, &mut full);
        let cutter = full.iter().position(|e| e.0 == 200).unwrap();
        assert_eq!(full[cutter + 1], (vox::BUTCHER_BLOCK, 0, None));
        assert_eq!(full[cutter + ORDER.len()], (vox::BELL, 0, None));
    }

    #[test]
    fn the_names_are_english_and_the_sprite_names_resolve() {
        assert_eq!(lang_default("tile.vox.butcherBlock.name"), Some("Butcher Block"));
        assert_eq!(lang_default("tile.vox.kiln.name"), Some("Kiln"));
        assert_eq!(lang_default("tile.vox.barrel.name"), Some("Barrel"));
        assert_eq!(lang_default("container.barrel"), Some("Barrel"));
        assert_eq!(lang_default("tile.vox.nope.name"), None);
        assert_eq!(crate::backport::lang_default("tile.vox.guardPost.name"), Some("Guard Post"));
        for (id, key) in [(206, "composter"), (209, "butcherBlock"), (218, "ledger")] {
            assert_eq!(item_gui(id).unwrap().tooltip, [format!("\u{e000}tile.vox.{key}.name\u{e001}\u{e004}")]);
        }
        assert_eq!(sprite_name(crate::backport_blocks::SPRITE_BASE + SPRITE_FIRST as u16), Some("vox_butcher_top"));
    }
}
