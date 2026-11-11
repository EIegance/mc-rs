//! The small vector / matrix / quaternion maths of the ragdoll (f64, row-major 3 x 3 matrices, no dependencies).

pub type V3 = [f64; 3];
pub type M3 = [[f64; 3]; 3];

pub const ZERO: V3 = [0.0; 3];
pub const IDENTITY: M3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn mul(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}
pub fn norm(a: V3) -> V3 {
    let l = len(a);
    if l > 1e-12 {
        mul(a, 1.0 / l)
    } else {
        [0.0, 1.0, 0.0]
    }
}
/// `a` cut to at most `max` long.
pub fn clamp_len(a: V3, max: f64) -> V3 {
    let l = len(a);
    if l > max {
        mul(a, max / l)
    } else {
        a
    }
}
pub fn finite(a: V3) -> bool {
    a.iter().all(|c| c.is_finite())
}

pub fn m_mul(a: &M3, b: &M3) -> M3 {
    let mut m = [[0.0; 3]; 3];
    for (r, row) in m.iter_mut().enumerate() {
        for (c, v) in row.iter_mut().enumerate() {
            *v = (0..3).map(|k| a[r][k] * b[k][c]).sum();
        }
    }
    m
}
pub fn m_vec(m: &M3, v: V3) -> V3 {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}
pub fn m_t(m: &M3) -> M3 {
    [[m[0][0], m[1][0], m[2][0]], [m[0][1], m[1][1], m[2][1]], [m[0][2], m[1][2], m[2][2]]]
}
/// `glRotatef` about x, y, z (radians).
pub fn rot_x(a: f64) -> M3 {
    let (s, c) = a.sin_cos();
    [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
}
pub fn rot_y(a: f64) -> M3 {
    let (s, c) = a.sin_cos();
    [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
}
pub fn rot_z(a: f64) -> M3 {
    let (s, c) = a.sin_cos();
    [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]
}

/// `ModelPart.render`'s rotation: Z, then Y, then X (`Rz * Ry * Rx`).
pub fn from_euler_zyx(x: f64, y: f64, z: f64) -> M3 {
    m_mul(&rot_z(z), &m_mul(&rot_y(y), &rot_x(x)))
}

/// The angles (x, y, z) with `from_euler_zyx(x, y, z) == m`. At |y| = 90 degrees z is 0 (exact for drawing).
pub fn to_euler_zyx(m: &M3) -> [f64; 3] {
    let sy = (-m[2][0]).clamp(-1.0, 1.0);
    let y = sy.asin();
    if sy.abs() < 0.999_999 {
        [m[2][1].atan2(m[2][2]), y, m[1][0].atan2(m[0][0])]
    } else {
        [(-m[1][2]).atan2(m[1][1]), y, 0.0]
    }
}

/// A unit quaternion (w, x, y, z).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Q {
    pub w: f64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

pub const Q_ID: Q = Q { w: 1.0, x: 0.0, y: 0.0, z: 0.0 };

impl Q {
    pub fn mul(self, o: Q) -> Q {
        Q {
            w: self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
            x: self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            y: self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            z: self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
        }
    }
    pub fn conj(self) -> Q {
        Q { w: self.w, x: -self.x, y: -self.y, z: -self.z }
    }
    pub fn normalized(self) -> Q {
        let l = (self.w * self.w + self.x * self.x + self.y * self.y + self.z * self.z).sqrt();
        if l > 1e-12 && l.is_finite() {
            Q { w: self.w / l, x: self.x / l, y: self.y / l, z: self.z / l }
        } else {
            Q_ID
        }
    }
    pub fn from_axis_angle(axis: V3, angle: f64) -> Q {
        let a = norm(axis);
        let (s, c) = (angle * 0.5).sin_cos();
        Q { w: c, x: a[0] * s, y: a[1] * s, z: a[2] * s }
    }
    pub fn rotate(self, v: V3) -> V3 {
        m_vec(&self.to_m3(), v)
    }
    pub fn to_m3(self) -> M3 {
        let Q { w, x, y, z } = self;
        [
            [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
            [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
            [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
        ]
    }
    pub fn from_m3(m: &M3) -> Q {
        let t = m[0][0] + m[1][1] + m[2][2];
        let q = if t > 0.0 {
            let s = (t + 1.0).sqrt() * 2.0;
            Q { w: 0.25 * s, x: (m[2][1] - m[1][2]) / s, y: (m[0][2] - m[2][0]) / s, z: (m[1][0] - m[0][1]) / s }
        } else if m[0][0] > m[1][1] && m[0][0] > m[2][2] {
            let s = (1.0 + m[0][0] - m[1][1] - m[2][2]).sqrt() * 2.0;
            Q { w: (m[2][1] - m[1][2]) / s, x: 0.25 * s, y: (m[0][1] + m[1][0]) / s, z: (m[0][2] + m[2][0]) / s }
        } else if m[1][1] > m[2][2] {
            let s = (1.0 + m[1][1] - m[0][0] - m[2][2]).sqrt() * 2.0;
            Q { w: (m[0][2] - m[2][0]) / s, x: (m[0][1] + m[1][0]) / s, y: 0.25 * s, z: (m[1][2] + m[2][1]) / s }
        } else {
            let s = (1.0 + m[2][2] - m[0][0] - m[1][1]).sqrt() * 2.0;
            Q { w: (m[1][0] - m[0][1]) / s, x: (m[0][2] + m[2][0]) / s, y: (m[1][2] + m[2][1]) / s, z: 0.25 * s }
        };
        q.normalized()
    }
    /// The shortest rotation taking direction `a` onto direction `b` (unit vectors).
    pub fn arc(a: V3, b: V3) -> Q {
        let d = dot(a, b).clamp(-1.0, 1.0);
        if d > 1.0 - 1e-12 {
            return Q_ID;
        }
        if d < -1.0 + 1e-12 {
            // opposite: any axis across a
            let axis = if a[0].abs() < 0.9 { cross(a, [1.0, 0.0, 0.0]) } else { cross(a, [0.0, 1.0, 0.0]) };
            return Q::from_axis_angle(axis, std::f64::consts::PI);
        }
        let c = cross(a, b);
        Q { w: 1.0 + d, x: c[0], y: c[1], z: c[2] }.normalized()
    }
    /// The rotation as (axis, angle) with the angle in [0, pi].
    pub fn axis_angle(self) -> (V3, f64) {
        let q = if self.w < 0.0 { Q { w: -self.w, x: -self.x, y: -self.y, z: -self.z } } else { self };
        let s = (q.x * q.x + q.y * q.y + q.z * q.z).sqrt();
        if s < 1e-12 {
            ([0.0, 1.0, 0.0], 0.0)
        } else {
            ([q.x / s, q.y / s, q.z / s], 2.0 * s.atan2(q.w))
        }
    }
    /// This rotation scaled by `f` (0 = none, 1 = whole).
    pub fn scaled(self, f: f64) -> Q {
        let (axis, angle) = self.axis_angle();
        Q::from_axis_angle(axis, angle * f)
    }
    pub fn slerp(self, o: Q, t: f64) -> Q {
        let o = if self.w * o.w + self.x * o.x + self.y * o.y + self.z * o.z < 0.0 { Q { w: -o.w, x: -o.x, y: -o.y, z: -o.z } } else { o };
        // relative rotation, scaled
        self.mul(self.conj().mul(o).scaled(t)).normalized()
    }
}

/// A small deterministic generator (splitmix64) for the spin of a collapse.
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// In [-1, 1).
    pub fn signed(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn euler_round_trip_including_the_gimbal() {
        for (x, y, z) in [(0.3, 0.2, -0.4), (2.5, -1.0, 0.7), (-3.0, 0.0, 3.0), (0.5, std::f64::consts::FRAC_PI_2, 0.0), (0.5, -std::f64::consts::FRAC_PI_2, 0.2)] {
            let m = from_euler_zyx(x, y, z);
            let e = to_euler_zyx(&m);
            let m2 = from_euler_zyx(e[0], e[1], e[2]);
            for r in 0..3 {
                for c in 0..3 {
                    assert!((m[r][c] - m2[r][c]).abs() < 1e-6, "{x} {y} {z}: {m:?} {m2:?}");
                }
            }
        }
    }

    #[test]
    fn quaternions_agree_with_matrices() {
        let q = Q::from_axis_angle([1.0, 2.0, 3.0], 1.1);
        let m = q.to_m3();
        let back = Q::from_m3(&m);
        let v = [0.3, -0.7, 0.2];
        let (a, b) = (q.rotate(v), back.rotate(v));
        assert!(len(sub(a, b)) < 1e-9);
        let r = Q::arc([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]).rotate([1.0, 0.0, 0.0]);
        assert!(len(sub(r, [0.0, 1.0, 0.0])) < 1e-9);
        let h = Q_ID.slerp(Q::from_axis_angle([0.0, 0.0, 1.0], 1.0), 0.5);
        assert!((h.axis_angle().1 - 0.5).abs() < 1e-9);
    }
}
