//! `MC_SANDBOX_PARTICLES=1` (D178, for screenshots): a patch of ground in front of the camera with the blocks whose
//! particles the port shows - a torch (smoke and flame), a lit furnace, a powered redstone wire, a lit redstone torch
//! and a powered repeater (red dust), a lava basin (pops and drips), a water basin (the suspended dust), a nether portal
//! (the violet swirl) - and a stone block the script breaks at tick 40 (the 4 x 4 x 4 break grid). The particle counts
//! are printed every 40 ticks (`[particles] [blocks, items, lit, ...]`).

use super::Game;

impl Game {
    /// Called every tick of the sandbox while `MC_SANDBOX_PARTICLES` is set.
    pub(super) fn scripted_particles(&mut self) {
        if self.age == 3 {
            self.build_particle_patch();
        }
        if self.age == 40 {
            self.break_particle_stone();
        }
        if self.age > 0 && self.age % 40 == 0 {
            eprintln!("[particles] tick {} layers {:?}", self.age, self.particles.counts());
        }
    }

    /// The patch: stone floor, the blocks in it, and the camera looking at it from the south-west.
    fn build_particle_patch(&mut self) {
        let yaw = (self.yaw as f64).to_radians();
        let (fx, fz) = (-yaw.sin(), yaw.cos());
        let (cx, cz) = ((self.pos.0 + fx * 8.0).floor() as i32, (self.pos.2 + fz * 8.0).floor() as i32);
        let Some(w) = self.world.as_mut() else { return };
        let mut gy = (self.pos.1.floor() as i32).min(250);
        while gy > 1 && w.get_block(cx, gy, cz) == 0 {
            gy -= 1;
        }
        let (bx, by, bz) = (cx, gy + 1, cz);
        // a flat stone pad, clear above it
        for dx in -8..=8 {
            for dz in -8..=8 {
                w.set_block_with_metadata(bx + dx, by - 1, bz + dz, 1, 0, 2);
                for dy in 0..6 {
                    w.set_block_with_metadata(bx + dx, by + dy, bz + dz, 0, 0, 2);
                }
            }
        }
        // a torch on the ground and a lit furnace facing south
        w.set_block_with_metadata(bx - 4, by, bz, 50, 5, 2);
        w.set_block_with_metadata(bx - 2, by, bz, 62, 3, 2);
        // the powered redstone wire, the lit redstone torch and a powered repeater facing east
        for dx in 1..=4 {
            w.set_block_with_metadata(bx + dx, by, bz, 55, 15, 2);
        }
        w.set_block_with_metadata(bx + 5, by, bz - 2, 76, 5, 2);
        w.set_block_with_metadata(bx + 2, by, bz - 2, 94, 1, 2);
        // a lava basin (stone walls round a still source) and a water basin
        for dx in -6..=-4 {
            for dz in -5..=-3 {
                let wall = dx == -6 || dx == -4 || dz == -5 || dz == -3;
                w.set_block_with_metadata(bx + dx, by, bz + dz, if wall { 1 } else { 11 }, 0, 2);
            }
        }
        for dx in -6..=-4 {
            for dz in 3..=5 {
                let wall = dx == -6 || dx == -4 || dz == 3 || dz == 5;
                w.set_block_with_metadata(bx + dx, by, bz + dz, if wall { 1 } else { 9 }, 0, 2);
            }
        }
        // a nether portal, two cells high, in the open
        w.set_block_with_metadata(bx + 3, by, bz + 4, 90, 0, 2);
        w.set_block_with_metadata(bx + 3, by + 1, bz + 4, 90, 0, 2);
        // a stone block to break, in front of the camera
        w.set_block_with_metadata(bx, by, bz + 5, 1, 0, 2);
        // the camera: above the patch's middle, looking south and down at it
        self.pos = (bx as f64 + 0.5, by as f64 + 3.0, bz as f64 - 6.0);
        self.prev = self.pos;
        self.yaw = 0.0;
        self.pitch = 30.0;
        self.sync_body();
    }

    /// The break of the stone at tick 40: the block goes (flags 2) and the client's break grid is made (2001).
    fn break_particle_stone(&mut self) {
        let colors = self.colors.clone();
        let Some(w) = self.world.as_mut() else { return };
        let (bx, by, bz) = {
            let yaw = (self.yaw as f64).to_radians();
            let (fx, fz) = (-yaw.sin(), yaw.cos());
            let (cx, cz) = ((self.pos.0 + fx * 8.0).floor() as i32, (self.pos.2 + fz * 8.0).floor() as i32);
            let mut gy = 250;
            while gy > 1 && w.get_block(cx, gy, cz) == 0 {
                gy -= 1;
            }
            (cx, gy + 1, cz)
        };
        let (x, y, z) = (bx, by, bz + 5);
        let id = w.get_block(x, y, z);
        if id == 0 {
            eprintln!("[particles] no block to break at {x} {y} {z}");
            return;
        }
        let meta = w.get_block_metadata(x, y, z);
        w.set_block_with_metadata(x, y, z, 0, 0, 2);
        self.particles.handle_block_breaking(w, &colors, x, y, z, id, meta);
    }
}
