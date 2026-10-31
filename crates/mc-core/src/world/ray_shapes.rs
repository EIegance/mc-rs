//! The bounds `Block.rayTrace` leaves on a block after its `updateShape(world, x, y, z)` (D184), for the classes whose
//! shape depends on the metadata: pistons, signs, ladders, levers, pressure plates, buttons, trap doors, stems, the end
//! portal, cocoa, tripwire hooks, skulls, daylight detectors and carpets. Every `setShape` takes floats: the sums and
//! products are `f32`, widened when stored. A block whose `updateShape` sets nothing for a metadata keeps the bounds it
//! had (`block_bounds`, else the constructor's).
//!
//! Not ported (panics): the moving piston block (its shape comes from its block entity).

use super::*;

impl World {
    /// The bounds of block `id` at the position after `Block.rayTrace`'s `updateShape`; also stored in
    /// `block_bounds`. `None` for a class this module does not know.
    pub(super) fn ray_extra_bounds(&mut self, id: i32, x: i32, y: i32, z: i32) -> Option<[f64; 6]> {
        let props = block::by_id(id)?;
        let meta = self.get_block_metadata(x, y, z);
        let kept = self.block_bounds.get(&id).unwrap_or(props.shape);
        let f = |a: f32, b: f32, c: f32, d: f32, e: f32, g: f32| [a as f64, b as f64, c as f64, d as f64, e as f64, g as f64];
        let s: [f64; 6] = match id {
            // PistonBaseBlock.updateShape: shortened by a quarter on the side of its head when extended
            29 | 33 => {
                if meta & 8 != 0 {
                    match meta & 7 {
                        0 => f(0.0, 0.25, 0.0, 1.0, 1.0, 1.0),
                        1 => f(0.0, 0.0, 0.0, 1.0, 0.75, 1.0),
                        2 => f(0.0, 0.0, 0.25, 1.0, 1.0, 1.0),
                        3 => f(0.0, 0.0, 0.0, 1.0, 1.0, 0.75),
                        4 => f(0.25, 0.0, 0.0, 1.0, 1.0, 1.0),
                        5 => f(0.0, 0.0, 0.0, 0.75, 1.0, 1.0),
                        _ => kept,
                    }
                } else {
                    f(0.0, 0.0, 0.0, 1.0, 1.0, 1.0)
                }
            }
            // PistonHeadBlock.updateShape: a quarter-thick plate on the side it faces (facing 6 and 7 keep the bounds)
            34 => match meta & 7 {
                0 => f(0.0, 0.0, 0.0, 1.0, 0.25, 1.0),
                1 => f(0.0, 0.75, 0.0, 1.0, 1.0, 1.0),
                2 => f(0.0, 0.0, 0.0, 1.0, 1.0, 0.25),
                3 => f(0.0, 0.0, 0.75, 1.0, 1.0, 1.0),
                4 => f(0.0, 0.0, 0.0, 0.25, 1.0, 1.0),
                5 => f(0.75, 0.0, 0.0, 1.0, 1.0, 1.0),
                _ => kept,
            },
            // SignBlock.updateShape: a standing sign keeps its bounds; a wall sign is a flat board on its wall
            63 => kept,
            68 => {
                let (a, b, lo, hi, t) = (0.28125f32, 0.78125f32, 0.0f32, 1.0f32, 0.125f32);
                match meta {
                    2 => f(lo, a, 1.0 - t, hi, b, 1.0),
                    3 => f(lo, a, 0.0, hi, b, t),
                    4 => f(1.0 - t, a, lo, 1.0, b, hi),
                    5 => f(0.0, a, lo, t, b, hi),
                    _ => f(0.0, 0.0, 0.0, 1.0, 1.0, 1.0),
                }
            }
            // LadderBlock.updateShape(metadata): a 1/8 slab against the wall (2: south, 3: north, 4: east, 5: west)
            65 => {
                let t = 0.125f32;
                match meta {
                    2 => f(0.0, 0.0, 1.0 - t, 1.0, 1.0, 1.0),
                    3 => f(0.0, 0.0, 0.0, 1.0, 1.0, t),
                    4 => f(1.0 - t, 0.0, 0.0, 1.0, 1.0, 1.0),
                    5 => f(0.0, 0.0, 0.0, t, 1.0, 1.0),
                    _ => kept,
                }
            }
            // LeverBlock.updateShape (metadata & 7)
            69 => {
                let w = 0.1875f32;
                let v = 0.25f32;
                match meta & 7 {
                    1 => f(0.0, 0.2, 0.5 - w, w * 2.0, 0.8, 0.5 + w),
                    2 => f(1.0 - w * 2.0, 0.2, 0.5 - w, 1.0, 0.8, 0.5 + w),
                    3 => f(0.5 - w, 0.2, 0.0, 0.5 + w, 0.8, w * 2.0),
                    4 => f(0.5 - w, 0.2, 1.0 - w * 2.0, 0.5 + w, 0.8, 1.0),
                    5 | 6 => f(0.5 - v, 0.0, 0.5 - v, 0.5 + v, 0.6, 0.5 + v),
                    _ => f(0.5 - v, 0.4, 0.5 - v, 0.5 + v, 1.0, 0.5 + v),
                }
            }
            // AbstractPressurePlateBlock.updateShape: pressed (an output signal above 0) is half as tall; a wooden or stone
            // plate outputs 15 for metadata 1, a weighted one its metadata
            70 | 72 | 147 | 148 => {
                let pressed = if id == 70 || id == 72 { meta == 1 } else { meta > 0 };
                let i = 0.0625f32;
                if pressed {
                    f(i, 0.0, i, 1.0 - i, 0.03125, 1.0 - i)
                } else {
                    f(i, 0.0, i, 1.0 - i, 0.0625, 1.0 - i)
                }
            }
            // ButtonBlock.updateShape(metadata): a flat plate on the side it is on, thinner when pressed (bit 8)
            77 | 143 => {
                let (lo, hi, w) = (0.375f32, 0.625f32, 0.1875f32);
                let t = if meta & 8 > 0 { 0.0625f32 } else { 0.125f32 };
                match meta & 7 {
                    1 => f(0.0, lo, 0.5 - w, t, hi, 0.5 + w),
                    2 => f(1.0 - t, lo, 0.5 - w, 1.0, hi, 0.5 + w),
                    3 => f(0.5 - w, lo, 0.0, 0.5 + w, hi, t),
                    4 => f(0.5 - w, lo, 1.0 - t, 0.5 + w, hi, 1.0),
                    // (`bp_floor_buttons`: flat on the floor or the ceiling)
                    _ => match self.backports.is(mc_backports::Feature::FloorButtons).then(|| crate::bp_ext::building::button_shape(meta)).flatten() {
                        Some(s) => f(s[0], s[1], s[2], s[3], s[4], s[5]),
                        None => kept,
                    },
                }
            }
            // TrapdoorBlock.updateShape(metadata): flat at the bottom or top (bit 8); open (bit 4), flat on a wall
            96 => {
                let t = 0.1875f32;
                let mut s = if meta & 8 != 0 { f(0.0, 1.0 - t, 0.0, 1.0, 1.0, 1.0) } else { f(0.0, 0.0, 0.0, 1.0, t, 1.0) };
                if meta & 4 != 0 {
                    match meta & 3 {
                        0 => s = f(0.0, 0.0, 1.0 - t, 1.0, 1.0, 1.0),
                        1 => s = f(0.0, 0.0, 0.0, 1.0, 1.0, t),
                        2 => s = f(1.0 - t, 0.0, 0.0, 1.0, 1.0, 1.0),
                        _ => s = f(0.0, 0.0, 0.0, t, 1.0, 1.0),
                    }
                }
                s
            }
            // StemBlock.updateShape: maxY = (metadata * 2 + 2) / 16.0F, a post 1/4 wide
            104 | 105 => {
                let top = (meta * 2 + 2) as f32 / 16.0f32;
                let w = 0.125f32;
                f(0.5 - w, 0.0, 0.5 - w, 0.5 + w, top, 0.5 + w)
            }
            // EndPortalBlock.updateShape: a plate 1/16 high
            119 => f(0.0, 0.0, 0.0, 1.0, 0.0625, 1.0),
            // CocoaBlock.updateShape: the pod by its age (metadata & 12) >> 2 on the side given by metadata & 3
            127 => {
                let facing = meta & 3;
                let stage = (meta & 12) >> 2;
                let a = (4 + stage * 2) as f32;
                let b = (5 + stage * 2) as f32;
                let h = a / 2.0f32;
                match facing {
                    0 => f((8.0f32 - h) / 16.0f32, (12.0f32 - b) / 16.0f32, (15.0f32 - a) / 16.0f32, (8.0f32 + h) / 16.0f32, 0.75, 0.9375),
                    1 => f(0.0625, (12.0f32 - b) / 16.0f32, (8.0f32 - h) / 16.0f32, (1.0f32 + a) / 16.0f32, 0.75, (8.0f32 + h) / 16.0f32),
                    2 => f((8.0f32 - h) / 16.0f32, (12.0f32 - b) / 16.0f32, 0.0625, (8.0f32 + h) / 16.0f32, 0.75, (1.0f32 + a) / 16.0f32),
                    _ => f((15.0f32 - a) / 16.0f32, (12.0f32 - b) / 16.0f32, (8.0f32 - h) / 16.0f32, 0.9375, 0.75, (8.0f32 + h) / 16.0f32),
                }
            }
            // TripwireHookBlock.updateShape (metadata & 3)
            131 => {
                let w = 0.1875f32;
                match meta & 3 {
                    3 => f(0.0, 0.2, 0.5 - w, w * 2.0, 0.8, 0.5 + w),
                    1 => f(1.0 - w * 2.0, 0.2, 0.5 - w, 1.0, 0.8, 0.5 + w),
                    0 => f(0.5 - w, 0.2, 0.0, 0.5 + w, 0.8, w * 2.0),
                    _ => f(0.5 - w, 0.2, 1.0 - w * 2.0, 0.5 + w, 0.8, 1.0),
                }
            }
            // SkullBlock.updateShape (metadata & 7): the floor skull by default
            144 => super::entities::skull_shape(meta & 7),
            // DaylightDetectorBlock.updateShape
            151 | 205 => f(0.0, 0.0, 0.0, 1.0, 0.375, 1.0),
            // CarpetBlock.updateShape: 1 * (1 + 0) / 16.0F high
            171 => f(0.0, 0.0, 0.0, 1.0, 1.0f32 / 16.0f32, 1.0),
            _ => return None,
        };
        self.block_bounds.insert(id, s);
        Some(s)
    }

    /// The box the client's hit chips are placed in (`ParticleManager.handleBlockMining` reads the block's bounds after
    /// `setBlockBoundsBasedOnState`): a trapdoor's state box, for `modern-trapdoors` only (a floor or ceiling trapdoor is a
    /// thin plate, not the full cube its static shape is). `None` for every other block and with the switch off, so the
    /// caller keeps the box it had.
    pub fn hit_state_bounds(&mut self, x: i32, y: i32, z: i32) -> Option<[f64; 6]> {
        let id = self.get_block(x, y, z);
        if id != 96 || !self.modern_trapdoors {
            return None;
        }
        self.ray_extra_bounds(id, x, y, z)
    }
}
