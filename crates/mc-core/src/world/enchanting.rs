//! The enchanting table's world side (`EnchantingTableMenu.onContentsChanged`): the bookshelves around the table and the
//! menu's unseeded Random in live play.

use super::*;
use crate::menu::{MenuKind, PlayerMenu};

impl World {
    /// The bookshelf count of `EnchantingTableMenu.onContentsChanged`: for each of the 8 neighbours at the table's height
    /// whose own block and the one above are air, the shelves in the ring behind it (two blocks out; the diagonal ones
    /// also at the knight's moves), at the table's height and one above.
    pub fn enchant_bookshelves(&mut self, x: i32, y: i32, z: i32) -> i32 {
        let mut count = 0;
        for dz in -1..=1 {
            for dx in -1..=1 {
                if (dz != 0 || dx != 0) && self.is_air(x + dx, y, z + dz) && self.is_air(x + dx, y + 1, z + dz) {
                    let shelf = |w: &mut World, px: i32, py: i32, pz: i32| i32::from(w.get_block(px, py, pz) == 47);
                    count += shelf(self, x + dx * 2, y, z + dz * 2);
                    count += shelf(self, x + dx * 2, y + 1, z + dz * 2);
                    if dx != 0 && dz != 0 {
                        count += shelf(self, x + dx * 2, y, z + dz);
                        count += shelf(self, x + dx * 2, y + 1, z + dz);
                        count += shelf(self, x + dx, y, z + dz * 2);
                        count += shelf(self, x + dx, y + 1, z + dz * 2);
                    }
                }
            }
        }
        count
    }

    /// Before a click in an enchanting table menu: the bookshelves as they are now, and (live play) the menu's own
    /// `new Random()`, made on first use. The oracle pins the Random instead.
    pub fn enchant_prepare(&mut self, menu: &mut PlayerMenu) {
        if let MenuKind::Enchant(x, y, z) = menu.kind {
            menu.enchant.bookshelves = self.enchant_bookshelves(x, y, z);
            if menu.enchant.random.is_none() {
                if let Some(seed) = self.next_live_seed() {
                    menu.enchant.random = Some(mc_jvm::JavaRandom::new(seed));
                }
            }
        }
    }
}
