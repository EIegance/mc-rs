//! Backports on the client (BP-1, `docs/extensions/backports/PLAN.md`): the switches the launcher's Backports page writes to `rust-extensions.txt`
//! (they have no typed view in [`crate::ext_options`], the rows are launcher-only) and the folder of the Mojang files they need
//! (`vendor-private/backports/`, fetched by `tools/scripts/backport_assets.py`, listed by `mc_backports::assets`).
//!
//! The set the single-player server runs is [`current`]; a client of a server predicts what that server announced (`MCRS|Ext` v2), not this.

use crate::item_gui_table::{BlockGui, ItemGui};
use mc_backports::{Backports, Feature};
use std::path::{Path, PathBuf};

const fn mushroom_gui(id: i32, meta: i32, sprite: &'static str) -> BlockGui {
    BlockGui { id, meta, render_type: 0, color: 0xffffffu32 as i32, bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0], sprites_meta: [Some(sprite); 6], sprites: [Some(sprite); 6] }
}

/// The 3D item of the silk touch huge mushroom blocks (`bp_mushroom_silk`), in the order brown cap, brown stem, red cap, red stem: `MushroomBlock.getSprite`
/// of metadata 14 (the skin on every side) and 15 (the stem texture on every side).
pub static MUSHROOM_GUI: [BlockGui; 4] = [
    mushroom_gui(99, 14, "mushroom_block_skin_brown"),
    mushroom_gui(99, 15, "mushroom_block_skin_stem"),
    mushroom_gui(100, 14, "mushroom_block_skin_red"),
    mushroom_gui(100, 15, "mushroom_block_skin_stem"),
];

/// The backports the settings switch on now: each `bp_*` key (absent = its default, on) under the master `backports`. A `MC_OPT_<KEY>`
/// variable wins over the file, as for every extension.
pub fn current() -> Backports {
    Backports::from_settings(&crate::settings_store::bool_value)
}

/// The registry keys the game shows itself (the rest of the Backports rows are launcher-only): they have no typed view, the store holds their words.
pub const KEYS: [&str; 1] = ["bp_modern_f3"];

/// Whether the F3 screen is the modern one (`bp_modern_f3`, Quality of Life, live: read when the screen is drawn). The row is client-only and
/// sits in the game's own settings, so it is read on its own: the launcher's master switch for the other backports does not hide it.
pub fn modern_f3() -> bool {
    crate::settings_store::bool_value("bp_modern_f3").unwrap_or(true)
}

/// `(key, word)` of the in-game keys as the settings screens show them.
pub fn words() -> Vec<(String, String)> {
    vec![("bp_modern_f3".to_string(), if modern_f3() { "on" } else { "off" }.to_string())]
}

/// Whether the witches make sounds (`bp_witch_sounds`, live: read when a witch sound plays).
pub fn witch_sounds() -> bool {
    current().is(Feature::WitchSounds)
}

/// Whether every jukebox plays its own record (`bp_jukebox_multi`, live: read each tick by the sound system).
pub fn jukebox_multi() -> bool {
    current().is(Feature::JukeboxMulti)
}

/// Whether stained glass tints a beacon's beam (`bp_beacon_tint`, live: read when a beam is drawn).
pub fn beacon_tint() -> bool {
    current().is(Feature::BeaconTint)
}

/// Whether a beacon's beam reaches 1024 blocks above the beacon (`bp_beacon_tall_beam`, live: read when a beam is drawn); off, vanilla's 256.
pub fn beacon_tall_beam() -> bool {
    current().is(Feature::BeaconTallBeam)
}

/// The resource root of the backports: `MC_BACKPORTS`, else `vendor-private/backports` beside the 1.6.4 jar's folder, in the game directory or in
/// the working directory (the first that is a folder).
pub fn find_root(jar: &Path, game_dir: &Path) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("MC_BACKPORTS") {
        candidates.push(PathBuf::from(p));
    }
    // (`vendor-private/1.6.4/client.jar` -> `vendor-private/backports`)
    if let Some(vendor) = jar.parent().and_then(Path::parent) {
        candidates.push(vendor.join("backports"));
    }
    candidates.push(game_dir.join(mc_backports::assets::DIR));
    candidates.push(PathBuf::from(mc_backports::assets::DIR));
    candidates.into_iter().find(|c| c.is_dir())
}

// ---------------------------------------------------------------------------------------------------------------- BP-6: the sponge and the fishing enchants

/// The atlas name of the wet sponge's sprite (`textures/blocks/bp_sponge_wet.png` of the backports' folder).
pub const WET_SPONGE_SPRITE: &str = "bp_sponge_wet";
/// The atlas name of the dry sponge's sprite (`textures/blocks/bp_sponge.png`: the user's own sponge, drawn while `bp_sponge` is on).
pub const DRY_SPONGE_SPRITE: &str = "bp_sponge";

static ROOT: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
static WET_SPRITE_IN_ATLAS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static DRY_SPRITE_IN_ATLAS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static OPAQUE_GLASS_IN_ATLAS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Remembers the backports' folder ([`find_root`]) for the atlas, which is stitched when the game starts.
pub fn set_root(root: Option<PathBuf>) {
    *ROOT.lock().unwrap_or_else(|e| e.into_inner()) = root;
}

fn root() -> Option<PathBuf> {
    ROOT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The block sprites of the backports whose setting is on and whose file is there, for the atlas: `(name, sprite)`. Without the folder, or with the
/// setting off, none, so the atlas is the vanilla one.
pub fn block_sprites() -> Vec<(String, crate::atlas::LoadedSprite)> {
    let mut out = Vec::new();
    WET_SPRITE_IN_ATLAS.store(false, std::sync::atomic::Ordering::Relaxed);
    DRY_SPRITE_IN_ATLAS.store(false, std::sync::atomic::Ordering::Relaxed);
    OPAQUE_GLASS_IN_ATLAS.store(false, std::sync::atomic::Ordering::Relaxed);
    let (b, root) = (current(), root());
    let Some(root) = root else { return out };
    if b.is(Feature::Sponge) {
        if let Some(l) = crate::atlas::load_sprite_file(&root.join("textures/blocks/bp_sponge_wet.png")) {
            out.push((WET_SPONGE_SPRITE.to_string(), l));
            WET_SPRITE_IN_ATLAS.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if let Some(l) = crate::atlas::load_sprite_file(&root.join("textures/blocks/bp_sponge.png")) {
            out.push((DRY_SPONGE_SPRITE.to_string(), l));
            DRY_SPRITE_IN_ATLAS.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
    out.extend(block_texture_sprites(b, &root));
    // (Fast graphics draw stained glass opaque, but only when every colour's opaque file is there: one missing keeps the translucent glass)
    OPAQUE_GLASS_IN_ATLAS.store(opaque_glass_complete(&out), std::sync::atomic::Ordering::Relaxed);
    out
}

/// Whether the stitched sprites hold the opaque glass of all 16 colours.
fn opaque_glass_complete(sprites: &[(String, crate::atlas::LoadedSprite)]) -> bool {
    (0..16).all(|m| sprites.iter().any(|(n, _)| n == crate::backport_blocks::glass_opaque_sprite(m)))
}

/// The switches whose blocks draw with textures of the manifest (`textures/blocks/bp_*.png`): each file is stitched into the atlas while its switch is on.
/// A slice that adds blocks adds its switch here (and its sprites to `backport_blocks::SPRITES`). A file that is not there is not stitched, and the sprite's
/// name is then an alias of the manifest's vanilla fallback sprite ([`crate::backport_blocks::aliases`]): the block draws in a vanilla look, the atlas is
/// the vanilla one (no stand-in pixels: that keeps the atlas of a machine without the Mojang files identical to the original's).
const TEXTURE_FEATURES: [Feature; 5] = [Feature::InvertedDetector, Feature::StainedGlass, Feature::Observer, Feature::WitherRose, Feature::Stonecutter];

/// The atlas sprites of the blocks of the switches that are on and whose manifest file is in `root`: `(atlas name, sprite)`.
pub fn block_texture_sprites(b: Backports, root: &Path) -> Vec<(String, crate::atlas::LoadedSprite)> {
    let mut out = Vec::new();
    for f in TEXTURE_FEATURES {
        if !b.is(f) {
            continue;
        }
        for e in mc_backports::assets::entries_for(f.key()) {
            let Some(name) = e.dest.strip_prefix("textures/blocks/").and_then(|n| n.strip_suffix(".png")) else { continue };
            if let Some(l) = crate::atlas::load_sprite_file(&root.join(&e.dest)) {
                out.push((name.to_string(), l));
            }
        }
    }
    out
}

/// The bytes of a file of the backports' folder (`dest` as the manifest names it, e.g. `textures/gui/bp_stonecutter.png`), or `None` without the folder or
/// the file: the GUI textures of the new screens, which are not atlas sprites.
pub fn read(dest: &str) -> Option<Vec<u8>> {
    if dest.contains("..") {
        return None;
    }
    std::fs::read(root()?.join(dest)).ok()
}

/// Whether the user's dry sponge sprite is in the atlas that was stitched last (`bp_sponge` on and the file there).
pub fn dry_sprite_in_atlas() -> bool {
    DRY_SPRITE_IN_ATLAS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether Fast graphics (`fancy` false) draw stained glass opaque: the switch was on and all 16 `_opaque` files were stitched into the atlas that was
/// stitched last. The chunk compile moves the glass block (201) to the solid pass and the renderer gives it the opaque sprite; panes stay as they are.
pub fn opaque_glass(fancy: bool) -> bool {
    !fancy && OPAQUE_GLASS_IN_ATLAS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether the wet sponge's own sprite is in the atlas that was stitched last.
pub fn wet_sprite_in_atlas() -> bool {
    WET_SPRITE_IN_ATLAS.load(std::sync::atomic::Ordering::Relaxed)
}

/// English text for the keys the backports add and 1.6.4's language file does not have (`I18n` falls back to these before it answers the key).
pub fn lang_default(key: &str) -> Option<&'static str> {
    match key {
        "tile.sponge.wet.name" => Some("Wet Sponge"),
        _ if key.starts_with("tile.bp.") => crate::backport_blocks::lang_default(key),
        _ if key.starts_with("tile.ca.") || key.starts_with("item.ca.") => crate::custom_art_blocks::lang_default(key),
        "enchantment.lootBonusFishing" => Some("Luck of the Sea"),
        "enchantment.fishingSpeed" => Some("Lure"),
        mc_core::illum::KEY => Some(mc_core::illum::NAME),
        _ => None,
    }
}

/// The translation key of a backport enchantment (`Enchantment.getTranslationKey`).
pub fn enchantment_key(id: i32) -> Option<&'static str> {
    match id {
        61 => Some("enchantment.lootBonusFishing"),
        62 => Some("enchantment.fishingSpeed"),
        mc_core::illum::ID => Some(mc_core::illum::KEY),
        _ => None,
    }
}

const TINT: [i32; 2] = [0xffffffu32 as i32, 0x0u32 as i32];

/// The wet sponge as an item (`bp_sponge`).
pub static WET_SPONGE_GUI: ItemGui = ItemGui {
    id: 19,
    meta: 1,
    ench: None,
    rarity: 15,
    glint: false,
    atlas: 0,
    is_3d: true,
    layered: false,
    sprite: [Some("sponge"), None],
    tint: TINT,
    max_size: 64,
    max_damage: 0,
    tooltip: &["\u{e000}tile.sponge.wet.name\u{e001}\u{e004}"],
};

/// The wet sponge as a 3D item: the backports' sprite on every side (used only while the atlas has it, see [`wet_sprite_in_atlas`]).
pub static WET_SPONGE_BLOCK_GUI: BlockGui =
    BlockGui { id: 19, meta: 1, render_type: 0, color: 0xffffffu32 as i32, bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0], sprites_meta: [Some(WET_SPONGE_SPRITE); 6], sprites: [Some(WET_SPONGE_SPRITE); 6] };

macro_rules! book {
    ($ench:expr, $lvl:expr, $key:expr, $numeral:expr) => {
        ItemGui {
            id: 403,
            meta: 0,
            ench: Some(($ench, $lvl)),
            rarity: 14,
            glint: true,
            atlas: 1,
            is_3d: false,
            layered: false,
            sprite: [Some("book_enchanted"), None],
            tint: TINT,
            max_size: 1,
            max_damage: 0,
            tooltip: &["\u{e000}item.enchantedBook.name\u{e001}\u{e004}", concat!("\u{e000}", $key, "\u{e001}\u{e004} \u{e000}", $numeral, "\u{e001}\u{e004}")],
        }
    };
}

/// The enchanted books of Luck of the Sea (61) and Lure (62), levels 1 to 3 (`bp_fishing_enchants`).
pub static FISHING_BOOKS: [ItemGui; 6] = [
    book!(61, 1, "enchantment.lootBonusFishing", "enchantment.level.1"),
    book!(61, 2, "enchantment.lootBonusFishing", "enchantment.level.2"),
    book!(61, 3, "enchantment.lootBonusFishing", "enchantment.level.3"),
    book!(62, 1, "enchantment.fishingSpeed", "enchantment.level.1"),
    book!(62, 2, "enchantment.fishingSpeed", "enchantment.level.2"),
    book!(62, 3, "enchantment.fishingSpeed", "enchantment.level.3"),
];

/// The enchanted books of Illumination (8), levels 1 to 3 (LIGHT-HELMET, `illumination_enchant`).
pub static ILLUMINATION_BOOKS: [ItemGui; 3] = [
    book!(8, 1, "enchantment.illumination", "enchantment.level.1"),
    book!(8, 2, "enchantment.illumination", "enchantment.level.2"),
    book!(8, 3, "enchantment.illumination", "enchantment.level.3"),
];

/// The GUI data of a stack the 1.6.4 table does not have: the wet sponge, the fishing books and the Illumination books.
pub fn extra_gui(id: i32, meta: i32, ench: Option<(i32, i32)>) -> Option<&'static ItemGui> {
    if mc_core::bp_ext::blocks::in_range(id) {
        return crate::backport_blocks::item_gui(id, meta);
    }
    // (CUSTOM-ART: the Easel, the Disc Lathe and the three art items)
    if mc_core::custom_art::is_reserved(id) {
        return crate::custom_art_blocks::item_gui(id);
    }
    if id == 19 && meta & 1 == 1 && mc_core::bp_ext::render::is(Feature::Sponge) {
        return Some(&WET_SPONGE_GUI);
    }
    if id == 403 {
        let (e, l) = ench?;
        if (61..=62).contains(&e) && (1..=3).contains(&l) {
            return Some(&FISHING_BOOKS[((e - 61) * 3 + l - 1) as usize]);
        }
        if e == mc_core::illum::ID && (1..=3).contains(&l) {
            return Some(&ILLUMINATION_BOOKS[(l - 1) as usize]);
        }
    }
    None
}

/// The dry sponge as a 3D item: the user's sprite on every side (used only while the atlas has it, see [`dry_sprite_in_atlas`]).
pub static DRY_SPONGE_BLOCK_GUI: BlockGui =
    BlockGui { id: 19, meta: 0, render_type: 0, color: 0xffffffu32 as i32, bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0], sprites_meta: [Some(DRY_SPONGE_SPRITE); 6], sprites: [Some(DRY_SPONGE_SPRITE); 6] };

/// The 3D block of the sponge items, when the backports' sprites are in the atlas.
pub fn extra_block_gui(id: i32, meta: i32) -> Option<&'static BlockGui> {
    if mc_core::bp_ext::blocks::in_range(id) {
        return crate::backport_blocks::block_gui(id, meta);
    }
    if mc_core::custom_art::is_reserved(id) {
        return crate::custom_art_blocks::block_gui(id);
    }
    if id != 19 || !mc_core::bp_ext::render::is(Feature::Sponge) {
        return None;
    }
    if meta & 1 == 1 {
        wet_sprite_in_atlas().then_some(&WET_SPONGE_BLOCK_GUI)
    } else {
        dry_sprite_in_atlas().then_some(&DRY_SPONGE_BLOCK_GUI)
    }
}

/// The creative inventory's list for `tab` (`crate::item_gui_table::TABS`, the search tab's is `SEARCH`) with what the backports add: the wet sponge
/// after the sponge (Building Blocks and the search), and the books of Luck of the Sea and Lure (the Tools tab has the highest level of each, the
/// search every level).
pub fn with_extras(tab: i32, base: &[crate::item_gui_table::Entry]) -> Vec<crate::item_gui_table::Entry> {
    let mut out = base.to_vec();
    crate::backport_blocks::creative_after(mc_core::bp_ext::render::current(), tab, &mut out);
    crate::custom_art_blocks::creative_after(tab, &mut out);
    if matches!(tab, 0 | 5) && mc_core::bp_ext::render::is(Feature::Sponge) {
        if let Some(i) = out.iter().position(|e| *e == (19, 0, None)) {
            out.insert(i + 1, (19, 1, None));
        }
    }
    if matches!(tab, 5 | 7) && mc_core::bp_ext::render::is(Feature::FishingEnchants) {
        for e in [61, 62] {
            let levels: &[i32] = if tab == 5 { &[1, 2, 3] } else { &[3] };
            for l in levels {
                out.push((403, 0, Some((e, *l))));
            }
        }
    }
    // (LIGHT-HELMET: the books of Illumination, where the process has the enchantment)
    if matches!(tab, 5 | 7) && mc_core::illum::active() {
        let levels: &[i32] = if tab == 5 { &[1, 2, 3] } else { &[3] };
        for l in levels {
            out.push((403, 0, Some((mc_core::illum::ID, *l))));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_root_is_the_first_folder_that_exists() {
        let t = tempfile::tempdir().unwrap();
        let jar = t.path().join("vendor-private/1.6.4/client.jar");
        assert_eq!(find_root(&jar, &t.path().join("game")), None, "nothing there");
        std::fs::create_dir_all(t.path().join("vendor-private/backports")).unwrap();
        assert_eq!(find_root(&jar, &t.path().join("game")), Some(t.path().join("vendor-private/backports")));
        let game = t.path().join("game");
        std::fs::create_dir_all(game.join(mc_backports::assets::DIR)).unwrap();
        // (the jar's own vendor folder comes before the game directory's)
        assert_eq!(find_root(&jar, &game), Some(t.path().join("vendor-private/backports")));
    }

    fn png_bytes(w: u32, argb: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, w, w);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().unwrap();
        let px = [(argb >> 16) as u8, (argb >> 8) as u8, argb as u8, (argb >> 24) as u8];
        wr.write_image_data(&px.repeat((w * w) as usize)).unwrap();
        drop(wr);
        out
    }

    #[test]
    fn a_backport_block_texture_is_stitched_from_the_folder_only_with_its_switch_on_and_the_file_there() {
        let on = Backports::none().with(Feature::InvertedDetector, true);
        let dir = tempfile::tempdir().unwrap();
        // no file: nothing is stitched (the name is a vanilla alias then)
        assert!(block_texture_sprites(on, dir.path()).is_empty());
        std::fs::create_dir_all(dir.path().join("textures/blocks")).unwrap();
        std::fs::write(dir.path().join("textures/blocks/bp_daylight_detector_inverted_top.png"), png_bytes(16, 0xFF123456)).unwrap();
        let s = block_texture_sprites(on, dir.path());
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].0, "bp_daylight_detector_inverted_top");
        assert_eq!((s[0].1.width, s[0].1.frames.len(), s[0].1.frames[0][5]), (16, 1, 0xFF123456));
        // the switch off, or another one: the atlas stays the vanilla one
        assert!(block_texture_sprites(Backports::none(), dir.path()).is_empty());
        assert!(block_texture_sprites(Backports::none().with(Feature::Sponge, true), dir.path()).is_empty());
        // a file that is not a square image is left out
        std::fs::write(dir.path().join("textures/blocks/bp_daylight_detector_inverted_top.png"), b"not a png").unwrap();
        assert!(block_texture_sprites(on, dir.path()).is_empty());
    }

    #[test]
    fn the_opaque_glass_of_fast_graphics_needs_the_switch_and_all_16_files_and_never_touches_fancy() {
        let on = Backports::none().with(Feature::StainedGlass, true);
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("textures/blocks")).unwrap();
        assert!(!opaque_glass_complete(&block_texture_sprites(on, dir.path())), "no files: the translucent glass stays");
        for m in 0..15 {
            let n = crate::backport_blocks::glass_opaque_sprite(m);
            std::fs::write(dir.path().join(format!("textures/blocks/{n}.png")), png_bytes(16, 0xFF123456)).unwrap();
        }
        assert!(!opaque_glass_complete(&block_texture_sprites(on, dir.path())), "15 of 16 files are not enough");
        let n = crate::backport_blocks::glass_opaque_sprite(15);
        std::fs::write(dir.path().join(format!("textures/blocks/{n}.png")), png_bytes(16, 0xFF123456)).unwrap();
        let s = block_texture_sprites(on, dir.path());
        assert!(opaque_glass_complete(&s));
        assert_eq!(s.len(), 16, "only the opaque files are there");
        assert!(!opaque_glass_complete(&block_texture_sprites(Backports::none(), dir.path())), "the switch off stitches nothing");
        // (the flag is set by `block_sprites` only; here it is false: Fancy and Fast both draw the translucent glass)
        assert!(!opaque_glass(true) && !opaque_glass(false));
    }

    #[test]
    fn the_sponge_gui_blocks_follow_the_atlas_flags() {
        // without the switch (a test's default) neither sponge has a 3D block of its own
        assert!(extra_block_gui(19, 0).is_none() && extra_block_gui(19, 1).is_none());
        assert_eq!(DRY_SPONGE_BLOCK_GUI.sprites[0], Some(DRY_SPONGE_SPRITE));
        assert_eq!((DRY_SPONGE_BLOCK_GUI.id, DRY_SPONGE_BLOCK_GUI.meta), (19, 0));
    }

    #[test]
    fn the_creative_inventory_lists_the_wet_sponge_and_the_fishing_books_only_with_their_switches_on() {
        use mc_core::bp_ext::render;
        let tools = crate::item_gui_table::TABS[7].items;
        let building = crate::item_gui_table::TABS[0].items;
        // off: the lists of 1.6.4
        render::scoped(Backports::none(), || {
            assert_eq!(with_extras(7, tools).len(), tools.len());
            assert_eq!(with_extras(0, building).len(), building.len());
            assert!(extra_gui(19, 1, None).is_none());
        });
        render::scoped(Backports::all(), || {
            let b = with_extras(0, building);
            let at = b.iter().position(|e| *e == (19, 0, None)).unwrap();
            assert_eq!(b[at + 1], (19, 1, None), "the wet sponge follows the sponge");
            assert_eq!(b.len(), building.len() + 1 + 16, "the wet sponge and the 16 stained glasses");
            let t = with_extras(7, tools);
            assert_eq!(&t[t.len() - 2..], &[(403, 0, Some((61, 3))), (403, 0, Some((62, 3)))]);
            // the search tab has every level
            let all = with_extras(5, &crate::item_gui_table::SEARCH);
            assert_eq!(all.iter().filter(|e| e.0 == 403 && matches!(e.2, Some((61 | 62, _)))).count(), 6);
            // every one of them has an entry that names it
            for e in b.iter().chain(t.iter()).chain(all.iter()) {
                assert!(crate::item_render::gui(&crate::item_render::stack_of(e)).is_some(), "{e:?}");
            }
            let wet = crate::item_render::stack_of(&(19, 1, None));
            let lang = crate::lang::Lang::load(b"");
            assert_eq!(crate::item_render::hover_name(&wet, &lang), "Wet Sponge");
            // (this language has no numerals, so the level shows as its key)
            let book = crate::item_render::stack_of(&(403, 0, Some((61, 3))));
            assert_eq!(crate::item_render::tooltip(&book, false, &lang)[1], "Luck of the Sea enchantment.level.3");
            let book = crate::item_render::stack_of(&(403, 0, Some((62, 1))));
            assert_eq!(crate::item_render::tooltip(&book, false, &lang)[1], "Lure enchantment.level.1");
        });
        // only the sponge's switch
        render::scoped(Backports::none().with(Feature::Sponge, true), || {
            assert_eq!(with_extras(7, tools).len(), tools.len());
            assert_eq!(with_extras(0, building).len(), building.len() + 1);
        });
    }

    #[test]
    fn a_rod_tooltip_names_the_enchantments_and_the_wet_sponge_has_a_3d_block_only_with_its_sprite() {
        use mc_core::bp_ext::render;
        let lang = crate::lang::Lang::load(b"");
        let mut rod = mc_core::item::ItemStack::new(346, 1, 0);
        mc_core::enchant::add_enchantment(&mut rod, 62, 3);
        let lines = crate::item_render::tooltip(&rod, false, &lang);
        assert!(lines.iter().any(|l| l.starts_with("Lure")), "{lines:?}");
        render::scoped(Backports::all(), || {
            // no atlas sprite for it in a test: the 3D block falls back to the sponge's
            assert!(extra_block_gui(19, 1).is_none());
            assert_eq!(crate::item_render::block_gui(19, 1).map(|g| g.sprites[0]), Some(Some("sponge")));
        });
        assert_eq!(lang_default("enchantment.fishingSpeed"), Some("Lure"));
        assert_eq!(lang.translate("tile.sponge.wet.name"), "Wet Sponge");
        assert_eq!(lang.translate("tile.unknown.name"), "tile.unknown.name");
    }
}
