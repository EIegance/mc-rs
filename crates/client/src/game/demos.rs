//! The demo scenes of the anvil and beacon screens (`--gui anvil|beacon`, for screenshots): the block built in front of the camera
//! with the items the screen shows already in its slots.
//!
//! Environment knobs: `MC_SANDBOX_ANVIL=repair|expensive|rename` (a damaged sword and iron to repair it, the same with a tool
//! worked on many times, a sword with an anvil name), `MC_SANDBOX_XP=<levels>` (the player's levels, default 30);
//! `MC_SANDBOX_BEACON_LEVELS=<0..4>` and `MC_SANDBOX_BEACON_PRIMARY=<effect id>` (default level 4, speed chosen).

use super::*;
use mc_core::block_entity::BlockEntity;

impl Game {
    fn demo_xp(&self) -> i32 {
        std::env::var("MC_SANDBOX_XP").ok().and_then(|v| v.parse().ok()).unwrap_or(30)
    }

    /// `--gui anvil`: an anvil, the player's levels, the item to work on and the material shift-clicked into the inputs.
    pub(super) fn open_demo_anvil(&mut self) -> bool {
        let (x, y, z) = (self.pos.0.floor() as i32 + 2, self.pos.1.floor() as i32 - 1, self.pos.2.floor() as i32);
        let Some(w) = self.world.as_mut() else { return false };
        w.set_block_with_metadata(x, y, z, 145, 0, 3);
        let used = w.block_use(x, y, z, 0, 0.0, None);
        let mode = std::env::var("MC_SANDBOX_ANVIL").unwrap_or_else(|_| "repair".into());
        let xp = self.demo_xp();
        {
            let mut p = self.player.borrow_mut();
            p.xp_level = xp;
            let mut tool = ItemStack::new(267, 1, 120);
            match mode.as_str() {
                // a tool anvilled many times: the prior-work penalty makes it too dear
                "expensive" => mc_core::anvil::set_repair_cost(&mut tool, 63),
                "rename" => mc_core::anvil::set_name(&mut tool, "Excalibur"),
                _ => {}
            }
            p.inv.items[0] = Some(tool);
            p.inv.items[1] = Some(ItemStack::new(265, 5, 0));
        }
        self.open_container(used, (x, y, z));
        let mut p = self.player.borrow_mut();
        // (the hotbar's first two slots are menu slots 30 and 31: a shift-click moves each into an input)
        p.click_open_menu(30, 0, 1);
        p.click_open_menu(31, 0, 1);
        true
    }

    /// `--gui beacon`: a beacon over an iron pyramid with its levels and a chosen effect, an emerald shift-clicked into the
    /// payment slot.
    pub(super) fn open_demo_beacon(&mut self) -> bool {
        let (x, y, z) = (self.pos.0.floor() as i32 + 2, self.pos.1.floor() as i32 - 1, self.pos.2.floor() as i32);
        let levels: i32 = std::env::var("MC_SANDBOX_BEACON_LEVELS").ok().and_then(|v| v.parse().ok()).unwrap_or(4);
        let primary: i32 = std::env::var("MC_SANDBOX_BEACON_PRIMARY").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
        let Some(w) = self.world.as_mut() else { return false };
        for layer in 1..=4i32 {
            for dx in -layer..=layer {
                for dz in -layer..=layer {
                    w.set_block_with_metadata(x + dx, y - layer, z + dz, if layer <= levels { 42 } else { 3 }, 0, 3);
                }
            }
        }
        w.set_block_with_metadata(x, y, z, 138, 0, 3);
        if let Some(BlockEntity::Beacon { levels: l, primary: p, active, .. }) = w.get_block_entity(x, y, z) {
            *l = levels;
            *p = if levels > 0 { primary } else { 0 };
            *active = levels > 0;
        }
        let used = w.block_use(x, y, z, 0, 0.0, None);
        {
            let mut p = self.player.borrow_mut();
            p.inv.items[0] = Some(ItemStack::new(388, 1, 0));
        }
        self.open_container(used, (x, y, z));
        // (the emerald is menu slot 1 + 27 = 28: a single payment item goes into the payment slot)
        self.player.borrow_mut().click_open_menu(28, 0, 1);
        true
    }
}
