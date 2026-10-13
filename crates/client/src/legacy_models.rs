#![allow(dead_code, clippy::all)] // D155 step 4: transcribed from vanilla, not wired in yet (WIP)
//! Box approximations for the block render types `block_renderer` has not ported yet (pistons, panes, beds,
//! diodes, walls, hoppers, ...): each box is drawn with the block's own sprites. Not vanilla geometry; the renderer
//! reports the types it draws this way once.

/// The boxes (min x, y, z, max x, y, z) of a block of an unported render type; empty for crosses and nothing.
pub fn boxes(id: i32, meta: i32) -> Vec<[f32; 6]> {
    let thin = |h: f32| vec![[0.0, 0.0, 0.0, 1.0, h, 1.0]];
    match id {
        // redstone wire, repeaters, comparators, pressure plates: flat
        55 => thin(0.0625 / 4.0),
        93 | 94 | 149 | 150 => thin(0.125),
        // beds
        26 => thin(0.5625),
        // pistons (base and head)
        29 | 33 => {
            let f = (meta & 7) as usize;
            let mut shape = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
            if meta & 8 != 0 {
                match f {
                    0 => shape[1] = 0.25,
                    1 => shape[4] = 0.75,
                    2 => shape[2] = 0.25,
                    3 => shape[5] = 0.75,
                    4 => shape[0] = 0.25,
                    _ => shape[3] = 0.75,
                }
            }
            vec![shape]
        }
        34 => {
            let (plate, rod): ([f32; 6], [f32; 6]) = match (meta & 7) as usize {
                0 => ([0.0, 0.0, 0.0, 1.0, 0.25, 1.0], [0.375, 0.25, 0.375, 0.625, 1.0, 0.625]),
                1 => ([0.0, 0.75, 0.0, 1.0, 1.0, 1.0], [0.375, 0.0, 0.375, 0.625, 0.75, 0.625]),
                2 => ([0.0, 0.0, 0.0, 1.0, 1.0, 0.25], [0.25, 0.375, 0.25, 0.75, 0.625, 1.0]),
                3 => ([0.0, 0.0, 0.75, 1.0, 1.0, 1.0], [0.25, 0.375, 0.0, 0.75, 0.625, 0.75]),
                4 => ([0.0, 0.0, 0.0, 0.25, 1.0, 1.0], [0.375, 0.25, 0.25, 0.625, 0.75, 1.0]),
                _ => ([0.75, 0.0, 0.0, 1.0, 1.0, 1.0], [0.0, 0.375, 0.25, 0.75, 0.625, 0.75]),
            };
            vec![plate, rod]
        }
        // panes and iron bars: two crossing slabs
        101 | 102 => vec![[0.4375, 0.0, 0.0, 0.5625, 1.0, 1.0], [0.0, 0.0, 0.4375, 1.0, 1.0, 0.5625]],
        // fence gates, walls: the fence post shape
        107 => vec![[0.375, 0.0, 0.375, 0.625, 1.0, 0.625]],
        139 => vec![[0.25, 0.0, 0.25, 0.75, 1.0, 0.75]],
        // doors: a thin slab on the hinge side
        64 | 71 => vec![match meta & 3 {
            0 => [0.0, 0.0, 0.0, 0.1875, 1.0, 1.0],
            1 => [0.0, 0.0, 0.0, 1.0, 1.0, 0.1875],
            2 => [0.8125, 0.0, 0.0, 1.0, 1.0, 1.0],
            _ => [0.0, 0.0, 0.8125, 1.0, 1.0, 1.0],
        }],
        // cauldron, end portal frame, dragon egg, cocoa, flower pot, beacon, anvil, hopper, tripwire hook
        118 => vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]],
        120 => thin(0.8125),
        122 => vec![[0.0625, 0.0, 0.0625, 0.9375, 1.0, 0.9375]],
        127 => vec![[0.3125, 0.4375, 0.3125, 0.6875, 0.75, 0.6875]],
        140 => vec![[0.3125, 0.0, 0.3125, 0.6875, 0.375, 0.6875]],
        138 => vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]],
        145 => vec![[0.125, 0.0, 0.125, 0.875, 1.0, 0.875]],
        154 => vec![[0.0, 0.625, 0.0, 1.0, 1.0, 1.0], [0.25, 0.25, 0.25, 0.75, 0.625, 0.75]],
        131 => vec![[0.3125, 0.0, 0.3125, 0.6875, 0.375, 0.6875]],
        _ => Vec::new(),
    }
}
