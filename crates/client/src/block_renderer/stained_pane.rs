//! BP-11: the mesh of a stained glass pane (id 202): modern geometry, two pixels thick (7/16 .. 9/16) with a face on each side of every arm, instead of
//! the plane of 1.6.4 (two quads in the same plane, one for each side, and the same again for the top and bottom strips). The pane is in the translucent
//! pass, where the two quads of a plane drew on top of each other with depths that differ in the last bits: a flickering mesh ("z-fighting") and a
//! double blend. Here no two quads share a plane and an area. The clear glass pane (102) and the iron bars keep the vanilla mesh.

use super::*;

/// The texture coordinates of the tile a wall quad is drawn with: `(u at the left, at the middle, at the right, v at the top, at the bottom)`.
pub(super) type PaneTile = (f64, f64, f64, f64, f64);

const LO: f64 = 7.0 / 16.0;
const HI: f64 = 9.0 / 16.0;
/// The columns / rows of the pane's footprint: the arm on one side, the post, the arm on the other.
const CUTS: [f64; 4] = [0.0, LO, HI, 1.0];
/// How far the top and bottom strips lie beyond the block, as in 1.6.4 (the block above or below may be a pane with a face there).
pub(super) const STRIP_LIFT: f64 = 0.01;

impl<'a, V: BlockView> BlockRenderer<'a, V> {
    /// The pane at (x, y, z) with its arms `[north, south, west, east]`. `top` / `bottom`: the strips on the pane's top and bottom are drawn.
    /// `tiles`: the tile of a wall facing south, north, west and east (the connected-texture variant, or the pane's own sprite). `strip`: the top sprite.
    /// The light and the colour are set by the caller.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tesselate_stained_pane(&mut self, x: i32, y: i32, z: i32, arms: [bool; 4], top: bool, bottom: bool, tiles: [PaneTile; 4], strip: &Sprite) {
        let [n, s, w, e] = arms;
        // (the footprint is a cross of cells: `filled[column][row]`, the corners are never there)
        let mut filled = [[false; 3]; 3];
        filled[1][1] = true;
        filled[1][0] = n;
        filled[1][2] = s;
        filled[0][1] = w;
        filled[2][1] = e;
        let (xd, yd, zd) = (x as f64, y as f64, z as f64);
        let (ytop, ybot) = (yd + 1.0, yd);
        // (the strips lie `STRIP_LIFT` beyond the block; the walls reach up to them, so a strip's edges are the walls' edges: no seam between the top and the sides)
        let (wtop, wbot) = (if top { ytop + STRIP_LIFT } else { ytop }, if bottom { ybot - STRIP_LIFT } else { ybot });
        let lerp = |t: &PaneTile, k: f64| t.0 + (t.2 - t.0) * k;
        // walls facing south (+z) at z = 9/16 and north (-z) at z = 7/16: the columns whose cell has no cell beside it in that direction, in runs
        for (face_south, tile) in [(true, &tiles[0]), (false, &tiles[1])] {
            let beside = if face_south { 2 } else { 0 };
            for (c0, c1) in runs(|i| filled[i][1] && !filled[i][beside]) {
                let (xl, xr) = (CUTS[c0], CUTS[c1 + 1]);
                let zz = zd + if face_south { HI } else { LO };
                if face_south {
                    let (ul, ur) = (lerp(tile, xl), lerp(tile, xr));
                    self.tess.vertex_uv(xd + xl, wtop, zz, ul, tile.3);
                    self.tess.vertex_uv(xd + xl, wbot, zz, ul, tile.4);
                    self.tess.vertex_uv(xd + xr, wbot, zz, ur, tile.4);
                    self.tess.vertex_uv(xd + xr, wtop, zz, ur, tile.3);
                } else {
                    // (seen from the north the texture runs from east to west)
                    let (ul, ur) = (lerp(tile, 1.0 - xl), lerp(tile, 1.0 - xr));
                    self.tess.vertex_uv(xd + xr, wtop, zz, ur, tile.3);
                    self.tess.vertex_uv(xd + xr, wbot, zz, ur, tile.4);
                    self.tess.vertex_uv(xd + xl, wbot, zz, ul, tile.4);
                    self.tess.vertex_uv(xd + xl, wtop, zz, ul, tile.3);
                }
            }
        }
        // walls facing east (+x) at x = 9/16 and west (-x) at x = 7/16: the rows, in runs
        for (face_east, tile) in [(true, &tiles[3]), (false, &tiles[2])] {
            let beside = if face_east { 2 } else { 0 };
            for (r0, r1) in runs(|j| filled[1][j] && !filled[beside][j]) {
                let (zl, zr) = (CUTS[r0], CUTS[r1 + 1]);
                let xx = xd + if face_east { HI } else { LO };
                if face_east {
                    // (seen from the east the texture runs from south to north)
                    let (ul, ur) = (lerp(tile, 1.0 - zl), lerp(tile, 1.0 - zr));
                    self.tess.vertex_uv(xx, wtop, zd + zr, ur, tile.3);
                    self.tess.vertex_uv(xx, wbot, zd + zr, ur, tile.4);
                    self.tess.vertex_uv(xx, wbot, zd + zl, ul, tile.4);
                    self.tess.vertex_uv(xx, wtop, zd + zl, ul, tile.3);
                } else {
                    let (ul, ur) = (lerp(tile, zl), lerp(tile, zr));
                    self.tess.vertex_uv(xx, wtop, zd + zl, ul, tile.3);
                    self.tess.vertex_uv(xx, wbot, zd + zl, ul, tile.4);
                    self.tess.vertex_uv(xx, wbot, zd + zr, ur, tile.4);
                    self.tess.vertex_uv(xx, wtop, zd + zr, ur, tile.3);
                }
            }
        }
        // the strips on the top and the bottom, a little beyond the block as 1.6.4's are (the block above or below may be glass with a face there)
        for (col, row_cells) in filled.iter().enumerate() {
            for (row, &cell) in row_cells.iter().enumerate() {
                if !cell {
                    continue;
                }
                let (x0, x1, z0, z1) = (xd + CUTS[col], xd + CUTS[col + 1], zd + CUTS[row], zd + CUTS[row + 1]);
                // (the strip texture runs along the arm: across the cell's narrow side)
                let along_z = col == 1 && row != 1;
                let u = |wx: f64, wz: f64| strip.get_u(if along_z { (wx - xd) * 16.0 } else { (wz - zd) * 16.0 }) as f64;
                let v = |wx: f64, wz: f64| strip.get_v(if along_z { (wz - zd) * 16.0 } else { (wx - xd) * 16.0 }) as f64;
                if top {
                    let yy = ytop + STRIP_LIFT;
                    self.tess.vertex_uv(x0, yy, z1, u(x0, z1), v(x0, z1));
                    self.tess.vertex_uv(x1, yy, z1, u(x1, z1), v(x1, z1));
                    self.tess.vertex_uv(x1, yy, z0, u(x1, z0), v(x1, z0));
                    self.tess.vertex_uv(x0, yy, z0, u(x0, z0), v(x0, z0));
                }
                if bottom {
                    let yy = ybot - STRIP_LIFT;
                    self.tess.vertex_uv(x0, yy, z0, u(x0, z0), v(x0, z0));
                    self.tess.vertex_uv(x1, yy, z0, u(x1, z0), v(x1, z0));
                    self.tess.vertex_uv(x1, yy, z1, u(x1, z1), v(x1, z1));
                    self.tess.vertex_uv(x0, yy, z1, u(x0, z1), v(x0, z1));
                }
            }
        }
    }
}

/// The runs of consecutive indices 0..3 for which `p` holds, as `(first, last)`.
fn runs(p: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for i in 0..3 {
        if !p(i) {
            continue;
        }
        match out.last_mut() {
            Some(l) if l.1 + 1 == i => l.1 = i,
            _ => out.push((i, i)),
        }
    }
    out
}
