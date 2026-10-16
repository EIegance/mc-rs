//! D210 scripted checks of the sandbox (`MC_SANDBOX_PLAY=d210:<what>`; each prints `[d210]` lines and a `result PASS` / `FAIL`;
//! `tools/scripts/check_d210.py` runs them):
//!
//! - `place`: a ring of twelve end portal frames built with the real right click, the camera turned for each side (every frame takes
//!   its facing from the yaw of the player: `EndPortalFrameBlock.onPlaced`), the eyes of ender put in (the last one makes the nine
//!   portal blocks), and tripwire hooks on the faces of stone pillars (the metadata from the clicked side, a string between two
//!   hooks attaches them, a top face and the side of glass take none).
//! - `throw`: a snowball, an experience bottle and a splash potion thrown looking east at pitch -20 / -30 / -30; the thrown entity's
//!   position is read every tick and compared with the flight the vanilla formulas give (start 0.1 under the eyes, speed 1.5 / 0.7 / 0.5,
//!   the 20 degrees higher aim of the last two, gravity 0.03 / 0.07 / 0.05, drag 0.99), up to the spread of the aim (a gaussian of
//!   0.0075 per axis). The body of the sandbox has its `y` at the eyes: a throw that started 1.62 higher fails.
//! - `remote` (in a server game: `mc_serve` and a client joining it, `tools/scripts/check_d210.py remote`): the same placements and a throw by
//!   the packets. Once the client stands in the world it prints `[d210] remote ready`; the script that started it gives the items on the server's
//!   console (end portal frames, eyes of ender, tripwire hooks, string, stone, a snowball); then four frames are placed looking
//!   north / east / south / west on the ground east of the player and must have the facings the yaw gives, an eye goes into one, hooks go on the
//!   sides of a stone pillar, and a snowball thrown at pitch -20 spawns where and flies as the vanilla formulas say.
//! - `watch` (with `MC_SANDBOX_VEHICLES=portal MC_SANDBOX_PORTAL_SURVIVAL=1`, the survival body that waits in a nether portal): every 20
//!   ticks the dimension, the health and the monsters of the world. The wait of 80 ticks in the portal must not hurt (the lintel of the
//!   frame is three blocks over the feet), and the Nether the body arrives in fills with its monsters. `MC_D210_EXIT=<tick>` ends the run.

use super::*;
use mc_core::entity::Entity;
use std::cell::RefCell;

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

#[derive(Default)]
struct State {
    /// The thrown entity's positions since the throw (the first is the start), and the throw being followed.
    track: Vec<(f64, f64, f64)>,
    throw: Option<usize>,
    results: Vec<bool>,
    /// The remote check: ticks since the items arrived, and the cells it remembers.
    rt: i32,
    cells: Vec<(i32, i32, i32)>,
    /// The ground it chose: four cells for the frames, then the pillar's (x, y of the block to click, z).
    ground: Vec<(i32, i32, i32)>,
    /// The nearest portal block of the watch, to print once.
    nether_seen: bool,
}

fn verdict(ok: bool, what: &str) -> bool {
    eprintln!("[d210] {} {what}", if ok { "ok  " } else { "FAIL" });
    ok
}

impl Game {
    pub(super) fn play_d210(&mut self, what: &str) {
        match what {
            // (a server game - the integrated server's too - does the same by the packets)
            "torch" => self.d210_torch(),
            "place" if self.remote.is_some() => self.d210_remote_place(),
            "throw" if self.remote.is_some() => self.d210_remote_throw(),
            "place" => self.d210_place(),
            "throw" => self.d210_throw(),
            "watch" => self.d210_watch(),
            "remote" => self.d210_remote(),
            _ => {
                if self.age == 20 {
                    eprintln!("[d210] unknown check {what}");
                }
            }
        }
    }

    /// The camera turned to `yaw` (the body follows) and a right click on a face of a block.
    fn d210_click(&mut self, yaw: f32, x: i32, y: i32, z: i32, face: usize) {
        self.yaw = yaw;
        self.sync_body();
        self.aim_block(x, y, z, face);
        self.use_item();
    }

    fn d210_finish(&mut self, name: &str) {
        let ok = STATE.with(|s| s.borrow().results.iter().all(|&r| r));
        let n = STATE.with(|s| s.borrow().results.len());
        eprintln!("[d210] {name}: {n} checks, result {}", if ok { "PASS" } else { "FAIL" });
        std::process::exit(if ok { 0 } else { 1 });
    }

    fn d210_check(&mut self, ok: bool, what: &str) {
        let ok = verdict(ok, what);
        STATE.with(|s| s.borrow_mut().results.push(ok));
    }

    fn d210_place(&mut self) {
        let t = self.age - 20;
        match t {
            0 => {
                let Some((x0, g, z0)) = self.play_setup(0.0) else { return };
                self.scene_anchor = Some((x0, g, z0));
                self.give(0, 120, 20, 0);
                self.give(1, 381, 20, 0);
                self.give(2, 131, 16, 0);
                self.give(3, 287, 4, 0);
                self.give(4, 1, 8, 0);
                eprintln!("[d210] patch at {x0} {g} {z0}");
            }
            // the ring: centre (x0, z0 + 6), frames on the grass (y g + 1); north row facing the player at yaw 180 ...
            2 => {
                let (x0, g, z0) = self.scene_anchor.expect("the patch");
                let (cx, cz) = (x0, z0 + 6);
                for (yaw, cells) in [
                    (180.0f32, [(cx - 1, cz - 2), (cx, cz - 2), (cx + 1, cz - 2)]),
                    (0.0, [(cx - 1, cz + 2), (cx, cz + 2), (cx + 1, cz + 2)]),
                    (90.0, [(cx - 2, cz - 1), (cx - 2, cz), (cx - 2, cz + 1)]),
                    (270.0, [(cx + 2, cz - 1), (cx + 2, cz), (cx + 2, cz + 1)]),
                ] {
                    for (x, z) in cells {
                        self.d210_click(yaw, x, g, z, 1);
                    }
                }
            }
            4 => {
                let (x0, g, z0) = self.scene_anchor.expect("the patch");
                let (cx, cz) = (x0, z0 + 6);
                let want = |dx: i32, dz: i32, meta: i32, self_: &mut Game| {
                    let got = self_.block_at(cx + dx, g + 1, cz + dz);
                    self_.d210_check(got == (120, meta), &format!("frame at ({dx}, {dz}) from the centre: {got:?}, wanted (120, {meta})"));
                };
                for k in -1..=1 {
                    want(k, -2, 0, self);
                    want(k, 2, 2, self);
                    want(-2, k, 3, self);
                    want(2, k, 1, self);
                }
                // the eyes
                self.player.borrow_mut().select(1);
            }
            6 => {
                let (x0, g, z0) = self.scene_anchor.expect("the patch");
                let (cx, cz) = (x0, z0 + 6);
                let mut cells = Vec::new();
                for k in -1..=1 {
                    cells.extend([(cx + k, cz - 2), (cx + k, cz + 2), (cx - 2, cz + k), (cx + 2, cz + k)]);
                }
                for (x, z) in cells {
                    self.d210_click(0.0, x, g + 1, z, 1);
                }
            }
            8 => {
                let (x0, g, z0) = self.scene_anchor.expect("the patch");
                let (cx, cz) = (x0, z0 + 6);
                let mut portal = 0;
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        if self.block_at(cx + dx, g + 1, cz + dz).0 == 119 {
                            portal += 1;
                        }
                    }
                }
                let eyes = (-1..=1).all(|k| [(k, -2), (k, 2), (-2, k), (2, k)].iter().all(|&(dx, dz)| self.block_at(cx + dx, g + 1, cz + dz).1 & 4 == 4));
                self.d210_check(eyes, "every frame has its eye");
                self.d210_check(portal == 9, &format!("the portal: {portal} of 9 blocks"));
                // the hook stage: pillars at z0 + 12 (a pair 4 apart), a lone pillar, glass; the player holds the hooks
                let w = self.world.as_mut().unwrap();
                for (x, y, z, id) in [(x0 - 6, g + 1, z0 + 12, 1), (x0 - 2, g + 1, z0 + 12, 1), (x0 + 3, g + 1, z0 + 12, 1), (x0 + 8, g + 1, z0 + 12, 20)] {
                    w.set_block_with_metadata(x, y, z, id, 0, 3);
                }
                self.player.borrow_mut().select(2);
            }
            10 => {
                let (x0, g, z0) = self.scene_anchor.expect("the patch");
                let z = z0 + 12;
                // a pair along x: the east face of the left pillar and the west face of the right one, a string between
                self.d210_click(0.0, x0 - 6, g + 1, z, 5);
                self.player.borrow_mut().select(3);
            }
            11 => {
                let (x0, g, z0) = self.scene_anchor.expect("the patch");
                self.d210_click(0.0, x0 - 4, g, z0 + 12, 1);
                self.player.borrow_mut().select(2);
            }
            12 => {
                let (x0, g, z0) = self.scene_anchor.expect("the patch");
                let z = z0 + 12;
                self.d210_click(0.0, x0 - 2, g + 1, z, 4);
                // the lone pillar: a hook on each of its four sides; the top face of the grass and the side of glass: nothing
                for face in [2, 3, 4, 5] {
                    self.d210_click(0.0, x0 + 3, g + 1, z, face);
                }
                self.d210_click(0.0, x0 + 6, g, z, 1);
                self.d210_click(0.0, x0 + 8, g + 1, z, 4);
            }
            14 => {
                let (x0, g, z0) = self.scene_anchor.expect("the patch");
                let z = z0 + 12;
                let y = g + 1;
                let b = |s: &Game, x: i32, zz: i32| s.block_at(x, y, zz);
                let (left, right) = (b(self, x0 - 5, z), b(self, x0 - 3, z));
                self.d210_check(left == (131, 3 | 4) && right == (131, 1 | 4), &format!("the pair along x: {left:?} {right:?}, wanted attached (131, 7) and (131, 5)"));
                let sides = [b(self, x0 + 3, z + 1), b(self, x0 + 3, z - 1), b(self, x0 + 4, z), b(self, x0 + 2, z)];
                self.d210_check(sides == [(131, 0), (131, 2), (131, 3), (131, 1)], &format!("a hook on each side of a pillar: {sides:?}, wanted metadata 0, 2, 3, 1"));
                let (top, glass) = (b(self, x0 + 6, z), b(self, x0 + 7, z));
                self.d210_check(top.0 == 0 && glass.0 == 0, &format!("no hook on a top face or on glass: {top:?} {glass:?}"));
                self.d210_finish("place");
            }
            _ => {}
        }
    }

    /// The y of the highest solid block (the top face to click) of a column near `y`, in the world the client has.
    fn d210_surface(&self, x: i32, z: i32, y: i32) -> Option<i32> {
        (y - 6..=y + 6).rev().find(|&yy| {
            let id = self.block_at(x, yy, z).0;
            id != 0 && block::is_solid(id)
        })
    }

    /// Open ground round the player: cells (x, z, y of the block to click) whose top is stone, grass, dirt, sand or gravel with
    /// air over it (`sides`: and on its four sides), at most 5 cells away, 2 apart from each other and from the player.
    fn d210_open_cells(&self, n: usize, sides: bool, taken: &[(i32, i32, i32)]) -> Vec<(i32, i32, i32)> {
        let (bx, bz) = (self.pos.0.floor() as i32, self.pos.2.floor() as i32);
        let feet = (self.pos.1 - 1.62).floor() as i32;
        let mut out: Vec<(i32, i32, i32)> = Vec::new();
        for r in 2..=5i32 {
            for dx in -r..=r {
                for dz in -r..=r {
                    if dx.abs().max(dz.abs()) != r {
                        continue;
                    }
                    let (x, z) = (bx + dx, bz + dz);
                    let Some(sy) = self.d210_surface(x, z, feet) else { continue };
                    let top = self.block_at(x, sy, z).0;
                    let air = |s: &Game, x: i32, y: i32, z: i32| s.block_at(x, y, z).0 == 0;
                    let free = matches!(top, 1 | 2 | 3 | 12 | 13)
                        && air(self, x, sy + 1, z)
                        && air(self, x, sy + 2, z)
                        && (!sides || [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().all(|&(ax, az)| air(self, x + ax, sy + 1, z + az) && air(self, x + ax, sy + 2, z + az)));
                    let apart = out.iter().chain(taken).all(|&(ox, _, oz)| (ox - x).abs().max((oz - z).abs()) >= 3);
                    if free && apart {
                        out.push((x, sy, z));
                        if out.len() == n {
                            return out;
                        }
                    }
                }
            }
        }
        out
    }

    /// The hotbar slot holding item `id`.
    fn d210_slot(&self, id: i32) -> Option<usize> {
        self.player.borrow().inv.items[..9].iter().position(|s| s.as_ref().is_some_and(|s| s.id == id))
    }

    /// A server game's scripted check waits here until the items it needs are in the hotbar (the harness gives them on the console once
    /// `[d210] remote ready` is printed), then counts: the value is the tick since they arrived, 1 for the first.
    fn d210_remote_gate(&mut self, ids: &[i32]) -> Option<i32> {
        if self.remote.is_none() || self.age < 60 || self.world.is_none() {
            return None;
        }
        let rt = STATE.with(|s| s.borrow().rt);
        if rt == 0 {
            if self.age % 40 == 0 {
                eprintln!("[d210] remote ready");
            }
            if ids.iter().all(|&i| self.d210_slot(i).is_some()) {
                STATE.with(|s| s.borrow_mut().rt = 1);
            }
            if self.age > 3000 {
                eprintln!("[d210] FAIL no items arrived");
                std::process::exit(1);
            }
            return None;
        }
        STATE.with(|s| s.borrow_mut().rt += 1);
        Some(rt)
    }

    /// The feet cell the player stands on: (x, z, y of the top solid block under the feet).
    fn d210_ground(&self) -> Option<(i32, i32, i32)> {
        let (bx, bz) = (self.pos.0.floor() as i32, self.pos.2.floor() as i32);
        let feet = (self.pos.1 - 1.62).floor() as i32;
        self.d210_surface(bx, bz, feet).map(|sy| (bx, bz, sy))
    }

    /// `place` by the packets (the integrated server's game, or `mc_serve`'s): the sandbox's twelve end portal frames on a ring five blocks
    /// north of the player (the facing follows the yaw of the position packets), the twelve eyes (nine portal blocks), and the tripwire hooks
    /// on three pillars and a pane of glass five blocks south. Items: 120 x16, 381 x64, 131 x16, 287 x4, 1 x8, 20 x1 (the harness's
    /// `give`s; the eyes are many because the client sends a use in the air after each click on a frame: `remote_use_item` predicts only the
    /// placing of blocks, so an eye that vanilla's client counts as used goes out as a throw as well). The world needs 20 x 20 blocks of open ground.
    fn d210_remote_place(&mut self) {
        let Some(rt) = self.d210_remote_gate(&[120, 381, 131, 287, 1, 20]) else { return };
        let slot = |s: &Game, id: i32| s.d210_slot(id).unwrap_or(0);
        let select = |s: &mut Game, id: i32| {
            let k = slot(s, id);
            s.player.borrow_mut().select(k);
        };
        let (bx, bz, sy) = STATE.with(|s| s.borrow().ground.first().copied()).unwrap_or((0, 0, 0));
        let (cx, cz) = (bx, bz - 5);
        let pz = bz + 3;
        // the four sides of the ring: (yaw, the cells), facings 0 / 2 / 3 / 1 as the sandbox's check wants them
        type Side = (f32, [(i32, i32); 3], i32);
        let sides: [Side; 4] = [
            (180.0, [(cx - 1, cz - 2), (cx, cz - 2), (cx + 1, cz - 2)], 0),
            (0.0, [(cx - 1, cz + 2), (cx, cz + 2), (cx + 1, cz + 2)], 2),
            (90.0, [(cx - 2, cz - 1), (cx - 2, cz), (cx - 2, cz + 1)], 3),
            (270.0, [(cx + 2, cz - 1), (cx + 2, cz), (cx + 2, cz + 1)], 1),
        ];
        let click = |s: &mut Game, x: i32, y: i32, z: i32, face: usize| {
            s.target = None;
            s.aim_block(x, y, z, face);
            s.use_item();
        };
        match rt {
            1 => {
                let Some((x, z, y)) = self.d210_ground() else {
                    eprintln!("[d210] FAIL no ground under the player");
                    std::process::exit(1);
                };
                // the ring (5 x 5), the pillars' row and the standing spot must be open
                let free = (-3..=3).all(|dx| (-8..=8).all(|dz| self.block_at(x + dx, y + 1, z + dz).0 == 0 && self.block_at(x + dx, y + 2, z + dz).0 == 0)) && (-8..=8).all(|dx| self.block_at(x + dx, y + 1, z + 3).0 == 0);
                if !free || !matches!(self.block_at(x, y, z).0, 1 | 2 | 3 | 12 | 13) {
                    eprintln!("[d210] FAIL not enough open ground round the player at {x} {y} {z}");
                    std::process::exit(1);
                }
                STATE.with(|s| s.borrow_mut().ground = vec![(x, z, y)]);
                eprintln!("[d210] ring centre {} {} on ground y {y}", x, z - 5);
                select(self, 120);
            }
            // each side: turn (the position packet carries the yaw), then three clicks two ticks apart
            r @ 3..=34 if (r - 3) % 8 == 0 => {
                let i = ((r - 3) / 8) as usize;
                self.yaw = sides[i].0;
                self.pitch = 30.0;
            }
            r @ 5..=36 if (r - 5) % 2 == 0 && (r - 3) % 8 != 0 && ((r - 3) % 8) <= 6 => {
                let i = ((r - 3) / 8) as usize;
                let j = (((r - 3) % 8) / 2 - 1) as usize;
                let (x, z) = sides[i].1[j];
                click(self, x, sy, z, 1);
            }
            40 => {
                let mut ok = true;
                for (_, cells, meta) in &sides {
                    for &(x, z) in cells {
                        let got = self.block_at(x, sy + 1, z);
                        self.d210_check(got == (120, *meta), &format!("frame at {x} {z}: {got:?}, wanted (120, {meta})"));
                        ok &= got.0 == 120;
                    }
                }
                if !ok {
                    eprintln!("[d210] FAIL the frames were not placed");
                }
                select(self, 381);
            }
            r @ 42..=64 if r % 2 == 0 => {
                // the eyes: the top of each frame
                let k = ((r - 42) / 2) as usize;
                let (x, z) = sides[k / 3].1[k % 3];
                click(self, x, sy + 1, z, 1);
            }
            70 => {
                let mut portal = 0;
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        if self.block_at(cx + dx, sy + 1, cz + dz).0 == 119 {
                            portal += 1;
                        }
                    }
                }
                let eyes = sides.iter().all(|(_, cells, _)| cells.iter().all(|&(x, z)| self.block_at(x, sy + 1, z).1 & 4 == 4));
                self.d210_check(eyes, "every frame has its eye");
                self.d210_check(portal == 9, &format!("the portal: {portal} of 9 blocks"));
                select(self, 1);
            }
            // the pillars (stone on the ground, then a pane of glass), five blocks south of the ring's centre line
            72 | 74 | 76 => {
                let x = [bx - 6, bx - 2, bx + 3][((rt - 72) / 2) as usize];
                click(self, x, sy, pz, 1);
            }
            77 => select(self, 20),
            78 => click(self, bx + 7, sy, pz, 1),
            82 => {
                let stone = [bx - 6, bx - 2, bx + 3].iter().all(|&x| self.block_at(x, sy + 1, pz).0 == 1);
                let glass = self.block_at(bx + 7, sy + 1, pz).0 == 20;
                self.d210_check(stone && glass, &format!("the pillars stand: stone {stone}, glass {glass}"));
                select(self, 131);
            }
            // a pair along x: the east face of the left pillar, a string on the ground between, the west face of the right pillar
            84 => click(self, bx - 6, sy + 1, pz, 5),
            86 => select(self, 287),
            88 => click(self, bx - 4, sy, pz, 1),
            90 => select(self, 131),
            92 => click(self, bx - 2, sy + 1, pz, 4),
            // the lone pillar: a hook on each of its four sides; the top face of the ground and the side of glass take none
            r @ (94 | 96 | 98 | 100) => click(self, bx + 3, sy + 1, pz, [2, 3, 4, 5][((r - 94) / 2) as usize]),
            102 => click(self, bx + 5, sy, pz, 1),
            104 => click(self, bx + 7, sy + 1, pz, 4),
            110 => {
                let b = |s: &Game, x: i32, z: i32| s.block_at(x, sy + 1, z);
                let (left, right) = (b(self, bx - 5, pz), b(self, bx - 3, pz));
                self.d210_check(left == (131, 3 | 4) && right == (131, 1 | 4), &format!("the pair along x: {left:?} {right:?}, wanted attached (131, 7) and (131, 5)"));
                let sides_got = [b(self, bx + 3, pz + 1), b(self, bx + 3, pz - 1), b(self, bx + 4, pz), b(self, bx + 2, pz)];
                self.d210_check(sides_got == [(131, 0), (131, 2), (131, 3), (131, 1)], &format!("a hook on each side of a pillar: {sides_got:?}, wanted metadata 0, 2, 3, 1"));
                let (top, glass) = (b(self, bx + 5, pz), b(self, bx + 6, pz));
                self.d210_check(top.0 == 0 && glass.0 == 0, &format!("no hook on a top face or on glass: {top:?} {glass:?}"));
                self.d210_finish("place");
            }
            _ => {}
        }
    }

    /// `torch` (D181) by the packets (the integrated server's game, or `mc_serve`'s): a torch placed 5 blocks inside a chunk (`x & 15 == 5`,
    /// `z & 15 == 5`) on the ground near the player; the sections across the chunk edges (beside it and diagonal to it, not face-adjacent
    /// to the torch's section) must get new meshes with the new light within 15 ticks of the block change. Item: 50 x4 (the `give`). Prints
    /// `[torch]` lines and `[torch] result PASS` / `FAIL`, then ends the run.
    fn d210_torch(&mut self) {
        let Some(rt) = self.d210_remote_gate(&[50]) else { return };
        let (bx, bz) = (self.pos.0.floor() as i32, self.pos.2.floor() as i32);
        let feet = (self.pos.1 - 1.62).floor() as i32;
        match rt {
            1 => {
                // the ground cell 5 blocks into its chunk that is nearest to the player (within the server's reach)
                let mut best: Option<(i32, i32, i32, i32)> = None;
                for x in bx - 7..=bx + 7 {
                    for z in bz - 7..=bz + 7 {
                        if x & 15 != 5 || z & 15 != 5 {
                            continue;
                        }
                        let Some(sy) = self.d210_surface(x, z, feet) else { continue };
                        let d = (x - bx).pow(2) + (z - bz).pow(2);
                        if self.block_at(x, sy + 1, z).0 == 0 && d <= 50 && best.is_none_or(|b| d < b.3) {
                            best = Some((x, sy, z, d));
                        }
                    }
                }
                let Some((x, sy, z, _)) = best else {
                    eprintln!("[torch] result FAIL: no open ground cell 5 blocks into its chunk near the player");
                    std::process::exit(1);
                };
                STATE.with(|s| s.borrow_mut().ground = vec![(x, z, sy)]);
                // the baseline: every section that matters is compiled once more with its hash taken
                self.mesh_hashes = Some((Default::default(), Default::default()));
                let (cx, cz, sk) = (x >> 4, z >> 4, sy >> 4);
                for k in [(cx, sk, cz), (cx - 1, sk, cz), (cx, sk, cz - 1), (cx - 1, sk, cz - 1)] {
                    self.mesh.mark_section(k);
                }
                let slot = self.d210_slot(50).unwrap_or(0);
                self.player.borrow_mut().select(slot);
                eprintln!("[torch] ground cell {x} {sy} {z}");
            }
            12 => {
                let (x, z, sy) = STATE.with(|s| s.borrow().ground[0]);
                if let Some(h) = self.mesh_hashes.as_mut() {
                    h.1 = h.0.clone();
                }
                self.target = None;
                self.aim_block(x, sy, z, 1);
                self.use_item();
                eprintln!("[torch] clicked {x} {sy} {z}");
            }
            13..=40 => {
                let (x, z, sy) = STATE.with(|s| s.borrow().ground[0]);
                let (cx, cz, sk) = (x >> 4, z >> 4, sy >> 4);
                // the ground's top faces read the light of the cells above them: the section across the x edge, across the z edge, and the diagonal one
                let watch = [(cx - 1, sk, cz), (cx, sk, cz - 1), (cx - 1, sk, cz - 1)];
                let Some((now, base)) = self.mesh_hashes.as_ref() else { return };
                let changed: Vec<bool> = watch.iter().map(|k| now.get(k) != base.get(k)).collect();
                let tick = rt - 12;
                let placed = self.block_at(x, sy + 1, z).0 == 50;
                if changed.iter().all(|&c| c) && placed {
                    eprintln!("[torch] {tick} ticks after the click: sections {watch:?} re-meshed {changed:?}");
                    eprintln!("[torch] result PASS after {tick} ticks");
                    std::process::exit(0);
                }
                if rt == 40 {
                    eprintln!("[torch] {tick} ticks after the click: torch placed {placed}, sections {watch:?} re-meshed {changed:?}");
                    eprintln!("[torch] result FAIL: not all re-meshed within the time");
                    std::process::exit(1);
                }
            }
            _ => {}
        }
    }

    /// `throw` by the packets: a snowball, an experience bottle and a splash potion thrown looking east at pitch -20 / -30 / -30. Each
    /// spawns where the formulas put it (0.16 to the side, 0.1 under the eyes) with the velocity of the aim (speed 1.5 / 0.7 / 0.5, the 20
    /// degrees higher aim of the last two), within the spread of the aim; the stack has one item fewer. Items: 332 x8, 384 x8, 373:16421 x8.
    fn d210_remote_throw(&mut self) {
        // (item, entity kind, pitch, power, pitch offset)
        const KINDS: [(i32, &str, f64, f64, f64); 3] = [(332, "snowball", -20.0, 1.5, 0.0), (384, "xpbottle", -30.0, 0.7, -20.0), (373, "potion", -30.0, 0.5, -20.0)];
        let Some(rt) = self.d210_remote_gate(&[332, 384, 373]) else { return };
        let k = ((rt - 3).max(0) / 20) as usize;
        let phase = (rt - 3).max(0) % 20;
        if rt < 3 {
            return;
        }
        if k >= KINDS.len() {
            self.d210_finish("throw");
            return;
        }
        let (item, kind, pitch, power, offset) = KINDS[k];
        let count = |s: &Game| -> Vec<i32> { s.remote.as_ref().map_or(Vec::new(), |r| r.net.entities.map.values().filter(|e| e.kind == kind).map(|e| e.id).collect()) };
        match phase {
            0 => {
                let slot = self.d210_slot(item).unwrap_or(0);
                self.player.borrow_mut().select(slot);
                self.yaw = 270.0;
                self.pitch = pitch as f32;
                // the stack and the entities before the throw
                let before = self.player.borrow().selected_stack().map(|s| s.size);
                let known = count(self);
                STATE.with(|s| {
                    let mut s = s.borrow_mut();
                    s.cells.clear();
                    s.cells.push((before.unwrap_or(-1), 0, 0));
                    s.track.clear();
                    s.ground = known.iter().map(|&i| (i, 0, 0)).collect();
                });
            }
            3 => {
                self.target = None;
                self.use_item();
                // the formulas, from where the player stands
                let feet = self.pos.1 - 1.62;
                STATE.with(|s| s.borrow_mut().track.push((self.pos.0, feet, self.pos.2)));
            }
            4..=16 => {
                if STATE.with(|s| s.borrow().results.len()) >= (k + 1) * 3 {
                    return;
                }
                let known: Vec<i32> = STATE.with(|s| s.borrow().ground.iter().map(|g| g.0).collect());
                let found = self.remote.as_ref().and_then(|r| {
                    r.net.entities.map.values().find(|e| e.kind == kind && !known.contains(&e.id)).map(|e| {
                        let b = e.entity.base();
                        ((b.x, b.y, b.z), (b.velocity_x, b.velocity_y, b.velocity_z))
                    })
                });
                let Some((p, v)) = found else { return };
                let (px, feet, pz) = STATE.with(|s| s.borrow().track[0]);
                let pi = std::f64::consts::PI;
                let (yaw, po) = (270.0f64, pitch + offset);
                let start = (px - (yaw / 180.0 * pi).cos() * 0.16, feet + 1.52, pz - (yaw / 180.0 * pi).sin() * 0.16);
                let dir = (-(yaw / 180.0 * pi).sin() * (pitch / 180.0 * pi).cos() * 0.4, -(po / 180.0 * pi).sin() * 0.4, (yaw / 180.0 * pi).cos() * (pitch / 180.0 * pi).cos() * 0.4);
                let m = (dir.0 * dir.0 + dir.1 * dir.1 + dir.2 * dir.2).sqrt();
                let vm = (dir.0 / m * power, dir.1 / m * power, dir.2 / m * power);
                // the flight the formulas give, tick by tick (`ThrownEntity.onUpdate`: move, then the drag and the gravity): the server has
                // ticked the entity before its spawn packet is made (entities tick before the tracker, the use is handled after both), and
                // the client has ticked it since: the first sighting is a tick or two into the flight
                let gravity = [0.03, 0.07, 0.05][k];
                let mut flight = vec![(start, vm)];
                for _ in 0..4 {
                    let (q, w) = *flight.last().expect("the start");
                    flight.push(((q.0 + w.0, q.1 + w.1, q.2 + w.2), (w.0 * 0.99, w.1 * 0.99 - gravity, w.2 * 0.99)));
                }
                let dist = |a: (f64, f64, f64), b: (f64, f64, f64)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)).sqrt();
                let (at, dp) = (0..flight.len()).map(|i| (i, dist(p, flight[i].0))).min_by(|a, b| a.1.total_cmp(&b.1)).expect("a flight");
                let dv = dist(v, flight[at].1);
                eprintln!("[d210] {kind} first seen at {:.3} {:.3} {:.3} velocity {:.3} {:.3} {:.3}: the formulas' flight is there after {at} ticks (off by {dp:.3}, velocity off by {dv:.3})", p.0, p.1, p.2, v.0, v.1, v.2);
                // (the spawn packet's position is in 1/32 blocks, the velocity in 1/8000 of a block a tick; the aim's spread is a gaussian of 0.0075)
                self.d210_check(dp < 0.1 && at <= 3, &format!("item {kind}: it flies as the formulas say from 0.1 under the eyes ({at} ticks in, off by {dp:.3})"));
                self.d210_check(dv < 0.1, &format!("item {item}: the velocity follows the aim and the speed {power} (off by {dv:.3})"));
                self.d210_check(true, &format!("item {item}: thrown"));
            }
            18 => {
                let (before, _, _) = STATE.with(|s| s.borrow().cells[0]);
                let after = self.player.borrow().selected_stack().map(|s| s.size);
                self.d210_check(after == Some(before - 1), &format!("item {item}: one fewer in the stack ({before} -> {after:?})"));
            }
            // nothing came: the check failed
            19 if STATE.with(|s| s.borrow().results.len()) < (k + 1) * 4 - 1 => {
                eprintln!("[d210] FAIL no {kind} came");
                std::process::exit(1);
            }
            _ => {}
        }
    }

    /// A server game: see the module comment. `rt` counts the ticks since the items arrived.
    fn d210_remote(&mut self) {
        let Some(rt) = self.d210_remote_gate(&[120, 381, 131, 287, 1, 332]) else { return };
        // where the player stands: the block cell, the feet
        let (bx, bz) = (self.pos.0.floor() as i32, self.pos.2.floor() as i32);
        let slot = |s: &Game, id: i32| s.d210_slot(id).unwrap_or(0);
        // the frames: open cells near the player, one for each yaw (the facing: ((floor(yaw * 4 / 360 + 0.5) & 3) + 2) % 4)
        let _ = (bx, bz);
        let yaws = [0.0f32, 90.0, 180.0, 270.0];
        let wanted = |yaw: f32| ((((yaw * 4.0 / 360.0) as f64 + 0.5).floor() as i32 & 3) + 2) % 4;
        match rt {
            1 => {
                let frames = self.d210_open_cells(4, false, &[]);
                let pillar = self.d210_open_cells(1, true, &frames);
                eprintln!("[d210] open ground: frames at {frames:?}, the pillar at {pillar:?}");
                if frames.len() < 4 || pillar.is_empty() {
                    eprintln!("[d210] FAIL not enough open ground near the player");
                    std::process::exit(1);
                }
                STATE.with(|s| {
                    let mut s = s.borrow_mut();
                    s.ground = frames;
                    s.ground.extend(pillar);
                });
                let k = slot(self, 120);
                self.player.borrow_mut().select(k);
            }
            // 4 frames: turn at 3 + 4i, click at 5 + 4i
            r @ 3..=18 if (r - 3) % 4 == 0 => {
                let i = (r - 3) / 4;
                self.yaw = yaws[i as usize];
                self.pitch = 30.0;
            }
            r @ 5..=20 if (r - 5) % 4 == 0 => {
                let i = ((r - 5) / 4) as usize;
                let (x, sy, z) = STATE.with(|s| s.borrow().ground[i]);
                self.target = None;
                self.aim_block(x, sy, z, 1);
                self.use_item();
            }
            26 => {
                let mut frames = Vec::new();
                for (i, &yaw) in yaws.iter().enumerate() {
                    let (x, sy, z) = STATE.with(|s| s.borrow().ground[i]);
                    let got = self.block_at(x, sy + 1, z);
                    frames.push((x, sy + 1, z));
                    let ok = got == (120, wanted(yaw));
                    self.d210_check(ok, &format!("frame placed looking at yaw {}: {got:?}, wanted (120, {})", yaw, wanted(yaw)));
                }
                STATE.with(|s| s.borrow_mut().cells = frames);
                let k = slot(self, 381);
                self.player.borrow_mut().select(k);
            }
            28 => {
                let (x, y, z) = STATE.with(|s| s.borrow().cells[0]);
                self.target = None;
                self.aim_block(x, y, z, 1);
                self.use_item();
            }
            32 => {
                let (x, y, z) = STATE.with(|s| s.borrow().cells[0]);
                let got = self.block_at(x, y, z);
                self.d210_check(got.0 == 120 && got.1 & 4 == 4 && got.1 & 3 == wanted(yaws[0]), &format!("an eye in the first frame keeps its facing: {got:?}"));
                // the stone pillar east of the frames
                let k = slot(self, 1);
                self.player.borrow_mut().select(k);
            }
            34 => {
                let (x, sy, z) = STATE.with(|s| s.borrow().ground[4]);
                self.target = None;
                self.aim_block(x, sy, z, 1);
                self.use_item();
                STATE.with(|s| s.borrow_mut().cells.push((x, sy + 1, z)));
                let k = slot(self, 131);
                self.player.borrow_mut().select(k);
            }
            r @ 38..=41 => {
                // the hooks: east (5), north (2), south (3), west (4) faces of the pillar
                let (x, y, z) = STATE.with(|s| s.borrow().cells.last().copied()).expect("the pillar");
                self.target = None;
                self.aim_block(x, y, z, [5, 2, 3, 4][(r - 38) as usize]);
                self.use_item();
            }
            46 => {
                let (x, y, z) = STATE.with(|s| s.borrow().cells.last().copied()).expect("the pillar");
                let pillar = self.block_at(x, y, z);
                let hooks = [self.block_at(x + 1, y, z), self.block_at(x, y, z - 1), self.block_at(x, y, z + 1), self.block_at(x - 1, y, z)];
                self.d210_check(pillar.0 == 1 && hooks == [(131, 3), (131, 2), (131, 0), (131, 1)], &format!("the pillar {pillar:?} and its hooks (east, north, south, west) {hooks:?}, wanted metadata 3, 2, 0, 1"));
                let k = slot(self, 332);
                self.player.borrow_mut().select(k);
                self.yaw = 270.0;
                self.pitch = -20.0;
            }
            49 => {
                // the throw
                self.target = None;
                self.use_item();
                STATE.with(|s| {
                    let mut s = s.borrow_mut();
                    s.track.clear();
                    s.throw = Some(0);
                });
                // the formulas, from where the player is
                STATE.with(|s| s.borrow_mut().cells.push(((self.pos.0 * 1000.0) as i32, ((self.pos.1 - 1.62) * 1000.0) as i32, (self.pos.2 * 1000.0) as i32)));
            }
            r if r > 49 && r < 90 => {
                let seen = STATE.with(|s| s.borrow().track.len());
                if seen == 0 {
                    let snow = self.remote.as_ref().and_then(|g| {
                        g.net.entities.map.values().find(|e| e.kind == "snowball").map(|e| {
                            let b = e.entity.base();
                            ((b.x, b.y, b.z), (b.velocity_x, b.velocity_y, b.velocity_z))
                        })
                    });
                    if let Some((p, v)) = snow {
                        STATE.with(|s| s.borrow_mut().track.push(p));
                        let (px, feet, pz) = STATE.with(|s| s.borrow().cells.last().map(|c| (c.0 as f64 / 1000.0, c.1 as f64 / 1000.0, c.2 as f64 / 1000.0)).expect("the throw's position"));
                        let pi = std::f64::consts::PI;
                        let (yaw, pitch) = (270.0f64, -20.0f64);
                        let start = (px - (yaw / 180.0 * pi).cos() * 0.16, feet + 1.52, pz - (yaw / 180.0 * pi).sin() * 0.16);
                        let dir = (-(yaw / 180.0 * pi).sin() * (pitch / 180.0 * pi).cos(), -(pitch / 180.0 * pi).sin(), (yaw / 180.0 * pi).cos() * (pitch / 180.0 * pi).cos());
                        let m = (dir.0 * dir.0 + dir.1 * dir.1 + dir.2 * dir.2).sqrt();
                        let vm = (dir.0 / m * 1.5, dir.1 / m * 1.5, dir.2 / m * 1.5);
                        let dp = ((p.0 - start.0).powi(2) + (p.1 - start.1).powi(2) + (p.2 - start.2).powi(2)).sqrt();
                        let dv = ((v.0 - vm.0).powi(2) + (v.1 - vm.1).powi(2) + (v.2 - vm.2).powi(2)).sqrt();
                        eprintln!("[d210] snowball spawned at {:.3} {:.3} {:.3} velocity {:.3} {:.3} {:.3}; the formulas {:.3} {:.3} {:.3} velocity {:.3} {:.3} {:.3}", p.0, p.1, p.2, v.0, v.1, v.2, start.0, start.1, start.2, vm.0, vm.1, vm.2);
                        self.d210_check(dp < 0.1, &format!("the snowball starts 0.1 under the eyes (off by {dp:.3})"));
                        self.d210_check(dv < 0.1, &format!("the snowball's velocity follows the aim and the speed 1.5 (off by {dv:.3})"));
                        self.d210_finish("remote");
                    }
                }
            }
            r if r >= 90 => {
                eprintln!("[d210] FAIL no snowball came");
                std::process::exit(1);
            }
            _ => {}
        }
    }

    /// The flight of a thrown entity as the formulas give it: positions of the start and of every tick until it is below `floor`.
    fn d210_model(start: (f64, f64, f64), v: (f64, f64, f64), gravity: f64, floor: f64) -> Vec<(f64, f64, f64)> {
        let (mut p, mut v) = (start, v);
        let mut out = vec![p];
        while out.len() < 400 {
            p = (p.0 + v.0, p.1 + v.1, p.2 + v.2);
            if p.1 <= floor {
                break;
            }
            out.push(p);
            v = (v.0 * 0.99, v.1 * 0.99 - gravity, v.2 * 0.99);
        }
        out
    }

    fn d210_throw(&mut self) {
        // (item, damage, pitch, power, pitch offset, gravity)
        const KINDS: [(i32, i32, f32, f64, f32, f64); 3] = [(332, 0, -20.0, 1.5, 0.0, 0.03), (384, 0, -30.0, 0.7, -20.0, 0.07), (373, 16421, -30.0, 0.5, -20.0, 0.05)];
        let t = self.age - 20;
        if t == 0 {
            let Some((x0, g, z0)) = self.play_setup(0.0) else { return };
            self.scene_anchor = Some((x0, g, z0));
            // a flat corridor east of the body (the throws fly 40 blocks): 5 wide, ten high, grass at the patch's level
            if let Some(w) = self.world.as_mut() {
                for cx in (x0 >> 4)..=((x0 + 75) >> 4) {
                    for cz in ((z0 - 4) >> 4)..=((z0 + 4) >> 4) {
                        if !w.is_chunk_loaded_at(cx, cz) {
                            let _ = catch_unwind(AssertUnwindSafe(|| w.load_chunk(cx, cz)));
                        }
                    }
                }
                for x in x0..=x0 + 75 {
                    for z in z0 - 2..=z0 + 2 {
                        for y in g + 1..=g + 12 {
                            w.set_block_with_metadata(x, y, z, 0, 0, 3);
                        }
                        w.set_block_with_metadata(x, g, z, 2, 0, 3);
                        w.set_block_with_metadata(x, g - 1, z, 3, 0, 3);
                    }
                }
            }
            // the camera at the body's eyes, looking east
            self.give(0, 332, 8, 0);
            self.give(1, 384, 8, 0);
            self.give(2, 373, 8, 16421);
            self.yaw = 270.0;
            self.sync_body();
            eprintln!("[d210] patch at {x0} {g} {z0}, the eyes at {:?}", self.pos);
            return;
        }
        let Some((x0, g, z0)) = self.scene_anchor else { return };
        let feet = g as f64 + 1.0;
        let (px, pz) = (x0 as f64 + 0.5, z0 as f64 + 0.5);
        // a throw every 80 ticks from tick 10
        if t >= 10 && (t - 10) % 80 == 0 {
            let k = ((t - 10) / 80) as usize;
            if k >= KINDS.len() {
                self.d210_finish("throw");
                return;
            }
            let (item, _, pitch, _, _, _) = KINDS[k];
            self.yaw = 270.0;
            self.pitch = pitch;
            self.sync_body();
            self.player.borrow_mut().select(k);
            let before = self.player.borrow().selected_stack().map(|s| s.size);
            // (no block under the crosshair: a use in the air)
            self.target = None;
            self.use_item();
            let after = self.player.borrow().selected_stack().map(|s| s.size);
            self.d210_check(before.zip(after).is_some_and(|(b, a)| a == b - 1), &format!("item {item}: one fewer in the stack ({before:?} -> {after:?})"));
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                s.track.clear();
                s.throw = Some(k);
            });
        }
        let Some(k) = STATE.with(|s| s.borrow().throw) else { return };
        let thrown = self.world.as_ref().and_then(|w| w.entities().find_map(|e| if let Entity::Thrown(x) = e { Some((x.base.x, x.base.y, x.base.z)) } else { None }));
        let Some(pos) = thrown else {
            // landed: compare the flight with the formulas'
            let track = STATE.with(|s| std::mem::take(&mut s.borrow_mut().track));
            if track.is_empty() {
                return;
            }
            STATE.with(|s| s.borrow_mut().throw = None);
            let (item, _, pitch, power, offset, gravity) = KINDS[k];
            let pi = std::f64::consts::PI;
            let (yaw, p, po) = (270.0f64, pitch as f64, (pitch + offset) as f64);
            // the start: 0.16 to the side, 0.1 under the eyes (1.62 over the feet)
            let start = (px - (yaw / 180.0 * pi).cos() * 0.16, feet + 1.62 - 0.1, pz - (yaw / 180.0 * pi).sin() * 0.16);
            let v = (-(yaw / 180.0 * pi).sin() * (p / 180.0 * pi).cos() * 0.4, -(po / 180.0 * pi).sin() * 0.4, (yaw / 180.0 * pi).cos() * (p / 180.0 * pi).cos() * 0.4);
            let len = (v.0 * v.0 + v.1 * v.1 + v.2 * v.2).sqrt();
            let model = Self::d210_model(start, (v.0 / len * power, v.1 / len * power, v.2 / len * power), gravity, feet);
            let n = track.len().min(model.len());
            let mut worst = 0.0f64;
            let mut worst_at = 0;
            for i in 0..n {
                let d = ((track[i].0 - model[i].0).powi(2) + (track[i].1 - model[i].1).powi(2) + (track[i].2 - model[i].2).powi(2)).sqrt();
                // (the aim's spread: a gaussian of 0.0075 on each axis of the unit direction, times the power, grows with the ticks)
                if d - 0.04 * (i as f64 + 1.0) * power > worst {
                    worst = d - 0.04 * (i as f64 + 1.0) * power;
                    worst_at = i;
                }
            }
            eprintln!(
                "[d210] throw {item} pitch {pitch}: start {:.3} {:.3} {:.3} (the formulas {:.3} {:.3} {:.3}), flew {} ticks (the formulas {}), lands at x {:.1}",
                track[0].0, track[0].1, track[0].2, start.0, start.1, start.2, track.len(), model.len(), track.last().map_or(0.0, |l| l.0)
            );
            let start_ok = (track[0].1 - start.1).abs() < 1e-6 && (track[0].0 - start.0).abs() < 1e-6 && (track[0].2 - start.2).abs() < 1e-6;
            self.d210_check(start_ok, &format!("throw {item}: starts 0.1 under the eyes, {:.3} over the feet", track[0].1 - feet));
            self.d210_check(worst <= 0.0 && (track.len() as i64 - model.len() as i64).abs() <= 2, &format!("throw {item}: the flight follows the formulas (worst excess {worst:.3} at tick {worst_at})"));
            return;
        };
        STATE.with(|s| s.borrow_mut().track.push(pos));
    }

    fn d210_watch(&mut self) {
        let Some(w) = self.world.as_ref() else { return };
        let exit: i32 = std::env::var("MC_D210_EXIT").ok().and_then(|v| v.parse().ok()).unwrap_or(900);
        let health = self.body.as_ref().map(|b| (b.living.health, b.base.in_portal, b.base.portal_time));
        if self.age % 20 == 0 {
            let mut kinds = std::collections::BTreeMap::<String, usize>::new();
            for e in w.entities() {
                if let Entity::PathMob(m) = e {
                    *kinds.entry(format!("{:?}", m.kind)).or_default() += 1;
                }
            }
            eprintln!("[d210] age {} dimension {} body {health:?} mobs {kinds:?} spawn_monsters {} difficulty {}", self.age, w.dimension, w.spawn_monsters, w.difficulty);
        }
        if w.dimension == -1 {
            STATE.with(|s| s.borrow_mut().nether_seen = true);
        }
        if self.age >= exit {
            let nether = STATE.with(|s| s.borrow().nether_seen);
            let monsters = self.world.as_ref().map_or(0, |w| w.entities().filter(|e| matches!(e, Entity::PathMob(_))).count());
            let hurt = STATE.with(|s| s.borrow().results.iter().any(|&r| !r));
            eprintln!("[d210] watch: nether reached {nether}, {monsters} mobs in the last world, result {}", if nether && monsters > 0 && !hurt { "PASS" } else { "FAIL" });
            std::process::exit(0);
        }
        // the health must stay full until the body is in the Nether (80 ticks of the portal, none of them hurt)
        if let Some((h, _, _)) = health {
            if h < 20.0 && !STATE.with(|s| s.borrow().nether_seen) {
                eprintln!("[d210] FAIL the body is hurt ({h}) before the Nether at tick {}", self.age);
                STATE.with(|s| s.borrow_mut().results.push(false));
            }
        }
    }
}
