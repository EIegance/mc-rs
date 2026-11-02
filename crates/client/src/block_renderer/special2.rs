//! Hand-written parts of the remaining render types (levers, tripwire hooks, repeaters, comparators, pistons, dragon
//! egg, beacon, hopper) and the helpers the generated ones use. See `special.rs`; the generated tesselators are in
//! `generated.rs`.
#![allow(unused_parens, unused_assignments, unused_mut, unused_variables)]

use super::*;
use mc_core::math_helper::{cos, sin};

/// `Vec3d` with its float-angle rotations (`rotateX` / `rotateY` / `rotateZ`).
#[derive(Clone, Copy)]
struct V3 {
    x: f64,
    y: f64,
    z: f64,
}

impl V3 {
    fn new(x: f64, y: f64, z: f64) -> V3 {
        V3 { x, y, z }
    }

    fn rotate_x(&mut self, angle: f32) {
        let var2 = cos(angle);
        let var3 = sin(angle);
        let var4 = self.x;
        let var6 = self.y * var2 as f64 + self.z * var3 as f64;
        let var8 = self.z * var2 as f64 - self.y * var3 as f64;
        self.x = var4;
        self.y = var6;
        self.z = var8;
    }

    fn rotate_y(&mut self, angle: f32) {
        let var2 = cos(angle);
        let var3 = sin(angle);
        let var4 = self.x * var2 as f64 + self.z * var3 as f64;
        let var6 = self.y;
        let var8 = self.z * var2 as f64 - self.x * var3 as f64;
        self.x = var4;
        self.y = var6;
        self.z = var8;
    }

    fn rotate_z(&mut self, angle: f32) {
        let var2 = cos(angle);
        let var3 = sin(angle);
        let var4 = self.x * var2 as f64 + self.y * var3 as f64;
        let var6 = self.y * var2 as f64 - self.x * var3 as f64;
        let var8 = self.z;
        self.x = var4;
        self.y = var6;
        self.z = var8;
    }
}

const PI: f64 = std::f64::consts::PI;
/// `RepeaterBlock.RANDOM_DISPLAY`.
const RANDOM_DISPLAY: [f64; 4] = [-0.0625, 0.0625, 0.1875, 0.3125];
/// `(float) Math.PI * 2.0F / 9.0F` and its negative (`(float) -Math.PI * 2.0F / 9.0F`).
fn two_pi_ninth() -> f32 {
    (PI as f32) * 2.0 / 9.0
}
fn neg_two_pi_ninth() -> f32 {
    ((-PI) as f32) * 2.0 / 9.0
}

impl<'a, V: BlockView> BlockRenderer<'a, V> {
    // ---- helpers

    /// `FireBlock.isFlammable(world, x, y, z)`: `flammability[id] > 0` (`FireBlock.init`).
    pub(super) fn fire_flammable_at(&self, x: i32, y: i32, z: i32) -> bool {
        matches!(self.world.get_block(x, y, z), 5 | 125 | 126 | 85 | 53 | 135 | 134 | 136 | 17 | 18 | 47 | 46 | 31 | 35 | 106 | 173 | 170)
    }

    /// `World.hasSolidTop(block, metadata)` at a position.
    pub(super) fn has_solid_top(&self, x: i32, y: i32, z: i32) -> bool {
        let id = self.world.get_block(x, y, z);
        let meta = self.world.get_metadata(x, y, z);
        let Some(b) = info(id) else { return false };
        if id == 0 {
            return false;
        }
        if material(id).props().solid_blocking && b.is_cube {
            true
        } else if b.render_type == 10 {
            // StairsBlock
            (meta & 4) == 4
        } else if id == 44 || id == 126 {
            // SlabBlock (a single slab; a double one is a cube)
            (meta & 8) == 8
        } else if id == 154 {
            true
        } else if id == 78 {
            (meta & 7) == 7
        } else {
            false
        }
    }

    /// `RedstoneWireBlock.shouldConnectTo(world, x, y, z, side)`.
    pub(super) fn wire_connects_to(&self, x: i32, y: i32, z: i32, side: i32) -> bool {
        let var5 = self.world.get_block(x, y, z);
        if var5 == 55 {
            return true;
        }
        if var5 == 0 {
            return false;
        }
        // `bp_observer`: a dust connects to the back of an observer only (see the server's `wire_should_connect_to`)
        if var5 == mc_core::bp_ext::blocks::OBSERVER {
            const SIDE_TO_FACING: [i32; 4] = [3, 4, 2, 5];
            let f = mc_core::bp_ext::blocks::observer_facing(self.world.get_metadata(x, y, z));
            return (0..4).contains(&side) && SIDE_TO_FACING[side as usize] == f;
        }
        if var5 != 93 && var5 != 94 {
            return block::by_id(var5).is_some_and(|b| b.is_signal_source) && side != -1;
        }
        let var6 = self.world.get_metadata(x, y, z);
        const OPPOSITE: [i32; 4] = [2, 3, 0, 1];
        side == (var6 & 3) || side == OPPOSITE[(var6 & 3) as usize]
    }

    /// `TripwireBlock.shouldConnectTo(world, x, y, z, metadata, dir)`.
    pub(super) fn tripwire_connects_to(&self, x: i32, y: i32, z: i32, metadata: i32, dir: i32) -> bool {
        const X_OFFSET: [i32; 4] = [0, -1, 0, 1];
        const Z_OFFSET: [i32; 4] = [1, 0, -1, 0];
        const OPPOSITE: [i32; 4] = [2, 3, 0, 1];
        let var6 = x + X_OFFSET[dir as usize];
        let var7 = y;
        let var8 = z + Z_OFFSET[dir as usize];
        let var9 = self.world.get_block(var6, var7, var8);
        let var10 = (metadata & 2) == 2;
        if var9 == 131 {
            let var13 = self.world.get_metadata(var6, var7, var8);
            let var14 = var13 & 3;
            var14 == OPPOSITE[dir as usize]
        } else if var9 == 132 {
            let var11 = self.world.get_metadata(var6, var7, var8);
            let var12 = (var11 & 2) == 2;
            var10 == var12
        } else {
            false
        }
    }

    /// `block.updateShape(world, x, y, z)` on its own (the renderer's bounds stay).
    pub(super) fn update_block_shape(&mut self, id: i32, x: i32, y: i32, z: i32) {
        let keep = [self.min_x, self.min_y, self.min_z, self.max_x, self.max_y, self.max_z];
        let keep_max_ao = self.max_ambient_occlusion;
        self.update_shape(id, x, y, z);
        self.min_x = keep[0];
        self.min_y = keep[1];
        self.min_z = keep[2];
        self.max_x = keep[3];
        self.max_y = keep[4];
        self.max_z = keep[5];
        self.max_ambient_occlusion = keep_max_ao;
    }

    /// `WorldRegion.getRawBrightness(x, y, z)` then the overworld's brightness table: `Block.getBrightness`.
    pub(super) fn block_brightness(&self, id: i32, x: i32, y: i32, z: i32) -> f32 {
        let mut raw = self.world.raw_brightness(x, y, z);
        let own = block::light(self.world.get_block(x, y, z));
        if raw < own {
            raw = own;
        }
        crate::sky::brightness_table(0)[raw.clamp(0, 15) as usize]
    }

    // ---- lever

    pub(super) fn tesselate_lever(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var5 = self.world.get_metadata(x, y, z);
        let var6 = var5 & 7;
        let var7 = (var5 & 8) > 0;
        let var9 = self.forced_sprite.is_some();
        if !var9 {
            self.forced_sprite = Some(self.sprite(4, 1, 0));
        }
        let var10 = 0.25f32;
        let var11 = 0.1875f32;
        let var12 = 0.1875f32;
        let h = |v: f32| v as f64;
        if var6 == 5 {
            self.prepare(h(0.5 - var11), 0.0, h(0.5 - var10), h(0.5 + var11), h(var12), h(0.5 + var10));
        } else if var6 == 6 {
            self.prepare(h(0.5 - var10), 0.0, h(0.5 - var11), h(0.5 + var10), h(var12), h(0.5 + var11));
        } else if var6 == 4 {
            self.prepare(h(0.5 - var11), h(0.5 - var10), h(1.0 - var12), h(0.5 + var11), h(0.5 + var10), 1.0);
        } else if var6 == 3 {
            self.prepare(h(0.5 - var11), h(0.5 - var10), 0.0, h(0.5 + var11), h(0.5 + var10), h(var12));
        } else if var6 == 2 {
            self.prepare(h(1.0 - var12), h(0.5 - var10), h(0.5 - var11), 1.0, h(0.5 + var10), h(0.5 + var11));
        } else if var6 == 1 {
            self.prepare(0.0, h(0.5 - var10), h(0.5 - var11), h(var12), h(0.5 + var10), h(0.5 + var11));
        } else if var6 == 0 {
            self.prepare(h(0.5 - var10), h(1.0 - var12), h(0.5 - var11), h(0.5 + var10), 1.0, h(0.5 + var11));
        } else if var6 == 7 {
            self.prepare(h(0.5 - var11), h(1.0 - var12), h(0.5 - var10), h(0.5 + var11), 1.0, h(0.5 + var10));
        }
        self.tesselate_block(id, x, y, z);
        if !var9 {
            self.forced_sprite = None;
        }
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        let var13 = 1.0f32;
        self.tess.color_f3(var13, var13, var13);
        let var14 = self.forced_or(self.sprite(id, 0, 0));
        let mut var15 = var14.u_min() as f64;
        let mut var17 = var14.v_min() as f64;
        let mut var19 = var14.u_max() as f64;
        let mut var21 = var14.v_max() as f64;
        let var24 = 0.0625f32;
        let var25 = 0.0625f32;
        let var26 = 0.625f32;
        let (a, b, c) = (var24 as f64, var25 as f64, var26 as f64);
        let mut var23 = [
            V3::new(-a, 0.0, -b),
            V3::new(a, 0.0, -b),
            V3::new(a, 0.0, b),
            V3::new(-a, 0.0, b),
            V3::new(-a, c, -b),
            V3::new(a, c, -b),
            V3::new(a, c, b),
            V3::new(-a, c, b),
        ];
        let (xd, yd, zd) = (x as f64, y as f64, z as f64);
        for v in var23.iter_mut() {
            if var7 {
                v.z -= 0.0625;
                v.rotate_x(two_pi_ninth());
            } else {
                v.z += 0.0625;
                v.rotate_x(neg_two_pi_ninth());
            }
            if var6 == 0 || var6 == 7 {
                v.rotate_z(PI as f32);
            }
            if var6 == 6 || var6 == 0 {
                v.rotate_y((PI / 2.0) as f32);
            }
            if var6 > 0 && var6 < 5 {
                v.y -= 0.375;
                v.rotate_x((PI / 2.0) as f32);
                if var6 == 4 {
                    v.rotate_y(0.0);
                }
                if var6 == 3 {
                    v.rotate_y(PI as f32);
                }
                if var6 == 2 {
                    v.rotate_y((PI / 2.0) as f32);
                }
                if var6 == 1 {
                    v.rotate_y((-PI / 2.0) as f32);
                }
                v.x += xd + 0.5;
                v.y += (y as f32 + 0.5) as f64;
                v.z += zd + 0.5;
            } else if var6 != 0 && var6 != 7 {
                v.x += xd + 0.5;
                v.y += (y as f32 + 0.125) as f64;
                v.z += zd + 0.5;
            } else {
                v.x += xd + 0.5;
                v.y += (y as f32 + 0.875) as f64;
                v.z += zd + 0.5;
            }
        }
        let _ = yd;
        let (mut var32, mut var28, mut var29, mut var30);
        for var31 in 0..6 {
            if var31 == 0 {
                var15 = var14.get_u(7.0) as f64;
                var17 = var14.get_v(6.0) as f64;
                var19 = var14.get_u(9.0) as f64;
                var21 = var14.get_v(8.0) as f64;
            } else if var31 == 2 {
                var15 = var14.get_u(7.0) as f64;
                var17 = var14.get_v(6.0) as f64;
                var19 = var14.get_u(9.0) as f64;
                var21 = var14.v_max() as f64;
            }
            match var31 {
                0 => {
                    var32 = var23[0];
                    var28 = var23[1];
                    var29 = var23[2];
                    var30 = var23[3];
                }
                1 => {
                    var32 = var23[7];
                    var28 = var23[6];
                    var29 = var23[5];
                    var30 = var23[4];
                }
                2 => {
                    var32 = var23[1];
                    var28 = var23[0];
                    var29 = var23[4];
                    var30 = var23[5];
                }
                3 => {
                    var32 = var23[2];
                    var28 = var23[1];
                    var29 = var23[5];
                    var30 = var23[6];
                }
                4 => {
                    var32 = var23[3];
                    var28 = var23[2];
                    var29 = var23[6];
                    var30 = var23[7];
                }
                _ => {
                    var32 = var23[0];
                    var28 = var23[3];
                    var29 = var23[7];
                    var30 = var23[4];
                }
            }
            self.tess.vertex_uv(var32.x, var32.y, var32.z, var15, var21);
            self.tess.vertex_uv(var28.x, var28.y, var28.z, var19, var21);
            self.tess.vertex_uv(var29.x, var29.y, var29.z, var19, var17);
            self.tess.vertex_uv(var30.x, var30.y, var30.z, var15, var17);
        }
        true
    }

    // ---- tripwire hook

    pub(super) fn tesselate_tripwire_hook(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var6 = self.world.get_metadata(x, y, z);
        let var7 = var6 & 3;
        let var8 = (var6 & 4) == 4;
        let var9 = (var6 & 8) == 8;
        let var10 = !self.has_solid_top(x, y - 1, z);
        let var11 = self.forced_sprite.is_some();
        if !var11 {
            self.forced_sprite = Some(self.sprite(5, 1, 0));
        }
        let var12 = 0.25f32;
        let var13 = 0.125f32;
        let var14 = 0.125f32;
        let var15 = 0.3f32 - var12;
        let var16 = 0.3f32 + var12;
        let h = |v: f32| v as f64;
        if var7 == 2 {
            self.prepare(h(0.5 - var13), h(var15), h(1.0 - var14), h(0.5 + var13), h(var16), 1.0);
        } else if var7 == 0 {
            self.prepare(h(0.5 - var13), h(var15), 0.0, h(0.5 + var13), h(var16), h(var14));
        } else if var7 == 1 {
            self.prepare(h(1.0 - var14), h(var15), h(0.5 - var13), 1.0, h(var16), h(0.5 + var13));
        } else if var7 == 3 {
            self.prepare(0.0, h(var15), h(0.5 - var13), h(var14), h(var16), h(0.5 + var13));
        }
        self.tesselate_block(id, x, y, z);
        if !var11 {
            self.forced_sprite = None;
        }
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        let mut var17 = 1.0f32;
        self.tess.color_f3(var17, var17, var17);
        let var18 = self.forced_or(self.sprite(id, 0, 0));
        let mut var19 = var18.u_min() as f64;
        let mut var21 = var18.v_min() as f64;
        let mut var23 = var18.u_max() as f64;
        let mut var25 = var18.v_max() as f64;
        let var28 = 0.046875f32 as f64;
        let var29 = 0.046875f32 as f64;
        let var30 = 0.3125f32 as f64;
        let mut var27 = [
            V3::new(-var28, 0.0, -var29),
            V3::new(var28, 0.0, -var29),
            V3::new(var28, 0.0, var29),
            V3::new(-var28, 0.0, var29),
            V3::new(-var28, var30, -var29),
            V3::new(var28, var30, -var29),
            V3::new(var28, var30, var29),
            V3::new(-var28, var30, var29),
        ];
        let (xd, yd, zd) = (x as f64, y as f64, z as f64);
        let rot_y = |v: &mut V3, dir: i32| {
            if dir == 2 {
                v.rotate_y(0.0);
            }
            if dir == 0 {
                v.rotate_y(PI as f32);
            }
            if dir == 1 {
                v.rotate_y((PI / 2.0) as f32);
            }
            if dir == 3 {
                v.rotate_y((-PI / 2.0) as f32);
            }
        };
        for v in var27.iter_mut() {
            v.z += 0.0625;
            if var9 {
                v.rotate_x((PI / 6.0) as f32);
                v.y -= 0.4375;
            } else if var8 {
                v.rotate_x(0.08726647f32);
                v.y -= 0.4375;
            } else {
                v.rotate_x(neg_two_pi_ninth());
                v.y -= 0.375;
            }
            v.rotate_x((PI / 2.0) as f32);
            rot_y(v, var7);
            v.x += xd + 0.5;
            v.y += (y as f32 + 0.3125) as f64;
            v.z += zd + 0.5;
        }
        let (mut var63, mut var32, mut var33, mut var34);
        let (var35, var36, var37, var38) = (7, 9, 9, 16);
        for var39 in 0..6 {
            match var39 {
                0 => {
                    var63 = var27[0];
                    var32 = var27[1];
                    var33 = var27[2];
                    var34 = var27[3];
                    var19 = var18.get_u(var35 as f64) as f64;
                    var21 = var18.get_v(var37 as f64) as f64;
                    var23 = var18.get_u(var36 as f64) as f64;
                    var25 = var18.get_v((var37 + 2) as f64) as f64;
                }
                1 => {
                    var63 = var27[7];
                    var32 = var27[6];
                    var33 = var27[5];
                    var34 = var27[4];
                }
                2 => {
                    var63 = var27[1];
                    var32 = var27[0];
                    var33 = var27[4];
                    var34 = var27[5];
                    var19 = var18.get_u(var35 as f64) as f64;
                    var21 = var18.get_v(var37 as f64) as f64;
                    var23 = var18.get_u(var36 as f64) as f64;
                    var25 = var18.get_v(var38 as f64) as f64;
                }
                3 => {
                    var63 = var27[2];
                    var32 = var27[1];
                    var33 = var27[5];
                    var34 = var27[6];
                }
                4 => {
                    var63 = var27[3];
                    var32 = var27[2];
                    var33 = var27[6];
                    var34 = var27[7];
                }
                _ => {
                    var63 = var27[0];
                    var32 = var27[3];
                    var33 = var27[7];
                    var34 = var27[4];
                }
            }
            self.tess.vertex_uv(var63.x, var63.y, var63.z, var19, var25);
            self.tess.vertex_uv(var32.x, var32.y, var32.z, var23, var25);
            self.tess.vertex_uv(var33.x, var33.y, var33.z, var23, var21);
            self.tess.vertex_uv(var34.x, var34.y, var34.z, var19, var21);
        }
        let var64 = 0.09375f32 as f64;
        let var40 = 0.09375f32 as f64;
        let var41 = 0.03125f32 as f64;
        let mut var27 = [
            V3::new(-var64, 0.0, -var40),
            V3::new(var64, 0.0, -var40),
            V3::new(var64, 0.0, var40),
            V3::new(-var64, 0.0, var40),
            V3::new(-var64, var41, -var40),
            V3::new(var64, var41, -var40),
            V3::new(var64, var41, var40),
            V3::new(-var64, var41, var40),
        ];
        for v in var27.iter_mut() {
            v.z += 0.21875;
            if var9 {
                v.y -= 0.09375;
                v.z -= 0.1625;
                v.rotate_x(0.0);
            } else if var8 {
                v.y += 0.015625;
                v.z -= 0.171875;
                v.rotate_x(0.17453294f32);
            } else {
                v.rotate_x(0.87266463f32);
            }
            rot_y(v, var7);
            v.x += xd + 0.5;
            v.y += (y as f32 + 0.3125) as f64;
            v.z += zd + 0.5;
        }
        let (var65, var43, var44, var45) = (5, 11, 3, 9);
        for var46 in 0..6 {
            match var46 {
                0 => {
                    var63 = var27[0];
                    var32 = var27[1];
                    var33 = var27[2];
                    var34 = var27[3];
                    var19 = var18.get_u(var65 as f64) as f64;
                    var21 = var18.get_v(var44 as f64) as f64;
                    var23 = var18.get_u(var43 as f64) as f64;
                    var25 = var18.get_v(var45 as f64) as f64;
                }
                1 => {
                    var63 = var27[7];
                    var32 = var27[6];
                    var33 = var27[5];
                    var34 = var27[4];
                }
                2 => {
                    var63 = var27[1];
                    var32 = var27[0];
                    var33 = var27[4];
                    var34 = var27[5];
                    var19 = var18.get_u(var65 as f64) as f64;
                    var21 = var18.get_v(var44 as f64) as f64;
                    var23 = var18.get_u(var43 as f64) as f64;
                    var25 = var18.get_v((var44 + 2) as f64) as f64;
                }
                3 => {
                    var63 = var27[2];
                    var32 = var27[1];
                    var33 = var27[5];
                    var34 = var27[6];
                }
                4 => {
                    var63 = var27[3];
                    var32 = var27[2];
                    var33 = var27[6];
                    var34 = var27[7];
                }
                _ => {
                    var63 = var27[0];
                    var32 = var27[3];
                    var33 = var27[7];
                    var34 = var27[4];
                }
            }
            self.tess.vertex_uv(var63.x, var63.y, var63.z, var19, var25);
            self.tess.vertex_uv(var32.x, var32.y, var32.z, var23, var25);
            self.tess.vertex_uv(var33.x, var33.y, var33.z, var23, var21);
            self.tess.vertex_uv(var34.x, var34.y, var34.z, var19, var21);
        }
        if var8 {
            let var66 = var27[0].y;
            let var48 = 0.03125f32;
            let var49 = 0.5f32 - var48 / 2.0;
            let var50 = var49 + var48;
            let var52 = var18.u_min() as f64;
            let var54 = var18.get_v(if var8 { 2.0 } else { 0.0 }) as f64;
            let var56 = var18.u_max() as f64;
            let var58 = var18.get_v(if var8 { 4.0 } else { 2.0 }) as f64;
            let var60 = (if var10 { 3.5f32 } else { 1.5f32 }) as f64 / 16.0;
            var17 = self.block_brightness(id, x, y, z) * 0.75;
            self.tess.color_f3(var17, var17, var17);
            let xf = x as f32;
            let (v49, v50) = ((xf + var49) as f64, (xf + var50) as f64);
            let (z49, z50) = ((z as f32 + var49) as f64, (z as f32 + var50) as f64);
            let t = &mut self.tess;
            if var7 == 2 {
                t.vertex_uv(v49, yd + var60, zd + 0.25, var52, var54);
                t.vertex_uv(v50, yd + var60, zd + 0.25, var52, var58);
                t.vertex_uv(v50, yd + var60, zd, var56, var58);
                t.vertex_uv(v49, yd + var60, zd, var56, var54);
                t.vertex_uv(v49, var66, zd + 0.5, var52, var54);
                t.vertex_uv(v50, var66, zd + 0.5, var52, var58);
                t.vertex_uv(v50, yd + var60, zd + 0.25, var56, var58);
                t.vertex_uv(v49, yd + var60, zd + 0.25, var56, var54);
            } else if var7 == 0 {
                t.vertex_uv(v49, yd + var60, zd + 0.75, var52, var54);
                t.vertex_uv(v50, yd + var60, zd + 0.75, var52, var58);
                t.vertex_uv(v50, var66, zd + 0.5, var56, var58);
                t.vertex_uv(v49, var66, zd + 0.5, var56, var54);
                t.vertex_uv(v49, yd + var60, zd + 1.0, var52, var54);
                t.vertex_uv(v50, yd + var60, zd + 1.0, var52, var58);
                t.vertex_uv(v50, yd + var60, zd + 0.75, var56, var58);
                t.vertex_uv(v49, yd + var60, zd + 0.75, var56, var54);
            } else if var7 == 1 {
                t.vertex_uv(xd, yd + var60, z50, var52, var58);
                t.vertex_uv(xd + 0.25, yd + var60, z50, var56, var58);
                t.vertex_uv(xd + 0.25, yd + var60, z49, var56, var54);
                t.vertex_uv(xd, yd + var60, z49, var52, var54);
                t.vertex_uv(xd + 0.25, yd + var60, z50, var52, var58);
                t.vertex_uv(xd + 0.5, var66, z50, var56, var58);
                t.vertex_uv(xd + 0.5, var66, z49, var56, var54);
                t.vertex_uv(xd + 0.25, yd + var60, z49, var52, var54);
            } else {
                t.vertex_uv(xd + 0.5, var66, z50, var52, var58);
                t.vertex_uv(xd + 0.75, yd + var60, z50, var56, var58);
                t.vertex_uv(xd + 0.75, yd + var60, z49, var56, var54);
                t.vertex_uv(xd + 0.5, var66, z49, var52, var54);
                t.vertex_uv(xd + 0.75, yd + var60, z50, var52, var58);
                t.vertex_uv(xd + 1.0, yd + var60, z50, var56, var58);
                t.vertex_uv(xd + 1.0, yd + var60, z49, var56, var54);
                t.vertex_uv(xd + 0.75, yd + var60, z49, var52, var54);
            }
        }
        true
    }

    // ---- repeater, comparator, diodes

    /// `DiodeBlock.getInputSignalFromSide(...)` for a repeater's lock check: the neighbour must be a diode.
    fn repeater_side_input(&self, x: i32, y: i32, z: i32, dir: i32) -> i32 {
        let var6 = self.world.get_block(x, y, z);
        if matches!(var6, 93 | 94 | 149 | 150) {
            if var6 == 55 {
                return self.world.get_metadata(x, y, z);
            }
            // world.getDirectSignal -> DiodeBlock.getSignal
            let var6m = self.world.get_metadata(x, y, z);
            let powered = if var6 >= 149 { var6 == 150 || (var6m & 8) != 0 } else { var6 == 94 };
            if !powered {
                return 0;
            }
            let var7 = var6m & 3;
            let hit = (var7 == 0 && dir == 3) || (var7 == 1 && dir == 4) || (var7 == 2 && dir == 2) || (var7 == 3 && dir == 5);
            if !hit {
                return 0;
            }
            if var6 >= 149 {
                // ComparatorBlock.getOutputSignal: its block entity's output signal
                return self.world.comparator_output(x, y, z);
            }
            15
        } else {
            0
        }
    }

    /// `RepeaterBlock.isLocked(world, x, y, z, metadata)`.
    fn repeater_locked(&self, x: i32, y: i32, z: i32, metadata: i32) -> bool {
        let var6 = metadata & 3;
        let v = match var6 {
            0 | 2 => std::cmp::max(self.repeater_side_input(x - 1, y, z, 4), self.repeater_side_input(x + 1, y, z, 5)),
            1 | 3 => std::cmp::max(self.repeater_side_input(x, y, z + 1, 3), self.repeater_side_input(x, y, z - 1, 2)),
            _ => 0,
        };
        v > 0
    }

    pub(super) fn tesselate_repeater(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var5 = self.world.get_metadata(x, y, z);
        let var6 = var5 & 3;
        let var7 = ((var5 & 12) >> 2) as usize;
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        self.tess.color_f3(1.0, 1.0, 1.0);
        let var9 = -0.1875f64;
        let var11 = self.repeater_locked(x, y, z, var5);
        let (mut var12, mut var14, mut var16, mut var18) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        match var6 {
            0 => {
                var18 = -0.3125;
                var14 = RANDOM_DISPLAY[var7];
            }
            1 => {
                var16 = 0.3125;
                var12 = -RANDOM_DISPLAY[var7];
            }
            2 => {
                var18 = 0.3125;
                var14 = -RANDOM_DISPLAY[var7];
            }
            _ => {
                var16 = -0.3125;
                var12 = RANDOM_DISPLAY[var7];
            }
        }
        let (xd, yd, zd) = (x as f64, y as f64, z as f64);
        if !var11 {
            self.tesselate_torch(id, xd + var12, yd + var9, zd + var14, 0.0, 0.0, 0);
        } else {
            let var20 = self.sprite(7, 1, 0);
            self.forced_sprite = Some(var20);
            let (mut var21, mut var22, mut var23, mut var24) = (2.0f32, 14.0f32, 7.0f32, 9.0f32);
            if var6 == 1 || var6 == 3 {
                var21 = 7.0;
                var22 = 9.0;
                var23 = 2.0;
                var24 = 14.0;
            }
            self.prepare(
                (var21 / 16.0 + var12 as f32) as f64,
                0.125,
                (var23 / 16.0 + var14 as f32) as f64,
                (var22 / 16.0 + var12 as f32) as f64,
                0.25,
                (var24 / 16.0 + var14 as f32) as f64,
            );
            let var25 = var20.get_u(var21 as f64) as f64;
            let var27 = var20.get_v(var23 as f64) as f64;
            let var29 = var20.get_u(var22 as f64) as f64;
            let var31 = var20.get_v(var24 as f64) as f64;
            let yy = (y as f32 + 0.25) as f64;
            let xa = ((x as f32 + var21 / 16.0) as f64) + var12;
            let xb = ((x as f32 + var22 / 16.0) as f64) + var12;
            let za = ((z as f32 + var23 / 16.0) as f64) + var14;
            let zb = ((z as f32 + var24 / 16.0) as f64) + var14;
            self.tess.vertex_uv(xa, yy, za, var25, var27);
            self.tess.vertex_uv(xa, yy, zb, var25, var31);
            self.tess.vertex_uv(xb, yy, zb, var29, var31);
            self.tess.vertex_uv(xb, yy, za, var29, var27);
            self.tesselate_block(id, x, y, z);
            self.prepare(0.0, 0.0, 0.0, 1.0, 0.125, 1.0);
            self.forced_sprite = None;
        }
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        self.tess.color_f3(1.0, 1.0, 1.0);
        self.tesselate_torch(id, xd + var16, yd + var9, zd + var18, 0.0, 0.0, 0);
        self.tesselate_diode(id, x, y, z);
        true
    }

    pub(super) fn tesselate_comparator(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        self.tess.color_f3(1.0, 1.0, 1.0);
        let var6 = self.world.get_metadata(x, y, z);
        let var7 = var6 & 3;
        let mut var8 = 0.0f64;
        let mut var10 = -0.1875f64;
        let mut var12 = 0.0f64;
        let mut var14 = 0.0f64;
        let mut var16 = 0.0f64;
        let var18;
        if (var6 & 4) == 4 {
            var18 = self.sprite(76, 0, 0);
        } else {
            var10 -= 0.1875;
            var18 = self.sprite(75, 0, 0);
        }
        match var7 {
            0 => {
                var12 = -0.3125;
                var16 = 1.0;
            }
            1 => {
                var8 = 0.3125;
                var14 = -1.0;
            }
            2 => {
                var12 = 0.3125;
                var16 = -1.0;
            }
            _ => {
                var8 = -0.3125;
                var14 = 1.0;
            }
        }
        let (xd, yd, zd) = (x as f64, y as f64, z as f64);
        let yb = (y as f32 - 0.1875) as f64;
        self.tesselate_torch(id, xd + 0.25 * var14 + 0.1875 * var16, yb, zd + 0.25 * var16 + 0.1875 * var14, 0.0, 0.0, var6);
        self.tesselate_torch(id, xd + 0.25 * var14 + -0.1875 * var16, yb, zd + 0.25 * var16 + -0.1875 * var14, 0.0, 0.0, var6);
        self.forced_sprite = Some(var18);
        self.tesselate_torch(id, xd + var8, yd + var10, zd + var12, 0.0, 0.0, var6);
        self.forced_sprite = None;
        self.tesselate_diode_base(id, x, y, z, var7);
        true
    }

    pub(super) fn tesselate_diode(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let f = self.world.get_metadata(x, y, z) & 3;
        self.tesselate_diode_base(id, x, y, z, f);
        true
    }

    fn tesselate_diode_base(&mut self, id: i32, x: i32, y: i32, z: i32, facing: i32) {
        self.tesselate_block(id, x, y, z);
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        self.tess.color_f3(1.0, 1.0, 1.0);
        let var7 = self.world.get_metadata(x, y, z);
        let var8 = self.sprite(id, 1, var7);
        let var9 = var8.u_min() as f64;
        let var11 = var8.u_max() as f64;
        let var13 = var8.v_min() as f64;
        let var15 = var8.v_max() as f64;
        let var17 = 0.125f64;
        let (xd, yd, zd) = (x as f64, y as f64, z as f64);
        let (mut var19, mut var21, mut var23, mut var25) = (xd + 1.0, xd + 1.0, xd + 0.0, xd + 0.0);
        let (mut var27, mut var29, mut var31, mut var33) = (zd + 0.0, zd + 1.0, zd + 1.0, zd + 0.0);
        let var35 = yd + var17;
        if facing == 2 {
            var19 = xd + 0.0;
            var21 = xd + 0.0;
            var23 = xd + 1.0;
            var25 = xd + 1.0;
            var27 = zd + 1.0;
            var33 = zd + 1.0;
            var29 = zd + 0.0;
            var31 = zd + 0.0;
        } else if facing == 3 {
            var19 = xd + 0.0;
            var25 = xd + 0.0;
            var21 = xd + 1.0;
            var23 = xd + 1.0;
            var27 = zd + 0.0;
            var29 = zd + 0.0;
            var31 = zd + 1.0;
            var33 = zd + 1.0;
        } else if facing == 1 {
            var19 = xd + 1.0;
            var25 = xd + 1.0;
            var21 = xd + 0.0;
            var23 = xd + 0.0;
            var27 = zd + 1.0;
            var29 = zd + 1.0;
            var31 = zd + 0.0;
            var33 = zd + 0.0;
        }
        self.tess.vertex_uv(var25, var35, var33, var9, var13);
        self.tess.vertex_uv(var23, var35, var31, var9, var15);
        self.tess.vertex_uv(var21, var35, var29, var11, var15);
        self.tess.vertex_uv(var19, var35, var27, var11, var13);
    }

    // ---- pistons

    pub(super) fn reset_rotations(&mut self) {
        self.north_face_rotation = 0;
        self.south_face_rotation = 0;
        self.west_face_rotation = 0;
        self.east_face_rotation = 0;
        self.top_face_rotation = 0;
        self.bottom_face_rotation = 0;
    }

    pub(super) fn tesselate_piston_base(&mut self, id: i32, x: i32, y: i32, z: i32, extended: bool) -> bool {
        let var6 = self.world.get_metadata(x, y, z);
        let var7 = extended || (var6 & 8) != 0;
        let var8 = var6 & 7;
        if var7 {
            match var8 {
                0 => {
                    self.north_face_rotation = 3;
                    self.south_face_rotation = 3;
                    self.west_face_rotation = 3;
                    self.east_face_rotation = 3;
                    self.prepare(0.0, 0.25, 0.0, 1.0, 1.0, 1.0);
                }
                1 => self.prepare(0.0, 0.0, 0.0, 1.0, 0.75, 1.0),
                2 => {
                    self.west_face_rotation = 1;
                    self.east_face_rotation = 2;
                    self.prepare(0.0, 0.0, 0.25, 1.0, 1.0, 1.0);
                }
                3 => {
                    self.west_face_rotation = 2;
                    self.east_face_rotation = 1;
                    self.top_face_rotation = 3;
                    self.bottom_face_rotation = 3;
                    self.prepare(0.0, 0.0, 0.0, 1.0, 1.0, 0.75);
                }
                4 => {
                    self.north_face_rotation = 1;
                    self.south_face_rotation = 2;
                    self.top_face_rotation = 2;
                    self.bottom_face_rotation = 1;
                    self.prepare(0.25, 0.0, 0.0, 1.0, 1.0, 1.0);
                }
                5 => {
                    self.north_face_rotation = 2;
                    self.south_face_rotation = 1;
                    self.top_face_rotation = 1;
                    self.bottom_face_rotation = 2;
                    self.prepare(0.0, 0.0, 0.0, 0.75, 1.0, 1.0);
                }
                _ => {}
            }
            // PistonBaseBlock.setShapeForRendering((float) minX ... maxZ)
            self.sync_block_shape_f(id);
            self.tesselate_block(id, x, y, z);
            self.reset_rotations();
            self.prepare(0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
            self.sync_block_shape_f(id);
        } else {
            match var8 {
                0 => {
                    self.north_face_rotation = 3;
                    self.south_face_rotation = 3;
                    self.west_face_rotation = 3;
                    self.east_face_rotation = 3;
                }
                2 => {
                    self.west_face_rotation = 1;
                    self.east_face_rotation = 2;
                }
                3 => {
                    self.west_face_rotation = 2;
                    self.east_face_rotation = 1;
                    self.top_face_rotation = 3;
                    self.bottom_face_rotation = 3;
                }
                4 => {
                    self.north_face_rotation = 1;
                    self.south_face_rotation = 2;
                    self.top_face_rotation = 2;
                    self.bottom_face_rotation = 1;
                }
                5 => {
                    self.north_face_rotation = 2;
                    self.south_face_rotation = 1;
                    self.top_face_rotation = 1;
                    self.bottom_face_rotation = 2;
                }
                _ => {}
            }
            self.tesselate_block(id, x, y, z);
            self.reset_rotations();
        }
        true
    }

    /// `PistonBaseBlock.setShapeForRendering(float x6)`: the block's bounds become the renderer's, through floats.
    fn sync_block_shape_f(&mut self, id: i32) {
        let f = |v: f64| v as f32 as f64;
        self.block_shapes.insert(id, [f(self.min_x), f(self.min_y), f(self.min_z), f(self.max_x), f(self.max_y), f(self.max_z)]);
    }

    fn piston_side_sprite(&self) -> &'a Sprite {
        match self.forced_sprite {
            Some(f) => f,
            None => self.atlas.sprite("piston_side"),
        }
    }

    pub(super) fn piston_side_x(&mut self, min_x: f64, max_x: f64, min_y: f64, max_y: f64, min_z: f64, max_z: f64, color: f32, length: f64) {
        let var16 = self.piston_side_sprite();
        let var18 = var16.u_min() as f64;
        let var20 = var16.v_min() as f64;
        let var22 = var16.get_u(length) as f64;
        let var24 = var16.get_v(4.0) as f64;
        self.tess.color_f3(color, color, color);
        self.tess.vertex_uv(min_x, max_y, min_z, var22, var20);
        self.tess.vertex_uv(min_x, min_y, min_z, var18, var20);
        self.tess.vertex_uv(max_x, min_y, max_z, var18, var24);
        self.tess.vertex_uv(max_x, max_y, max_z, var22, var24);
    }

    pub(super) fn piston_side_y(&mut self, min_x: f64, max_x: f64, min_y: f64, max_y: f64, min_z: f64, max_z: f64, color: f32, length: f64) {
        let var16 = self.piston_side_sprite();
        let var18 = var16.u_min() as f64;
        let var20 = var16.v_min() as f64;
        let var22 = var16.get_u(length) as f64;
        let var24 = var16.get_v(4.0) as f64;
        self.tess.color_f3(color, color, color);
        self.tess.vertex_uv(min_x, min_y, max_z, var22, var20);
        self.tess.vertex_uv(min_x, min_y, min_z, var18, var20);
        self.tess.vertex_uv(max_x, max_y, min_z, var18, var24);
        self.tess.vertex_uv(max_x, max_y, max_z, var22, var24);
    }

    pub(super) fn piston_side_z(&mut self, min_x: f64, max_x: f64, min_y: f64, max_y: f64, min_z: f64, max_z: f64, color: f32, length: f64) {
        let var16 = self.piston_side_sprite();
        let var18 = var16.u_min() as f64;
        let var20 = var16.v_min() as f64;
        let var22 = var16.get_u(length) as f64;
        let var24 = var16.get_v(4.0) as f64;
        self.tess.color_f3(color, color, color);
        self.tess.vertex_uv(max_x, min_y, min_z, var22, var20);
        self.tess.vertex_uv(min_x, min_y, min_z, var18, var20);
        self.tess.vertex_uv(min_x, max_y, max_z, var18, var24);
        self.tess.vertex_uv(max_x, max_y, max_z, var22, var24);
    }

    // ---- dragon egg, beacon, hopper

    pub(super) fn tesselate_dragon_egg(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let mut var6 = 0;
        for var7 in 0..8 {
            let mut var8 = 0;
            let mut var9 = 1;
            if var7 == 0 {
                var8 = 2;
            }
            if var7 == 1 {
                var8 = 3;
            }
            if var7 == 2 {
                var8 = 4;
            }
            if var7 == 3 {
                var8 = 5;
                var9 = 2;
            }
            if var7 == 4 {
                var8 = 6;
                var9 = 3;
            }
            if var7 == 5 {
                var8 = 7;
                var9 = 5;
            }
            if var7 == 6 {
                var8 = 6;
                var9 = 2;
            }
            if var7 == 7 {
                var8 = 3;
            }
            let var10 = var8 as f32 / 16.0;
            let var11 = 1.0f32 - var6 as f32 / 16.0;
            let var12 = 1.0f32 - (var6 + var9) as f32 / 16.0;
            var6 += var9;
            self.prepare((0.5f32 - var10) as f64, var12 as f64, (0.5f32 - var10) as f64, (0.5f32 + var10) as f64, var11 as f64, (0.5f32 + var10) as f64);
            self.tesselate_block(id, x, y, z);
        }
        self.prepare(0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
        true
    }

    pub(super) fn tesselate_beacon(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var5 = 0.1875f32;
        self.forced_sprite = Some(self.sprite(20, 1, 0));
        self.prepare(0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
        self.tesselate_block(id, x, y, z);
        self.render_face_always = true;
        self.forced_sprite = Some(self.sprite(49, 1, 0));
        self.prepare(0.125, 0.00625f32 as f64, 0.125, 0.875, var5 as f64, 0.875);
        self.tesselate_block(id, x, y, z);
        self.forced_sprite = Some(self.sprite(138, 1, 0));
        self.prepare(0.1875, var5 as f64, 0.1875, 0.8125, 0.875, 0.8125);
        self.tesselate_block(id, x, y, z);
        self.render_face_always = false;
        self.forced_sprite = None;
        true
    }

    pub(super) fn tesselate_hopper(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        let var6 = 1.0f32;
        let (var8, var9, var10) = self.tint_rgb(id, x, y, z);
        self.tess.color_f3(var6 * var8, var6 * var9, var6 * var10);
        let metadata = self.world.get_metadata(x, y, z);
        let var8 = metadata & 7;
        let var9 = 0.625f64;
        self.prepare(0.0, var9, 0.0, 1.0, 1.0, 1.0);
        self.tesselate_block(id, x, y, z);
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        let var11 = 1.0f32;
        let (var13, var14, var15) = self.tint_rgb(id, x, y, z);
        self.tess.color_f3(var11 * var13, var11 * var14, var11 * var15);
        let var24 = self.atlas.sprite("hopper_outside");
        let var25 = self.atlas.sprite("hopper_inside");
        let var26 = 0.125f32;
        let (xf, yf, zf) = (x as f32, y as f32, z as f32);
        self.tesselate_east_face((xf - 1.0 + var26) as f64, y as f64, z as f64, var24);
        self.tesselate_west_face((xf + 1.0 - var26) as f64, y as f64, z as f64, var24);
        self.tesselate_south_face(x as f64, y as f64, (zf - 1.0 + var26) as f64, var24);
        self.tesselate_north_face(x as f64, y as f64, (zf + 1.0 - var26) as f64, var24);
        self.tesselate_top_face(x as f64, ((yf - 1.0) as f64) + var9, z as f64, var25);
        self.forced_sprite = Some(var24);
        let var27 = 0.25f64;
        let var28 = 0.25f64;
        let var29 = var9;
        self.prepare(var27, var28, var27, 1.0 - var27, var29 - 0.002, 1.0 - var27);
        self.tesselate_block(id, x, y, z);
        let var20 = 0.375f64;
        let var22 = 0.25f64;
        self.forced_sprite = Some(var24);
        if var8 == 0 {
            self.prepare(var20, 0.0, var20, 1.0 - var20, 0.25, 1.0 - var20);
            self.tesselate_block(id, x, y, z);
        }
        if var8 == 2 {
            self.prepare(var20, var28, 0.0, 1.0 - var20, var28 + var22, var27);
            self.tesselate_block(id, x, y, z);
        }
        if var8 == 3 {
            self.prepare(var20, var28, 1.0 - var27, 1.0 - var20, var28 + var22, 1.0);
            self.tesselate_block(id, x, y, z);
        }
        if var8 == 4 {
            self.prepare(0.0, var28, var20, var27, var28 + var22, 1.0 - var20);
            self.tesselate_block(id, x, y, z);
        }
        if var8 == 5 {
            self.prepare(1.0 - var27, var28, var20, 1.0, var28 + var22, 1.0 - var20);
            self.tesselate_block(id, x, y, z);
        }
        self.forced_sprite = None;
        true
    }
}
