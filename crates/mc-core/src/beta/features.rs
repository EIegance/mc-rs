//! The b1.7.3 world generation features, draw order as in the source (BETA173.md section 8). All run on a [`BWorld`] and the population Random.

use super::world::*;
use crate::math_helper::{floor_d, sin};
use mc_jvm::java_math;
use mc_jvm::JavaRandom;

const PI_F: f32 = std::f32::consts::PI;

// ---- trees ------------------------------------------------------------------------------------------------------------------

/// `TreeFeature` (oak) and `BirchTreeFeature`.
pub fn oak_tree(w: &mut BWorld, r: &JavaRandom, x: i32, y: i32, z: i32, birch: bool) -> bool {
    let h = r.next_int_bounded(3) + if birch { 5 } else { 4 };
    if !(y >= 1 && y + h < 128) {
        return false;
    }
    let mut ok = true;
    for yy in y..=y + 1 + h {
        let mut rad = 1;
        if yy == y {
            rad = 0;
        }
        if yy >= y + 1 + h - 2 {
            rad = 2;
        }
        let mut xx = x - rad;
        while xx <= x + rad && ok {
            let mut zz = z - rad;
            while zz <= z + rad && ok {
                if (0..128).contains(&yy) {
                    let b = w.get_block(xx, yy, zz);
                    if b != 0 && b != LEAVES {
                        ok = false;
                    }
                } else {
                    ok = false;
                }
                zz += 1;
            }
            xx += 1;
        }
    }
    if !ok {
        return false;
    }
    let below = w.get_block(x, y - 1, z);
    if (below == GRASS || below == DIRT) && y < 128 - h - 1 {
        w.set_block_quietly(x, y - 1, z, DIRT);
        for yy in (y - 3 + h)..=(y + h) {
            let lay = yy - (y + h);
            let rad = 1 - lay / 2;
            for xx in (x - rad)..=(x + rad) {
                let dx = xx - x;
                for zz in (z - rad)..=(z + rad) {
                    let dz = zz - z;
                    if (dx.abs() != rad || dz.abs() != rad || (r.next_int_bounded(2) != 0 && lay != 0)) && !is_solid_render(w.get_block(xx, yy, zz)) {
                        if birch {
                            w.set_block_meta_quietly(xx, yy, zz, LEAVES, 2);
                        } else {
                            w.set_block_quietly(xx, yy, zz, LEAVES);
                        }
                    }
                }
            }
        }
        for i in 0..h {
            let b = w.get_block(x, y + i, z);
            if b == 0 || b == LEAVES {
                if birch {
                    w.set_block_meta_quietly(x, y + i, z, LOG, 2);
                } else {
                    w.set_block_quietly(x, y + i, z, LOG);
                }
            }
        }
        true
    } else {
        false
    }
}

/// `PineTreeFeature`
pub fn pine_tree(w: &mut BWorld, r: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
    let h = r.next_int_bounded(5) + 7;
    let bare = h - r.next_int_bounded(2) - 3;
    let crown = h - bare;
    let max_rad = 1 + r.next_int_bounded(crown + 1);
    if !(y >= 1 && y + h < 128) {
        return false;
    }
    let mut ok = true;
    let mut yy = y;
    while yy <= y + 1 + h && ok {
        let rad = if yy - y < bare { 0 } else { max_rad };
        let mut xx = x - rad;
        while xx <= x + rad && ok {
            let mut zz = z - rad;
            while zz <= z + rad && ok {
                if (0..128).contains(&yy) {
                    let b = w.get_block(xx, yy, zz);
                    if b != 0 && b != LEAVES {
                        ok = false;
                    }
                } else {
                    ok = false;
                }
                zz += 1;
            }
            xx += 1;
        }
        yy += 1;
    }
    if !ok {
        return false;
    }
    let below = w.get_block(x, y - 1, z);
    if (below == GRASS || below == DIRT) && y < 128 - h - 1 {
        w.set_block_quietly(x, y - 1, z, DIRT);
        let mut rad = 0;
        let mut yy = y + h;
        while yy >= y + bare {
            for xx in (x - rad)..=(x + rad) {
                let dx = xx - x;
                for zz in (z - rad)..=(z + rad) {
                    let dz = zz - z;
                    if (dx.abs() != rad || dz.abs() != rad || rad <= 0) && !is_solid_render(w.get_block(xx, yy, zz)) {
                        w.set_block_meta_quietly(xx, yy, zz, LEAVES, 1);
                    }
                }
            }
            if rad >= 1 && yy == y + bare + 1 {
                rad -= 1;
            } else if rad < max_rad {
                rad += 1;
            }
            yy -= 1;
        }
        for i in 0..h - 1 {
            let b = w.get_block(x, y + i, z);
            if b == 0 || b == LEAVES {
                w.set_block_meta_quietly(x, y + i, z, LOG, 1);
            }
        }
        true
    } else {
        false
    }
}

/// `SpruceTreeFeature`
pub fn spruce_tree(w: &mut BWorld, r: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
    let h = r.next_int_bounded(4) + 6;
    let bare = 1 + r.next_int_bounded(2);
    let crown = h - bare;
    let max_rad = 2 + r.next_int_bounded(2);
    if !(y >= 1 && y + h < 128) {
        return false;
    }
    let mut ok = true;
    let mut yy = y;
    while yy <= y + 1 + h && ok {
        let rad = if yy - y < bare { 0 } else { max_rad };
        let mut xx = x - rad;
        while xx <= x + rad && ok {
            let mut zz = z - rad;
            while zz <= z + rad && ok {
                if (0..128).contains(&yy) {
                    let b = w.get_block(xx, yy, zz);
                    if b != 0 && b != LEAVES {
                        ok = false;
                    }
                } else {
                    ok = false;
                }
                zz += 1;
            }
            xx += 1;
        }
        yy += 1;
    }
    if !ok {
        return false;
    }
    let below = w.get_block(x, y - 1, z);
    if (below == GRASS || below == DIRT) && y < 128 - h - 1 {
        w.set_block_quietly(x, y - 1, z, DIRT);
        let mut rad = r.next_int_bounded(2);
        let mut limit = 1;
        let mut next = 0;
        for layer in 0..=crown {
            let ly = y + h - layer;
            for xx in (x - rad)..=(x + rad) {
                let dx = xx - x;
                for zz in (z - rad)..=(z + rad) {
                    let dz = zz - z;
                    if (dx.abs() != rad || dz.abs() != rad || rad <= 0) && !is_solid_render(w.get_block(xx, ly, zz)) {
                        w.set_block_meta_quietly(xx, ly, zz, LEAVES, 1);
                    }
                }
            }
            if rad >= limit {
                rad = next;
                next = 1;
                limit += 1;
                if limit > max_rad {
                    limit = max_rad;
                }
            } else {
                rad += 1;
            }
        }
        let cut = r.next_int_bounded(3);
        for i in 0..h - cut {
            let b = w.get_block(x, y + i, z);
            if b == 0 || b == LEAVES {
                w.set_block_meta_quietly(x, y + i, z, LOG, 1);
            }
        }
        true
    } else {
        false
    }
}

const MINOR_AXES: [usize; 6] = [2, 0, 0, 1, 2, 1];

/// `LargeOakTreeFeature` (one instance per tree, `prepare(1.0, 1.0, 1.0)` applied).
pub struct LargeOak {
    random: JavaRandom,
    origin: [i32; 3],
    height: i32,
    trunk_height: i32,
    branch_slope: f64,
    branch_length_scale: f64,
    foliage_density: f64,
    max_trunk_height: i32,
    foliage_cluster_height: i32,
    branches: Vec<[i32; 4]>,
}

impl LargeOak {
    pub fn new() -> LargeOak {
        let mut t = LargeOak {
            random: JavaRandom::new(0),
            origin: [0; 3],
            height: 0,
            trunk_height: 0,
            branch_slope: 0.381,
            branch_length_scale: 1.0,
            foliage_density: 1.0,
            max_trunk_height: 12,
            foliage_cluster_height: 4,
            branches: Vec::new(),
        };
        t.prepare(1.0, 1.0, 1.0);
        t
    }

    fn prepare(&mut self, d0: f64, d1: f64, d2: f64) {
        self.max_trunk_height = (d0 * 12.0) as i32;
        if d0 > 0.5 {
            self.foliage_cluster_height = 5;
        }
        self.branch_length_scale = d1;
        self.foliage_density = d2;
    }

    #[allow(clippy::approx_constant)]
    fn make_branches(&mut self, w: &BWorld) {
        self.trunk_height = (self.height as f64 * 0.618) as i32;
        if self.trunk_height >= self.height {
            self.trunk_height = self.height - 1;
        }
        let mut per_layer = (1.382 + java_math::pow2(self.foliage_density * self.height as f64 / 13.0)) as i32;
        if per_layer < 1 {
            per_layer = 1;
        }
        let mut out: Vec<[i32; 4]> = Vec::new();
        let mut y = self.origin[1] + self.height - self.foliage_cluster_height;
        let trunk_top = self.origin[1] + self.trunk_height;
        let mut layer = y - self.origin[1];
        out.push([self.origin[0], y, self.origin[2], trunk_top]);
        y -= 1;
        while layer >= 0 {
            let shape = self.tree_shape(layer);
            if shape < 0.0f32 {
                y -= 1;
                layer -= 1;
            } else {
                let half = 0.5;
                let mut n = 0;
                while n < per_layer {
                    let len = self.branch_length_scale * (shape as f64 * (self.random.next_float() as f64 + 0.328));
                    let angle = self.random.next_float() as f64 * 2.0 * 3.14159;
                    let bx = floor_d(len * java_math::sin(angle) + self.origin[0] as f64 + half);
                    let bz = floor_d(len * java_math::cos(angle) + self.origin[2] as f64 + half);
                    let tip = [bx, y, bz];
                    let top = [bx, y + self.foliage_cluster_height, bz];
                    if self.try_branch(w, &tip, &top) == -1 {
                        let mut from = self.origin;
                        let dist = java_math::sqrt(java_math::pow2((self.origin[0] - tip[0]).abs() as f64) + java_math::pow2((self.origin[2] - tip[2]).abs() as f64));
                        let drop = dist * self.branch_slope;
                        if tip[1] as f64 - drop > trunk_top as f64 {
                            from[1] = trunk_top;
                        } else {
                            from[1] = (tip[1] as f64 - drop) as i32;
                        }
                        if self.try_branch(w, &from, &tip) == -1 {
                            out.push([bx, y, bz, from[1]]);
                        }
                    }
                    n += 1;
                }
                y -= 1;
                layer -= 1;
            }
        }
        self.branches = out;
    }

    fn tree_shape(&self, layer: i32) -> f32 {
        if (layer as f64) < self.height as f64 * 0.3 {
            return -1.618f32;
        }
        let half = self.height as f32 / 2.0f32;
        let off = self.height as f32 / 2.0f32 - layer as f32;
        let v = if off == 0.0f32 {
            half
        } else if off.abs() >= half {
            0.0f32
        } else {
            java_math::sqrt(java_math::pow2(half.abs() as f64) - java_math::pow2(off.abs() as f64)) as f32
        };
        v * 0.5f32
    }

    fn cluster_shape(&self, layer: i32) -> f32 {
        if layer < 0 || layer >= self.foliage_cluster_height {
            -1.0f32
        } else if layer != 0 && layer != self.foliage_cluster_height - 1 {
            3.0f32
        } else {
            2.0f32
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn place_cluster(&self, w: &mut BWorld, x: i32, y: i32, z: i32, shape: f32, major: usize, block: u8) {
        let reach = (shape as f64 + 0.618) as i32;
        let a1 = MINOR_AXES[major];
        let a2 = MINOR_AXES[major + 3];
        let base = [x, y, z];
        let mut pos = [0i32; 3];
        pos[major] = base[major];
        let mut i = -reach;
        while i <= reach {
            pos[a1] = base[a1] + i;
            let mut j = -reach;
            while j <= reach {
                let d = java_math::sqrt(java_math::pow2(i.abs() as f64 + 0.5) + java_math::pow2(j.abs() as f64 + 0.5));
                if d > shape as f64 {
                    j += 1;
                } else {
                    pos[a2] = base[a2] + j;
                    let b = w.get_block(pos[0], pos[1], pos[2]);
                    if b != 0 && b != 18 {
                        j += 1;
                    } else {
                        w.set_block_quietly(pos[0], pos[1], pos[2], block);
                        j += 1;
                    }
                }
            }
            i += 1;
        }
    }

    fn place_foliage_cluster(&self, w: &mut BWorld, x: i32, base_y: i32, z: i32) {
        let mut y = base_y;
        while y < base_y + self.foliage_cluster_height {
            let s = self.cluster_shape(y - base_y);
            self.place_cluster(w, x, y, z, s, 1, 18);
            y += 1;
        }
    }

    fn place_branch(&self, w: &mut BWorld, from: &[i32; 3], to: &[i32; 3], log: u8) {
        let mut d = [0i32; 3];
        let mut major = 0usize;
        for a in 0..3 {
            d[a] = to[a] - from[a];
            if d[a].abs() > d[major].abs() {
                major = a;
            }
        }
        if d[major] != 0 {
            let a1 = MINOR_AXES[major];
            let a2 = MINOR_AXES[major + 3];
            let step: i32 = if d[major] > 0 { 1 } else { -1 };
            let s1 = d[a1] as f64 / d[major] as f64;
            let s2 = d[a2] as f64 / d[major] as f64;
            let mut pos = [0i32; 3];
            let mut k = 0i32;
            let end = d[major] + step;
            while k != end {
                pos[major] = floor_d(from[major] as f64 + k as f64 + 0.5);
                pos[a1] = floor_d(from[a1] as f64 + k as f64 * s1 + 0.5);
                pos[a2] = floor_d(from[a2] as f64 + k as f64 * s2 + 0.5);
                w.set_block_quietly(pos[0], pos[1], pos[2], log);
                k += step;
            }
        }
    }

    fn try_branch(&self, w: &BWorld, from: &[i32; 3], to: &[i32; 3]) -> i32 {
        let mut d = [0i32; 3];
        let mut major = 0usize;
        for a in 0..3 {
            d[a] = to[a] - from[a];
            if d[a].abs() > d[major].abs() {
                major = a;
            }
        }
        if d[major] == 0 {
            return -1;
        }
        let a1 = MINOR_AXES[major];
        let a2 = MINOR_AXES[major + 3];
        let step: i32 = if d[major] > 0 { 1 } else { -1 };
        let s1 = d[a1] as f64 / d[major] as f64;
        let s2 = d[a2] as f64 / d[major] as f64;
        let mut pos = [0i32; 3];
        let mut k = 0i32;
        let end = d[major] + step;
        while k != end {
            pos[major] = from[major] + k;
            pos[a1] = floor_d(from[a1] as f64 + k as f64 * s1);
            pos[a2] = floor_d(from[a2] as f64 + k as f64 * s2);
            let b = w.get_block(pos[0], pos[1], pos[2]);
            if b != 0 && b != 18 {
                break;
            }
            k += step;
        }
        if k == end {
            -1
        } else {
            k.abs()
        }
    }

    fn can_place(&mut self, w: &BWorld) -> bool {
        let from = self.origin;
        let to = [self.origin[0], self.origin[1] + self.height - 1, self.origin[2]];
        let below = w.get_block(self.origin[0], self.origin[1] - 1, self.origin[2]);
        if below != 2 && below != 3 {
            return false;
        }
        let n = self.try_branch(w, &from, &to);
        if n == -1 {
            return true;
        }
        if n < 6 {
            return false;
        }
        self.height = n;
        true
    }

    pub fn place(&mut self, w: &mut BWorld, r: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
        let seed = r.next_long();
        self.random.set_seed(seed);
        self.origin = [x, y, z];
        if self.height == 0 {
            self.height = 5 + self.random.next_int_bounded(self.max_trunk_height);
        }
        if !self.can_place(w) {
            return false;
        }
        self.make_branches(w);
        for b in self.branches.clone() {
            self.place_foliage_cluster(w, b[0], b[1], b[2]);
        }
        // placeTrunk (trunk width 1)
        let o = self.origin;
        self.place_branch(w, &[o[0], o[1], o[2]], &[o[0], o[1] + self.trunk_height, o[2]], 17);
        // placeBranches
        let mut from = self.origin;
        for b in self.branches.clone() {
            let to = [b[0], b[1], b[2]];
            from[1] = b[3];
            let rel = from[1] - self.origin[1];
            if (rel as f64) >= self.height as f64 * 0.2 {
                self.place_branch(w, &from, &to, 17);
            }
        }
        true
    }
}

impl Default for LargeOak {
    fn default() -> Self {
        Self::new()
    }
}

// ---- lakes, dungeons, veins, clay ---------------------------------------------------------------------------------------------

/// `LakeFeature`
pub fn lake(w: &mut BWorld, r: &JavaRandom, mut x: i32, mut y: i32, mut z: i32, liquid: u8) -> bool {
    x -= 8;
    z -= 8;
    while y > 0 && w.is_air(x, y, z) {
        y -= 1;
    }
    y -= 4;
    let mut mask = [false; 2048];
    let blobs = r.next_int_bounded(4) + 4;
    for _ in 0..blobs {
        let a = r.next_double() * 6.0 + 3.0;
        let b = r.next_double() * 4.0 + 2.0;
        let c = r.next_double() * 6.0 + 3.0;
        let cx = r.next_double() * (16.0 - a - 2.0) + 1.0 + a / 2.0;
        let cy = r.next_double() * (8.0 - b - 4.0) + 2.0 + b / 2.0;
        let cz = r.next_double() * (16.0 - c - 2.0) + 1.0 + c / 2.0;
        for i in 1..15 {
            for j in 1..15 {
                for k in 1..7 {
                    let dx = (i as f64 - cx) / (a / 2.0);
                    let dy = (k as f64 - cy) / (b / 2.0);
                    let dz = (j as f64 - cz) / (c / 2.0);
                    let d = dx * dx + dy * dy + dz * dz;
                    if d < 1.0 {
                        mask[(i * 16 + j) * 8 + k] = true;
                    }
                }
            }
        }
    }
    let edge = |m: &[bool; 2048], i: usize, j: usize, k: usize| -> bool {
        !m[(i * 16 + j) * 8 + k]
            && (i < 15 && m[((i + 1) * 16 + j) * 8 + k]
                || i > 0 && m[((i - 1) * 16 + j) * 8 + k]
                || j < 15 && m[(i * 16 + j + 1) * 8 + k]
                || j > 0 && m[(i * 16 + (j - 1)) * 8 + k]
                || k < 7 && m[(i * 16 + j) * 8 + k + 1]
                || k > 0 && m[(i * 16 + j) * 8 + (k - 1)])
    };
    for i in 0..16usize {
        for j in 0..16usize {
            for k in 0..8usize {
                if edge(&mask, i, j, k) {
                    let (bx, by, bz) = (x + i as i32, y + k as i32, z + j as i32);
                    let m = w.get_material(bx, by, bz);
                    if k >= 4 && m.is_liquid() {
                        return false;
                    }
                    if k < 4 && !m.is_solid() && w.get_block(bx, by, bz) != liquid {
                        return false;
                    }
                }
            }
        }
    }
    for i in 0..16usize {
        for j in 0..16usize {
            for k in 0..8usize {
                if mask[(i * 16 + j) * 8 + k] {
                    w.set_block_quietly(x + i as i32, y + k as i32, z + j as i32, if k >= 4 { 0 } else { liquid });
                }
            }
        }
    }
    for i in 0..16usize {
        for j in 0..16usize {
            for k in 4..8usize {
                if mask[(i * 16 + j) * 8 + k] && w.get_block(x + i as i32, y + k as i32 - 1, z + j as i32) == DIRT && w.get_sky_light(x + i as i32, y + k as i32, z + j as i32) > 0 {
                    w.set_block_quietly(x + i as i32, y + k as i32 - 1, z + j as i32, GRASS);
                }
            }
        }
    }
    if material(liquid) == Mat::Lava {
        for i in 0..16usize {
            for j in 0..16usize {
                for k in 0..8usize {
                    if edge(&mask, i, j, k) && (k < 4 || r.next_int_bounded(2) != 0) && w.get_material(x + i as i32, y + k as i32, z + j as i32).is_solid() {
                        w.set_block_quietly(x + i as i32, y + k as i32, z + j as i32, STONE);
                    }
                }
            }
        }
    }
    true
}

fn pick_loot(r: &JavaRandom) -> Option<Stack> {
    let s = |id: i16, count: u8, damage: i16| Some(Stack { id, count, damage });
    let pick = r.next_int_bounded(11);
    match pick {
        0 => s(329, 1, 0),
        1 => s(265, (r.next_int_bounded(4) + 1) as u8, 0),
        2 => s(297, 1, 0),
        3 => s(296, (r.next_int_bounded(4) + 1) as u8, 0),
        4 => s(289, (r.next_int_bounded(4) + 1) as u8, 0),
        5 => s(287, (r.next_int_bounded(4) + 1) as u8, 0),
        6 => s(325, 1, 0),
        7 if r.next_int_bounded(100) == 0 => s(322, 1, 0),
        8 if r.next_int_bounded(2) == 0 => s(331, (r.next_int_bounded(4) + 1) as u8, 0),
        9 if r.next_int_bounded(10) == 0 => s(2256 + r.next_int_bounded(2) as i16, 1, 0),
        10 => s(351, 1, 3),
        _ => None,
    }
}

/// `DungeonFeature` (the two removal arms are kept as in the source)
#[allow(clippy::if_same_then_else)]
pub fn dungeon(w: &mut BWorld, r: &JavaRandom, x: i32, y: i32, z: i32) -> bool {
    let h = 3;
    let rx = r.next_int_bounded(2) + 2;
    let rz = r.next_int_bounded(2) + 2;
    let mut openings = 0;
    for xx in x - rx - 1..=x + rx + 1 {
        for yy in y - 1..=y + h + 1 {
            for zz in z - rz - 1..=z + rz + 1 {
                let m = w.get_material(xx, yy, zz);
                if yy == y - 1 && !m.is_solid() {
                    return false;
                }
                if yy == y + h + 1 && !m.is_solid() {
                    return false;
                }
                if (xx == x - rx - 1 || xx == x + rx + 1 || zz == z - rz - 1 || zz == z + rz + 1) && yy == y && w.is_air(xx, yy, zz) && w.is_air(xx, yy + 1, zz) {
                    openings += 1;
                }
            }
        }
    }
    if !(1..=5).contains(&openings) {
        return false;
    }
    for xx in x - rx - 1..=x + rx + 1 {
        let mut yy = y + h;
        while yy >= y - 1 {
            for zz in z - rz - 1..=z + rz + 1 {
                if xx != x - rx - 1 && yy != y - 1 && zz != z - rz - 1 && xx != x + rx + 1 && yy != y + h + 1 && zz != z + rz + 1 {
                    w.set_block(xx, yy, zz, 0);
                } else if yy >= 0 && !w.get_material(xx, yy - 1, zz).is_solid() {
                    w.set_block(xx, yy, zz, 0);
                } else if w.get_material(xx, yy, zz).is_solid() {
                    if yy == y - 1 && r.next_int_bounded(4) != 0 {
                        w.set_block(xx, yy, zz, MOSSY_COBBLE);
                    } else {
                        w.set_block(xx, yy, zz, COBBLE);
                    }
                }
            }
            yy -= 1;
        }
    }
    for _ in 0..2 {
        for _ in 0..3 {
            let cx = x + r.next_int_bounded(rx * 2 + 1) - rx;
            let cy = y;
            let cz = z + r.next_int_bounded(rz * 2 + 1) - rz;
            if w.is_air(cx, cy, cz) {
                let mut solid = 0;
                if w.get_material(cx - 1, cy, cz).is_solid() {
                    solid += 1;
                }
                if w.get_material(cx + 1, cy, cz).is_solid() {
                    solid += 1;
                }
                if w.get_material(cx, cy, cz - 1).is_solid() {
                    solid += 1;
                }
                if w.get_material(cx, cy, cz + 1).is_solid() {
                    solid += 1;
                }
                if solid == 1 {
                    w.set_block(cx, cy, cz, CHEST);
                    for _ in 0..8 {
                        let stack = pick_loot(r);
                        if let Some(stack) = stack {
                            let slot = r.next_int_bounded(27) as usize;
                            if let Some(Tile::Chest(items)) = w.tile_mut(cx, cy, cz) {
                                items[slot] = Some(stack);
                            }
                        }
                    }
                    break;
                }
            }
        }
    }
    w.set_block(x, y, z, SPAWNER);
    let entity = match r.next_int_bounded(4) {
        0 => "Skeleton",
        1 | 2 => "Zombie",
        3 => "Spider",
        _ => "",
    };
    if let Some(Tile::Spawner { entity: e, .. }) = w.tile_mut(x, y, z) {
        *e = entity.to_string();
    }
    true
}

#[allow(clippy::too_many_arguments)]
/// The elongated-ellipsoid walk of `VeinFeature` (`clay` = `ClayPatchFeature`, which loops its box in another order and only swaps sand).
pub fn vein(w: &mut BWorld, r: &JavaRandom, x: i32, y: i32, z: i32, block: u8, size: i32, clay: bool) -> bool {
    if clay && w.get_material(x, y, z) != Mat::Water {
        return false;
    }
    let a = r.next_float() * PI_F;
    let sz = size as f32;
    let x1 = ((x + 8) as f32 + sin(a) * sz / 8.0f32) as f64;
    let x2 = ((x + 8) as f32 - sin(a) * sz / 8.0f32) as f64;
    let z1 = ((z + 8) as f32 + crate::math_helper::cos(a) * sz / 8.0f32) as f64;
    let z2 = ((z + 8) as f32 - crate::math_helper::cos(a) * sz / 8.0f32) as f64;
    let y1 = (y + r.next_int_bounded(3) + 2) as f64;
    let y2 = (y + r.next_int_bounded(3) + 2) as f64;
    for i in 0..=size {
        let cx = x1 + (x2 - x1) * i as f64 / size as f64;
        let cy = y1 + (y2 - y1) * i as f64 / size as f64;
        let cz = z1 + (z2 - z1) * i as f64 / size as f64;
        let d = r.next_double() * size as f64 / 16.0;
        let rad = (sin(i as f32 * PI_F / size as f32) + 1.0f32) as f64 * d + 1.0;
        let rad_y = rad;
        let (minx, maxx) = (floor_d(cx - rad / 2.0), floor_d(cx + rad / 2.0));
        let (miny, maxy) = (floor_d(cy - rad_y / 2.0), floor_d(cy + rad_y / 2.0));
        let (minz, maxz) = (floor_d(cz - rad / 2.0), floor_d(cz + rad / 2.0));
        if clay {
            for bx in minx..=maxx {
                for by in miny..=maxy {
                    for bz in minz..=maxz {
                        let dx = (bx as f64 + 0.5 - cx) / (rad / 2.0);
                        let dy = (by as f64 + 0.5 - cy) / (rad_y / 2.0);
                        let dz = (bz as f64 + 0.5 - cz) / (rad / 2.0);
                        if dx * dx + dy * dy + dz * dz < 1.0 && w.get_block(bx, by, bz) == SAND {
                            w.set_block_quietly(bx, by, bz, block);
                        }
                    }
                }
            }
        } else {
            for bx in minx..=maxx {
                let dx = (bx as f64 + 0.5 - cx) / (rad / 2.0);
                if dx * dx < 1.0 {
                    for by in miny..=maxy {
                        let dy = (by as f64 + 0.5 - cy) / (rad_y / 2.0);
                        if dx * dx + dy * dy < 1.0 {
                            for bz in minz..=maxz {
                                let dz = (bz as f64 + 0.5 - cz) / (rad / 2.0);
                                if dx * dx + dy * dy + dz * dz < 1.0 && w.get_block(bx, by, bz) == STONE {
                                    w.set_block_quietly(bx, by, bz, block);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    true
}

// ---- plants -------------------------------------------------------------------------------------------------------------------

/// `PlantFeature` (flowers, mushrooms)
pub fn plant(w: &mut BWorld, r: &JavaRandom, x: i32, y: i32, z: i32, id: u8) {
    for _ in 0..64 {
        let px = x + r.next_int_bounded(8) - r.next_int_bounded(8);
        let py = y + r.next_int_bounded(4) - r.next_int_bounded(4);
        let pz = z + r.next_int_bounded(8) - r.next_int_bounded(8);
        if w.is_air(px, py, pz) && w.plant_can_survive(id, px, py, pz) {
            w.set_block_quietly(px, py, pz, id);
        }
    }
}

/// `TallPlantFeature`
pub fn tall_plant(w: &mut BWorld, r: &JavaRandom, x: i32, mut y: i32, z: i32, variant: u8) {
    loop {
        let b = w.get_block(x, y, z);
        if !((b == 0 || b == LEAVES) && y > 0) {
            break;
        }
        y -= 1;
    }
    for _ in 0..128 {
        let px = x + r.next_int_bounded(8) - r.next_int_bounded(8);
        let py = y + r.next_int_bounded(4) - r.next_int_bounded(4);
        let pz = z + r.next_int_bounded(8) - r.next_int_bounded(8);
        if w.is_air(px, py, pz) && w.plant_can_survive(TALLGRASS, px, py, pz) {
            w.set_block_meta_quietly(px, py, pz, TALLGRASS, variant);
        }
    }
}

/// `DeadBushFeature`
pub fn dead_bush(w: &mut BWorld, r: &JavaRandom, x: i32, mut y: i32, z: i32) {
    loop {
        let b = w.get_block(x, y, z);
        if !((b == 0 || b == LEAVES) && y > 0) {
            break;
        }
        y -= 1;
    }
    for _ in 0..4 {
        let px = x + r.next_int_bounded(8) - r.next_int_bounded(8);
        let py = y + r.next_int_bounded(4) - r.next_int_bounded(4);
        let pz = z + r.next_int_bounded(8) - r.next_int_bounded(8);
        if w.is_air(px, py, pz) && w.plant_can_survive(DEADBUSH, px, py, pz) {
            w.set_block_quietly(px, py, pz, DEADBUSH);
        }
    }
}

/// `CactusFeature`
pub fn cactus(w: &mut BWorld, r: &JavaRandom, x: i32, y: i32, z: i32) {
    for _ in 0..10 {
        let px = x + r.next_int_bounded(8) - r.next_int_bounded(8);
        let py = y + r.next_int_bounded(4) - r.next_int_bounded(4);
        let pz = z + r.next_int_bounded(8) - r.next_int_bounded(8);
        if w.is_air(px, py, pz) {
            let inner = r.next_int_bounded(3) + 1;
            let n = 1 + r.next_int_bounded(inner);
            for i in 0..n {
                if w.cactus_can_survive(px, py + i, pz) {
                    w.set_block_quietly(px, py + i, pz, CACTUS);
                }
            }
        }
    }
}

/// `SugarcaneFeature`
pub fn sugarcane(w: &mut BWorld, r: &JavaRandom, x: i32, y: i32, z: i32) {
    for _ in 0..20 {
        let px = x + r.next_int_bounded(4) - r.next_int_bounded(4);
        let py = y;
        let pz = z + r.next_int_bounded(4) - r.next_int_bounded(4);
        if w.is_air(px, py, pz)
            && (w.get_material(px - 1, py - 1, pz) == Mat::Water
                || w.get_material(px + 1, py - 1, pz) == Mat::Water
                || w.get_material(px, py - 1, pz - 1) == Mat::Water
                || w.get_material(px, py - 1, pz + 1) == Mat::Water)
        {
            let inner = r.next_int_bounded(3) + 1;
            let n = 2 + r.next_int_bounded(inner);
            for i in 0..n {
                if w.reeds_can_survive(px, py + i, pz) {
                    w.set_block_quietly(px, py + i, pz, REEDS);
                }
            }
        }
    }
}

/// `PumpkinPatchFeature`
pub fn pumpkin_patch(w: &mut BWorld, r: &JavaRandom, x: i32, y: i32, z: i32) {
    for _ in 0..64 {
        let px = x + r.next_int_bounded(8) - r.next_int_bounded(8);
        let py = y + r.next_int_bounded(4) - r.next_int_bounded(4);
        let pz = z + r.next_int_bounded(8) - r.next_int_bounded(8);
        // (`PumpkinBlock.canBePlaced`: the cell is air or replaceable, the block below a solid cube)
        if w.is_air(px, py, pz) && w.get_block(px, py - 1, pz) == GRASS && w.is_solid_block(px, py - 1, pz) {
            let meta = r.next_int_bounded(4) as u8;
            w.set_block_meta_quietly(px, py, pz, PUMPKIN, meta);
        }
    }
}

/// `LiquidFallFeature` (springs): the first tick of the liquid runs at once with the population Random, and the flow that follows with `World.random`.
pub fn liquid_fall(w: &mut BWorld, r: &JavaRandom, x: i32, y: i32, z: i32, liquid: u8) -> bool {
    if w.get_block(x, y + 1, z) != STONE {
        return false;
    }
    if w.get_block(x, y - 1, z) != STONE {
        return false;
    }
    if w.get_block(x, y, z) != 0 && w.get_block(x, y, z) != STONE {
        return false;
    }
    let mut stone = 0;
    for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        if w.get_block(x + dx, y, z + dz) == STONE {
            stone += 1;
        }
    }
    let mut air = 0;
    for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        if w.is_air(x + dx, y, z + dz) {
            air += 1;
        }
    }
    if stone == 3 && air == 1 {
        w.set_block(x, y, z, liquid);
        w.do_ticks_immediately = true;
        w.tick(liquid, x, y, z, r);
        w.do_ticks_immediately = false;
    }
    true
}
