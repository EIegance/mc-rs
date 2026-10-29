//! Backports on the client (BP-1, `docs/extensions/backports/PLAN.md`): the switches the launcher's Backports page writes to `rust-extensions.txt`
//! (they have no typed view in [`crate::ext_options`], the rows are launcher-only) and the folder of the Mojang files they need
//! (`vendor-private/backports/`, fetched by `tools/scripts/backport_assets.py`, listed by `mc_backports::assets`).
//!
//! The set the single-player server runs is [`current`]; a client of a server predicts what that server announced (`MCRS|Ext` v2), not this.

use crate::item_gui_table::BlockGui;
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
}
