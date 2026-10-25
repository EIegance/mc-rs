//! Remembered chests, the client's half (EXT-SORT-7; design 6.3): which block an open container is, the key of its `chest` line, and the
//! Ctrl+R toggle that writes or removes that line.
//!
//! The block is the target of the last use packet when the window opens within `OPEN_WINDOW_TICKS` of it (`Event::OpenWindow::at`). The
//! ender chest is keyed by the world or server alone (its contents are per player), a double chest by the lower `(x, z)` of its two halves.
//! Minecarts and donkeys are not blocks: nothing is remembered for them.

use std::path::Path;

use mc_core::inv_sort::{learn, ChestAt, ChestKey, Remembered};
use mc_core::item::ItemStack;

/// The block of an open container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockAt {
    pub dim: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub ender: bool,
}

const CHEST: i32 = 54;
const TRAPPED_CHEST: i32 = 146;
const ENDER_CHEST: i32 = 130;
const DISPENSER: i32 = 23;
const DROPPER: i32 = 158;
const HOPPER: i32 = 154;

/// The block the window of `slots` container slots belongs to, from the clicked block `used` (`None`: the window was not opened by a click on a
/// block). `block(x, y, z)` is the id the client's world has there. Only blocks that hold a sortable container with the window's size count: a
/// chest (27 or, with a neighbouring chest of its id, 54), an ender chest (27), a dispenser or dropper (9), a hopper (5).
pub fn block_at(used: Option<(i32, i32, i32)>, dim: i32, slots: usize, mut block: impl FnMut(i32, i32, i32) -> i32) -> Option<BlockAt> {
    let (x, y, z) = used?;
    let id = block(x, y, z);
    let at = |x, z, ender| BlockAt { dim, x, y, z, ender };
    match (id, slots) {
        (ENDER_CHEST, 27) => Some(at(x, z, true)),
        (CHEST | TRAPPED_CHEST, 27) => Some(at(x, z, false)),
        (CHEST | TRAPPED_CHEST, 54) => {
            // (`ChestBlock.getInventory` looks west, east, north, south for the other half)
            let other = [(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)].into_iter().find(|&(nx, nz)| block(nx, y, nz) == id)?;
            let (lx, lz) = (x.min(other.0), z.min(other.1));
            Some(at(lx, lz, false))
        }
        (DISPENSER | DROPPER, 9) | (HOPPER, 5) => Some(at(x, z, false)),
        _ => None,
    }
}

/// The key of the `chest` line of a container in `scope`.
pub fn key_of(at: &BlockAt, slots: usize, scope: &str) -> ChestKey {
    let at = if at.ender { ChestAt::Ender } else { ChestAt::Block { dim: at.dim, x: at.x, y: at.y, z: at.z, slots } };
    ChestKey { scope: scope.to_string(), at }
}

/// The layout remembered for a container, read from the file at the press (`None`: nothing remembered, no file, or the player is not in it).
pub fn remembered(game_dir: &Path, player: &str, key: &ChestKey) -> Option<Remembered> {
    super::store::load(&super::store::path(game_dir)).file.player(player)?.chest(key)
}

/// What Ctrl+R did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggled {
    Remembered,
    Forgotten,
    /// An empty chest has nothing to learn.
    Nothing,
}

/// Ctrl+R: forgets the chest when it is remembered, else learns `contents` (the container's slots as they are now). The file is written
/// atomically with this player's entry replaced (`store::save_player`); a file of a newer format is not written.
pub fn toggle(game_dir: &Path, player: &str, key: &ChestKey, contents: &[Option<ItemStack>]) -> std::io::Result<Toggled> {
    let path = super::store::path(game_dir);
    let loaded = super::store::load(&path);
    let mut entry = loaded.file.player(player).cloned().unwrap_or_else(|| mc_core::inv_sort::store::PlayerEntry::new(player));
    let result = if entry.forget_chest(key) {
        Toggled::Forgotten
    } else if entry.remember_chest(key, &learn(contents)) {
        Toggled::Remembered
    } else {
        return Ok(Toggled::Nothing);
    };
    super::store::save_player(&path, &entry)?;
    Ok(result)
}

/// The layout remembered for the container the player has open (`None`: it is not a block, nothing is remembered, no scope, or no file).
pub fn remembered_of(p: &crate::player::SandboxPlayer, game_dir: &Path, player: &str, scope: Option<&str>) -> Option<Remembered> {
    let o = p.open.as_ref()?;
    remembered(game_dir, player, &key_of(&o.at?, o.menu.grid.len(), scope?))
}

/// Ctrl + the sort key over the open container: remembers its layout as it is now or forgets it, shows the HUD line and keeps the open window's
/// `remembered` flag (the button's dot) right. `None`: there is nothing to do (not a block, no scope) or the file could not be written (reported on
/// stderr).
pub fn remember_open(p: &mut crate::player::SandboxPlayer, game_dir: &Path, player: &str, scope: Option<&str>) -> Option<Toggled> {
    let o = p.open.as_ref()?;
    let n = o.menu.grid.len();
    let key = key_of(&o.at?, n, scope?);
    let contents: Vec<Option<ItemStack>> = (0..n).map(|i| p.open_slot(i)).collect();
    match toggle(game_dir, player, &key, &contents) {
        Ok(t) => {
            if let Some(msg) = message(t) {
                p.set_overlay_message(msg, false);
            }
            if let Some(o) = p.open.as_mut() {
                o.remembered = t == Toggled::Remembered || (t == Toggled::Nothing && o.remembered);
            }
            Some(t)
        }
        Err(e) => {
            eprintln!("[client] sorting: cannot write rust-sorting.txt: {e}");
            None
        }
    }
}

/// The HUD overlay line of an explicit action (the way vanilla shows a message above the hotbar).
pub fn message(t: Toggled) -> Option<&'static str> {
    match t {
        Toggled::Remembered => Some("Layout remembered"),
        Toggled::Forgotten => Some("Layout forgotten"),
        Toggled::Nothing => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::inv_sort::SortingFile;

    fn world(chests: &[(i32, i32, i32, i32)]) -> impl FnMut(i32, i32, i32) -> i32 + '_ {
        move |x, y, z| chests.iter().find(|c| (c.0, c.1, c.2) == (x, y, z)).map_or(0, |c| c.3)
    }

    #[test]
    fn a_single_chest_the_ender_chest_and_the_small_containers_are_blocks() {
        let w = [(1, 64, 1, CHEST), (5, 64, 5, ENDER_CHEST), (7, 64, 7, DROPPER), (9, 64, 9, HOPPER), (11, 64, 11, 61)];
        assert_eq!(block_at(Some((1, 64, 1)), 0, 27, world(&w)), Some(BlockAt { dim: 0, x: 1, y: 64, z: 1, ender: false }));
        assert_eq!(block_at(Some((5, 64, 5)), -1, 27, world(&w)).map(|b| (b.dim, b.ender)), Some((-1, true)));
        assert!(block_at(Some((7, 64, 7)), 0, 9, world(&w)).is_some() && block_at(Some((9, 64, 9)), 0, 5, world(&w)).is_some());
        assert_eq!(block_at(Some((11, 64, 11)), 0, 27, world(&w)), None, "a furnace is not remembered");
        assert_eq!(block_at(Some((1, 64, 1)), 0, 15, world(&w)), None, "the window size must fit the block");
        assert_eq!(block_at(None, 0, 27, world(&w)), None, "no click on a block: a minecart or a donkey");
    }

    #[test]
    fn a_double_chest_is_keyed_by_the_lower_corner_whichever_half_was_clicked() {
        let w = [(3, 64, 8, CHEST), (4, 64, 8, CHEST), (10, 64, 2, TRAPPED_CHEST), (10, 64, 3, TRAPPED_CHEST)];
        let a = block_at(Some((3, 64, 8)), 0, 54, world(&w)).unwrap();
        let b = block_at(Some((4, 64, 8)), 0, 54, world(&w)).unwrap();
        assert_eq!(a, b);
        assert_eq!((a.x, a.z), (3, 8));
        let c = block_at(Some((10, 64, 3)), 0, 54, world(&w)).unwrap();
        assert_eq!((c.x, c.z), (10, 2));
        assert_eq!(block_at(Some((3, 64, 8)), 0, 27, world(&w)).map(|b| (b.x, b.z)), Some((3, 8)), "a single window keeps the clicked block");
        let lone = [(0, 64, 0, CHEST)];
        assert_eq!(block_at(Some((0, 64, 0)), 0, 54, world(&lone)), None, "no other half known: not remembered");
    }

    #[test]
    fn the_key_of_the_ender_chest_leaves_out_the_position() {
        let ender = BlockAt { dim: 0, x: 5, y: 64, z: 5, ender: true };
        assert_eq!(key_of(&ender, 27, "world-a").at, ChestAt::Ender);
        let chest = BlockAt { dim: -1, x: 1, y: 2, z: 3, ender: false };
        assert_eq!(key_of(&chest, 54, "server-x_25565").at, ChestAt::Block { dim: -1, x: 1, y: 2, z: 3, slots: 54 });
    }

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mc-sort-remember-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn ctrl_r_remembers_then_forgets_and_the_file_round_trips() {
        let d = dir("toggle");
        let at = BlockAt { dim: 0, x: 120, y: 64, z: -30, ender: false };
        let key = key_of(&at, 27, "world-New_World");
        let mut chest: Vec<Option<ItemStack>> = vec![None; 27];
        chest[0] = Some(ItemStack::new(4, 64, 0));
        chest[13] = Some(ItemStack::new(264, 3, 0));
        assert_eq!(remembered(&d, "Steve", &key), None);
        assert_eq!(toggle(&d, "Steve", &key, &chest).unwrap(), Toggled::Remembered);
        // (read back by a fresh load, as the next game would)
        let back = remembered(&d, "Steve", &key).expect("remembered");
        assert_eq!((back[0], back[13], back[1]), (Some((4, 0)), Some((264, 0)), None));
        assert_eq!(remembered(&d, "Alex", &key), None, "per player");
        let text = std::fs::read_to_string(super::super::store::path(&d)).unwrap();
        assert!(text.contains("chest world-New_World 0 120 64 -30 27 = 0:4:0 13:264:0"), "{text}");
        assert!(SortingFile::parse(&text).problems.is_empty());
        assert_eq!(toggle(&d, "Steve", &key, &chest).unwrap(), Toggled::Forgotten);
        assert_eq!(remembered(&d, "Steve", &key), None);
        // an empty chest learns nothing and writes nothing new
        assert_eq!(toggle(&d, "Steve", &key, &vec![None; 27]).unwrap(), Toggled::Nothing);
        assert_eq!(remembered(&d, "Steve", &key), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_of_a_newer_format_is_not_written_by_ctrl_r() {
        let d = dir("newer");
        let p = super::super::store::path(&d);
        let text = "# Rust inventory sorting (format 9). later\nplayer Steve\n";
        std::fs::write(&p, text).unwrap();
        let key = key_of(&BlockAt { dim: 0, x: 1, y: 2, z: 3, ender: false }, 27, "world-a");
        let mut chest: Vec<Option<ItemStack>> = vec![None; 27];
        chest[0] = Some(ItemStack::new(4, 1, 0));
        assert!(toggle(&d, "Steve", &key, &chest).is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), text);
        let _ = std::fs::remove_dir_all(&d);
    }
}
