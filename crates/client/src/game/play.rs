//! Scripted sandbox scenes for the playability work (D176), for screenshots and for checking the click paths without a mouse
//! (`MC_SANDBOX_PLAY=<mode>`; each run prints `[play]` lines):
//!
//! - `use`: a row of right-click blocks (note block, door, trap door, fence gate, lever, button, cauldron, flower pot, cake, jukebox,
//!   repeater, dragon egg) clicked in turn through the real use path; the block's metadata before and after is printed.
//! - `open:<block id>[:meta]`: that block (an enchanting table, a brewing stand, an ender chest, ...) in front of the camera,
//!   right-clicked: its screen opens.
//! - `item:<id>[:meta]` with `MC_SANDBOX_PLAY_ACT=none|swing|use|punch` and `MC_SANDBOX_PLAY_FOOD=<level>`: that item held in the first
//!   person view, optionally with a swing, held right button (eating, drinking, a bow drawn) or a left click on the ground.
//! - `frame`: an item frame put on a wall, a sword put in it and the frame turned, by right clicks.
//! - `armor`: iron armour with a diamond helmet worn (the armour bar).
//! - `bed`: a bed at night, right-clicked: the body sleeps (the pillow view, the dimmed screen, the sleep screen); after 100 ticks the
//!   night is skipped.
//! - `hurt`, `fire`, `wall`, `water`: the hurt tilt, the burning overlay, the view from inside a block, the view under water.
//! - `effects`: potion effects on the body (the hearts, the food, the inventory's effect list).
//! - `items`: every item id right-clicked on the ground in turn; what each one did (or refused) is printed.
//! - `torch` (D181): a torch placed 5 blocks inside a chunk in both directions; the sections beside and diagonal to it (across the
//!   chunk edges, not face-adjacent to the torch's section) must get new meshes with the new light within a few ticks. Prints
//!   `[torch]` lines and `[torch] result PASS` / `FAIL`.
//! - `anim` (D202): water, lava, fire, a nether portal and an enchanting table in front of the camera, a compass and a clock in
//!   the hotbar: for checking that the textures animate (shots some ticks apart differ) and that the book is drawn.
//! - `tnt` (D204): the world `tools/screens/build_world.py tnt` (open it with `--open play:tnt`): four stations, each a TNT block in front of a wall.
//!   The body is put 3.5 blocks from the first, a flint and steel is used on the TNT through the real use path, and 450 ticks later the blocks of
//!   the station's box and of its witness box are printed as `[tnt] blocks x0,y0,z0,x1,y1,z1: <hex>`; then the next station; the run exits
//!   at the end (`tools/scripts/check_tnt_crater.py --sandbox` runs it and reads the lines).
//! - `drop`, `xp`, `pick` (D207): the drop key, experience orbs and the middle click (see `play_items.rs`).
//! - `fly[:<blocks a tick>]` (PERF.md round 2): from tick 20 the creative body flies east (+x) 30 blocks above where it stood,
//!   at that speed (default 1), through new terrain: generation, population and meshing on the way (`MC_FRAME_LOG` times it).

use super::*;
use mc_core::entity::EffectInstance;

impl Game {
    /// A flat patch, the body in survival standing on it facing south (+z), the camera on it.
    pub(super) fn play_setup(&mut self, pitch: f32) -> Option<(i32, i32, i32)> {
        let (x0, ground, z0) = self.flat_patch()?;
        self.scene_anchor = Some((x0, ground, z0));
        {
            let mut p = self.player.borrow_mut();
            p.creative = false;
            for s in p.inv.items.iter_mut() {
                *s = None;
            }
            p.select(0);
        }
        if let Some(b) = self.body.as_mut() {
            survival::set_mode(b, false);
            b.spawn_protection_ticks = 0;
        }
        self.pos = (x0 as f64 + 0.5, ground as f64 + 1.0 + 1.62, z0 as f64 + 0.5);
        self.prev = self.pos;
        self.sync_body();
        self.yaw = 0.0;
        self.pitch = pitch;
        self.remesh_now();
        Some((x0, ground, z0))
    }

    /// The crosshair on a face of a block (the middle of it).
    pub(super) fn aim_block(&mut self, x: i32, y: i32, z: i32, face: usize) {
        self.target = Some(Hit { x, y, z, face, fx: 0.5, fy: if face == 1 { 1.0 } else { 0.5 }, fz: 0.5 });
    }

    pub(super) fn give(&mut self, slot: usize, id: i32, size: i32, meta: i32) {
        self.player.borrow_mut().inv.items[slot] = Some(ItemStack::new(id, size, meta));
    }

    pub(super) fn scripted_play(&mut self, mode: &str) {
        let (kind, arg) = mode.split_once(':').unwrap_or((mode, ""));
        match kind {
            "use" => self.play_use(),
            "open" => self.play_open(arg),
            "item" => self.play_item(arg),
            "bed" => self.play_bed(),
            "frame" => self.play_frame(),
            "armor" => self.play_armor(),
            "hurt" | "fire" | "wall" | "water" => self.play_view(kind),
            "effects" => self.play_effects(),
            "items" => self.play_items(),
            "torch" => self.play_torch(),
            "fly" => self.play_fly(arg),
            "anim" => self.play_anim(),
            "tnt" => self.play_tnt(),
            "sound" => self.play_sound(arg),
            "drop" | "xp" | "pick" => self.play_hands(kind, arg),
            "d210" => self.play_d210(arg),
            "chestbreak" => self.play_chestbreak(arg),
            "pause" => self.play_pause(arg),
            "save" => self.play_save(arg),
            _ => {
                if self.age == 20 {
                    eprintln!("[play] unknown mode {mode}");
                }
            }
        }
    }

    /// `MC_SANDBOX_PLAY=tp:X,Y,Z` (slice U1, `tools/scripts/check_tp_far.py`): `/tp NAME X Y Z` typed as a chat line at tick 40 with no
    /// input after it; the camera is printed (`[tp] TAG pos x feet_y z`) before, 1, 3 and 13 ticks after, and at tick 250 (`[tp] done`).
    pub(super) fn play_tp(&mut self, ctx: &Ctx, arg: &str) {
        let tag = match self.age {
            40 => {
                ctx.chat.borrow_mut().outgoing.push(format!("/tp {} {}", self.local_name, arg.replace(',', " ")));
                "before"
            }
            41 => "t1",
            43 => "t3",
            53 => "t13",
            250 => "late",
            _ => return,
        };
        eprintln!("[tp] {tag} {}", self.script_state().split(" yaw ").next().unwrap_or(""));
        if tag == "late" {
            eprintln!("[tp] done");
        }
    }

    /// `chestbreak:single|double|triple|plain` (play-test 2: breaking a chest with items crashed the client): chests (one, a double, a row of
    /// three, or the same with metadata 0) filled with stacks, broken one by one by the left button, the world ticking on; prints what each
    /// break did (`[chest]` lines) and `[chest] result PASS` when no `Not ported` message came up.
    fn play_chestbreak(&mut self, arg: &str) {
        match self.age {
            20 => {
                let Some((x0, g, z0)) = self.play_setup(45.0) else { return };
                let cells: Vec<(i32, i32)> = match arg.split(',').next().unwrap_or("single") {
                    "double" => vec![(x0, z0 + 2), (x0 + 1, z0 + 2)],
                    "triple" => vec![(x0 - 1, z0 + 2), (x0, z0 + 2), (x0 + 1, z0 + 2)],
                    _ => vec![(x0, z0 + 2)],
                };
                let meta0 = arg.contains("meta0");
                if arg.contains("creative") {
                    self.player.borrow_mut().creative = true;
                    if let Some(b) = self.body.as_mut() {
                        survival::set_mode(b, true);
                    }
                }
                if let Some(w) = self.world.as_mut() {
                    for &(x, z) in &cells {
                        w.set_block_with_metadata(x, g + 1, z, 54, if meta0 { 0 } else { 3 }, 3);
                        w.chest_set_item(x, g + 1, z, 0, ItemStack::new(4, 40, 0));
                        w.chest_set_item(x, g + 1, z, 5, ItemStack::new(17, 3, 0));
                        w.chest_set_item(x, g + 1, z, 13, ItemStack::new(276, 1, 17));
                    }
                }
                self.scene_cells = cells;
                eprintln!("[chest] {} chests at {x0} {} {z0}+2", self.scene_cells.len(), g + 1);
            }
            30 => {
                if let Some(&(x, z)) = self.scene_cells.first() {
                    let g = self.scene_anchor.map_or(64, |a| a.1);
                    self.aim_block(x, g + 1, z, 1);
                    self.break_block();
                    eprintln!("[chest] broke the first at {x} {z}: block now {:?}", self.world.as_mut().map(|w| w.get_block(x, g + 1, z)));
                }
            }
            40 => {
                if self.scene_cells.len() > 1 {
                    let g = self.scene_anchor.map_or(64, |a| a.1);
                    let (x, z) = self.scene_cells[self.scene_cells.len() - 1];
                    self.aim_block(x, g + 1, z, 1);
                    self.break_block();
                    eprintln!("[chest] broke the last at {x} {z}");
                }
            }
            60 => {
                let said = self.message.as_ref().map(|m| m.0.clone());
                match said {
                    Some(m) if m.contains("Not ported") => eprintln!("[chest] result FAIL: {m}"),
                    _ => eprintln!("[chest] result PASS"),
                }
            }
            _ => {}
        }
    }

    /// `pause:inv|menu|chat` (D206): the body is put 6 blocks up and falls; at tick 24 the inventory, the game menu or the chat opens.
    /// With `MC_SANDBOX_PROBE=1` (`play_probe`) the body's height and the world's time are printed every 5 ticks: the inventory and the
    /// chat leave them running, the game menu stops them (and the view).
    fn play_pause(&mut self, arg: &str) {
        match self.age {
            20 => {
                if self.play_setup(0.0).is_none() {
                    return;
                }
                self.pos.1 += 6.0;
                self.prev = self.pos;
                self.sync_body();
            }
            24 => match arg {
                "menu" => self.open_menu_request = true,
                _ => self.open_inventory_request = true,
            },
            _ => {}
        }
    }

    /// `MC_SANDBOX_PROBE=1`: one `[probe]` line every 5 ticks from tick 20, whatever screen is open (the scripted modes only run
    /// while none is).
    pub(super) fn play_probe(&mut self, paused: bool) {
        if self.age < 20 || self.age % 5 != 0 {
            return;
        }
        let (time, day) = self.world.as_ref().map_or((0, 0), |w| (w.time, w.day_time));
        let (y, vy, sleeping, st) = self.body.as_ref().map_or((0.0, 0.0, false, 0), |b| (b.base.y, b.base.velocity_y, b.living.sleeping, b.sleeping_time));
        eprintln!(
            "[probe] age {} paused {paused} y {y:.4} vy {vy:.4} time {time} day {day} sleeping {sleeping} sleep_ticks {st} render_ticks {} camera_y {:.4}",
            self.age, self.render_ticks, self.pos.1
        );
    }

    /// The summary line of what the last click changed: the block's id and metadata, a screen, the message line.
    fn play_state(&mut self, x: i32, y: i32, z: i32) -> String {
        let (id, meta) = self.block_at(x, y, z);
        let screen = self.player.borrow().open.is_some();
        let msg = self.message.as_ref().map(|m| m.0.clone());
        format!("block {id}:{meta} screen {screen} sleeping {} message {msg:?}", self.sleeping())
    }

    fn play_use(&mut self) {
        // the row, at z0 + 3, every 2 blocks from x0 - 10
        const NAMES: [&str; 12] = ["note block", "door", "trap door", "fence gate", "lever", "stone button", "cauldron", "flower pot", "cake", "jukebox", "repeater", "dragon egg"];
        match self.age {
            20 => {
                let Some((x0, g, z0)) = self.play_setup(10.0) else { return };
                let Some(w) = self.world.as_mut() else { return };
                let y = g + 1;
                let z = z0 + 3;
                let x = |i: i32| x0 - 11 + i * 2;
                w.set_block_with_metadata(x(0), y, z, 25, 0, 3);
                w.set_block_with_metadata(x(1), y, z, 64, 0, 3);
                w.set_block_with_metadata(x(1), y + 1, z, 64, 8, 3);
                w.set_block_with_metadata(x(2), y, z, 96, 0, 3);
                w.set_block_with_metadata(x(3), y, z, 107, 0, 3);
                w.set_block_with_metadata(x(4), y, z, 1, 0, 3);
                w.set_block_with_metadata(x(4), y, z - 1, 69, 4, 3);
                w.set_block_with_metadata(x(5), y, z, 1, 0, 3);
                w.set_block_with_metadata(x(5), y, z - 1, 77, 4, 3);
                w.set_block_with_metadata(x(6), y, z, 118, 0, 3);
                w.set_block_with_metadata(x(7), y, z, 140, 0, 3);
                w.set_block_with_metadata(x(8), y, z, 92, 0, 3);
                w.set_block_with_metadata(x(9), y, z, 84, 0, 3);
                w.set_block_with_metadata(x(10), y, z, 93, 0, 3);
                w.set_block_with_metadata(x(11), y, z, 122, 0, 3);
                self.give(0, 326, 1, 0);
                self.give(1, 38, 1, 0);
                self.give(2, 2256, 1, 0);
                self.remesh_now();
                eprintln!("[play] row built at y {y} z {z} from x {}", x(0));
            }
            // one click every 6 ticks
            t if t >= 30 && (t - 30) % 6 == 0 && ((t - 30) / 6) < 12 => {
                let Some((x0, g, z0)) = self.scene_anchor else { return };
                let i = (t - 30) / 6;
                let (x, y, z) = (x0 - 11 + i * 2, g + 1, z0 + 3);
                // the held item the block wants (a water bucket for the cauldron, a flower for the pot, a disc for the jukebox)
                let slot = match i {
                    6 => 0,
                    7 => 1,
                    9 => 2,
                    _ => 3,
                };
                self.player.borrow_mut().select(slot);
                // the lever and the button are clicked on their own face (north of the stone block), the rest on top
                let (cx, cy, cz, face) = if matches!(i, 4 | 5) { (x, y, z - 1, 2) } else { (x, y, z, 1) };
                // a door is clicked on its lower half
                let before = self.play_state(cx, cy, cz);
                self.message = None;
                self.aim_block(cx, cy, cz, face);
                self.use_item();
                let after = self.play_state(cx, cy, cz);
                let upper = if i == 1 { format!(" upper {:?}", self.block_at(x, y + 1, z)) } else { String::new() };
                eprintln!("[play] {}: {before} -> {after}{upper}", NAMES[i as usize]);
                if self.player.borrow().open.is_some() {
                    self.player.borrow_mut().close_open_menu();
                }
            }
            // the camera on the row
            t if t == 30 + 6 * 12 + 2 => {
                self.pitch = 20.0;
                self.yaw = 0.0;
                self.remesh_now();
            }
            _ => {}
        }
    }

    fn play_open(&mut self, arg: &str) {
        let (id, meta) = {
            let mut it = arg.split(':').map(|n| n.parse::<i32>().unwrap_or(0));
            (it.next().unwrap_or(58), it.next().unwrap_or(0))
        };
        match self.age {
            20 => {
                let Some((x0, g, z0)) = self.play_setup(25.0) else { return };
                let Some(w) = self.world.as_mut() else { return };
                w.set_block_with_metadata(x0, g + 1, z0 + 2, id, meta, 3);
                if id == 116 {
                    // bookshelves in the ring two blocks out
                    for dx in -2i32..=2 {
                        for dz in -2i32..=2 {
                            if dx.abs() == 2 || dz.abs() == 2 {
                                w.set_block_with_metadata(x0 + dx, g + 1, z0 + 2 + dz, 47, 0, 3);
                                w.set_block_with_metadata(x0 + dx, g + 2, z0 + 2 + dz, 47, 0, 3);
                            }
                        }
                    }
                    self.give(0, 276, 1, 0);
                    self.player.borrow_mut().xp_level = 30;
                }
                self.remesh_now();
            }
            24 => {
                let Some((x0, g, z0)) = self.scene_anchor else { return };
                if id == 130 {
                    // something in the ender chest, so the screen shows a slot used
                    self.player.borrow_mut().ender_items[4] = Some(ItemStack::new(264, 3, 0));
                }
                self.aim_block(x0, g + 1, z0 + 2, 1);
                self.use_item();
                let s = self.play_state(x0, g + 1, z0 + 2);
                eprintln!("[play] open {id}:{meta}: {s}");
                if id == 116 {
                    // the sword goes into the table's slot (a shift-click)
                    self.player.borrow_mut().click_open_menu(28, 0, 1);
                }
            }
            _ => {}
        }
    }

    /// `MC_SANDBOX_PLAY=torch`: see the module comment. Tick 20 builds the patch, 30 takes the meshes' hashes and places the torch
    /// (block 50, metadata 5: standing on the floor) at local (5, _, 5) of its chunk, 31..=45 watch which sections got a new mesh.
    /// `MC_SANDBOX_PLAY=tnt` (D204), see the module documentation.
    fn play_tnt(&mut self) {
        const STATIONS: [(i32, i32); 4] = [(24, 24), (56, 24), (24, 56), (88, 24)];
        const START: i32 = 40;
        const SPAN: i32 = 520;
        if self.age < START {
            return;
        }
        let k = ((self.age - START) / SPAN) as usize;
        let t = (self.age - START) % SPAN;
        if k >= STATIONS.len() {
            eprintln!("[tnt] done");
            std::process::exit(0);
        }
        let (x, z) = STATIONS[k];
        match t {
            0 => {
                self.pos = (x as f64 + 0.5, 4.0 + 1.62, z as f64 - 3.5);
                self.prev = self.pos;
                self.sync_body();
                self.yaw = 0.0;
                self.pitch = 12.0;
                eprintln!("[tnt] station {x},{z}: the body at {:?}", self.pos);
            }
            40 => {
                self.give(0, 259, 1, 0);
                self.player.borrow_mut().select(0);
                let before = self.block_at(x, 4, z);
                self.aim_block(x, 4, z, 2);
                self.use_item();
                eprintln!("[tnt] station {x},{z}: used on {before:?}, now {:?}", self.block_at(x, 4, z));
            }
            t if t == 40 + 450 => {
                for b in [(x - 12, 3, z - 8, x + 12, 16, z + 12), (2 * x - 12, 4, 2 * z - 12, 2 * x + 12, 18, 2 * z + 12)] {
                    let mut hex = String::new();
                    for bx in b.0..=b.3 {
                        for by in b.1..=b.4 {
                            for bz in b.2..=b.5 {
                                let (id, meta) = self.block_at(bx, by, bz);
                                hex.push_str(&format!("{:02x}{:02x}", id as u8, meta as u8));
                            }
                        }
                    }
                    eprintln!("[tnt] blocks {},{},{},{},{},{}: {hex}", b.0, b.1, b.2, b.3, b.4, b.5);
                }
            }
            _ => {}
        }
    }

    fn play_torch(&mut self) {
        const WATCH: usize = 3;
        match self.age {
            20 => {
                self.mesh_hashes = Some((Default::default(), Default::default()));
                let Some((x0, g, z0)) = self.play_setup(30.0) else { return };
                eprintln!("[torch] patch at {x0} {g} {z0}");
            }
            30 => {
                let Some((x0, g, z0)) = self.scene_anchor else { return };
                let xb = (x0 - 6..=x0 + 9).find(|x| x & 15 == 5).unwrap();
                let zb = (z0 + 2..=z0 + 17).find(|z| z & 15 == 5).unwrap();
                if let Some(h) = self.mesh_hashes.as_mut() {
                    h.1 = h.0.clone();
                }
                if let Some(w) = self.world.as_mut() {
                    w.set_block_with_metadata(xb, g + 1, zb, 50, 5, 3);
                    eprintln!("[torch] placed at {xb} {} {zb}: light {} at the torch, {} six blocks west, {} diagonally across the corner", g + 1, w.get_light(mc_core::world::LightType::Block, xb, g + 1, zb), w.get_light(mc_core::world::LightType::Block, xb - 6, g + 1, zb), w.get_light(mc_core::world::LightType::Block, xb - 6, g + 1, zb - 6));
                }
            }
            31..=45 => {
                let Some((x0, g, z0)) = self.scene_anchor else { return };
                let xb = (x0 - 6..=x0 + 9).find(|x| x & 15 == 5).unwrap();
                let zb = (z0 + 2..=z0 + 17).find(|z| z & 15 == 5).unwrap();
                let (cx, cz, sy) = (xb >> 4, zb >> 4, g >> 4);
                // the ground's top faces read the light of the cells above them: the section across the x edge, across the z edge, and the diagonal one
                let watch: [(i32, i32, i32); WATCH] = [(cx - 1, sy, cz), (cx, sy, cz - 1), (cx - 1, sy, cz - 1)];
                let Some((now, base)) = self.mesh_hashes.as_ref() else { return };
                let changed: Vec<bool> = watch.iter().map(|k| now.get(k) != base.get(k)).collect();
                let tick = self.age - 30;
                if self.age == 31 || changed.iter().all(|&c| c) || self.age == 45 {
                    eprintln!("[torch] {tick} ticks after the torch: sections {watch:?} re-meshed {changed:?}, queue {}", self.mesh.len());
                }
                if changed.iter().all(|&c| c) {
                    eprintln!("[torch] result PASS after {tick} ticks");
                    self.mesh_hashes = None;
                } else if self.age == 45 {
                    eprintln!("[torch] result FAIL: not all re-meshed within 15 ticks");
                    self.mesh_hashes = None;
                }
            }
            _ => {}
        }
    }

    fn play_item(&mut self, arg: &str) {
        let (id, meta) = {
            let mut it = arg.split(':').map(|n| n.parse::<i32>().unwrap_or(0));
            (it.next().unwrap_or(276), it.next().unwrap_or(0))
        };
        let act = std::env::var("MC_SANDBOX_PLAY_ACT").unwrap_or_else(|_| "none".into());
        match self.age {
            20 => {
                let Some((x0, g, z0)) = self.play_setup(12.0) else { return };
                if let Some(w) = self.world.as_mut() {
                    // a stone wall to look at beyond the hand
                    for dx in -6..=6 {
                        for dy in 1..=4 {
                            w.set_block_with_metadata(x0 + dx, g + dy, z0 + 9, 1, 0, 3);
                        }
                    }
                }
                if id > 0 {
                    self.give(0, id, 1, meta);
                }
                self.give(1, 262, 20, 0);
                self.player.borrow_mut().select(0);
                if let Ok(food) = std::env::var("MC_SANDBOX_PLAY_FOOD") {
                    if let Some(b) = self.body.as_mut() {
                        b.food_level = food.parse().unwrap_or(6);
                        b.saturation = 0.0;
                    }
                }
                self.remesh_now();
                eprintln!("[play] holding {id}:{meta}");
            }
            // (the equip animation is over after ~8 ticks)
            // a bow drawn for 26 ticks and released
            60 if act == "shoot" => self.scripted_use = false,
            34 => match act.as_str() {
                "use" | "shoot" => self.scripted_use = true,
                "swing" => self.swing_arm(),
                "punch" => {
                    self.target = self.raycast();
                    self.break_block();
                }
                _ => {}
            },
            _ => {}
        }
        if self.age >= 34 && self.age % 10 == 4 && self.age < 130 {
            if let Some(b) = self.body.as_ref() {
                let ents = self.world.as_ref().map_or(0, |w| w.entities().filter(|e| Some(e.base().id) != self.mirror_id).count());
                let held = self.player.borrow().inv.items[0].as_ref().map(|s| (s.id, s.size));
                eprintln!(
                    "[play] tick {}: using {:?} timer {} swing {:.2} food {} hand height {:.2} held {held:?} entities {ents}",
                    self.age, b.item_in_use, b.item_use_timer, b.living.attack_animation_progress, b.food_level, self.hand.height
                );
            }
        }
    }

    /// An item frame on a wall (the item frame in hand), a sword in it (the sword in hand), then the frame turned twice.
    fn play_frame(&mut self) {
        let frame_state = |g: &Game| -> String {
            let w = g.world.as_ref().unwrap();
            let f: Vec<String> = w
                .entities()
                .filter_map(|e| match e {
                    Entity::Hanging(h) => match &h.kind {
                        mc_core::entity::HangingKind::ItemFrame { item, rotation, .. } => Some(format!("frame item {:?} rotation {rotation}", item.as_ref().map(|i| i.id))),
                        _ => None,
                    },
                    _ => None,
                })
                .collect();
            format!("{f:?}")
        };
        match self.age {
            20 => {
                let Some((x0, g, z0)) = self.play_setup(2.0) else { return };
                if let Some(w) = self.world.as_mut() {
                    for dx in -3..=3 {
                        for dy in 1..=4 {
                            w.set_block_with_metadata(x0 + dx, g + dy, z0 + 3, 1, 0, 3);
                        }
                    }
                }
                self.give(0, 389, 2, 0);
                self.give(1, 276, 1, 0);
                self.remesh_now();
            }
            // the frame on the wall's near face
            26 => {
                let Some((x0, g, z0)) = self.scene_anchor else { return };
                self.aim_block(x0, g + 2, z0 + 3, 2);
                self.use_item();
                eprintln!("[play] frame placed: {} message {:?}", frame_state(self), self.message.as_ref().map(|m| m.0.clone()));
            }
            // the crosshair on the frame: a sword goes in, then it turns
            30 | 34 | 38 => {
                if self.age == 30 {
                    self.player.borrow_mut().select(1);
                }
                self.pitch = 0.0;
                self.target = self.raycast();
                let hang: Vec<_> = self.world.as_ref().unwrap().entities().filter_map(|e| if let Entity::Hanging(h) = e { Some((h.base.x, h.base.y, h.base.z, h.base.shape)) } else { None }).collect();
                eprintln!("[play] pick {:?} eye {:?} frames {hang:?}", self.pick_entity().is_some(), self.pos);
                self.use_item();
                eprintln!("[play] tick {}: {}", self.age, frame_state(self));
            }
            _ => {}
        }
    }

    /// A body in iron armour (the armour bar), hit once.
    fn play_armor(&mut self) {
        if self.age == 20 {
            if self.play_setup(10.0).is_none() {
                return;
            }
            let mut p = self.player.borrow_mut();
            // boots, leggings, chestplate, helmet (iron: 306 helmet .. 309 boots; the leather boots and a diamond helmet mixed in)
            p.inv.armor[0] = Some(ItemStack::new(309, 1, 0));
            p.inv.armor[1] = Some(ItemStack::new(308, 1, 0));
            p.inv.armor[2] = Some(ItemStack::new(307, 1, 0));
            p.inv.armor[3] = Some(ItemStack::new(310, 1, 0));
            eprintln!("[play] armour protection {}", p.armor_protection());
        }
    }

    fn play_bed(&mut self) {
        match self.age {
            20 => {
                let Some((x0, g, z0)) = self.play_setup(20.0) else { return };
                if let Some(w) = self.world.as_mut() {
                    // a bed (foot at z0 + 2, head at z0 + 3, feet to the north), night time
                    w.set_block_with_metadata(x0, g + 1, z0 + 2, 26, 0, 3);
                    w.set_block_with_metadata(x0, g + 1, z0 + 3, 26, 8, 3);
                    w.day_time = 14000;
                    w.time = 14000;
                }
                self.remesh_now();
            }
            // the night's darkness is computed by the world tick
            30 => {
                let Some((x0, g, z0)) = self.scene_anchor else { return };
                self.aim_block(x0, g + 1, z0 + 2, 1);
                let t0 = self.world.as_ref().map_or(0, |w| w.day_time);
                self.use_item();
                let sleeping = self.sleeping();
                eprintln!("[play] bed clicked at day time {t0}: sleeping {sleeping} message {:?}", self.message.as_ref().map(|m| m.0.clone()));
            }
            // `MC_SANDBOX_PLAY_WAKE=<tick>`: "Leave Bed" is pressed at that tick
            t if Some(t) == std::env::var("MC_SANDBOX_PLAY_WAKE").ok().and_then(|v| v.parse().ok()) => {
                self.wake_up();
                let b = self.body.as_ref();
                eprintln!("[play] woke up at tick {t}: sleeping {} eyes {:?} spawn {:?}", self.sleeping(), self.pos, b.and_then(|b| b.spawn_point));
            }
            t if t >= 31 && t % 20 == 0 => {
                let (dt, sl) = (self.world.as_ref().map_or(0, |w| w.day_time), self.body.as_ref().map_or(0, |b| b.sleeping_time));
                eprintln!("[play] tick {t}: sleeping {} time {sl} day time {dt} spawn {:?}", self.sleeping(), self.body.as_ref().and_then(|b| b.spawn_point));
            }
            _ => {}
        }
    }

    /// `anim` (D202): the animated textures and the enchanting table's book in front of the camera - a water basin, a lava
    /// basin, a fire on netherrack, a nether portal, an enchanting table - and a compass and a clock in the hotbar. The
    /// run takes screenshots some ticks apart (`--do wait:N|shot:a.png|wait:N|shot:b.png`) and compares them.
    fn play_anim(&mut self) {
        if self.age != 20 {
            return;
        }
        let Some((x0, g, z0)) = self.play_setup(25.0) else { return };
        let Some(w) = self.world.as_mut() else { return };
        let y = g + 1;
        let (z_lo, z_hi) = (z0 + 5, z0 + 9);
        // two basins sharing a wall: water at x0 - 8 .. x0 - 5, lava at x0 - 4 .. x0 - 1 (stone ring, liquid sources inside)
        for x in (x0 - 9)..=x0 {
            for z in z_lo..=z_hi {
                if x == x0 - 9 || x == x0 - 5 || x == x0 || z == z_lo || z == z_hi {
                    w.set_block_with_metadata(x, y, z, 1, 0, 3);
                }
            }
        }
        for x in (x0 - 8)..=(x0 - 6) {
            for z in (z_lo + 1)..=(z_hi - 1) {
                w.set_block_with_metadata(x, y, z, 9, 0, 3);
            }
        }
        for x in (x0 - 4)..=(x0 - 2) {
            for z in (z_lo + 1)..=(z_hi - 1) {
                w.set_block_with_metadata(x, y, z, 11, 0, 3);
            }
        }
        // a fire on netherrack
        w.set_block_with_metadata(x0 + 2, y, z0 + 6, 87, 0, 3);
        w.set_block_with_metadata(x0 + 2, y + 1, z0 + 6, 51, 0, 3);
        // a nether portal in the x plane: obsidian frame 4 wide, 5 tall, the portal inside
        for x in (x0 + 4)..=(x0 + 7) {
            for dy in 0..=4 {
                let edge = x == x0 + 4 || x == x0 + 7 || dy == 0 || dy == 4;
                w.set_block_with_metadata(x, y + dy, z0 + 9, if edge { 49 } else { 90 }, if edge { 0 } else { 1 }, 3);
            }
        }
        // an enchanting table beside the player
        w.set_block_with_metadata(x0 + 2, y, z0 + 2, 116, 0, 3);
        self.give(0, 345, 1, 0);
        self.give(1, 347, 1, 0);
        self.remesh_now();
        eprintln!("[play] anim scene built at y {y} from x {x0}");
    }

    fn play_fly(&mut self, arg: &str) {
        let speed: f64 = arg.parse().unwrap_or(1.0);
        if self.age == 20 {
            self.player.borrow_mut().creative = true;
            if let Some(b) = self.body.as_mut() {
                survival::set_mode(b, true);
                b.abilities.flying = true;
            }
            self.pos.1 += 30.0;
            self.yaw = -90.0;
            self.pitch = 10.0;
            self.prev = self.pos;
            self.sync_body();
            eprintln!("[play] fly from {:.1} {:.1} {:.1} at {speed} blocks a tick", self.pos.0, self.pos.1, self.pos.2);
        } else if self.age > 20 {
            self.prev = self.pos;
            self.pos.0 += speed;
            self.sync_body();
            if self.age % 100 == 0 {
                let n = self.world.as_ref().map_or(0, |w| w.chunk_map().len());
                eprintln!("[play] fly tick {} at x {:.1}, {n} chunks", self.age, self.pos.0);
            }
        }
    }

    fn play_view(&mut self, kind: &str) {
        match self.age {
            20 => {
                let Some((x0, g, z0)) = self.play_setup(10.0) else { return };
                if let (Some(w), "water") = (self.world.as_mut(), kind) {
                    for dx in -4..=4 {
                        for dz in -4..=4 {
                            for dy in 0..=3 {
                                w.set_block_with_metadata(x0 + dx, g + 1 + dy, z0 + dz, 9, 0, 3);
                            }
                        }
                    }
                }
                self.remesh_now();
            }
            // the body is inside a gold block in the tick the picture is taken (the next tick pushes it out)
            30 if kind == "wall" => {
                let Some((x0, g, z0)) = self.scene_anchor else { return };
                if let Some(w) = self.world.as_mut() {
                    for dy in 0..=2 {
                        w.set_block_with_metadata(x0, g + 1 + dy, z0, 41, 0, 3);
                    }
                }
                self.remesh_now();
            }
            24 if kind == "hurt" => {
                self.with_body(|w, b, _m| {
                    w.player_take_damage(b, mc_core::world::mining::PlayerDamage::Cactus, 3.0);
                });
            }
            24 if kind == "fire" => {
                if let Some(b) = self.body.as_mut() {
                    b.base.on_fire_timer = 300;
                }
            }
            _ => {}
        }
        if self.age >= 24 && self.age < 40 && kind == "hurt" {
            if let Some(b) = self.body.as_ref() {
                eprintln!("[play] tick {}: hurt timer {} / {} swing dir {} health {}", self.age, b.living.damaged_timer, b.living.damaged_time, b.living.damaged_swing_dir, b.living.health);
            }
        }
    }

    fn play_effects(&mut self) {
        if self.age == 20 {
            if self.play_setup(10.0).is_none() {
                return;
            }
            self.with_body(|w, b, _m| {
                w.player_add_effect(b, EffectInstance::new(1, 20 * 600, 1));
                w.player_add_effect(b, EffectInstance::new(10, 20 * 45, 0));
                w.player_add_effect(b, EffectInstance::new(17, 20 * 30, 0));
                w.player_add_effect(b, EffectInstance::new(5, 20 * 90, 2));
                w.player_add_effect(b, EffectInstance::new(12, 20 * 3600, 0));
                b.food_level = 12;
            });
            self.with_body(|w, b, _m| {
                w.player_take_damage(b, mc_core::world::mining::PlayerDamage::Cactus, 6.0);
            });
        }
        if self.age == 30 {
            self.open_inventory_request = std::env::var("MC_SANDBOX_PLAY_INVENTORY").is_ok();
        }
    }

    /// Every item id right-clicked on the ground: what it did.
    fn play_items(&mut self) {
        const IDS: std::ops::RangeInclusive<i32> = 256..=421;
        if self.age == 20 {
            if self.play_setup(60.0).is_none() {
                return;
            }
            self.pitch = 70.0;
        }
        if self.age < 30 {
            return;
        }
        let n = self.age - 30;
        // (every id with damage 0, then a splash potion, spawn eggs, bone meal and dyes)
        let mut ids: Vec<(i32, i32)> = IDS.chain(2256..=2267).map(|i| (i, 0)).collect();
        ids.extend([(373, 16421), (383, 50), (383, 90), (351, 15), (351, 4)]);
        let Some(&(id, meta)) = ids.get(n as usize) else {
            if n as usize == ids.len() {
                eprintln!("[play] items done");
            }
            return;
        };
        let Some((x0, g, z0)) = self.scene_anchor else { return };
        self.pitch = 70.0;
        self.player.borrow_mut().select(0);
        self.give(0, id, 4, meta);
        self.give(1, 262, 4, 0);
        self.player.borrow_mut().inv.items[8] = Some(ItemStack::new(325, 1, 0));
        // (a clean world for each trial: what the last item made would hit this one's throw)
        let keep = self.mirror_id;
        if let Some(w) = self.world.as_mut() {
            let ids: Vec<u64> = w.entities().map(|e| e.base().id).filter(|&i| Some(i) != keep).collect();
            for i in ids {
                let _ = w.remove_entity_now(i);
            }
            // and a clean patch of grass (a string left a tripwire, a seed a plant, a bucket water)
            for dx in -3..=3 {
                for dz in -3..=3 {
                    for dy in 1..=3 {
                        w.set_block_with_metadata(x0 + dx, g + dy, z0 + dz, 0, 0, 2);
                    }
                    w.set_block_with_metadata(x0 + dx, g, z0 + dz, 2, 0, 2);
                }
            }
        }
        self.message = None;
        self.target = self.raycast();
        let t = self.target.map(|h| (h.x, h.y, h.z, h.face));
        self.stop_using();
        if let Some(b) = self.body.as_mut() {
            b.food_level = 8;
        }
        eprintln!("[play] trying {id} (last sim {:.1} ms, entities {})", self.last_sim_ms, self.world.as_ref().map_or(0, |w| w.entities().count()));
        let before = self.player.borrow().selected_stack().map(|s| (s.id, s.size, s.metadata));
        self.use_item();
        let after = self.player.borrow().selected_stack().map(|s| (s.id, s.size, s.metadata));
        let using = self.body.as_ref().is_some_and(|b| b.item_in_use.is_some());
        let msg = self.message.as_ref().map(|m| m.0.clone());
        // what stands on the patch now (the first block above the grass), and the entities
        let mut placed = Vec::new();
        for dx in -3..=3 {
            for dz in -3..=3 {
                for dy in 1..=3 {
                    let (bid, bm) = self.block_at(x0 + dx, g + dy, z0 + dz);
                    if bid != 0 {
                        placed.push((x0 + dx, g + dy, z0 + dz, bid, bm));
                    }
                }
            }
        }
        let ents = self.world.as_ref().map_or(0, |w| w.entities().filter(|e| Some(e.base().id) != keep).count());
        eprintln!("[play] item {id}:{meta}: target {t:?} stack {before:?} -> {after:?} using {using} message {msg:?} placed {:?} entities {ents}", placed.first());
        self.stop_using();
    }
}
