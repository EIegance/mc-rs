//! `Frustum` + `FrustumData.contains` + `FrustumCuller`: the six clip planes from the GL projection and model-view matrices
//! (as the original reads them back from the pipeline), and the box test, with the original's `float` arithmetic.

/// How a box lies against the six planes (SOD-19): decided with a margin, so `Inside` and `Outside` hold for every box within it
/// whatever the rounding of [`Frustum::contains`]' `f64` sums.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Every corner is in front of every plane: [`Frustum::contains`] is true for the box and for each box inside it.
    Inside,
    /// All corners are behind one plane: `contains` is false for the box and for each box inside it.
    Outside,
    /// Neither is certain (a plane cuts the box, or a value is within the margin of 0 or not a number): test the boxes inside one by one.
    Straddle,
}

/// The margin of [`Frustum::classify`]: the plane sums are of at most a few thousand with `f64` rounding of about 1e-12.
const CLASS_EPS: f64 = 1e-6;

/// `Frustum.getInstance()`'s planes.
#[derive(Clone, Copy, Debug)]
pub struct Frustum {
    planes: [[f32; 4]; 6],
    /// The model-view matrix the planes were made with (the camera's; `occlusion` takes the eye from it).
    model: [f32; 16],
    /// The projection matrix they were made with (SOD-6 takes the near plane's reach from it).
    projection: [f32; 16],
}

impl Frustum {
    /// `Frustum.compute`: `clip = model * projection` (row by row, as the original writes it), then the planes
    /// right, left, bottom, top, far, near, each normalised by `MathHelper.sqrt(a*a + b*b + c*c)`.
    pub fn from_matrices(projection: &[f32; 16], model: &[f32; 16]) -> Self {
        let (p, m) = (projection, model);
        let mut c = [0f32; 16];
        for r in 0..4 {
            for col in 0..4 {
                c[r * 4 + col] = m[r * 4] * p[col] + m[r * 4 + 1] * p[4 + col] + m[r * 4 + 2] * p[8 + col] + m[r * 4 + 3] * p[12 + col];
            }
        }
        let mut planes = [[0f32; 4]; 6];
        // (the sign of the clip column and which one: `c3 -/+ c0`, `c3 +/- c1`, `c3 -/+ c2`)
        let defs: [(usize, f32); 6] = [(0, -1.0), (0, 1.0), (1, 1.0), (1, -1.0), (2, -1.0), (2, 1.0)];
        for (i, &(k, sign)) in defs.iter().enumerate() {
            let mut v = [0f32; 4];
            for (row, slot) in v.iter_mut().enumerate() {
                let (a, b) = (c[row * 4 + 3], c[row * 4 + k]);
                *slot = if sign > 0.0 { a + b } else { a - b };
            }
            let len = ((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]) as f64).sqrt() as f32;
            for x in v.iter_mut() {
                *x /= len;
            }
            planes[i] = v;
        }
        Self { planes, model: *model, projection: *projection }
    }

    /// The model-view matrix the planes were made with.
    pub fn model(&self) -> &[f32; 16] {
        &self.model
    }

    /// The projection matrix the planes were made with.
    pub fn projection(&self) -> &[f32; 16] {
        &self.projection
    }

    /// `FrustumData.contains`: false when all eight corners are behind one plane. Boxes are relative to the camera.
    pub fn contains(&self, min: [f64; 3], max: [f64; 3]) -> bool {
        for pl in &self.planes {
            let (a, b, c, d) = (pl[0] as f64, pl[1] as f64, pl[2] as f64, pl[3] as f64);
            let mut any = false;
            for corner in 0..8 {
                let x = if corner & 1 == 0 { min[0] } else { max[0] };
                let y = if corner & 2 == 0 { min[1] } else { max[1] };
                let z = if corner & 4 == 0 { min[2] } else { max[2] };
                if a * x + b * y + c * z + d > 0.0 {
                    any = true;
                    break;
                }
            }
            if !any {
                return false;
            }
        }
        true
    }

    /// SOD-19: [`Class`] of the box (relative to the camera) against the planes. Per plane the smallest and the largest corner sum
    /// are found from the signs of its normal instead of eight sums.
    pub fn classify(&self, min: [f64; 3], max: [f64; 3]) -> Class {
        let mut inside = true;
        for pl in &self.planes {
            let (a, b, c, d) = (pl[0] as f64, pl[1] as f64, pl[2] as f64, pl[3] as f64);
            let (ax, bx, cx) = (if a >= 0.0 { (min[0], max[0]) } else { (max[0], min[0]) }, if b >= 0.0 { (min[1], max[1]) } else { (max[1], min[1]) }, if c >= 0.0 { (min[2], max[2]) } else { (max[2], min[2]) });
            let lo = a * ax.0 + b * bx.0 + c * cx.0 + d;
            let hi = a * ax.1 + b * bx.1 + c * cx.1 + d;
            if hi < -CLASS_EPS {
                return Class::Outside;
            }
            // (a number that is not one fails both comparisons: Straddle)
            if lo.partial_cmp(&CLASS_EPS) != Some(std::cmp::Ordering::Greater) {
                inside = false;
            }
        }
        if inside {
            Class::Inside
        } else {
            Class::Straddle
        }
    }

    /// [`Frustum::classify`] with the camera at `offset`, like [`Frustum::is_visible`].
    pub fn classify_at(&self, offset: (f64, f64, f64), min: [f64; 3], max: [f64; 3]) -> Class {
        self.classify([min[0] - offset.0, min[1] - offset.1, min[2] - offset.2], [max[0] - offset.0, max[1] - offset.1, max[2] - offset.2])
    }

    /// `FrustumCuller.isVisible(box)` with the camera at `offset`.
    pub fn is_visible(&self, offset: (f64, f64, f64), min: [f64; 3], max: [f64; 3]) -> bool {
        self.contains([min[0] - offset.0, min[1] - offset.1, min[2] - offset.2], [max[0] - offset.0, max[1] - offset.1, max[2] - offset.2])
    }

    /// Reads the current GL matrices (`glGetFloat(GL_PROJECTION_MATRIX / GL_MODELVIEW_MATRIX)`); waits for every queued command.
    pub fn from_gl() -> Self {
        let (p, m) = crate::cam_matrix::read_gl();
        Self::from_matrices(&p, &m)
    }

    /// `Frustum.getInstance()` of the world camera: the matrices the camera's set-up made, kept on the CPU (`cam_matrix`; no read-back);
    /// the pipeline's when no world camera has been set up.
    pub fn current() -> Self {
        let (p, m) = crate::cam_matrix::matrices();
        Self::from_matrices(&p, &m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A column-major `gluPerspective(90, 1, 0.05, 100)` and the identity model-view (the camera looks down -z).
    fn looking_down_z() -> Frustum {
        let (n, f) = (0.05f32, 100.0f32);
        let mut p = [0f32; 16];
        p[0] = 1.0;
        p[5] = 1.0;
        p[10] = (f + n) / (n - f);
        p[11] = -1.0;
        p[14] = 2.0 * f * n / (n - f);
        let mut m = [0f32; 16];
        for i in 0..4 {
            m[i * 5] = 1.0;
        }
        Frustum::from_matrices(&p, &m)
    }

    #[test]
    fn boxes_in_front_are_visible_and_behind_are_not() {
        let f = looking_down_z();
        assert!(f.contains([-1.0, -1.0, -11.0], [1.0, 1.0, -9.0]));
        assert!(!f.contains([-1.0, -1.0, 9.0], [1.0, 1.0, 11.0]));
        // beyond the far plane, and far off to the side
        assert!(!f.contains([-1.0, -1.0, -210.0], [1.0, 1.0, -200.0]));
        assert!(!f.contains([60.0, -1.0, -11.0], [62.0, 1.0, -9.0]));
        // a box that only touches the view from the side still counts
        assert!(f.contains([8.0, -1.0, -11.0], [12.0, 1.0, -9.0]));
    }

    #[test]
    fn the_camera_offset_moves_the_box() {
        let f = looking_down_z();
        assert!(f.is_visible((100.0, 64.0, 100.0), [99.0, 63.0, 89.0], [101.0, 65.0, 91.0]));
        assert!(!f.is_visible((100.0, 64.0, 100.0), [99.0, 63.0, 109.0], [101.0, 65.0, 111.0]));
    }

    /// D206: the 0.2 x 0.2 box of a sleeping player lies 0.12 to 0.32 under the pillow camera (the entity's position is its eyes,
    /// 0.2 above the box's floor, and the camera sits 0.12 above that): even a 90 degree view does not reach it, so
    /// `renderEntities` never draws the body the camera looks from.
    #[test]
    fn the_box_under_the_pillow_camera_is_culled() {
        let f = looking_down_z();
        assert!(!f.contains([-0.1, -0.32, -0.1], [0.1, -0.12, 0.1]));
        // (a box as low but a metre ahead is in view)
        assert!(f.contains([-0.1, -0.32, -1.1], [0.1, -0.12, -0.9]));
    }
}
