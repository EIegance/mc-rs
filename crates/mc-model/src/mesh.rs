//! A part tree flattened to triangles, with the matrices `ModelPart.render` and `LivingEntityRenderer` apply (pivot, rotation Z Y X, the
//! translate, the mirror and the lift of the model so its feet stand at y = 0). No GL: the World Studio uploads the result.

use crate::Part;

/// One vertex of the flattened model, in blocks (the mob stands on y = 0, x mirrored as the game draws it, the front toward -z).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub normal: [f32; 3],
}

/// The `1/16` of `renderModel(.., 0.0625F)`.
pub const PIXEL: f32 = 0.0625;

/// `LivingEntityRenderer`: `glScalef(-1, -1, 1)` then `glTranslatef(0, -24 * 0.0625 - 0.0078125, 0)`.
const LIFT: f32 = 24.0 * PIXEL + 0.0078125;

/// A 3x3 matrix and a translation.
#[derive(Clone, Copy, Debug)]
struct Aff {
    m: [[f32; 3]; 3],
    t: [f32; 3],
}

impl Aff {
    fn apply(&self, v: [f32; 3]) -> [f32; 3] {
        let m = &self.m;
        [m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2] + self.t[0], m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2] + self.t[1], m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2] + self.t[2]]
    }

    fn linear(&self, v: [f32; 3]) -> [f32; 3] {
        let m = &self.m;
        [m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2], m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2], m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2]]
    }

    /// `self * other` (other first).
    fn then(&self, o: &Aff) -> Aff {
        let mut m = [[0.0; 3]; 3];
        for (r, row) in m.iter_mut().enumerate() {
            for (c, v) in row.iter_mut().enumerate() {
                *v = (0..3).map(|k| self.m[r][k] * o.m[k][c]).sum();
            }
        }
        let t = self.apply(o.t);
        Aff { m, t }
    }

    fn translation(t: [f32; 3]) -> Aff {
        Aff { m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], t }
    }

    /// `glRotatef(angle, axis)` for the three axes (radians).
    fn rot_x(a: f32) -> Aff {
        let (s, c) = a.sin_cos();
        Aff { m: [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]], t: [0.0; 3] }
    }

    fn rot_y(a: f32) -> Aff {
        let (s, c) = a.sin_cos();
        Aff { m: [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]], t: [0.0; 3] }
    }

    fn rot_z(a: f32) -> Aff {
        let (s, c) = a.sin_cos();
        Aff { m: [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]], t: [0.0; 3] }
    }
}

/// The triangles (three vertices each, two per quad) of `parts` as the entity renderer draws them: `scale` is the renderer's extra scale of
/// the whole mob (1.0 for most), applied about the feet.
pub fn flatten(parts: &[Part], scale: f32) -> Vec<Vertex> {
    let root = Aff { m: [[-scale, 0.0, 0.0], [0.0, -scale, 0.0], [0.0, 0.0, scale]], t: [0.0, LIFT * scale, 0.0] };
    let mut out = Vec::new();
    for p in parts {
        part(p, &root, &mut out);
    }
    out
}

fn part(p: &Part, parent: &Aff, out: &mut Vec<Vertex>) {
    if !p.visible {
        return;
    }
    // ModelPart.render: translate(translateX/Y/Z), then the pivot at x/y/z * scale and the rotations Z, Y, X
    let mut a = parent.then(&Aff::translation(p.translate));
    a = a.then(&Aff::translation([p.x * PIXEL, p.y * PIXEL, p.z * PIXEL]));
    if p.rotation_z != 0.0 {
        a = a.then(&Aff::rot_z(p.rotation_z));
    }
    if p.rotation_y != 0.0 {
        a = a.then(&Aff::rot_y(p.rotation_y));
    }
    if p.rotation_x != 0.0 {
        a = a.then(&Aff::rot_x(p.rotation_x));
    }
    for b in &p.boxes {
        for q in &b.quads {
            let n = a.linear(q.normal);
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            let normal = if len > 1e-6 { [n[0] / len, n[1] / len, n[2] / len] } else { [0.0, 1.0, 0.0] };
            let v = |i: usize| Vertex { pos: a.apply([q.pos[i][0] * PIXEL, q.pos[i][1] * PIXEL, q.pos[i][2] * PIXEL]), uv: q.uv[i], normal };
            for i in [0, 1, 2, 0, 2, 3] {
                out.push(v(i));
            }
        }
    }
    for c in &p.children {
        part(c, &a, out);
    }
}

/// The smallest and largest corner of the vertices (`([0; 3], [0; 3])` for none).
pub fn bounds(v: &[Vertex]) -> ([f32; 3], [f32; 3]) {
    let Some(f) = v.first() else { return ([0.0; 3], [0.0; 3]) };
    let (mut lo, mut hi) = (f.pos, f.pos);
    for p in v {
        for k in 0..3 {
            lo[k] = lo[k].min(p.pos[k]);
            hi[k] = hi[k].max(p.pos[k]);
        }
    }
    (lo, hi)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model_for_base, SUPPORTED};

    #[test]
    fn a_standing_zombie_is_two_blocks_tall_on_the_ground() {
        let m = model_for_base("zombie").unwrap();
        let v = flatten(&m.parts, m.scale);
        let (lo, hi) = bounds(&v);
        // the hat adds half a pixel around the head (8.5 pixels over the pivot); the legs reach the ground (the renderer's 0.0078125 lift)
        assert!((hi[1] - (1.5 + 0.0078125 + 8.5 / 16.0)).abs() < 1e-4 && (lo[1] - 0.0078125).abs() < 1e-4, "{lo:?} {hi:?}");
        assert!(hi[0] < 0.6 && lo[0] > -0.6);
    }

    #[test]
    fn every_supported_base_has_a_model_with_sane_uvs_and_unit_normals() {
        for key in SUPPORTED {
            let m = model_for_base(key).unwrap_or_else(|| panic!("{key}"));
            assert!(!m.parts.is_empty());
            let v = flatten(&m.parts, m.scale);
            assert!(v.len() >= 36, "{key}");
            for p in &v {
                assert!(p.uv.iter().all(|c| (-0.001..=1.001).contains(c)), "{key}: {:?}", p.uv);
                let l = (p.normal[0].powi(2) + p.normal[1].powi(2) + p.normal[2].powi(2)).sqrt();
                assert!((l - 1.0).abs() < 1e-3, "{key}: {l}");
            }
            let (lo, hi) = bounds(&v);
            assert!(lo[1] > -0.1 && hi[1] < 4.0, "{key}: {lo:?} {hi:?}");
        }
        assert!(model_for_base("blaze").is_none() && model_for_base("nonsense").is_none());
    }

    #[test]
    fn a_rotated_part_turns_about_its_pivot_in_the_order_z_y_x() {
        let mut p = Part::new((16, 16), 0, 0);
        p.add_box(0.0, 0.0, 0.0, 1, 1, 1, 0.0);
        p.set_pos(0.0, 0.0, 0.0);
        p.rotation_y = std::f32::consts::FRAC_PI_2;
        let v = flatten(&[p], 1.0);
        let (lo, hi) = bounds(&v);
        // the box [0,1]^3 (in pixels) turned a quarter about y: z goes to -x, x to z; then the game's mirror of x and y
        let px = PIXEL;
        assert!((hi[0] - 0.0).abs() < 1e-6 && (lo[0] + px).abs() < 1e-6, "{lo:?} {hi:?}");
    }

    #[test]
    fn the_cave_spider_is_smaller_than_the_spider() {
        let s = model_for_base("spider").unwrap();
        let c = model_for_base("cave_spider").unwrap();
        let (_, hs) = bounds(&flatten(&s.parts, s.scale));
        let (_, hc) = bounds(&flatten(&c.parts, c.scale));
        assert!((hc[1] / hs[1] - 0.7).abs() < 1e-3, "{hc:?} {hs:?}");
    }
}
