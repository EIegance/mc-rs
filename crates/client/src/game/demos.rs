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

    /// `MC_SANDBOX_MAP=hand` (screenshots): survival on a flat patch, an empty map used (a new `map_N` around the player: the inventory
    /// tick paints it a few columns at a time), the filled map held with the head tilted down.
    /// `MC_SANDBOX_MAP=frame`: a stone wall with two item frames in front of the camera, one holding a map with colours of every
    /// palette entry and shade and three decorations (a player marker, a frame marker, one off the edge), one a diamond sword
    /// (`MC_SANDBOX_MIRROR=1` makes the tracker's frame tick run, which adds the frame's own marker).
    pub(super) fn scripted_map(&mut self, mode: &str) {
        match self.age {
            20 => {
                let Some((x0, ground, z0)) = self.flat_patch() else { return };
                if let Some(w) = self.world.as_mut() {
                    if mode == "hand" {
                        // the map reads the columns 64 around the player: all those chunks
                        for cx in ((x0 - 66) >> 4)..=((x0 + 66) >> 4) {
                            for cz in ((z0 - 66) >> 4)..=((z0 + 66) >> 4) {
                                if !w.is_chunk_loaded_at(cx, cz) {
                                    let _ = catch_unwind(AssertUnwindSafe(|| w.load_chunk(cx, cz)));
                                }
                            }
                        }
                    }
                    for dx in -5..=5 {
                        for dy in 1..=4 {
                            w.set_block_with_metadata(x0 + dx, ground + dy, z0 + 6, 1, 0, 3);
                        }
                    }
                }
                self.scene_anchor = Some((x0, ground, z0));
                {
                    let mut p = self.player.borrow_mut();
                    p.creative = false;
                    p.inv.items[0] = (mode == "hand").then(|| ItemStack::new(mc_core::world::maps::EMPTY_MAP, 1, 0));
                    p.select(0);
                }
                if let Some(b) = self.body.as_mut() {
                    crate::survival::set_mode(b, false);
                    b.spawn_protection_ticks = 0;
                }
                self.pos = (x0 as f64 + 0.5, ground as f64 + 1.0 + 1.62, z0 as f64 + if mode == "frame" { 2.5 } else { 0.5 });
                self.prev = self.pos;
                self.sync_body();
                self.yaw = 0.0;
                self.pitch = if mode == "frame" { 0.0 } else { 55.0 };
                self.remesh_now();
            }
            // right click: `EmptyMapItem.startUsing`
            24 if mode == "hand" => self.use_item(),
            26 if mode == "frame" => {
                let Some((x0, ground, z0)) = self.scene_anchor else { return };
                let Some(w) = self.world.as_mut() else { return };
                w.maps.insert(0, demo_map(x0, z0));
                let mut body = crate::survival::make_body(w, "Player", (x0, ground, z0), true);
                // the map in the frame at x0 - 1, a sword in the one at x0 + 1 (on the wall's north face)
                for (x, stack) in [(x0 - 1, ItemStack::new(mc_core::world::maps::FILLED_MAP, 1, 0)), (x0 + 1, ItemStack::new(276, 1, 0))] {
                    let mut frame_item = ItemStack::new(389, 1, 0);
                    w.decoration_item_use_on(&mut body, &mut frame_item, x, ground + 2, z0 + 6, 2);
                    let frame = w.entities().filter_map(|e| if let Entity::Hanging(h) = e { Some(h.base.id) } else { None }).max();
                    if let Some(Entity::Hanging(h)) = frame.and_then(|f| w.entity_map.get_mut(&f)) {
                        if let mc_core::entity::HangingKind::ItemFrame { item, .. } = &mut h.kind {
                            *item = Some(stack);
                        }
                    }
                }
                self.yaw = 0.0;
                self.pitch = 8.0;
            }
            _ => {}
        }
    }
}

/// A map to look at: water round a sand shore, grass with a stone hill and snow on top, every shade in turn along the rows
/// (the colour byte is `id * 4 + shade`), and three decorations.
fn demo_map(x0: i32, z0: i32) -> mc_core::world::MapData {
    use mc_core::world::{MapData, MapDecoration};
    let mut colors = vec![0u8; 16384];
    for z in 0..128i32 {
        for x in 0..128i32 {
            let (dx, dz) = (x - 64, z - 64);
            let r = ((dx * dx + dz * dz) as f64).sqrt();
            let id = if r > 58.0 {
                12
            } else if r > 52.0 {
                2
            } else if (x - 80).abs() + (z - 50).abs() < 14 {
                8
            } else if (x - 80).abs() + (z - 50).abs() < 24 {
                11
            } else if x < 40 && z > 70 {
                7
            } else if x > 85 && z > 80 {
                13
            } else if (60..64).contains(&x) {
                9
            } else {
                1
            };
            // outside the disc nothing is known: the map's unpainted chequer
            let id = if r > 62.0 { 0 } else { id };
            colors[(z * 128 + x) as usize] = if id == 0 { 0 } else { (id * 4 + (x / 6 + z / 6) % 4) as u8 };
        }
    }
    let decoration = |kind: i8, x: i8, z: i8, rotation: i8| MapDecoration { kind, x, z, rotation };
    MapData {
        center_x: x0,
        center_z: z0,
        dimension: 0,
        scale: 0,
        colors,
        holders: Vec::new(),
        decorations: vec![
            ("Player".to_string(), decoration(0, -30, 20, 4)),
            ("frame-1".to_string(), decoration(1, 24, -40, 8)),
            ("far".to_string(), decoration(6, 127, -50, 0)),
        ],
        dirty: false,
    }
}
