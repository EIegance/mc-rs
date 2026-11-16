//! The render types `BlockRenderer.tesselateInWorld` dispatches that are not the plain block / cross / liquid
//! family (D155 step 6): end portal frame, bed, brewing stand, cauldron, flower pot, anvil, door, ... transcribed
//! from `BlockRenderer.java` in the original's call order. `GameRenderer.anaglyphEnabled` is never on in the scenes
//! (the anaglyph option is off), so the colour branch of every tesselator reads the plain tint.

use super::*;
use std::borrow::Cow;

/// `GameRenderer.anaglyphEnabled`: the port has no anaglyph rendering, so it is a constant false.
const ANAGLYPH: bool = false;
/// `bp_pane_post`: how far the post's top and bottom strips lie beyond the block (the walls reach up to them).
pub(super) const POST_STRIP_LIFT: f64 = 0.005;

impl<'a, V: BlockView> BlockRenderer<'a, V> {
    /// The tint split as the tesselators read it: `(tint >> 16 & 0xFF) / 255.0F` ...
    pub(super) fn tint_rgb(&self, id: i32, x: i32, y: i32, z: i32) -> (f32, f32, f32) {
        let c = self.color_tint(id, x, y, z);
        ((c >> 16 & 0xFF) as f32 / 255.0, (c >> 8 & 0xFF) as f32 / 255.0, (c & 0xFF) as f32 / 255.0)
    }

    /// `Block.updateShape` of the blocks this file adds (the others are in `update_shape`).
    pub(super) fn special_shape(&self, id: i32, x: i32, y: i32, z: i32, meta: i32) -> Option<[f64; 6]> {
        let f = |v: f32| v as f64;
        Some(match id {
            // BedBlock.setDefaultShape
            26 => [0.0, 0.0, 0.0, 1.0, f(0.5625), 1.0],
            // DoorBlock.updateShape(getCombinedMetadata)
            64 | 71 => {
                let m = self.door_combined_metadata(x, y, z);
                let var2 = 0.1875f32;
                let s: [f64; 6];
                let var3 = m & 3;
                let open = (m & 4) != 0;
                let flip = (m & 16) != 0;
                match var3 {
                    0 => {
                        if open {
                            s = if !flip { [0.0, 0.0, 0.0, 1.0, 1.0, f(var2)] } else { [0.0, 0.0, f(1.0 - var2), 1.0, 1.0, 1.0] };
                        } else {
                            s = [0.0, 0.0, 0.0, f(var2), 1.0, 1.0];
                        }
                    }
                    1 => {
                        if open {
                            s = if !flip { [f(1.0 - var2), 0.0, 0.0, 1.0, 1.0, 1.0] } else { [0.0, 0.0, 0.0, f(var2), 1.0, 1.0] };
                        } else {
                            s = [0.0, 0.0, 0.0, 1.0, 1.0, f(var2)];
                        }
                    }
                    2 => {
                        if open {
                            s = if !flip { [0.0, 0.0, f(1.0 - var2), 1.0, 1.0, 1.0] } else { [0.0, 0.0, 0.0, 1.0, 1.0, f(var2)] };
                        } else {
                            s = [f(1.0 - var2), 0.0, 0.0, 1.0, 1.0, 1.0];
                        }
                    }
                    _ => {
                        if open {
                            s = if !flip { [0.0, 0.0, 0.0, f(var2), 1.0, 1.0] } else { [f(1.0 - var2), 0.0, 0.0, 1.0, 1.0, 1.0] };
                        } else {
                            s = [0.0, 0.0, f(1.0 - var2), 1.0, 1.0, 1.0];
                        }
                    }
                }
                s
            }
            // FenceGateBlock.updateShape
            107 => {
                let var5 = meta & 3;
                if var5 != 2 && var5 != 0 {
                    [f(0.375), 0.0, 0.0, f(0.625), 1.0, 1.0]
                } else {
                    [0.0, 0.0, f(0.375), 1.0, 1.0, f(0.625)]
                }
            }
            // AnvilBlock.updateShape
            145 => {
                let var5 = meta & 3;
                if var5 != 3 && var5 != 1 { [f(0.125), 0.0, 0.0, f(0.875), 1.0, 1.0] } else { [0.0, 0.0, f(0.125), 1.0, 1.0, f(0.875)] }
            }
            // CocoaBlock.updateShape
            127 => {
                let var6 = meta & 3;
                let var7 = (meta & 12) >> 2;
                let var8 = 4 + var7 * 2;
                let var9 = 5 + var7 * 2;
                let var10 = var8 as f32 / 2.0;
                match var6 {
                    0 => [f((8.0 - var10) / 16.0), f((12.0 - var9 as f32) / 16.0), f((15.0 - var8 as f32) / 16.0), f((8.0 + var10) / 16.0), f(0.75), f(0.9375)],
                    1 => [f(0.0625), f((12.0 - var9 as f32) / 16.0), f((8.0 - var10) / 16.0), f((1.0 + var8 as f32) / 16.0), f(0.75), f((8.0 + var10) / 16.0)],
                    2 => [f((8.0 - var10) / 16.0), f((12.0 - var9 as f32) / 16.0), f(0.0625), f((8.0 + var10) / 16.0), f(0.75), f((1.0 + var8 as f32) / 16.0)],
                    _ => [f((15.0 - var8 as f32) / 16.0), f((12.0 - var9 as f32) / 16.0), f((8.0 - var10) / 16.0), f(0.9375), f(0.75), f((8.0 + var10) / 16.0)],
                }
            }
            // FenceBlock.updateShape
            85 | 113 => {
                let var5 = self.fence_connects(id, x, y, z - 1);
                let var6 = self.fence_connects(id, x, y, z + 1);
                let var7 = self.fence_connects(id, x - 1, y, z);
                let var8 = self.fence_connects(id, x + 1, y, z);
                let (mut var9, mut var10, mut var11, mut var12) = (0.375f32, 0.625f32, 0.375f32, 0.625f32);
                if var5 {
                    var11 = 0.0;
                }
                if var6 {
                    var12 = 1.0;
                }
                if var7 {
                    var9 = 0.0;
                }
                if var8 {
                    var10 = 1.0;
                }
                [f(var9), 0.0, f(var11), f(var10), 1.0, f(var12)]
            }
            // LeverBlock.updateShape
            69 => {
                let var5 = meta & 7;
                let mut var6 = 0.1875f32;
                match var5 {
                    1 => [0.0, f(0.2), f(0.5 - var6), f(var6 * 2.0), f(0.8), f(0.5 + var6)],
                    2 => [f(1.0 - var6 * 2.0), f(0.2), f(0.5 - var6), 1.0, f(0.8), f(0.5 + var6)],
                    3 => [f(0.5 - var6), f(0.2), 0.0, f(0.5 + var6), f(0.8), f(var6 * 2.0)],
                    4 => [f(0.5 - var6), f(0.2), f(1.0 - var6 * 2.0), f(0.5 + var6), f(0.8), 1.0],
                    5 | 6 => {
                        var6 = 0.25;
                        [f(0.5 - var6), 0.0, f(0.5 - var6), f(0.5 + var6), f(0.6), f(0.5 + var6)]
                    }
                    0 | 7 => {
                        var6 = 0.25;
                        [f(0.5 - var6), f(0.4), f(0.5 - var6), f(0.5 + var6), 1.0, f(0.5 + var6)]
                    }
                    _ => return None,
                }
            }
            // HopperBlock.updateShape
            154 => [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            // PistonBaseBlock.updateShape
            29 | 33 => {
                if meta & 8 != 0 {
                    match meta & 7 {
                        0 => [0.0, 0.25, 0.0, 1.0, 1.0, 1.0],
                        1 => [0.0, 0.0, 0.0, 1.0, 0.75, 1.0],
                        2 => [0.0, 0.0, 0.25, 1.0, 1.0, 1.0],
                        3 => [0.0, 0.0, 0.0, 1.0, 1.0, 0.75],
                        4 => [0.25, 0.0, 0.0, 1.0, 1.0, 1.0],
                        5 => [0.0, 0.0, 0.0, 0.75, 1.0, 1.0],
                        // no case: the block keeps its previous shape (the renderer's own prepare() follows anyway)
                        _ => return None,
                    }
                } else {
                    [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]
                }
            }
            // PistonHeadBlock.updateShape
            34 => match meta & 7 {
                0 => [0.0, 0.0, 0.0, 1.0, 0.25, 1.0],
                1 => [0.0, 0.75, 0.0, 1.0, 1.0, 1.0],
                2 => [0.0, 0.0, 0.0, 1.0, 1.0, 0.25],
                3 => [0.0, 0.0, 0.75, 1.0, 1.0, 1.0],
                4 => [0.0, 0.0, 0.0, 0.25, 1.0, 1.0],
                5 => [0.75, 0.0, 0.0, 1.0, 1.0, 1.0],
                _ => return None,
            },
            // TripwireBlock.updateShape
            132 => {
                let var6 = (meta & 4) == 4;
                let var7 = (meta & 2) == 2;
                if !var7 {
                    [0.0, 0.0, 0.0, 1.0, f(0.09375), 1.0]
                } else if !var6 {
                    [0.0, 0.0, 0.0, 1.0, 0.5, 1.0]
                } else {
                    [0.0, f(0.0625), 0.0, 1.0, f(0.15625), 1.0]
                }
            }
            // TripwireHookBlock.updateShape
            131 => {
                let var5 = meta & 3;
                let var6 = 0.1875f32;
                match var5 {
                    3 => [0.0, f(0.2), f(0.5 - var6), f(var6 * 2.0), f(0.8), f(0.5 + var6)],
                    1 => [f(1.0 - var6 * 2.0), f(0.2), f(0.5 - var6), 1.0, f(0.8), f(0.5 + var6)],
                    0 => [f(0.5 - var6), f(0.2), 0.0, f(0.5 + var6), f(0.8), f(var6 * 2.0)],
                    2 => [f(0.5 - var6), f(0.2), f(1.0 - var6 * 2.0), f(0.5 + var6), f(0.8), 1.0],
                    _ => return None,
                }
            }
            // PaneBlock.updateShape
            101 | 102 | 202 => {
                let (mut var5, mut var6, mut var7, mut var8) = (0.4375f32, 0.5625f32, 0.4375f32, 0.5625f32);
                let var9 = self.pane_connects_to(id, self.world.get_block(x, y, z - 1));
                let var10 = self.pane_connects_to(id, self.world.get_block(x, y, z + 1));
                let var11 = self.pane_connects_to(id, self.world.get_block(x - 1, y, z));
                let var12 = self.pane_connects_to(id, self.world.get_block(x + 1, y, z));
                // (`bp_pane_post`: nothing beside it, a 2 x 2 pixel post)
                let post = !var9 && !var10 && !var11 && !var12 && mc_core::bp_ext::render::is(mc_backports::Feature::PanePost);
                if post {
                    return Some([0.4375, 0.0, 0.4375, 0.5625, 1.0, 0.5625]);
                }
                if (!var11 || !var12) && (var11 || var12 || var9 || var10) {
                    if var11 && !var12 {
                        var5 = 0.0;
                    } else if !var11 && var12 {
                        var6 = 1.0;
                    }
                } else {
                    var5 = 0.0;
                    var6 = 1.0;
                }
                if (!var9 || !var10) && (var11 || var12 || var9 || var10) {
                    if var9 && !var10 {
                        var7 = 0.0;
                    } else if !var9 && var10 {
                        var8 = 1.0;
                    }
                } else {
                    var7 = 0.0;
                    var8 = 1.0;
                }
                [f(var5), 0.0, f(var7), f(var6), 1.0, f(var8)]
            }
            // WallBlock.updateShape
            139 => {
                let var5 = self.wall_connects_to(x, y, z - 1);
                let var6 = self.wall_connects_to(x, y, z + 1);
                let var7 = self.wall_connects_to(x - 1, y, z);
                let var8 = self.wall_connects_to(x + 1, y, z);
                let (mut var9, mut var10, mut var11, mut var12, mut var13) = (0.25f32, 0.75f32, 0.25f32, 0.75f32, 1.0f32);
                if var5 {
                    var11 = 0.0;
                }
                if var6 {
                    var12 = 1.0;
                }
                if var7 {
                    var9 = 0.0;
                }
                if var8 {
                    var10 = 1.0;
                }
                if var5 && var6 && !var7 && !var8 {
                    var13 = 0.8125;
                    var9 = 0.3125;
                    var10 = 0.6875;
                } else if !var5 && !var6 && var7 && var8 {
                    var13 = 0.8125;
                    var11 = 0.3125;
                    var12 = 0.6875;
                }
                [f(var9), 0.0, f(var11), f(var10), f(var13), f(var12)]
            }
            _ => return None,
        })
    }

    /// `DoorBlock.getCombinedMetadata`.
    pub(super) fn door_combined_metadata(&self, x: i32, y: i32, z: i32) -> i32 {
        let var5 = self.world.get_metadata(x, y, z);
        let var6 = (var5 & 8) != 0;
        let (var7, var8);
        if var6 {
            var7 = self.world.get_metadata(x, y - 1, z);
            var8 = var5;
        } else {
            var7 = var5;
            var8 = self.world.get_metadata(x, y + 1, z);
        }
        let var9 = (var8 & 1) != 0;
        var7 & 7 | (if var6 { 8 } else { 0 }) | (if var9 { 16 } else { 0 })
    }

    /// `DoorBlock.getSprite(world, x, y, z, face)`: the lower / upper sprite, flipped on the hinge side.
    fn door_sprite(&self, id: i32, x: i32, y: i32, z: i32, face: i32) -> Cow<'a, Sprite> {
        let base = if id == 71 { "door_iron" } else { "door_wood" };
        let lower = || Cow::Borrowed(self.atlas.sprite(&format!("{base}_lower")));
        if face != 1 && face != 0 {
            let var6 = self.door_combined_metadata(x, y, z);
            let var7 = var6 & 3;
            let var8 = (var6 & 4) != 0;
            let mut var9 = false;
            let var10 = (var6 & 8) != 0;
            if var8 {
                if var7 == 0 && face == 2 {
                    var9 = !var9;
                } else if var7 == 1 && face == 5 {
                    var9 = !var9;
                } else if var7 == 2 && face == 3 {
                    var9 = !var9;
                } else if var7 == 3 && face == 4 {
                    var9 = !var9;
                }
            } else {
                if var7 == 0 && face == 5 {
                    var9 = !var9;
                } else if var7 == 1 && face == 3 {
                    var9 = !var9;
                } else if var7 == 2 && face == 4 {
                    var9 = !var9;
                } else if var7 == 3 && face == 2 {
                    var9 = !var9;
                }
                if (var6 & 16) != 0 {
                    var9 = !var9;
                }
            }
            let name = format!("{base}_{}", if var10 { "upper" } else { "lower" });
            let s = self.atlas.sprite(&name);
            if var9 { Cow::Owned(s.flipped_h()) } else { Cow::Borrowed(s) }
        } else {
            lower()
        }
    }

    /// `PaneBlock.shouldConnectTo(id)`.
    pub(super) fn pane_connects_to(&self, id: i32, other: i32) -> bool {
        block::is_solid_render(other) || other == id || other == 20 || mc_core::bp_ext::blocks::pane_joins(id, other)
    }

    /// `WallBlock.shouldConnectTo(world, x, y, z)`: the fence rule with the wall's own id.
    pub(super) fn wall_connects_to(&self, x: i32, y: i32, z: i32) -> bool {
        self.fence_connects(139, x, y, z)
    }

    // ---- end portal frame, bed

    pub(super) fn tesselate_end_portal_frame(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var5 = self.world.get_metadata(x, y, z);
        let var6 = var5 & 3;
        if var6 == 0 {
            self.top_face_rotation = 3;
        } else if var6 == 3 {
            self.top_face_rotation = 1;
        } else if var6 == 1 {
            self.top_face_rotation = 2;
        }
        if (var5 & 4) == 0 {
            self.prepare(0.0, 0.0, 0.0, 1.0, 0.8125, 1.0);
            self.tesselate_block(id, x, y, z);
            self.top_face_rotation = 0;
            true
        } else {
            self.render_face_always = true;
            self.prepare(0.0, 0.0, 0.0, 1.0, 0.8125, 1.0);
            self.tesselate_block(id, x, y, z);
            self.forced_sprite = Some(self.atlas.sprite("endframe_eye"));
            self.prepare(0.25, 0.8125, 0.25, 0.75, 1.0, 0.75);
            self.tesselate_block(id, x, y, z);
            self.render_face_always = false;
            self.forced_sprite = None;
            self.top_face_rotation = 0;
            true
        }
    }

    pub(super) fn tesselate_bed(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var6 = self.world.get_metadata(x, y, z);
        let var7 = var6 & 3;
        let var8 = (var6 & 8) != 0;
        let var9 = 0.5f32;
        let var10 = 1.0f32;
        let var11 = 0.8f32;
        let var12 = 0.6f32;
        let (var13, var14, var15) = (var10, var10, var10);
        let (var16, var17, var18) = (var9, var11, var12);
        let (var19, var20, var21) = (var9, var11, var12);
        let (var22, var23, var24) = (var9, var11, var12);
        let var25 = self.light_color(x, y, z);
        self.tess.brightness(var25);
        self.tess.color_f3(var16, var19, var22);
        let mut var27 = self.sprite_world(id, x, y, z, 0);
        let mut var28 = var27.u_min() as f64;
        let mut var30 = var27.u_max() as f64;
        let mut var32 = var27.v_min() as f64;
        let mut var34 = var27.v_max() as f64;
        let (xd, yd, zd) = (x as f64, y as f64, z as f64);
        let var36 = xd + self.min_x;
        let var38 = xd + self.max_x;
        let var40 = yd + self.min_y + 0.1875;
        let var42 = zd + self.min_z;
        let var44 = zd + self.max_z;
        self.tess.vertex_uv(var36, var40, var44, var28, var34);
        self.tess.vertex_uv(var36, var40, var42, var28, var32);
        self.tess.vertex_uv(var38, var40, var42, var30, var32);
        self.tess.vertex_uv(var38, var40, var44, var30, var34);
        let l = self.light_color(x, y + 1, z);
        self.tess.brightness(l);
        self.tess.color_f3(var13, var14, var15);
        var27 = self.sprite_world(id, x, y, z, 1);
        var28 = var27.u_min() as f64;
        var30 = var27.u_max() as f64;
        var32 = var27.v_min() as f64;
        var34 = var27.v_max() as f64;
        let mut var69 = var28;
        let mut var70 = var30;
        let mut var71 = var32;
        let mut var72 = var32;
        let mut var73 = var28;
        let mut var46 = var30;
        let mut var48 = var34;
        let mut var50 = var34;
        if var7 == 0 {
            var70 = var28;
            var71 = var34;
            var73 = var30;
            var50 = var32;
        } else if var7 == 2 {
            var69 = var30;
            var72 = var34;
            var46 = var28;
            var48 = var32;
        } else if var7 == 3 {
            var69 = var30;
            var72 = var34;
            var46 = var28;
            var48 = var32;
            var70 = var28;
            var71 = var34;
            var73 = var30;
            var50 = var32;
        }
        let var52 = xd + self.min_x;
        let var54 = xd + self.max_x;
        let var56 = yd + self.max_y;
        let var58 = zd + self.min_z;
        let var60 = zd + self.max_z;
        self.tess.vertex_uv(var54, var56, var60, var73, var48);
        self.tess.vertex_uv(var54, var56, var58, var69, var71);
        self.tess.vertex_uv(var52, var56, var58, var70, var72);
        self.tess.vertex_uv(var52, var56, var60, var46, var50);
        const TO_DIR: [i32; 4] = [3, 4, 2, 5];
        const OPPOSITE: [usize; 4] = [2, 3, 0, 1];
        let mut var62 = TO_DIR[var7 as usize];
        if var8 {
            var62 = TO_DIR[OPPOSITE[var7 as usize]];
        }
        let mut var63 = 4;
        match var7 {
            0 => var63 = 5,
            1 => var63 = 3,
            3 => var63 = 2,
            _ => {}
        }
        if var62 != 2 && (self.render_face_always || self.bed_should_render(id, x, y, z - 1, 2)) {
            let l = if self.min_z > 0.0 { var25 } else { self.light_color(x, y, z - 1) };
            self.tess.brightness(l);
            self.tess.color_f3(var17, var20, var23);
            self.render_flipped = var63 == 2;
            let s = self.sprite_world(id, x, y, z, 2);
            self.tesselate_north_face(xd, yd, zd, s);
        }
        if var62 != 3 && (self.render_face_always || self.bed_should_render(id, x, y, z + 1, 3)) {
            let l = if self.max_z < 1.0 { var25 } else { self.light_color(x, y, z + 1) };
            self.tess.brightness(l);
            self.tess.color_f3(var17, var20, var23);
            self.render_flipped = var63 == 3;
            let s = self.sprite_world(id, x, y, z, 3);
            self.tesselate_south_face(xd, yd, zd, s);
        }
        if var62 != 4 && (self.render_face_always || self.bed_should_render(id, x - 1, y, z, 4)) {
            let l = if self.min_z > 0.0 { var25 } else { self.light_color(x - 1, y, z) };
            self.tess.brightness(l);
            self.tess.color_f3(var18, var21, var24);
            self.render_flipped = var63 == 4;
            let s = self.sprite_world(id, x, y, z, 4);
            self.tesselate_west_face(xd, yd, zd, s);
        }
        if var62 != 5 && (self.render_face_always || self.bed_should_render(id, x + 1, y, z, 5)) {
            let l = if self.max_z < 1.0 { var25 } else { self.light_color(x + 1, y, z) };
            self.tess.brightness(l);
            self.tess.color_f3(var18, var21, var24);
            self.render_flipped = var63 == 5;
            let s = self.sprite_world(id, x, y, z, 5);
            self.tesselate_east_face(xd, yd, zd, s);
        }
        self.render_flipped = false;
        true
    }

    /// `block.shouldRenderFace(world, x, y, z, face)` of the block `id` for the cell (x, y, z).
    fn bed_should_render(&self, id: i32, x: i32, y: i32, z: i32, face: i32) -> bool {
        self.should_render_face(id, x, y, z, face)
    }

    // ---- brewing stand, cauldron, flower pot, anvil

    pub(super) fn tesselate_brewing_stand(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        self.prepare(0.4375, 0.0, 0.4375, 0.5625, 0.875, 0.5625);
        self.tesselate_block(id, x, y, z);
        self.forced_sprite = Some(self.atlas.sprite("brewing_stand_base"));
        self.render_face_always = true;
        self.prepare(0.5625, 0.0, 0.3125, 0.9375, 0.125, 0.6875);
        self.tesselate_block(id, x, y, z);
        self.prepare(0.125, 0.0, 0.0625, 0.5, 0.125, 0.4375);
        self.tesselate_block(id, x, y, z);
        self.prepare(0.125, 0.0, 0.5625, 0.5, 0.125, 0.9375);
        self.tesselate_block(id, x, y, z);
        self.render_face_always = false;
        self.forced_sprite = None;
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        let var6 = 1.0f32;
        let (var8, var9, var10) = self.tint_rgb(id, x, y, z);
        self.tess.color_f3(var6 * var8, var6 * var9, var6 * var10);
        let var32 = self.sprite(id, 0, 0);
        let var32 = self.forced_or(var32);
        let var33 = var32.v_min() as f64;
        let var14 = var32.v_max() as f64;
        let var16 = self.world.get_metadata(x, y, z);
        let (xd, yd, zd) = (x as f64, y as f64, z as f64);
        for var17 in 0..3 {
            let var18 = var17 as f64 * std::f64::consts::PI * 2.0 / 3.0 + (std::f64::consts::PI / 2.0);
            let var20 = var32.get_u(8.0) as f64;
            let mut var22 = var32.u_max() as f64;
            if (var16 & 1 << var17) != 0 {
                var22 = var32.u_min() as f64;
            }
            let var24 = xd + 0.5;
            let var26 = xd + 0.5 + mc_jvm::strict_trig::sin(var18) * 8.0 / 16.0;
            let var28 = zd + 0.5;
            let var30 = zd + 0.5 + mc_jvm::strict_trig::cos(var18) * 8.0 / 16.0;
            let t = &mut self.tess;
            t.vertex_uv(var24, yd + 1.0, var28, var20, var33);
            t.vertex_uv(var24, yd + 0.0, var28, var20, var14);
            t.vertex_uv(var26, yd + 0.0, var30, var22, var14);
            t.vertex_uv(var26, yd + 1.0, var30, var22, var33);
            t.vertex_uv(var26, yd + 1.0, var30, var22, var33);
            t.vertex_uv(var26, yd + 0.0, var30, var22, var14);
            t.vertex_uv(var24, yd + 0.0, var28, var20, var14);
            t.vertex_uv(var24, yd + 1.0, var28, var20, var33);
        }
        // block.resetShape(): the renderer's bounds are re-read from the block by the next block
        true
    }

    pub(super) fn tesselate_cauldron(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        self.tesselate_block(id, x, y, z);
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        let var6 = 1.0f32;
        let (var8, var9, var10) = self.tint_rgb(id, x, y, z);
        self.tess.color_f3(var6 * var8, var6 * var9, var6 * var10);
        let var16 = self.sprite(id, 2, 0);
        let var17 = 0.125f32;
        let (xf, yf, zf) = (x as f32, y as f32, z as f32);
        self.tesselate_east_face((xf - 1.0 + var17) as f64, y as f64, z as f64, var16);
        self.tesselate_west_face((xf + 1.0 - var17) as f64, y as f64, z as f64, var16);
        self.tesselate_south_face(x as f64, y as f64, (zf - 1.0 + var17) as f64, var16);
        self.tesselate_north_face(x as f64, y as f64, (zf + 1.0 - var17) as f64, var16);
        let var18 = self.atlas.sprite("cauldron_inner");
        self.tesselate_top_face(x as f64, (yf - 1.0 + 0.25) as f64, z as f64, var18);
        self.tesselate_bottom_face(x as f64, (yf + 1.0 - 0.75) as f64, z as f64, var18);
        if id == mc_core::bp_ext::vox_blocks::KILN {
            // the VOX kiln (`bp_vox_blocks`): full of lava, 1/16 under the rim (a cauldron's third water level); the animated lava sprite, at the light of the block (13)
            let lava = self.atlas.sprite("lava_still");
            self.tesselate_top_face(x as f64, (yf - 1.0 + 15.0 / 16.0) as f64, z as f64, lava);
            return true;
        }
        let mut var14 = self.world.get_metadata(x, y, z);
        if var14 > 0 {
            let var15 = self.atlas.sprite("water_still");
            if var14 > 3 {
                var14 = 3;
            }
            self.tesselate_top_face(x as f64, (yf - 1.0 + (6.0 + var14 as f32 * 3.0) / 16.0) as f64, z as f64, var15);
        }
        true
    }

    /// The VOX bell: the lip and the body of `vox_blocks::BELL_PARTS`, each drawn face by face (the sprite is cropped by the part's uv bounds and the face moved by
    /// its offset, so the pixels are the modern bell's) at the light of the block's own cell, with 1.6.4's face shades (bottom 0.5, top 1, north and south 0.8,
    /// west and east 0.6); no ambient occlusion. The body's underside is hidden by the lip.
    /// Playtest 1115 V1: a hanging bell (metadata 1) is lifted 5 pixels under a 2x2 pixel hanger up to the block above; a bell on a fence (2..=5) is lifted the
    /// same, pulled 3 pixels towards its fence and hangs from an arm (two 6 pixel bars over the body) that reaches the fence's post. The arm is cut from the body's
    /// own pixels, so no new texture is needed.
    pub(super) fn tesselate_bell(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        use mc_core::bp_ext::vox_blocks as vb;
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        let meta = self.world.get_metadata(x, y, z);
        let side = vb::bell_fence_side(meta);
        let hanging = meta == vb::BELL_CEILING || side.is_some();
        let lift = if hanging { 5.0 / 16.0 } else { 0.0 };
        let (sx, sz) = side.map_or((0.0, 0.0), |(dx, dz)| (dx as f64 * 3.0 / 16.0, dz as f64 * 3.0 / 16.0));
        for (part, (uv, off)) in crate::vox_blocks::BELL_PARTS.iter().enumerate() {
            self.bell_box(id, *uv, (x as f64 + off.0 + sx, y as f64 + off.1 + lift, z as f64 + off.2 + sz), part == 0);
        }
        if meta == vb::BELL_CEILING {
            // the hanger: 2x2 pixels from the top of the body (14) to the top of the cell, over the middle
            let uv = [2.0 / 16.0, 14.0 / 16.0, 2.0 / 16.0, 4.0 / 16.0, 1.0, 4.0 / 16.0];
            self.bell_box(id, uv, (x as f64 + 5.0 / 16.0, y as f64, z as f64 + 5.0 / 16.0), false);
        } else if let Some((dx, dz)) = side {
            // the arm: along the way to the fence from the middle of the body (pixel 8 + 3 = 11 across the cell, or 5 away from it) to the fence's post
            for lo in if dx + dz > 0 { [10.0, 16.0] } else { [0.0, -6.0] } {
                let along = lo / 16.0 - 1.0 / 16.0;
                let (uv, pos) = if dx != 0 {
                    ([1.0 / 16.0, 14.0 / 16.0, 2.0 / 16.0, 7.0 / 16.0, 1.0, 4.0 / 16.0], (x as f64 + along, y as f64, z as f64 + 5.0 / 16.0))
                } else {
                    ([2.0 / 16.0, 14.0 / 16.0, 1.0 / 16.0, 4.0 / 16.0, 1.0, 7.0 / 16.0], (x as f64 + 5.0 / 16.0, y as f64, z as f64 + along))
                };
                self.bell_box(id, uv, pos, false);
            }
        }
        true
    }

    /// One box of the bell: the six faces (the bottom only when asked) with the shades of the bell, cropped by `uv` and drawn at `at`.
    fn bell_box(&mut self, id: i32, uv: [f64; 6], at: (f64, f64, f64), bottom: bool) {
        self.prepare(uv[0], uv[1], uv[2], uv[3], uv[4], uv[5]);
        let (px, py, pz) = at;
        let shade = |s: &mut Self, v: f32| s.tess.color_f3(v, v, v);
        if bottom {
            shade(self, 0.5);
            let sp = self.sprite(id, 0, 0);
            self.tesselate_bottom_face(px, py, pz, sp);
        }
        shade(self, 1.0);
        let sp = self.sprite(id, 1, 0);
        self.tesselate_top_face(px, py, pz, sp);
        let side = self.sprite(id, 2, 0);
        shade(self, 0.8);
        self.tesselate_north_face(px, py, pz, side);
        self.tesselate_south_face(px, py, pz, side);
        shade(self, 0.6);
        self.tesselate_west_face(px, py, pz, side);
        self.tesselate_east_face(px, py, pz, side);
    }

    pub(super) fn tesselate_flower_pot(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        self.tesselate_block(id, x, y, z);
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        let var6 = 1.0f32;
        let var7 = self.color_tint(id, x, y, z);
        let var8 = self.sprite(id, 0, 0);
        let mut var9 = (var7 >> 16 & 0xFF) as f32 / 255.0;
        let mut var10 = (var7 >> 8 & 0xFF) as f32 / 255.0;
        let mut var11 = (var7 & 0xFF) as f32 / 255.0;
        self.tess.color_f3(var6 * var9, var6 * var10, var6 * var11);
        let var23 = 0.1865f32;
        let (xf, yf, zf) = (x as f32, y as f32, z as f32);
        self.tesselate_east_face((xf - 0.5 + var23) as f64, y as f64, z as f64, var8);
        self.tesselate_west_face((xf + 0.5 - var23) as f64, y as f64, z as f64, var8);
        self.tesselate_south_face(x as f64, y as f64, (zf - 0.5 + var23) as f64, var8);
        self.tesselate_north_face(x as f64, y as f64, (zf + 0.5 - var23) as f64, var8);
        let dirt_top = self.sprite(3, 1, 0);
        self.tesselate_top_face(x as f64, (yf - 0.5 + var23 + 0.1875) as f64, z as f64, dirt_top);
        let var24 = self.world.get_metadata(x, y, z);
        if var24 != 0 {
            let var25 = 0.0f32;
            let var15 = 4.0f32;
            let var16 = 0.0f32;
            let mut var17: Option<i32> = None;
            match var24 {
                1 => var17 = Some(38),
                2 => var17 = Some(37),
                7 => var17 = Some(40),
                8 => var17 = Some(39),
                // a wither rose in the pot (`bp_wither_rose`); with the switch off, metadata 12 is an empty pot as in 1.6.4
                12 if mc_core::bp_ext::render::is(mc_backports::Feature::WitherRose) => var17 = Some(204),
                _ => {}
            }
            self.tess.add_offset(var25 / 16.0, var15 / 16.0, var16 / 16.0);
            if let Some(plant) = var17 {
                self.tesselate_in_world(plant, x, y, z);
            } else if var24 == 9 {
                self.render_face_always = true;
                let var18 = 0.125f32;
                let (a, b) = ((0.5f32 - var18) as f64, (0.5f32 + var18) as f64);
                self.prepare(a, 0.0, a, b, 0.25, b);
                self.tesselate_block(81, x, y, z);
                self.prepare(a, 0.25, a, b, 0.5, b);
                self.tesselate_block(81, x, y, z);
                self.prepare(a, 0.5, a, b, 0.75, b);
                self.tesselate_block(81, x, y, z);
                self.render_face_always = false;
                self.prepare(0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
            } else if var24 == 3 {
                self.tesselate_cross(6, 0, x as f64, y as f64, z as f64, 0.75);
            } else if var24 == 5 {
                self.tesselate_cross(6, 2, x as f64, y as f64, z as f64, 0.75);
            } else if var24 == 4 {
                self.tesselate_cross(6, 1, x as f64, y as f64, z as f64, 0.75);
            } else if var24 == 6 {
                self.tesselate_cross(6, 3, x as f64, y as f64, z as f64, 0.75);
            } else if var24 == 11 {
                let var7 = self.color_tint(31, x, y, z);
                var9 = (var7 >> 16 & 0xFF) as f32 / 255.0;
                var10 = (var7 >> 8 & 0xFF) as f32 / 255.0;
                var11 = (var7 & 0xFF) as f32 / 255.0;
                self.tess.color_f3(var6 * var9, var6 * var10, var6 * var11);
                self.tesselate_cross(31, 2, x as f64, y as f64, z as f64, 0.75);
            } else if var24 == 10 {
                self.tesselate_cross(32, 2, x as f64, y as f64, z as f64, 0.75);
            }
            self.tess.add_offset(-var25 / 16.0, -var15 / 16.0, -var16 / 16.0);
        }
        true
    }

    pub(super) fn tesselate_anvil(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let metadata = self.world.get_metadata(x, y, z);
        self.tesselate_anvil_meta(id, x, y, z, metadata)
    }

    /// `tesselateAnvil(block, x, y, z, metadata)` (a falling anvil gives its own metadata).
    pub(super) fn tesselate_anvil_meta(&mut self, id: i32, x: i32, y: i32, z: i32, metadata: i32) -> bool {
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        let var7 = 1.0f32;
        let (var9, var10, var11) = self.tint_rgb(id, x, y, z);
        self.tess.color_f3(var7 * var9, var7 * var10, var7 * var11);
        let var7 = metadata & 3;
        let mut var8 = false;
        let mut var9 = 0.0f32;
        match var7 {
            0 => {
                self.west_face_rotation = 2;
                self.east_face_rotation = 1;
                self.top_face_rotation = 3;
                self.bottom_face_rotation = 3;
            }
            1 => {
                self.north_face_rotation = 1;
                self.south_face_rotation = 2;
                self.top_face_rotation = 2;
                self.bottom_face_rotation = 1;
                var8 = true;
            }
            2 => {
                self.west_face_rotation = 1;
                self.east_face_rotation = 2;
            }
            3 => {
                self.north_face_rotation = 2;
                self.south_face_rotation = 1;
                self.top_face_rotation = 1;
                self.bottom_face_rotation = 2;
                var8 = true;
            }
            _ => {}
        }
        var9 = self.tesselate_anvil_part(id, x, y, z, 0, var9, 0.75, 0.25, 0.75, var8);
        var9 = self.tesselate_anvil_part(id, x, y, z, 1, var9, 0.5, 0.0625, 0.625, var8);
        var9 = self.tesselate_anvil_part(id, x, y, z, 2, var9, 0.25, 0.3125, 0.5, var8);
        let _ = self.tesselate_anvil_part(id, x, y, z, 3, var9, 0.625, 0.375, 1.0, var8);
        self.prepare(0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
        self.north_face_rotation = 0;
        self.south_face_rotation = 0;
        self.west_face_rotation = 0;
        self.east_face_rotation = 0;
        self.top_face_rotation = 0;
        self.bottom_face_rotation = 0;
        true
    }

    fn tesselate_anvil_part(&mut self, id: i32, x: i32, y: i32, z: i32, part: i32, height: f32, mut size_x: f32, size_y: f32, mut size_z: f32, rotated: bool) -> f32 {
        if rotated {
            std::mem::swap(&mut size_x, &mut size_z);
        }
        size_x /= 2.0;
        size_z /= 2.0;
        self.anvil_part = part;
        self.prepare((0.5f32 - size_x) as f64, height as f64, (0.5f32 - size_z) as f64, (0.5f32 + size_x) as f64, (height + size_y) as f64, (0.5f32 + size_z) as f64);
        self.tesselate_block(id, x, y, z);
        height + size_y
    }

    // ---- door

    pub(super) fn tesselate_door(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var6 = self.world.get_metadata(x, y, z);
        if (var6 & 8) != 0 {
            if self.world.get_block(x, y - 1, z) != id {
                return false;
            }
        } else if self.world.get_block(x, y + 1, z) != id {
            return false;
        }
        let var8 = 0.5f32;
        let var9 = 1.0f32;
        let var10 = 0.8f32;
        let var11 = 0.6f32;
        let var12 = self.light_color(x, y, z);
        let (xd, yd, zd) = (x as f64, y as f64, z as f64);
        let l = if self.min_y > 0.0 { var12 } else { self.light_color(x, y - 1, z) };
        self.tess.brightness(l);
        self.tess.color_f3(var8, var8, var8);
        let s = self.door_sprite(id, x, y, z, 0);
        self.tesselate_bottom_face(xd, yd, zd, &s);
        let l = if self.max_y < 1.0 { var12 } else { self.light_color(x, y + 1, z) };
        self.tess.brightness(l);
        self.tess.color_f3(var9, var9, var9);
        let s = self.door_sprite(id, x, y, z, 1);
        self.tesselate_top_face(xd, yd, zd, &s);
        let l = if self.min_z > 0.0 { var12 } else { self.light_color(x, y, z - 1) };
        self.tess.brightness(l);
        self.tess.color_f3(var10, var10, var10);
        let s = self.door_sprite(id, x, y, z, 2);
        self.tesselate_north_face(xd, yd, zd, &s);
        self.render_flipped = false;
        let l = if self.max_z < 1.0 { var12 } else { self.light_color(x, y, z + 1) };
        self.tess.brightness(l);
        self.tess.color_f3(var10, var10, var10);
        let s = self.door_sprite(id, x, y, z, 3);
        self.tesselate_south_face(xd, yd, zd, &s);
        self.render_flipped = false;
        let l = if self.min_x > 0.0 { var12 } else { self.light_color(x - 1, y, z) };
        self.tess.brightness(l);
        self.tess.color_f3(var11, var11, var11);
        let s = self.door_sprite(id, x, y, z, 4);
        self.tesselate_west_face(xd, yd, zd, &s);
        self.render_flipped = false;
        let l = if self.max_x < 1.0 { var12 } else { self.light_color(x + 1, y, z) };
        self.tess.brightness(l);
        self.tess.color_f3(var11, var11, var11);
        let s = self.door_sprite(id, x, y, z, 5);
        self.tesselate_east_face(xd, yd, zd, &s);
        self.render_flipped = false;
        true
    }

    /// `world.isAir(x, y, z)`: `Block.BY_ID[getBlock(x, y, z)] == null`.
    pub(super) fn is_air_at(&self, x: i32, y: i32, z: i32) -> bool {
        block::by_id(self.world.get_block(x, y, z)).is_none()
    }

    // ---- panes (glass panes, iron bars)

    pub(super) fn tesselate_pane(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var5 = 256; // world.getHeight()
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        let var7 = 1.0f32;
        let (var9, var10, var11) = self.tint_rgb(id, x, y, z);
        self.tess.color_f3(var7 * var9, var7 * var10, var7 * var11);
        let (var64, var65): (&Sprite, &Sprite) = match self.forced_sprite {
            Some(f) => (f, f),
            None => {
                let var66 = self.world.get_metadata(x, y, z);
                (
                    self.sprite(id, 0, var66),
                    self.atlas.sprite(match id {
                        101 => "iron_bars",
                        202 => crate::backport_blocks::pane_top_sprite(var66),
                        _ => "glass_pane_top",
                    }),
                )
            }
        };
        let var24 = var65.get_u(7.0) as f64;
        let var26 = var65.get_u(9.0) as f64;
        let var28 = var65.v_min() as f64;
        let var30 = var65.get_v(8.0) as f64;
        let var32 = var65.v_max() as f64;
        let (xd, yd, zd) = (x as f64, y as f64, z as f64);
        let var34 = xd;
        let var36 = xd + 0.5;
        let var38 = xd + 1.0;
        let var40 = zd;
        let var42 = zd + 0.5;
        let var44 = zd + 1.0;
        let var46 = xd + 0.5 - 0.0625;
        let var48 = xd + 0.5 + 0.0625;
        let var50 = zd + 0.5 - 0.0625;
        let var52 = zd + 0.5 + 0.0625;
        let var54 = self.pane_connects_to(id, self.world.get_block(x, y, z - 1));
        let var55 = self.pane_connects_to(id, self.world.get_block(x, y, z + 1));
        let var56 = self.pane_connects_to(id, self.world.get_block(x - 1, y, z));
        let var57 = self.pane_connects_to(id, self.world.get_block(x + 1, y, z));
        let var58 = self.should_render_face(id, x, y + 1, z, 1);
        let var59 = self.should_render_face(id, x, y - 1, z, 0);
        // The wall quads' texture coordinates `(u at the left, at the middle, at the right, v at the top, at the bottom)` of the tile the quad
        // is drawn with: the pane texture, or (EXT-CTM, `connected_textures=glass+panes`) the tile whose border is dropped where the
        // neighbouring pane in the quad's plane is the same block. `a`: the tile for a quad whose left edge is on the west (x plane) or north
        // (z plane) side, `b`: on the east or south side; vanilla draws each plane's two quads mirrored, and the groups below pick the one whose
        // left edge is where the quad's u_min is.
        let uv = |s: &Sprite| (s.u_min() as f64, s.get_u(8.0) as f64, s.u_max() as f64, s.v_min() as f64, s.v_max() as f64);
        let (sxa, sxb, sza, szb): (&Sprite, &Sprite, &Sprite, &Sprite) = if self.forced_sprite.is_none() && (self.ctm >= crate::ctm::CtmLevel::GlassPanes || self.atlas.pack_ctm.is_some()) {
            let up = (0, 1, 0);
            let (w, e, n, so) = ((-1, 0, 0), (1, 0, 0), (0, 0, -1), (0, 0, 1));
            // (EXT-CTM: a resource pack's rule for the quad's face first - the quad with its left edge on the west faces south, on the east north,
            // on the north west and on the south east - then the built-in tiles)
            let tile = |face: i32, left: (i32, i32, i32)| -> &Sprite {
                if let Some(s) = self.pack_tile(var64, id, x, y, z, face) {
                    return s;
                }
                if self.ctm >= crate::ctm::CtmLevel::GlassPanes {
                    self.ctm_tile(var64, id, x, y, z, left, up)
                } else {
                    var64
                }
            };
            (tile(3, w), tile(2, e), tile(4, n), tile(5, so))
        } else {
            (var64, var64, var64, var64)
        };
        let (xa, xb, za, zb) = (uv(sxa), uv(sxb), uv(sza), uv(szb));
        // `bp_pane_post`: a pane or bar with nothing beside it is a post (7/16 .. 9/16), its sides full height; the top and bottom from the pane's top strip
        if id != 202 && !var54 && !var55 && !var56 && !var57 && mc_core::bp_ext::render::is(mc_backports::Feature::PanePost) {
            // (EXT-CTM: each side takes the tile of its own face, so a column of posts is joined where the block above / below is the same pane or bar;
            // the sides are alone in their plane, so the tile has only its up / down sides joined)
            let side = |t: &Sprite| (t.get_u(7.0) as f64, t.get_u(9.0) as f64, t.v_min() as f64, t.v_max() as f64);
            let ((a0, a1, av0, av1), (b0, b1, bv0, bv1), (c0, c1, cv0, cv1), (d0, d1, dv0, dv1)) = (side(sxa), side(sxb), side(szb), side(sza));
            let (tv0, tv1) = (var65.get_v(7.0) as f64, var65.get_v(9.0) as f64);
            let (x0, x1, z0, z1) = (var46, var48, var50, var52);
            // The top and bottom strips sit 0.005 beyond the block (the block above or below may be a pane with a strip there). The sides run up to
            // them, so the strip's edges are the sides' edges (shared vertices, no seam; the sides' texture is not stretched by it).
            let (top, bottom) = (yd + 1.0 + if var58 { POST_STRIP_LIFT } else { 0.0 }, yd - if var59 { POST_STRIP_LIFT } else { 0.0 });
            // south (+z), north (-z), east (+x), west (-x); each quad faces out
            self.tess.vertex_uv(x0, top, z1, a0, av0);
            self.tess.vertex_uv(x0, bottom, z1, a0, av1);
            self.tess.vertex_uv(x1, bottom, z1, a1, av1);
            self.tess.vertex_uv(x1, top, z1, a1, av0);
            self.tess.vertex_uv(x1, top, z0, b0, bv0);
            self.tess.vertex_uv(x1, bottom, z0, b0, bv1);
            self.tess.vertex_uv(x0, bottom, z0, b1, bv1);
            self.tess.vertex_uv(x0, top, z0, b1, bv0);
            self.tess.vertex_uv(x1, top, z1, c0, cv0);
            self.tess.vertex_uv(x1, bottom, z1, c0, cv1);
            self.tess.vertex_uv(x1, bottom, z0, c1, cv1);
            self.tess.vertex_uv(x1, top, z0, c1, cv0);
            self.tess.vertex_uv(x0, top, z0, d0, dv0);
            self.tess.vertex_uv(x0, bottom, z0, d0, dv1);
            self.tess.vertex_uv(x0, bottom, z1, d1, dv1);
            self.tess.vertex_uv(x0, top, z1, d1, dv0);
            if var58 {
                self.tess.vertex_uv(x1, top, z1, var26, tv1);
                self.tess.vertex_uv(x1, top, z0, var26, tv0);
                self.tess.vertex_uv(x0, top, z0, var24, tv0);
                self.tess.vertex_uv(x0, top, z1, var24, tv1);
            }
            if var59 {
                self.tess.vertex_uv(x0, bottom, z1, var24, tv1);
                self.tess.vertex_uv(x0, bottom, z0, var24, tv0);
                self.tess.vertex_uv(x1, bottom, z0, var26, tv0);
                self.tess.vertex_uv(x1, bottom, z1, var26, tv1);
            }
            return true;
        }
        if id == 202 {
            // BP-11: the stained pane is two pixels thick, with no two quads in one plane (`stained_pane.rs`); a pane with nothing beside it is the post
            // (`bp_pane_post`) or, with the switch off, the cross of 1.6.4
            let alone = !var54 && !var55 && !var56 && !var57;
            let cross = alone && !mc_core::bp_ext::render::is(mc_backports::Feature::PanePost);
            let arms = if cross { [true; 4] } else { [var54, var55, var56, var57] };
            self.tesselate_stained_pane(x, y, z, arms, var58, var59, [xa, xb, za, zb], var65);
            return true;
        }
        if (!var56 || !var57) && (var56 || var57 || var54 || var55) {
            if var56 && !var57 {
                self.tess.vertex_uv(var34, yd + 1.0, var42, xa.0, xa.3);
                self.tess.vertex_uv(var34, yd + 0.0, var42, xa.0, xa.4);
                self.tess.vertex_uv(var36, yd + 0.0, var42, xa.1, xa.4);
                self.tess.vertex_uv(var36, yd + 1.0, var42, xa.1, xa.3);
                self.tess.vertex_uv(var36, yd + 1.0, var42, xb.0, xb.3);
                self.tess.vertex_uv(var36, yd + 0.0, var42, xb.0, xb.4);
                self.tess.vertex_uv(var34, yd + 0.0, var42, xb.1, xb.4);
                self.tess.vertex_uv(var34, yd + 1.0, var42, xb.1, xb.3);
                if !var55 && !var54 {
                    self.tess.vertex_uv(var36, yd + 1.0, var52, var24, var28);
                    self.tess.vertex_uv(var36, yd + 0.0, var52, var24, var32);
                    self.tess.vertex_uv(var36, yd + 0.0, var50, var26, var32);
                    self.tess.vertex_uv(var36, yd + 1.0, var50, var26, var28);
                    self.tess.vertex_uv(var36, yd + 1.0, var50, var24, var28);
                    self.tess.vertex_uv(var36, yd + 0.0, var50, var24, var32);
                    self.tess.vertex_uv(var36, yd + 0.0, var52, var26, var32);
                    self.tess.vertex_uv(var36, yd + 1.0, var52, var26, var28);
                }
                if var58 || y < var5 - 1 && self.is_air_at(x - 1, y + 1, z) {
                    self.tess.vertex_uv(var34, yd + 1.0 + 0.01, var52, var26, var30);
                    self.tess.vertex_uv(var36, yd + 1.0 + 0.01, var52, var26, var32);
                    self.tess.vertex_uv(var36, yd + 1.0 + 0.01, var50, var24, var32);
                    self.tess.vertex_uv(var34, yd + 1.0 + 0.01, var50, var24, var30);
                    self.tess.vertex_uv(var36, yd + 1.0 + 0.01, var52, var26, var30);
                    self.tess.vertex_uv(var34, yd + 1.0 + 0.01, var52, var26, var32);
                    self.tess.vertex_uv(var34, yd + 1.0 + 0.01, var50, var24, var32);
                    self.tess.vertex_uv(var36, yd + 1.0 + 0.01, var50, var24, var30);
                }
                if var59 || (y > 1 || y < 0) && self.is_air_at(x - 1, y - 1, z) {
                    self.tess.vertex_uv(var34, yd - 0.01, var52, var26, var30);
                    self.tess.vertex_uv(var36, yd - 0.01, var52, var26, var32);
                    self.tess.vertex_uv(var36, yd - 0.01, var50, var24, var32);
                    self.tess.vertex_uv(var34, yd - 0.01, var50, var24, var30);
                    self.tess.vertex_uv(var36, yd - 0.01, var52, var26, var30);
                    self.tess.vertex_uv(var34, yd - 0.01, var52, var26, var32);
                    self.tess.vertex_uv(var34, yd - 0.01, var50, var24, var32);
                    self.tess.vertex_uv(var36, yd - 0.01, var50, var24, var30);
                }
            } else if !var56 && var57 {
                self.tess.vertex_uv(var36, yd + 1.0, var42, xa.1, xa.3);
                self.tess.vertex_uv(var36, yd + 0.0, var42, xa.1, xa.4);
                self.tess.vertex_uv(var38, yd + 0.0, var42, xa.2, xa.4);
                self.tess.vertex_uv(var38, yd + 1.0, var42, xa.2, xa.3);
                self.tess.vertex_uv(var38, yd + 1.0, var42, xb.1, xb.3);
                self.tess.vertex_uv(var38, yd + 0.0, var42, xb.1, xb.4);
                self.tess.vertex_uv(var36, yd + 0.0, var42, xb.2, xb.4);
                self.tess.vertex_uv(var36, yd + 1.0, var42, xb.2, xb.3);
                if !var55 && !var54 {
                    self.tess.vertex_uv(var36, yd + 1.0, var50, var24, var28);
                    self.tess.vertex_uv(var36, yd + 0.0, var50, var24, var32);
                    self.tess.vertex_uv(var36, yd + 0.0, var52, var26, var32);
                    self.tess.vertex_uv(var36, yd + 1.0, var52, var26, var28);
                    self.tess.vertex_uv(var36, yd + 1.0, var52, var24, var28);
                    self.tess.vertex_uv(var36, yd + 0.0, var52, var24, var32);
                    self.tess.vertex_uv(var36, yd + 0.0, var50, var26, var32);
                    self.tess.vertex_uv(var36, yd + 1.0, var50, var26, var28);
                }
                if var58 || y < var5 - 1 && self.is_air_at(x + 1, y + 1, z) {
                    self.tess.vertex_uv(var36, yd + 1.0 + 0.01, var52, var26, var28);
                    self.tess.vertex_uv(var38, yd + 1.0 + 0.01, var52, var26, var30);
                    self.tess.vertex_uv(var38, yd + 1.0 + 0.01, var50, var24, var30);
                    self.tess.vertex_uv(var36, yd + 1.0 + 0.01, var50, var24, var28);
                    self.tess.vertex_uv(var38, yd + 1.0 + 0.01, var52, var26, var28);
                    self.tess.vertex_uv(var36, yd + 1.0 + 0.01, var52, var26, var30);
                    self.tess.vertex_uv(var36, yd + 1.0 + 0.01, var50, var24, var30);
                    self.tess.vertex_uv(var38, yd + 1.0 + 0.01, var50, var24, var28);
                }
                if var59 || (y > 1 || y < 0) && self.is_air_at(x + 1, y - 1, z) {
                    self.tess.vertex_uv(var36, yd - 0.01, var52, var26, var28);
                    self.tess.vertex_uv(var38, yd - 0.01, var52, var26, var30);
                    self.tess.vertex_uv(var38, yd - 0.01, var50, var24, var30);
                    self.tess.vertex_uv(var36, yd - 0.01, var50, var24, var28);
                    self.tess.vertex_uv(var38, yd - 0.01, var52, var26, var28);
                    self.tess.vertex_uv(var36, yd - 0.01, var52, var26, var30);
                    self.tess.vertex_uv(var36, yd - 0.01, var50, var24, var30);
                    self.tess.vertex_uv(var38, yd - 0.01, var50, var24, var28);
                }
            }
        } else {
            self.tess.vertex_uv(var34, yd + 1.0, var42, xa.0, xa.3);
            self.tess.vertex_uv(var34, yd + 0.0, var42, xa.0, xa.4);
            self.tess.vertex_uv(var38, yd + 0.0, var42, xa.2, xa.4);
            self.tess.vertex_uv(var38, yd + 1.0, var42, xa.2, xa.3);
            self.tess.vertex_uv(var38, yd + 1.0, var42, xb.0, xb.3);
            self.tess.vertex_uv(var38, yd + 0.0, var42, xb.0, xb.4);
            self.tess.vertex_uv(var34, yd + 0.0, var42, xb.2, xb.4);
            self.tess.vertex_uv(var34, yd + 1.0, var42, xb.2, xb.3);
            if var58 {
                self.tess.vertex_uv(var34, yd + 1.0 + 0.01, var52, var26, var32);
                self.tess.vertex_uv(var38, yd + 1.0 + 0.01, var52, var26, var28);
                self.tess.vertex_uv(var38, yd + 1.0 + 0.01, var50, var24, var28);
                self.tess.vertex_uv(var34, yd + 1.0 + 0.01, var50, var24, var32);
                self.tess.vertex_uv(var38, yd + 1.0 + 0.01, var52, var26, var32);
                self.tess.vertex_uv(var34, yd + 1.0 + 0.01, var52, var26, var28);
                self.tess.vertex_uv(var34, yd + 1.0 + 0.01, var50, var24, var28);
                self.tess.vertex_uv(var38, yd + 1.0 + 0.01, var50, var24, var32);
            } else {
                if y < var5 - 1 && self.is_air_at(x - 1, y + 1, z) {
                    self.tess.vertex_uv(var34, yd + 1.0 + 0.01, var52, var26, var30);
                    self.tess.vertex_uv(var36, yd + 1.0 + 0.01, var52, var26, var32);
                    self.tess.vertex_uv(var36, yd + 1.0 + 0.01, var50, var24, var32);
                    self.tess.vertex_uv(var34, yd + 1.0 + 0.01, var50, var24, var30);
                    self.tess.vertex_uv(var36, yd + 1.0 + 0.01, var52, var26, var30);
                    self.tess.vertex_uv(var34, yd + 1.0 + 0.01, var52, var26, var32);
                    self.tess.vertex_uv(var34, yd + 1.0 + 0.01, var50, var24, var32);
                    self.tess.vertex_uv(var36, yd + 1.0 + 0.01, var50, var24, var30);
                }
                if y < var5 - 1 && self.is_air_at(x + 1, y + 1, z) {
                    self.tess.vertex_uv(var36, yd + 1.0 + 0.01, var52, var26, var28);
                    self.tess.vertex_uv(var38, yd + 1.0 + 0.01, var52, var26, var30);
                    self.tess.vertex_uv(var38, yd + 1.0 + 0.01, var50, var24, var30);
                    self.tess.vertex_uv(var36, yd + 1.0 + 0.01, var50, var24, var28);
                    self.tess.vertex_uv(var38, yd + 1.0 + 0.01, var52, var26, var28);
                    self.tess.vertex_uv(var36, yd + 1.0 + 0.01, var52, var26, var30);
                    self.tess.vertex_uv(var36, yd + 1.0 + 0.01, var50, var24, var30);
                    self.tess.vertex_uv(var38, yd + 1.0 + 0.01, var50, var24, var28);
                }
            }
            if var59 {
                self.tess.vertex_uv(var34, yd - 0.01, var52, var26, var32);
                self.tess.vertex_uv(var38, yd - 0.01, var52, var26, var28);
                self.tess.vertex_uv(var38, yd - 0.01, var50, var24, var28);
                self.tess.vertex_uv(var34, yd - 0.01, var50, var24, var32);
                self.tess.vertex_uv(var38, yd - 0.01, var52, var26, var32);
                self.tess.vertex_uv(var34, yd - 0.01, var52, var26, var28);
                self.tess.vertex_uv(var34, yd - 0.01, var50, var24, var28);
                self.tess.vertex_uv(var38, yd - 0.01, var50, var24, var32);
            } else {
                if (y > 1 || y < 0) && self.is_air_at(x - 1, y - 1, z) {
                    self.tess.vertex_uv(var34, yd - 0.01, var52, var26, var30);
                    self.tess.vertex_uv(var36, yd - 0.01, var52, var26, var32);
                    self.tess.vertex_uv(var36, yd - 0.01, var50, var24, var32);
                    self.tess.vertex_uv(var34, yd - 0.01, var50, var24, var30);
                    self.tess.vertex_uv(var36, yd - 0.01, var52, var26, var30);
                    self.tess.vertex_uv(var34, yd - 0.01, var52, var26, var32);
                    self.tess.vertex_uv(var34, yd - 0.01, var50, var24, var32);
                    self.tess.vertex_uv(var36, yd - 0.01, var50, var24, var30);
                }
                if (y > 1 || y < 0) && self.is_air_at(x + 1, y - 1, z) {
                    self.tess.vertex_uv(var36, yd - 0.01, var52, var26, var28);
                    self.tess.vertex_uv(var38, yd - 0.01, var52, var26, var30);
                    self.tess.vertex_uv(var38, yd - 0.01, var50, var24, var30);
                    self.tess.vertex_uv(var36, yd - 0.01, var50, var24, var28);
                    self.tess.vertex_uv(var38, yd - 0.01, var52, var26, var28);
                    self.tess.vertex_uv(var36, yd - 0.01, var52, var26, var30);
                    self.tess.vertex_uv(var36, yd - 0.01, var50, var24, var30);
                    self.tess.vertex_uv(var38, yd - 0.01, var50, var24, var28);
                }
            }
        }
        if (!var54 || !var55) && (var56 || var57 || var54 || var55) {
            if var54 && !var55 {
                self.tess.vertex_uv(var36, yd + 1.0, var40, za.0, za.3);
                self.tess.vertex_uv(var36, yd + 0.0, var40, za.0, za.4);
                self.tess.vertex_uv(var36, yd + 0.0, var42, za.1, za.4);
                self.tess.vertex_uv(var36, yd + 1.0, var42, za.1, za.3);
                self.tess.vertex_uv(var36, yd + 1.0, var42, zb.0, zb.3);
                self.tess.vertex_uv(var36, yd + 0.0, var42, zb.0, zb.4);
                self.tess.vertex_uv(var36, yd + 0.0, var40, zb.1, zb.4);
                self.tess.vertex_uv(var36, yd + 1.0, var40, zb.1, zb.3);
                if !var57 && !var56 {
                    self.tess.vertex_uv(var46, yd + 1.0, var42, var24, var28);
                    self.tess.vertex_uv(var46, yd + 0.0, var42, var24, var32);
                    self.tess.vertex_uv(var48, yd + 0.0, var42, var26, var32);
                    self.tess.vertex_uv(var48, yd + 1.0, var42, var26, var28);
                    self.tess.vertex_uv(var48, yd + 1.0, var42, var24, var28);
                    self.tess.vertex_uv(var48, yd + 0.0, var42, var24, var32);
                    self.tess.vertex_uv(var46, yd + 0.0, var42, var26, var32);
                    self.tess.vertex_uv(var46, yd + 1.0, var42, var26, var28);
                }
                if var58 || y < var5 - 1 && self.is_air_at(x, y + 1, z - 1) {
                    self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var40, var26, var28);
                    self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var42, var26, var30);
                    self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var42, var24, var30);
                    self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var40, var24, var28);
                    self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var42, var26, var28);
                    self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var40, var26, var30);
                    self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var40, var24, var30);
                    self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var42, var24, var28);
                }
                if var59 || (y > 1 || y < 0) && self.is_air_at(x, y - 1, z - 1) {
                    self.tess.vertex_uv(var46, yd - 0.005, var40, var26, var28);
                    self.tess.vertex_uv(var46, yd - 0.005, var42, var26, var30);
                    self.tess.vertex_uv(var48, yd - 0.005, var42, var24, var30);
                    self.tess.vertex_uv(var48, yd - 0.005, var40, var24, var28);
                    self.tess.vertex_uv(var46, yd - 0.005, var42, var26, var28);
                    self.tess.vertex_uv(var46, yd - 0.005, var40, var26, var30);
                    self.tess.vertex_uv(var48, yd - 0.005, var40, var24, var30);
                    self.tess.vertex_uv(var48, yd - 0.005, var42, var24, var28);
                }
            } else if !var54 && var55 {
                self.tess.vertex_uv(var36, yd + 1.0, var42, za.1, za.3);
                self.tess.vertex_uv(var36, yd + 0.0, var42, za.1, za.4);
                self.tess.vertex_uv(var36, yd + 0.0, var44, za.2, za.4);
                self.tess.vertex_uv(var36, yd + 1.0, var44, za.2, za.3);
                self.tess.vertex_uv(var36, yd + 1.0, var44, zb.1, zb.3);
                self.tess.vertex_uv(var36, yd + 0.0, var44, zb.1, zb.4);
                self.tess.vertex_uv(var36, yd + 0.0, var42, zb.2, zb.4);
                self.tess.vertex_uv(var36, yd + 1.0, var42, zb.2, zb.3);
                if !var57 && !var56 {
                    self.tess.vertex_uv(var48, yd + 1.0, var42, var24, var28);
                    self.tess.vertex_uv(var48, yd + 0.0, var42, var24, var32);
                    self.tess.vertex_uv(var46, yd + 0.0, var42, var26, var32);
                    self.tess.vertex_uv(var46, yd + 1.0, var42, var26, var28);
                    self.tess.vertex_uv(var46, yd + 1.0, var42, var24, var28);
                    self.tess.vertex_uv(var46, yd + 0.0, var42, var24, var32);
                    self.tess.vertex_uv(var48, yd + 0.0, var42, var26, var32);
                    self.tess.vertex_uv(var48, yd + 1.0, var42, var26, var28);
                }
                if var58 || y < var5 - 1 && self.is_air_at(x, y + 1, z + 1) {
                    self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var42, var24, var30);
                    self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var44, var24, var32);
                    self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var44, var26, var32);
                    self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var42, var26, var30);
                    self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var44, var24, var30);
                    self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var42, var24, var32);
                    self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var42, var26, var32);
                    self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var44, var26, var30);
                }
                if var59 || (y > 1 || y < 0) && self.is_air_at(x, y - 1, z + 1) {
                    self.tess.vertex_uv(var46, yd - 0.005, var42, var24, var30);
                    self.tess.vertex_uv(var46, yd - 0.005, var44, var24, var32);
                    self.tess.vertex_uv(var48, yd - 0.005, var44, var26, var32);
                    self.tess.vertex_uv(var48, yd - 0.005, var42, var26, var30);
                    self.tess.vertex_uv(var46, yd - 0.005, var44, var24, var30);
                    self.tess.vertex_uv(var46, yd - 0.005, var42, var24, var32);
                    self.tess.vertex_uv(var48, yd - 0.005, var42, var26, var32);
                    self.tess.vertex_uv(var48, yd - 0.005, var44, var26, var30);
                }
            }
        } else {
            self.tess.vertex_uv(var36, yd + 1.0, var44, zb.0, zb.3);
            self.tess.vertex_uv(var36, yd + 0.0, var44, zb.0, zb.4);
            self.tess.vertex_uv(var36, yd + 0.0, var40, zb.2, zb.4);
            self.tess.vertex_uv(var36, yd + 1.0, var40, zb.2, zb.3);
            self.tess.vertex_uv(var36, yd + 1.0, var40, za.0, za.3);
            self.tess.vertex_uv(var36, yd + 0.0, var40, za.0, za.4);
            self.tess.vertex_uv(var36, yd + 0.0, var44, za.2, za.4);
            self.tess.vertex_uv(var36, yd + 1.0, var44, za.2, za.3);
            if var58 {
                self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var44, var26, var32);
                self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var40, var26, var28);
                self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var40, var24, var28);
                self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var44, var24, var32);
                self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var40, var26, var32);
                self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var44, var26, var28);
                self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var44, var24, var28);
                self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var40, var24, var32);
            } else {
                if y < var5 - 1 && self.is_air_at(x, y + 1, z - 1) {
                    self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var40, var26, var28);
                    self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var42, var26, var30);
                    self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var42, var24, var30);
                    self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var40, var24, var28);
                    self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var42, var26, var28);
                    self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var40, var26, var30);
                    self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var40, var24, var30);
                    self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var42, var24, var28);
                }
                if y < var5 - 1 && self.is_air_at(x, y + 1, z + 1) {
                    self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var42, var24, var30);
                    self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var44, var24, var32);
                    self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var44, var26, var32);
                    self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var42, var26, var30);
                    self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var44, var24, var30);
                    self.tess.vertex_uv(var46, yd + 1.0 + 0.005, var42, var24, var32);
                    self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var42, var26, var32);
                    self.tess.vertex_uv(var48, yd + 1.0 + 0.005, var44, var26, var30);
                }
            }
            if var59 {
                self.tess.vertex_uv(var48, yd - 0.005, var44, var26, var32);
                self.tess.vertex_uv(var48, yd - 0.005, var40, var26, var28);
                self.tess.vertex_uv(var46, yd - 0.005, var40, var24, var28);
                self.tess.vertex_uv(var46, yd - 0.005, var44, var24, var32);
                self.tess.vertex_uv(var48, yd - 0.005, var40, var26, var32);
                self.tess.vertex_uv(var48, yd - 0.005, var44, var26, var28);
                self.tess.vertex_uv(var46, yd - 0.005, var44, var24, var28);
                self.tess.vertex_uv(var46, yd - 0.005, var40, var24, var32);
            } else {
                if (y > 1 || y < 0) && self.is_air_at(x, y - 1, z - 1) {
                    self.tess.vertex_uv(var46, yd - 0.005, var40, var26, var28);
                    self.tess.vertex_uv(var46, yd - 0.005, var42, var26, var30);
                    self.tess.vertex_uv(var48, yd - 0.005, var42, var24, var30);
                    self.tess.vertex_uv(var48, yd - 0.005, var40, var24, var28);
                    self.tess.vertex_uv(var46, yd - 0.005, var42, var26, var28);
                    self.tess.vertex_uv(var46, yd - 0.005, var40, var26, var30);
                    self.tess.vertex_uv(var48, yd - 0.005, var40, var24, var30);
                    self.tess.vertex_uv(var48, yd - 0.005, var42, var24, var28);
                }
                if (y > 1 || y < 0) && self.is_air_at(x, y - 1, z + 1) {
                    self.tess.vertex_uv(var46, yd - 0.005, var42, var24, var30);
                    self.tess.vertex_uv(var46, yd - 0.005, var44, var24, var32);
                    self.tess.vertex_uv(var48, yd - 0.005, var44, var26, var32);
                    self.tess.vertex_uv(var48, yd - 0.005, var42, var26, var30);
                    self.tess.vertex_uv(var46, yd - 0.005, var44, var24, var30);
                    self.tess.vertex_uv(var46, yd - 0.005, var42, var24, var32);
                    self.tess.vertex_uv(var48, yd - 0.005, var42, var26, var32);
                    self.tess.vertex_uv(var48, yd - 0.005, var44, var26, var30);
                }
            }
        }
        true
    }
}
